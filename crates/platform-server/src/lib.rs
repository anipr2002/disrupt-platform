//! The data platform's server, the open equivalent of Foxglove's data platform (its
//! routes are listed in `src/routes.rs`): one program, with a catalogue (`disrupt-platform-catalogue`)
//! and a bucket.
//!
//! - **Uploads.** `POST /v1/data/upload` hands out a link, as Foxglove's does, and the
//!   file sent to it whole goes straight into the bucket as it arrives, then its MCAP
//!   summary (topics, schemas, time range, chunk offsets) is read by two range reads and
//!   kept in the catalogue. A file that is not an MCAP file with a summary is refused,
//!   saying why, and nothing of it is kept.
//! - **Recordings are read in place.** A recording is stored exactly as it was sent, and
//!   served by range requests (`/v1/recordings/{id}/bytes/{name}`), so the app reads it
//!   as it reads any MCAP file over HTTP (`disrupt-files`): its summary, then only the
//!   chunks wanted. `POST /v1/data/stream` says where.
//! - **The bucket** is a folder (`<data>/bucket`), or a bucket in any S3-compatible
//!   store ([`Bucket`]), both through `object_store`. From an S3 bucket a recording is
//!   read straight from the store by a presigned link, so its bytes never pass through
//!   the server, and its message indexes are kept as one object beside it at upload
//!   (`src/extract.rs`), so a timeline's first tracks take one request where a store
//!   answers one range a request.
//! - **The catalogue** is SQLite, in `<data>/catalogue.sqlite3`, or PostgreSQL
//!   ([`Config::database`]), the one the sign-in service keeps its users in.
//!
//! With no sign-in configured, the server listens only on a loopback address and answers
//! only programs on its own computer ([`ServerError::NotLoopback`]). With sign-in
//! ([`Config::auth`], `src/auth.rs`) it may listen anywhere, and then answers only
//! requests carrying a token from the sign-in service for its organisation, with a role
//! that allows what they ask.

mod auth;
mod bucket;
pub mod cli;
mod extract;
mod index;
mod range;
mod routes;
mod time;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use disrupt_platform_catalogue::{Catalogue, CatalogueError};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub use crate::auth::{AUDIENCE, Auth};
pub use crate::bucket::{Bucket, BucketError, DEFAULT_LINK_LIFETIME, MOST_LINK_LIFETIME, S3};
use crate::routes::Shared;

/// How long a client may take to send a request's headers.
const HEADERS_WITHIN: Duration = Duration::from_secs(30);

/// How the server is run.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where it listens: a loopback address unless [`Config::auth`] is set. Port 0 takes
    /// any free port; [`Running::address`] says which.
    pub listen: SocketAddr,
    /// The folder it keeps everything in: the catalogue, and the bucket when it is a
    /// folder. Made if missing.
    pub data: PathBuf,
    /// Where recordings are kept.
    pub bucket: Bucket,
    /// The PostgreSQL the catalogue is kept in, such as
    /// `postgres://platform:secret@127.0.0.1:4893/platform`; SQLite in `data` when not.
    pub database: Option<Database>,
    /// Sign-in: when set, every request but the few that carry their own permission must
    /// carry a token from this sign-in service, and the server may listen beyond this
    /// computer. When not, it answers only programs on this computer, as anyone.
    pub auth: Option<Auth>,
    /// How long an upload link may be used after it is given out ([`UPLOAD_LIFETIME`]
    /// unless set otherwise). An upload started in time runs to its end.
    pub upload_lifetime: Duration,
}

/// How long an upload link works unless told otherwise: as long as a sign-in token.
pub const UPLOAD_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// Where a PostgreSQL is, with the password to it, which is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Database(pub String);

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `postgres://user:password@host/db`: the password, if any, left out.
        let shown = match (self.0.split_once("://"), self.0.rfind('@')) {
            (Some((scheme, rest)), Some(at)) if at > scheme.len() + 3 => {
                let credentials = &rest[..at - scheme.len() - 3];
                let user = credentials.split(':').next().unwrap_or("");
                format!("{scheme}://{user}:…@{}", &self.0[at + 1..])
            }
            _ => self.0.clone(),
        };
        f.debug_tuple("Database").field(&shown).finish()
    }
}

