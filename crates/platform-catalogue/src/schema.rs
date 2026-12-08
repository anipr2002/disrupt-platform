//! The catalogue's tables, and bringing an older catalogue up to date.
//!
//! Each version's statements run once, in order, and SQLite's `user_version` says how
//! many have run. A version, once released, is never changed: a change is a new one.
//! PostgreSQL has the same versions, numbered alike ([`POSTGRES_VERSIONS`]), counted in
//! `catalogue_version`; its text is sorted byte by byte (`COLLATE "C"`), as SQLite sorts
//! it, so both list recordings and devices in the same order.

use rusqlite::Connection;

use crate::CatalogueError;

/// Each version's statements, in order.
const VERSIONS: &[&str] = &[
    // 1: devices, uploads, recordings and the index of each.
    r"
    CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL UNIQUE,
        -- JSON: an object of the owners' properties.
        properties TEXT NOT NULL DEFAULT '{}',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );

    -- A file announced by POST /data/upload and not yet sent to its link.
    CREATE TABLE uploads (
        token TEXT PRIMARY KEY,
        filename TEXT NOT NULL,
        device_id TEXT REFERENCES devices (id) ON DELETE CASCADE,
        key TEXT,
        created_at INTEGER NOT NULL
    );

    CREATE TABLE recordings (
        id TEXT PRIMARY KEY,
        key TEXT UNIQUE,
        -- The file's name as uploaded.
        path TEXT NOT NULL,
        -- Where it is in the bucket.
        object TEXT NOT NULL,
        size INTEGER NOT NULL,
        device_id TEXT REFERENCES devices (id) ON DELETE SET NULL,
        created_at INTEGER NOT NULL,
        imported_at INTEGER NOT NULL,
        start_time INTEGER NOT NULL,
        end_time INTEGER NOT NULL,
        message_count INTEGER NOT NULL
    );
    CREATE INDEX recordings_by_device ON recordings (device_id, start_time);
    CREATE INDEX recordings_by_start ON recordings (start_time);
    CREATE INDEX recordings_by_end ON recordings (end_time);

    -- Each schema once, found again by a digest of its name, encoding and text.
    CREATE TABLE schemas (
        id INTEGER PRIMARY KEY,
        digest INTEGER NOT NULL,
        name TEXT NOT NULL,
        encoding TEXT NOT NULL,
        data BLOB NOT NULL
    );
    CREATE INDEX schemas_by_digest ON schemas (digest);

    CREATE TABLE channels (
        recording_id TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        -- The channel's ID in the file.
        id INTEGER NOT NULL,
        topic TEXT NOT NULL,
        message_encoding TEXT NOT NULL,
        schema_id INTEGER REFERENCES schemas (id),
        -- JSON: an object of strings, as the file gives them.
        metadata TEXT NOT NULL DEFAULT '{}',
        -- Null when the file does not count them.
        message_count INTEGER,
        PRIMARY KEY (recording_id, id)
    ) WITHOUT ROWID;
    CREATE INDEX channels_by_topic ON channels (topic);

    CREATE TABLE chunks (
        recording_id TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        -- Where the chunk record starts in the file, and its length.
        record_offset INTEGER NOT NULL,
        record_length INTEGER NOT NULL,
        message_start_time INTEGER NOT NULL,
        message_end_time INTEGER NOT NULL,
        compression TEXT NOT NULL,
        compressed_size INTEGER NOT NULL,
        uncompressed_size INTEGER NOT NULL,
        -- Where each channel's message index is: (u16 channel, u64 offset) pairs, little
        -- endian, by channel. Packed, since a large file has thousands of chunks of
        -- dozens of channels each.
        message_indexes BLOB NOT NULL,
        message_index_length INTEGER NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    ) WITHOUT ROWID;

    CREATE TABLE attachments (
        recording_id TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        record_offset INTEGER NOT NULL,
        record_length INTEGER NOT NULL,
        log_time INTEGER NOT NULL,
        create_time INTEGER NOT NULL,
        data_size INTEGER NOT NULL,
        name TEXT NOT NULL,
        media_type TEXT NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    ) WITHOUT ROWID;

    CREATE TABLE metadata (
        recording_id TEXT NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        record_offset INTEGER NOT NULL,
        record_length INTEGER NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    ) WITHOUT ROWID;
    ",
    // 2: each recording's message indexes, kept as one object beside it.
    r"
    ALTER TABLE recordings ADD COLUMN indexes TEXT;
    ",
    // 3: the audit log, which refuses to be changed; and who asked for each upload.
    r"
    CREATE TABLE audit_log (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        at INTEGER NOT NULL,
        actor TEXT NOT NULL,
        action TEXT NOT NULL,
        subject TEXT,
        -- JSON, as whoever did it wrote it.
        detail TEXT
    );
    CREATE TRIGGER audit_log_never_changed BEFORE UPDATE ON audit_log
    BEGIN SELECT RAISE(ABORT, 'the audit log is never changed'); END;
    CREATE TRIGGER audit_log_never_removed BEFORE DELETE ON audit_log
    BEGIN SELECT RAISE(ABORT, 'nothing is ever removed from the audit log'); END;

    ALTER TABLE uploads ADD COLUMN actor TEXT;
    ",
];

