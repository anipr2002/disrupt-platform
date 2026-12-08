//! Where recordings are kept: a folder on the server's own disk, or a bucket in any
//! S3-compatible store (AWS S3, MinIO, Cloudflare R2, Ceph, Backblaze B2), both through
//! `object_store`, so every route reads and writes either with the same calls.
//!
//! In an S3 bucket a recording is read without passing through the server: each read of
//! the stream link is sent on to a presigned URL of the object itself, minted for that
//! read and valid for [`S3::link_lifetime`]. A store
//! that the server reaches at one address and the app at another (MinIO in Docker
//! Compose: `http://minio:9000` inside, `http://127.0.0.1:4891` outside) signs its links
//! for [`S3::public_endpoint`], since a signature covers the host it was made for.

use std::fmt;
use std::path::Path as FilePath;
use std::sync::Arc;
use std::time::Duration;

use object_store::ObjectStore;
use object_store::aws::{AmazonS3, AmazonS3Builder};
use object_store::local::LocalFileSystem;
use object_store::path::Path;
use object_store::signer::Signer;

/// How long a link to a recording in an S3 bucket works unless told otherwise. Each read
/// gets a link of its own, so it need only outlast the redirect to it; a store checks it
/// when a request starts, so a long read is not cut off.
pub const DEFAULT_LINK_LIFETIME: Duration = Duration::from_secs(60);
/// The longest a presigned link may work, as SigV4 allows.
pub const MOST_LINK_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Where recordings are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Bucket {
    /// The folder `bucket` in the server's data folder.
    #[default]
    Folder,
    /// A bucket in an S3-compatible store.
    S3(S3),
}

/// A bucket in an S3-compatible store, and how to reach it.
#[derive(Clone, PartialEq, Eq)]
pub struct S3 {
    /// The bucket's name. It must exist.
    pub bucket: String,
    /// The store's region; MinIO takes any.
    pub region: String,
    /// Where the server reaches the store, such as `http://minio:9000`; AWS's own
    /// endpoint for the region when `None`.
    pub endpoint: Option<String>,
    /// Where the app reaches the store, which links are signed for; `endpoint` when
    /// `None`.
    pub public_endpoint: Option<String>,
    /// The access key's ID.
    pub access_key_id: String,
    /// The access key's secret. Never printed.
    pub secret_access_key: String,
    /// How long a link to a recording works.
    pub link_lifetime: Duration,
}

impl fmt::Debug for S3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("S3")
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .field("public_endpoint", &self.public_endpoint)
            .field("access_key_id", &self.access_key_id)
            .field("secret_access_key", &"…")
            .field("link_lifetime", &self.link_lifetime)
            .finish()
    }
}

/// A bucket, open.
#[derive(Debug, Clone)]
pub(crate) struct Opened {
    /// What the server reads and writes through.
    pub(crate) store: Arc<dyn ObjectStore>,
    /// What signs links straight to objects, for a store the app can reach itself.
    pub(crate) signer: Option<Arc<dyn Signer>>,
    /// How long those links work.
    pub(crate) link_lifetime: Duration,
}

impl Opened {
    /// A link that reads `object` straight from the store for a while, if the store gives
    /// such links.
    pub(crate) async fn link(&self, object: &Path) -> Option<Result<String, String>> {
        let signer = self.signer.as_ref()?;
        Some(
            signer
                .signed_url(hyper::Method::GET, object, self.link_lifetime)
                .await
                .map(|url| url.to_string())
                .map_err(|e| e.to_string()),
        )
    }
}

/// Why a bucket could not be opened.
#[derive(Debug, thiserror::Error)]
#[error("cannot use the bucket {what}: {why}")]
pub struct BucketError {
    /// The bucket, as configured.
    pub what: String,
    /// What went wrong.
    pub why: String,
}