/// Why the server could not start.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// It was asked to listen beyond this computer.
    #[error(
        "{0} is not this computer's own address: with no sign-in configured, the server listens only on 127.0.0.1 or [::1], so nothing on the network can reach recordings with no one signed in"
    )]
    NotLoopback(SocketAddr),
    /// Its folder could not be made or used.
    #[error("cannot keep data in {path}: {why}")]
    Folder {
        /// The folder.
        path: PathBuf,
        /// What went wrong.
        why: String,
    },
    /// The catalogue could not be opened.
    #[error(transparent)]
    Catalogue(#[from] CatalogueError),
    /// The bucket could not be opened.
    #[error(transparent)]
    Bucket(#[from] BucketError),
    /// Sign-in could not be set up.
    #[error("cannot check sign-ins: {0}")]
    Auth(String),
    /// It could not listen.
    #[error("cannot listen on {address}: {why}")]
    Listen {
        /// The address.
        address: SocketAddr,
        /// What went wrong.
        why: String,
    },
}

/// A server running on tokio, until [`Running::stop`].
#[derive(Debug)]
pub struct Running {
    address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl Running {
    /// Where it listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Its base URL, such as `http://127.0.0.1:4890`.
    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Stops taking connections; requests under way finish on their own tasks.
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = (&mut self.task).await;
    }

    /// Waits until it stops, which is never unless it fails.
    pub async fn wait(self) {
        let _ = self.task.await;
    }
}

/// Opens the catalogue and the bucket in `config.data` and starts listening.
pub async fn start(config: Config) -> Result<Running, ServerError> {
    if !config.listen.ip().is_loopback() && config.auth.is_none() {
        return Err(ServerError::NotLoopback(config.listen));
    }
    let gate = config
        .auth
        .clone()
        .map(auth::Gate::new)
        .transpose()
        .map_err(ServerError::Auth)?;
    let folder = |why: std::io::Error| ServerError::Folder {
        path: config.data.clone(),
        why: why.to_string(),
    };
    std::fs::create_dir_all(&config.data).map_err(folder)?;
    let bucket = bucket::open(&config.bucket, &config.data.join("bucket"))?;
    let catalogue_file = config.data.join("catalogue.sqlite3");
    let database = config.database.clone();
    let catalogue = tokio::task::spawn_blocking(move || match database {
        Some(Database(url)) => Catalogue::connect(&url),
        None => Catalogue::open(&catalogue_file),
    })
    .await
    .map_err(|e| ServerError::Folder {
        path: config.data.clone(),
        why: e.to_string(),
    })??;
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|e| ServerError::Listen {
            address: config.listen,
            why: e.to_string(),
        })?;
    let address = listener.local_addr().map_err(|e| ServerError::Listen {
        address: config.listen,
        why: e.to_string(),
    })?;
    let shared = Arc::new(Shared {
        catalogue: Mutex::new(catalogue),
        bucket: Arc::clone(&bucket.store),
        links: bucket,
        address: address.to_string(),
        gate,
        upload_lifetime: config.upload_lifetime,
    });
    let (stop, stopped) = oneshot::channel();
    let task = tokio::spawn(accept(listener, shared, stopped));
    Ok(Running {
        address,
        stop: Some(stop),
        task,
    })
}

async fn accept(listener: TcpListener, shared: Arc<Shared>, mut stopped: oneshot::Receiver<()>) {
    loop {
        let (stream, peer) = tokio::select! {
            _ = &mut stopped => return,
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(error) => {
                    // Out of file handles, say: wait rather than spin, then carry on.
                    tracing::debug!(%error, "accepting a connection failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let shared = Arc::clone(&shared);
        tokio::spawn(async move {
            let served = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADERS_WITHIN)
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(move |request| routes::respond(Arc::clone(&shared), request)),
                )
                .await;
            if let Err(error) = served {
                tracing::debug!(%peer, %error, "connection ended");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::Database;

    #[test]
    fn a_databases_password_should_never_be_printed() {
        let database = Database("postgres://platform:s3cret@127.0.0.1:4893/platform".into());

        let shown = format!("{database:?}");

        assert!(!shown.contains("s3cret"), "{shown}");
        assert!(
            shown.contains("platform:…@127.0.0.1:4893/platform"),
            "{shown}"
        );
    }
}