/// The same versions for PostgreSQL. Every integer is `BIGINT`, as wide as SQLite's.
const POSTGRES_VERSIONS: &[&str] = &[
    // 1: devices, uploads, recordings and the index of each.
    r#"
    CREATE TABLE devices (
        id TEXT COLLATE "C" PRIMARY KEY,
        name TEXT COLLATE "C" NOT NULL UNIQUE,
        properties TEXT NOT NULL DEFAULT '{}',
        created_at BIGINT NOT NULL,
        updated_at BIGINT NOT NULL
    );
    CREATE TABLE uploads (
        token TEXT COLLATE "C" PRIMARY KEY,
        filename TEXT NOT NULL,
        device_id TEXT COLLATE "C" REFERENCES devices (id) ON DELETE CASCADE,
        key TEXT COLLATE "C",
        created_at BIGINT NOT NULL
    );
    CREATE TABLE recordings (
        id TEXT COLLATE "C" PRIMARY KEY,
        key TEXT COLLATE "C" UNIQUE,
        path TEXT COLLATE "C" NOT NULL,
        object TEXT NOT NULL,
        size BIGINT NOT NULL,
        device_id TEXT COLLATE "C" REFERENCES devices (id) ON DELETE SET NULL,
        created_at BIGINT NOT NULL,
        imported_at BIGINT NOT NULL,
        start_time BIGINT NOT NULL,
        end_time BIGINT NOT NULL,
        message_count BIGINT NOT NULL
    );
    CREATE INDEX recordings_by_device ON recordings (device_id, start_time);
    CREATE INDEX recordings_by_start ON recordings (start_time);
    CREATE INDEX recordings_by_end ON recordings (end_time);
    CREATE TABLE schemas (
        id BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
        digest BIGINT NOT NULL,
        name TEXT COLLATE "C" NOT NULL,
        encoding TEXT COLLATE "C" NOT NULL,
        data BYTEA NOT NULL
    );
    CREATE INDEX schemas_by_digest ON schemas (digest);
    CREATE TABLE channels (
        recording_id TEXT COLLATE "C" NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        id BIGINT NOT NULL,
        topic TEXT COLLATE "C" NOT NULL,
        message_encoding TEXT COLLATE "C" NOT NULL,
        schema_id BIGINT REFERENCES schemas (id),
        metadata TEXT NOT NULL DEFAULT '{}',
        message_count BIGINT,
        PRIMARY KEY (recording_id, id)
    );
    CREATE INDEX channels_by_topic ON channels (topic);
    CREATE TABLE chunks (
        recording_id TEXT COLLATE "C" NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        record_offset BIGINT NOT NULL,
        record_length BIGINT NOT NULL,
        message_start_time BIGINT NOT NULL,
        message_end_time BIGINT NOT NULL,
        compression TEXT NOT NULL,
        compressed_size BIGINT NOT NULL,
        uncompressed_size BIGINT NOT NULL,
        message_indexes BYTEA NOT NULL,
        message_index_length BIGINT NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    );
    CREATE TABLE attachments (
        recording_id TEXT COLLATE "C" NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        record_offset BIGINT NOT NULL,
        record_length BIGINT NOT NULL,
        log_time BIGINT NOT NULL,
        create_time BIGINT NOT NULL,
        data_size BIGINT NOT NULL,
        name TEXT NOT NULL,
        media_type TEXT NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    );
    CREATE TABLE metadata (
        recording_id TEXT COLLATE "C" NOT NULL REFERENCES recordings (id) ON DELETE CASCADE,
        record_offset BIGINT NOT NULL,
        record_length BIGINT NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (recording_id, record_offset)
    );
    "#,
    // 2: each recording's message indexes, kept as one object beside it.
    r"
    ALTER TABLE recordings ADD COLUMN indexes TEXT;
    ",
    // 3: the audit log, which refuses to be changed; and who asked for each upload. The
    // sign-in service (`apps/platform-auth/src/audit.ts`) makes the same log, word for
    // word, if it starts first.
    r"
    CREATE TABLE IF NOT EXISTS audit_log (
        id BIGSERIAL PRIMARY KEY,
        at BIGINT NOT NULL,
        actor TEXT NOT NULL,
        action TEXT NOT NULL,
        subject TEXT,
        detail TEXT
    );
    CREATE OR REPLACE FUNCTION audit_log_refuse() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN
        RAISE EXCEPTION 'the audit log is never changed, and nothing is ever removed from it';
    END $$;
    CREATE OR REPLACE TRIGGER audit_log_never_changed BEFORE UPDATE OR DELETE ON audit_log
        FOR EACH ROW EXECUTE FUNCTION audit_log_refuse();
    CREATE OR REPLACE TRIGGER audit_log_never_emptied BEFORE TRUNCATE ON audit_log
        FOR EACH STATEMENT EXECUTE FUNCTION audit_log_refuse();

    ALTER TABLE uploads ADD COLUMN actor TEXT;
    ",
];