/// Opens `bucket`; a folder bucket is `folder`, made if missing.
pub(crate) fn open(bucket: &Bucket, folder: &FilePath) -> Result<Opened, BucketError> {
    match bucket {
        Bucket::Folder => {
            let failed = |why: String| BucketError {
                what: folder.display().to_string(),
                why,
            };
            std::fs::create_dir_all(folder).map_err(|e| failed(e.to_string()))?;
            let store =
                LocalFileSystem::new_with_prefix(folder).map_err(|e| failed(e.to_string()))?;
            Ok(Opened {
                store: Arc::new(store),
                signer: None,
                link_lifetime: Duration::ZERO,
            })
        }
        Bucket::S3(s3) => {
            if s3.link_lifetime.is_zero() || s3.link_lifetime > MOST_LINK_LIFETIME {
                return Err(BucketError {
                    what: format!("s3://{}", s3.bucket),
                    why: format!(
                        "links must work for between a second and seven days, not {} s",
                        s3.link_lifetime.as_secs()
                    ),
                });
            }
            let store = s3_store(s3, s3.endpoint.as_deref())?;
            let signer = match &s3.public_endpoint {
                Some(public) if Some(public) != s3.endpoint.as_ref() => s3_store(s3, Some(public))?,
                _ => store.clone(),
            };
            Ok(Opened {
                store: Arc::new(store),
                signer: Some(Arc::new(signer)),
                link_lifetime: s3.link_lifetime,
            })
        }
    }
}

/// `s3`'s bucket reached at `endpoint`.
fn s3_store(s3: &S3, endpoint: Option<&str>) -> Result<AmazonS3, BucketError> {
    let mut builder = AmazonS3Builder::new()
        .with_bucket_name(&s3.bucket)
        .with_region(&s3.region)
        .with_access_key_id(&s3.access_key_id)
        .with_secret_access_key(&s3.secret_access_key);
    if let Some(endpoint) = endpoint {
        // A store of one's own is reached by path (`endpoint/bucket/key`), which every
        // S3-compatible store serves, and often over plain HTTP on a private network.
        builder = builder
            .with_endpoint(endpoint)
            .with_virtual_hosted_style_request(false)
            .with_allow_http(endpoint.starts_with("http://"));
    }
    builder.build().map_err(|e| BucketError {
        what: format!("s3://{}", s3.bucket),
        why: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "tests")]

    use super::*;

    fn minio() -> S3 {
        S3 {
            bucket: "recordings".into(),
            region: "us-east-1".into(),
            endpoint: Some("http://minio:9000".into()),
            public_endpoint: Some("http://127.0.0.1:4891".into()),
            access_key_id: "disrupt".into(),
            secret_access_key: "very-secret".into(),
            link_lifetime: DEFAULT_LINK_LIFETIME,
        }
    }

    #[test]
    fn an_s3_buckets_secret_should_never_be_printed() {
        let printed = format!("{:?}", Bucket::S3(minio()));

        assert!(!printed.contains("very-secret"), "{printed}");
        assert!(printed.contains("disrupt"), "{printed}");
    }

    #[tokio::test]
    async fn a_link_should_be_signed_for_where_the_app_reaches_the_store() {
        let opened = open(&Bucket::S3(minio()), FilePath::new("unused")).expect("opened");

        let link = opened
            .link(&Path::from("recordings/rec_1.mcap"))
            .await
            .expect("a store that gives links")
            .expect("signed");

        assert!(
            link.starts_with("http://127.0.0.1:4891/recordings/recordings/rec_1.mcap?"),
            "{link}"
        );
        assert!(link.contains("X-Amz-Signature="), "{link}");
        assert!(link.contains("X-Amz-Expires=60"), "{link}");
    }

    #[tokio::test]
    async fn a_folder_should_give_no_links() {
        let folder = tempfile::tempdir().expect("folder");

        let opened = open(&Bucket::Folder, folder.path()).expect("opened");

        assert!(opened.link(&Path::from("x")).await.is_none());
    }

    #[test]
    fn a_link_lifetime_beyond_seven_days_should_be_refused() {
        let mut s3 = minio();
        s3.link_lifetime = MOST_LINK_LIFETIME + Duration::from_secs(1);

        let error = open(&Bucket::S3(s3), FilePath::new("unused")).expect_err("refused");

        assert!(error.why.contains("seven days"), "{error}");
    }
}
