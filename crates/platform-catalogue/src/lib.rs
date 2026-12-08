//! The data platform's catalogue: what the server knows of the recordings it keeps, so
//! it can list and find them without reading a byte of them.
//!
//! - **Devices**: robots, or anything else recordings come from, each with a name unique
//!   on the server and properties of its owners' choosing ([`Catalogue::add_device`]).
//! - **Uploads**: files announced and not yet sent, each reached by a link with a random
//!   token in it, as Foxglove's `POST /data/upload` hands out ([`Catalogue::add_upload`]).
//! - **Recordings**, each one MCAP file in the bucket, with the index its summary holds:
//!   its time range and message count, its channels (topic, encoding, schema, metadata,
//!   message count), its chunks (where each starts and ends, its compression, its times,
//!   and where the message indexes of each channel in it are), its attachments and its
//!   metadata records ([`Index`]). A recording is never split or rewritten; this is what
//!   lets it be read in place, by range.
//! - **Schemas**, kept once however many recordings use them: a fleet's recordings share
//!   a handful.
//!
//! - **The audit log**: every change, by whom and when, written with the change and never
//!   changed or removed ([`Catalogue::audit_log`]).
//!
//! Recordings are listed by device, time, topic and file name, sorted as Foxglove's API
//! sorts them ([`RecordingFilter`]), and their topics gathered across recordings
//! ([`TopicFilter`]).
//!
//! It is SQLite, in one file, for a server on one machine ([`Catalogue::open`]), or
//! PostgreSQL for a team's server, shared with its sign-in ([`Catalogue::connect`]),
//! behind the same calls, which answer the same on both (`src/db.rs`). Every call
//! blocks, so none belongs on an async thread. Times are nanoseconds since the Unix
//! epoch, as MCAP keeps them, up to the year 2262, which is as far as SQLite's integers
//! reach.

mod audit;
mod db;
mod devices;
mod recordings;
mod schema;

use std::path::Path;

use rusqlite::Connection;

use crate::db::Db;

pub use audit::{AuditRow, action};
pub use devices::{DeviceFilter, DeviceRow, NewDevice, valid_device_name};
pub use recordings::{
    AttachmentEntry, ChannelEntry, ChunkEntry, Index, MetadataEntry, NewRecording, RecordingFilter,
    RecordingRow, SchemaEntry, Sort, TopicFilter, TopicRow, UploadRow,
};

/// Why the catalogue refused or failed.
#[derive(Debug, thiserror::Error)]
pub enum CatalogueError {
    /// What was asked for is not allowed, in words.
    #[error("{0}")]
    Invalid(String),
    /// What was named is not in the catalogue.
    #[error("no {what} is called `{name}`")]
    NotFound {
        /// What kind of thing: `recording`, `device`, `upload`.
        what: &'static str,
        /// The name or ID it was asked for by.
        name: String,
    },
    /// What was asked for clashes with what is there, in words.
    #[error("{0}")]
    Conflict(String),
    /// The database failed, in its words.
    #[error("the catalogue failed: {0}")]
    Database(String),
}

/// The catalogue, open.
#[derive(Debug)]
pub struct Catalogue {
    db: Db,
}

impl Catalogue {
    /// Opens the catalogue in the SQLite file at `path`, making it if there is none and
    /// bringing an older one up to date. Blocks.
    pub fn open(path: &Path) -> Result<Self, CatalogueError> {
        Self::prepared(Connection::open(path)?)
    }

    /// A catalogue held in memory, gone when dropped: for tests.
    pub fn in_memory() -> Result<Self, CatalogueError> {
        Self::prepared(Connection::open_in_memory()?)
    }

    /// Opens the catalogue in the PostgreSQL at `url`, such as
    /// `postgres://user:password@host/database`, making its tables if there are none and
    /// bringing older ones up to date. Blocks.
    pub fn connect(url: &str) -> Result<Self, CatalogueError> {
        let db = Db::postgres(url)?;
        if let Db::Postgres(postgres) = &db {
            let mut postgres = postgres
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            schema::migrate_postgres(postgres.client())?;
        }
        Ok(Self { db })
    }

    fn prepared(db: Connection) -> Result<Self, CatalogueError> {
        // Many readers beside one writer, and a recording's rows gone with it.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        schema::migrate(&db)?;
        Ok(Self { db: Db::Sqlite(db) })
    }
}

/// The letters and digits IDs are made of.
const ID_LETTERS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// A random string of `len` letters and digits.
fn random(len: usize) -> Result<String, CatalogueError> {
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes)
        .map_err(|e| CatalogueError::Invalid(format!("no randomness to make an ID: {e}")))?;
    // 248 is the largest multiple of 62 a byte holds; bytes above it are drawn again so
    // that every letter is as likely.
    let mut out = String::with_capacity(len);
    let mut spare = [0u8; 1];
    for mut byte in bytes {
        while byte >= 248 {
            getrandom::fill(&mut spare)
                .map_err(|e| CatalogueError::Invalid(format!("no randomness: {e}")))?;
            byte = spare[0];
        }
        out.push(char::from(ID_LETTERS[usize::from(byte % 62)]));
    }
    Ok(out)
}

/// A fresh ID as Foxglove makes them: `prefix`, an underscore and sixteen letters and
/// digits, such as `rec_0dHYwkGj9g7eA9DE`.
pub fn fresh_id(prefix: &str) -> Result<String, CatalogueError> {
    Ok(format!("{prefix}_{}", random(16)?))
}

/// A time in nanoseconds as SQLite keeps it.
fn stored(ns: u64) -> Result<i64, CatalogueError> {
    i64::try_from(ns).map_err(|_| {
        CatalogueError::Invalid(format!(
            "{ns} ns is after the year 2262, past what the catalogue keeps"
        ))
    })
}

/// A count or length as SQLite keeps it.
fn stored_len(n: u64) -> Result<i64, CatalogueError> {
    i64::try_from(n).map_err(|_| CatalogueError::Invalid(format!("{n} is too large to keep")))
}

/// A time or count as kept, back as it was.
fn unstored(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn a_fresh_id_should_be_its_prefix_and_sixteen_letters_and_digits() {
        let id = fresh_id("rec").unwrap();

        assert_eq!(id.len(), 20);
        assert!(id.starts_with("rec_"));
        assert!(id[4..].bytes().all(|b| b.is_ascii_alphanumeric()), "{id}");
    }

    #[test]
    fn two_fresh_ids_should_differ() {
        assert_ne!(fresh_id("rec").unwrap(), fresh_id("rec").unwrap());
    }

    #[test]
    fn a_time_past_what_sqlite_holds_should_be_refused() {
        assert!(stored(u64::MAX).is_err());
        assert_eq!(
            stored(1_700_000_000_000_000_000).unwrap(),
            1_700_000_000_000_000_000
        );
    }

    #[test]
    fn a_catalogue_should_open_again_from_its_file_with_what_it_held() {
        let folder = std::env::temp_dir().join(format!("catalogue-{}", random(8).unwrap()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("catalogue.sqlite3");
        {
            let catalogue = Catalogue::open(&path).unwrap();
            catalogue
                .add_device(
                    &NewDevice {
                        name: "rover-1".into(),
                        properties: "{}".into(),
                    },
                    "local",
                )
                .unwrap();
        }

        let again = Catalogue::open(&path).unwrap();

        let names: Vec<String> = again
            .devices()
            .unwrap()
            .into_iter()
            .map(|d| d.name)
            .collect();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(names, ["rover-1"]);
    }
}