/// The advisory lock the catalogue and the sign-in service take while they make tables,
/// so two starting at once wait for each other.
const MAKING_TABLES: i64 = 4890;

/// Runs the PostgreSQL statements of every version not run yet, all in one transaction.
pub(crate) fn migrate_postgres(client: &mut postgres::Client) -> Result<(), CatalogueError> {
    let mut tx = client.transaction()?;
    tx.execute("SELECT pg_advisory_xact_lock($1)", &[&MAKING_TABLES])?;
    tx.batch_execute("CREATE TABLE IF NOT EXISTS catalogue_version (version BIGINT NOT NULL)")?;
    let done: i64 = tx
        .query_one(
            "SELECT COALESCE(MAX(version), 0) FROM catalogue_version",
            &[],
        )?
        .get(0);
    let done = usize::try_from(done).unwrap_or(0);
    if done > POSTGRES_VERSIONS.len() {
        return Err(CatalogueError::Invalid(format!(
            "the catalogue is of version {done}, newer than this server knows ({}); run a newer server",
            POSTGRES_VERSIONS.len()
        )));
    }
    for (at, statements) in POSTGRES_VERSIONS.iter().enumerate().skip(done) {
        tx.batch_execute(statements)?;
        tx.execute(
            "INSERT INTO catalogue_version (version) VALUES ($1)",
            &[&i64::try_from(at + 1).unwrap_or(i64::MAX)],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Runs the statements of every version the catalogue has not run yet. Blocks.
pub(crate) fn migrate(db: &Connection) -> Result<(), CatalogueError> {
    let done: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let done = usize::try_from(done).unwrap_or(0);
    if done > VERSIONS.len() {
        return Err(CatalogueError::Invalid(format!(
            "the catalogue is of version {done}, newer than this server knows ({}); run a newer server",
            VERSIONS.len()
        )));
    }
    for (at, statements) in VERSIONS.iter().enumerate().skip(done) {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch(statements)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(at + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;

    #[test]
    fn the_audit_log_should_be_made_as_the_sign_in_service_makes_it() {
        let words = |sql: &str| sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let service = include_str!("../../../apps/platform-auth/src/audit-log.sql");

        assert!(words(POSTGRES_VERSIONS[2]).contains(&words(service)));
    }

    #[test]
    fn both_databases_should_have_the_same_versions() {
        assert_eq!(VERSIONS.len(), POSTGRES_VERSIONS.len());
    }

    #[test]
    fn a_new_catalogue_should_be_brought_to_the_latest_version() {
        let db = Connection::open_in_memory().unwrap();

        migrate(&db).unwrap();

        let version: i64 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, VERSIONS.len() as i64);
    }

    #[test]
    fn migrating_twice_should_change_nothing() {
        let db = Connection::open_in_memory().unwrap();
        migrate(&db).unwrap();

        migrate(&db).unwrap();
    }

    #[test]
    fn a_catalogue_newer_than_the_server_should_be_refused() {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "user_version", 99).unwrap();

        assert!(matches!(migrate(&db), Err(CatalogueError::Invalid(_))));
    }
}
