//! A real MinIO in Docker, for the tests of a bucket in an S3-compatible store: one
//! container for the tests of a binary that are running, started by the first and
//! removed when the last lets go of it, and each test's bucket of its own.
//!
//! MinIO's own images are no longer published; `pgsty/minio` is a community build of
//! MinIO's source, pinned here. The container is given 256 MiB and stops itself after
//! half an hour, should a test process be killed before it removes it.
//! `DISRUPT_SKIP_MINIO=1` skips these tests on a computer without Docker.

use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use disrupt_platform_server::{Bucket, DEFAULT_LINK_LIFETIME, S3};

/// The image, pinned.
pub const IMAGE: &str = "pgsty/minio:RELEASE.2026-08-04T00-00-00Z";
pub const USER: &str = "disrupt";
pub const PASSWORD: &str = "disrupt-test-secret";

/// A MinIO running in Docker.
pub struct Minio {
    name: String,
    /// Where it answers S3's API, such as `http://127.0.0.1:55012`.
    pub endpoint: String,
    pub address: std::net::SocketAddr,
}

static SHARED: Mutex<Weak<Minio>> = Mutex::new(Weak::new());

/// The MinIO the running tests share, started if none is; `None` when
/// `DISRUPT_SKIP_MINIO` is set.
pub fn minio() -> Option<Arc<Minio>> {
    if std::env::var_os("DISRUPT_SKIP_MINIO").is_some() {
        eprintln!("DISRUPT_SKIP_MINIO is set: skipped");
        return None;
    }
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(running) = shared.upgrade() {
        return Some(running);
    }
    let started = Arc::new(Minio::start());
    *shared = Arc::downgrade(&started);
    Some(started)
}

fn docker(args: &[&str]) -> String {
    let out = Command::new("docker")
        .args(args)
        .output()
        .expect("docker, which these tests need (DISRUPT_SKIP_MINIO=1 skips them)");
    assert!(
        out.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

impl Minio {
    fn start() -> Self {
        let name = format!("disrupt-platform-minio-{}", fresh());
        docker(&[
            "run",
            "--detach",
            "--rm",
            "--name",
            &name,
            "--label",
            "disrupt.test=platform-minio",
            "--memory",
            "256m",
            "--publish",
            "127.0.0.1::9000",
            "--env",
            &format!("MINIO_ROOT_USER={USER}"),
            "--env",
            &format!("MINIO_ROOT_PASSWORD={PASSWORD}"),
            "--entrypoint",
            "timeout",
            IMAGE,
            "1800",
            "minio",
            "server",
            "/data",
            "--quiet",
        ]);
        let port = docker(&["port", &name, "9000/tcp"]);
        let address: std::net::SocketAddr = port
            .lines()
            .find(|line| line.starts_with("127.0.0.1"))
            .expect("a port on loopback")
            .parse()
            .expect("an address");
        let minio = Self {
            endpoint: format!("http://{address}"),
            address,
            name,
        };
        let ready = format!("{}/minio/health/ready", minio.endpoint);
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let answered = ureq::get(&ready)
                .call()
                .is_ok_and(|r| r.status().as_u16() == 200);
            if answered {
                break;
            }
            assert!(Instant::now() < until, "MinIO did not become ready");
            std::thread::sleep(Duration::from_millis(200));
        }
        docker(&[
            "exec",
            &minio.name,
            "mc",
            "alias",
            "set",
            "local",
            "http://127.0.0.1:9000",
            USER,
            PASSWORD,
        ]);
        minio
    }

    /// A new bucket of its own, by a name made unique.
    pub fn bucket(&self, name: &str) -> String {
        let bucket = format!("{name}-{}", fresh());
        docker(&["exec", &self.name, "mc", "mb", &format!("local/{bucket}")]);
        bucket
    }

    /// The objects in `bucket`, by their keys.
    pub fn objects(&self, bucket: &str) -> Vec<String> {
        let listed = docker(&[
            "exec",
            &self.name,
            "mc",
            "ls",
            "--recursive",
            &format!("local/{bucket}"),
        ]);
        let mut keys: Vec<String> = listed
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .map(str::to_owned)
            .collect();
        keys.sort();
        keys
    }

    /// The server's view of `bucket`, its links signed for `public` when given.
    pub fn s3(&self, bucket: &str, public: Option<String>) -> Bucket {
        Bucket::S3(S3 {
            bucket: bucket.to_owned(),
            region: "us-east-1".into(),
            endpoint: Some(self.endpoint.clone()),
            public_endpoint: public,
            access_key_id: USER.into(),
            secret_access_key: PASSWORD.into(),
            link_lifetime: DEFAULT_LINK_LIFETIME,
        })
    }
}

impl Drop for Minio {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "--force", &self.name])
            .output();
    }
}

/// Eight letters, different each call.
pub fn fresh() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    format!("{:x}{n}", nanos ^ std::process::id())
}
