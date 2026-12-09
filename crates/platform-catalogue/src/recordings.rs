//! Recordings with their index, the uploads that become them, and their topics.

use std::collections::BTreeMap;

use crate::db::{Row, Sql, Value, values};
use crate::devices::{DeviceFilter, now_ns};
use crate::{Catalogue, CatalogueError, random, stored, stored_len, unstored};

/// What an MCAP file's summary says it holds: what the server reads from it once, when
/// it arrives, so it is never read again to be listed or found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    /// The log time of its first message, in nanoseconds since the Unix epoch.
    pub start: u64,
    /// The log time of its last message.
    pub end: u64,
    /// How many messages it holds.
    pub message_count: u64,
    /// Its schemas.
    pub schemas: Vec<SchemaEntry>,
    /// Its channels.
    pub channels: Vec<ChannelEntry>,
    /// Its chunks, in the order the file holds them.
    pub chunks: Vec<ChunkEntry>,
    /// Its attachments.
    pub attachments: Vec<AttachmentEntry>,
    /// Its metadata records.
    pub metadata: Vec<MetadataEntry>,
}

/// A schema in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaEntry {
    /// Its ID in the file.
    pub id: u16,
    /// Its name, such as `sensor_msgs/msg/Imu`.
    pub name: String,
    /// How it is written, such as `ros2msg`.
    pub encoding: String,
    /// The schema itself.
    pub data: Vec<u8>,
}

/// A channel in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEntry {
    /// Its ID in the file.
    pub id: u16,
    /// Its topic.
    pub topic: String,
    /// How its messages are encoded.
    pub message_encoding: String,
    /// The ID in the file of the schema its messages follow, if any.
    pub schema_id: Option<u16>,
    /// What else the file says about it.
    pub metadata: BTreeMap<String, String>,
    /// How many messages it has, when the file counts them.
    pub message_count: Option<u64>,
}

/// A chunk in a file, as its chunk index describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkEntry {
    /// Where its record starts in the file.
    pub offset: u64,
    /// How long its record is.
    pub length: u64,
    /// The log time of its first message.
    pub message_start_time: u64,
    /// The log time of its last message.
    pub message_end_time: u64,
    /// How it is compressed: `zstd`, `lz4` or empty.
    pub compression: String,
    /// How long its records are, compressed.
    pub compressed_size: u64,
    /// How long they are uncompressed.
    pub uncompressed_size: u64,
    /// Where each channel's message index for the chunk is, by channel.
    pub message_indexes: BTreeMap<u16, u64>,
    /// How long its message indexes are together.
    pub message_index_length: u64,
}

/// An attachment in a file, as its attachment index describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentEntry {
    /// Where its record starts.
    pub offset: u64,
    /// How long its record is.
    pub length: u64,
    /// When it was logged.
    pub log_time: u64,
    /// When it was made.
    pub create_time: u64,
    /// How long its data is.
    pub data_size: u64,
    /// Its name.
    pub name: String,
    /// Its media type, such as `image/png`.
    pub media_type: String,
}

/// A metadata record in a file, as its metadata index describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataEntry {
    /// Where its record starts.
    pub offset: u64,
    /// How long its record is.
    pub length: u64,
    /// Its name.
    pub name: String,
}

/// A file announced, not yet sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadRow {
    /// The token in its link.
    pub token: String,
    /// The file's name.
    pub filename: String,
    /// The device it comes from, if any.
    pub device_id: Option<String>,
    /// Its key, if any.
    pub key: Option<String>,
    /// Who announced it, for the audit log: `local` for one announced before sign-in.
    pub actor: String,
    /// When its link was given out, in nanoseconds since 1970: links last only so long.
    pub created_at: u64,
}

/// A recording to add, once its file is in the bucket and its summary read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRecording {
    /// Its ID, made with [`crate::fresh_id`] before its file was stored.
    pub id: String,
    /// The file's name as uploaded.
    pub path: String,
    /// Where the file is in the bucket.
    pub object: String,
    /// Where its message indexes are kept as one object in the bucket, if they are.
    pub indexes: Option<String>,
    /// The file's length.
    pub size: u64,
    /// The device it came from.
    pub device_id: Option<String>,
    /// Its key.
    pub key: Option<String>,
    /// When the file arrived.
    pub created_at: u64,
    /// What its summary holds.
    pub index: Index,
}

/// A recording as listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingRow {
    /// Its ID.
    pub id: String,
    /// Its key, if it has one.
    pub key: Option<String>,
    /// The file's name as uploaded.
    pub path: String,
    /// Where the file is in the bucket.
    pub object: String,
    /// Where its message indexes are kept as one object in the bucket, if they are.
    pub indexes: Option<String>,
    /// The file's length.
    pub size: u64,
    /// The device it came from: its ID and name.
    pub device: Option<(String, String)>,
    /// When the file arrived.
    pub created_at: u64,
    /// When its summary was read.
    pub imported_at: u64,
    /// The log time of its first message.
    pub start: u64,
    /// The log time of its last.
    pub end: u64,
    /// How many messages it holds.
    pub message_count: u64,
}

/// What recordings are sorted by, with Foxglove's names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    /// `createdAt`: when each arrived.
    #[default]
    CreatedAt,
    /// `start`: the time of each one's first message.
    Start,
    /// `end`: the time of each one's last message.
    End,
    /// `duration`: from first message to last.
    Duration,
    /// `path`: the file's name.
    Path,
    /// `deviceName` (or `device.name`): its device's name.
    DeviceName,
    /// `importedAt`: when each one's summary was read.
    ImportedAt,
}

impl Sort {
    /// The sort Foxglove's API calls `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "createdAt" => Self::CreatedAt,
            "start" => Self::Start,
            "end" => Self::End,
            "duration" => Self::Duration,
            "path" => Self::Path,
            "deviceName" | "device.name" => Self::DeviceName,
            "importedAt" => Self::ImportedAt,
            _ => return None,
        })
    }

    fn column(self) -> &'static str {
        match self {
            Self::CreatedAt => "r.created_at",
            Self::Start => "r.start_time",
            Self::End => "r.end_time",
            Self::Duration => "(r.end_time - r.start_time)",
            Self::Path => "r.path",
            Self::DeviceName => "d.name",
            Self::ImportedAt => "r.imported_at",
        }
    }
}

/// Which recordings to list, and in what order. Times are nanoseconds since the Unix
/// epoch; what is left out does not filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingFilter {
    /// Only this device's, or only those with none.
    pub device: DeviceFilter,
    /// Only those with data at or after this time: ending then or later.
    pub start: Option<u64>,
    /// Only those with data at or before this time: starting then or earlier.
    pub end: Option<u64>,
    /// Only those uploaded with this file name.
    pub path: Option<String>,
    /// Only those holding this topic.
    pub topic: Option<String>,
    /// What they are sorted by.
    pub sort: Sort,
    /// Largest first.
    pub descending: bool,
    /// At most this many.
    pub limit: u32,
    /// Skipping this many first.
    pub offset: u32,
}

impl Default for RecordingFilter {
    fn default() -> Self {
        Self {
            device: DeviceFilter::Any,
            start: None,
            end: None,
            path: None,
            topic: None,
            sort: Sort::CreatedAt,
            descending: false,
            limit: 2000,
            offset: 0,
        }
    }
}

/// Which recordings' topics to gather.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopicFilter {
    /// Only this recording's.
    pub recording_id: Option<String>,
    /// Only this device's recordings'.
    pub device: DeviceFilter,
    /// Only from recordings ending at or after this time.
    pub start: Option<u64>,
    /// Only from recordings starting at or before this time.
    pub end: Option<u64>,
}

/// A topic, with how its messages are encoded, across the recordings asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicRow {
    /// The topic.
    pub topic: String,
    /// How its messages are encoded.
    pub encoding: String,
    /// Its schema's name; empty when it has none.
    pub schema_name: String,
    /// How its schema is written; empty when it has none.
    pub schema_encoding: String,
    /// Its schema, when asked for and it has one.
    pub schema: Option<Vec<u8>>,
}

/// A stable 64-bit digest of a schema (FNV-1a), so it is found again whatever version of
/// Rust the server was built with. Equal digests are compared whole before a schema is
/// taken as kept.
fn digest(name: &str, encoding: &str, data: &[u8]) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [name.as_bytes(), b"\0", encoding.as_bytes(), b"\0", data] {
        for byte in part {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    i64::from_ne_bytes(hash.to_ne_bytes())
}

/// The ID of `schema` among those kept, keeping it if it is not yet.
fn keep_schema(tx: &dyn Sql, schema: &SchemaEntry) -> Result<i64, CatalogueError> {
    let digest = digest(&schema.name, &schema.encoding, &schema.data);
    let found = values![
        digest,
        schema.name.as_str(),
        schema.encoding.as_str(),
        schema.data.as_slice()
    ];
    if let Some(row) = tx.row(
        "SELECT id FROM schemas WHERE digest = ?1 AND name = ?2 AND encoding = ?3 AND data = ?4",
        &found,
    )? {
        return row.int(0);
    }
    tx.row(
        "INSERT INTO schemas (digest, name, encoding, data) VALUES (?1, ?2, ?3, ?4) RETURNING id",
        &found,
    )?
    .ok_or_else(|| CatalogueError::Database("a schema kept gave no ID".into()))?
    .int(0)
}

/// Where each channel's message index is, packed as the `chunks` table keeps it.
fn pack(indexes: &BTreeMap<u16, u64>) -> Vec<u8> {
    let mut out = Vec::with_capacity(indexes.len() * 10);
    for (channel, offset) in indexes {
        out.extend_from_slice(&channel.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
    }
    out
}

/// Packed message indexes, back as they were.
fn unpack(bytes: &[u8]) -> BTreeMap<u16, u64> {
    let (pairs, _) = bytes.as_chunks::<10>();
    pairs
        .iter()
        .map(|pair| {
            let (channel, offset) = pair.split_at(2);
            (
                u16::from_le_bytes([channel[0], channel[1]]),
                u64::from_le_bytes(offset.try_into().unwrap_or_default()),
            )
        })
        .collect()
}

const RECORDING_COLUMNS: &str = "r.id, r.key, r.path, r.object, r.size, r.device_id, d.name, \
     r.created_at, r.imported_at, r.start_time, r.end_time, r.message_count, r.indexes";

fn recording_of(row: &Row) -> Result<RecordingRow, CatalogueError> {
    let device_id = row.maybe_text(5)?;
    let device_name = row.maybe_text(6)?;
    Ok(RecordingRow {
        id: row.text(0)?,
        key: row.maybe_text(1)?,
        path: row.text(2)?,
        object: row.text(3)?,
        size: unstored(row.int(4)?),
        device: device_id.zip(device_name),
        created_at: unstored(row.int(7)?),
        imported_at: unstored(row.int(8)?),
        start: unstored(row.int(9)?),
        end: unstored(row.int(10)?),
        message_count: unstored(row.int(11)?),
        indexes: row.maybe_text(12)?,
    })
}

/// `WHERE` conditions for a device, appended with their values.
fn device_condition(device: &DeviceFilter, conditions: &mut Vec<String>, values: &mut Vec<Value>) {
    match device {
        DeviceFilter::Any => {}
        DeviceFilter::Without => conditions.push("r.device_id IS NULL".into()),
        DeviceFilter::Id(id) => {
            values.push(Value::Text(id.clone()));
            conditions.push(format!("r.device_id = ?{}", values.len()));
        }
        DeviceFilter::Name(name) => {
            values.push(Value::Text(name.clone()));
            conditions.push(format!("d.name = ?{}", values.len()));
        }
    }
}

/// `WHERE` conditions for a time range, appended with their values.
fn time_conditions(
    start: Option<u64>,
    end: Option<u64>,
    conditions: &mut Vec<String>,
    values: &mut Vec<Value>,
) -> Result<(), CatalogueError> {
    if let Some(start) = start {
        values.push(Value::Int(stored(start)?));
        conditions.push(format!("r.end_time >= ?{}", values.len()));
    }
    if let Some(end) = end {
        values.push(Value::Int(stored(end)?));
        conditions.push(format!("r.start_time <= ?{}", values.len()));
    }
    Ok(())
}

fn where_clause(conditions: &[String]) -> String {
    if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    }
}

/// The recording with this key or, failing that, this ID, read through `db`.
fn recording_in(db: &dyn Sql, key_or_id: &str) -> Result<Option<RecordingRow>, CatalogueError> {
    db.row(
        &format!(
            "SELECT {RECORDING_COLUMNS} FROM recordings r \
             LEFT JOIN devices d ON d.id = r.device_id \
             WHERE r.key = ?1 OR r.id = ?1 \
             ORDER BY CASE WHEN r.key = ?1 THEN 0 ELSE 1 END LIMIT 1"
        ),
        &values![key_or_id],
    )?
    .as_ref()
    .map(recording_of)
    .transpose()
}

impl Catalogue {
    /// Announces a file to come: a link token for it, which [`Catalogue::upload`] finds
    /// again. A key already taken by a recording is refused. `actor` is who announced it,
    /// for the audit log when it arrives.
    pub fn add_upload(
        &self,
        filename: &str,
        device_id: Option<&str>,
        key: Option<&str>,
        actor: &str,
    ) -> Result<UploadRow, CatalogueError> {
        if filename.trim().is_empty() {
            return Err(CatalogueError::Invalid("an upload needs a filename".into()));
        }
        if let Some(key) = key
            && self.recording(key)?.is_some()
        {
            return Err(CatalogueError::Conflict(format!(
                "a recording was already uploaded with the key `{key}`"
            )));
        }
        let upload = UploadRow {
            token: random(32)?,
            filename: filename.to_owned(),
            device_id: device_id.map(str::to_owned),
            key: key.map(str::to_owned),
            actor: actor.to_owned(),
            created_at: now_ns(),
        };
        self.db.run(
            "INSERT INTO uploads (token, filename, device_id, key, created_at, actor) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            &values![
                &upload.token,
                &upload.filename,
                upload.device_id.clone(),
                upload.key.clone(),
                stored(upload.created_at)?,
                &upload.actor,
            ],
        )?;
        Ok(upload)
    }

    /// The upload whose link holds `token`, if it has not been used.
    pub fn upload(&self, token: &str) -> Result<Option<UploadRow>, CatalogueError> {
        self.db
            .row(
                "SELECT token, filename, device_id, key, COALESCE(actor, 'local'), created_at \
                 FROM uploads WHERE token = ?1",
                &values![token],
            )?
            .map(|row| {
                Ok(UploadRow {
                    token: row.text(0)?,
                    filename: row.text(1)?,
                    device_id: row.maybe_text(2)?,
                    key: row.maybe_text(3)?,
                    actor: row.text(4)?,
                    created_at: u64::try_from(row.int(5)?).unwrap_or(0),
                })
            })
            .transpose()
    }

    /// Adds a recording with its index, and lets go of the upload it came from, all at
    /// once: either all of it is kept, or none. A key another recording has is refused.
    /// `actor` is who added it, for the audit log.
    pub fn add_recording(
        &mut self,
        recording: &NewRecording,
        upload: Option<&str>,
        actor: &str,
    ) -> Result<RecordingRow, CatalogueError> {
        let index = &recording.index;
        self.db.transaction(|tx| {
            if let Some(key) = &recording.key
                && tx
                    .row("SELECT id FROM recordings WHERE key = ?1", &values![key])?
                    .is_some()
            {
                return Err(CatalogueError::Conflict(format!(
                    "a recording was already uploaded with the key `{key}`"
                )));
            }
            tx.run(
                "INSERT INTO recordings (id, key, path, object, size, device_id, created_at, \
                 imported_at, start_time, end_time, message_count, indexes) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                &values![
                    &recording.id,
                    recording.key.clone(),
                    &recording.path,
                    &recording.object,
                    stored_len(recording.size)?,
                    recording.device_id.clone(),
                    stored(recording.created_at)?,
                    stored(now_ns())?,
                    stored(index.start)?,
                    stored(index.end)?,
                    stored_len(index.message_count)?,
                    recording.indexes.clone(),
                ],
            )?;
            let mut schema_rows = BTreeMap::new();
            for schema in &index.schemas {
                schema_rows.insert(schema.id, keep_schema(tx, schema)?);
            }
            for entry in &index.channels {
                let metadata = serde_json::to_string(&entry.metadata)
                    .map_err(|e| CatalogueError::Invalid(e.to_string()))?;
                let count = entry.message_count.map(stored_len).transpose()?;
                tx.run(
                    "INSERT INTO channels (recording_id, id, topic, message_encoding, schema_id, \
                     metadata, message_count) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    &values![
                        &recording.id,
                        i64::from(entry.id),
                        &entry.topic,
                        &entry.message_encoding,
                        entry.schema_id.and_then(|id| schema_rows.get(&id).copied()),
                        metadata,
                        count,
                    ],
                )?;
            }
            for entry in &index.chunks {
                tx.run(
                    "INSERT INTO chunks (recording_id, record_offset, record_length, \
                     message_start_time, message_end_time, compression, compressed_size, \
                     uncompressed_size, message_indexes, message_index_length) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    &values![
                        &recording.id,
                        stored_len(entry.offset)?,
                        stored_len(entry.length)?,
                        stored(entry.message_start_time)?,
                        stored(entry.message_end_time)?,
                        &entry.compression,
                        stored_len(entry.compressed_size)?,
                        stored_len(entry.uncompressed_size)?,
                        pack(&entry.message_indexes),
                        stored_len(entry.message_index_length)?,
                    ],
                )?;
            }
            for entry in &index.attachments {
                tx.run(
                    "INSERT INTO attachments (recording_id, record_offset, record_length, \
                     log_time, create_time, data_size, name, media_type) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    &values![
                        &recording.id,
                        stored_len(entry.offset)?,
                        stored_len(entry.length)?,
                        stored(entry.log_time)?,
                        stored(entry.create_time)?,
                        stored_len(entry.data_size)?,
                        &entry.name,
                        &entry.media_type,
                    ],
                )?;
            }
            for entry in &index.metadata {
                tx.run(
                    "INSERT INTO metadata (recording_id, record_offset, record_length, name) \
                     VALUES (?1, ?2, ?3, ?4)",
                    &values![
                        &recording.id,
                        stored_len(entry.offset)?,
                        stored_len(entry.length)?,
                        &entry.name,
                    ],
                )?;
            }
            if let Some(token) = upload {
                tx.run("DELETE FROM uploads WHERE token = ?1", &values![token])?;
            }
            crate::audit::write(
                tx,
                actor,
                crate::action::RECORDING_ADD,
                Some(&recording.id),
                Some(&serde_json::json!({
                    "path": recording.path,
                    "size": recording.size,
                    "deviceId": recording.device_id,
                    "key": recording.key,
                })),
            )?;
            recording_in(tx, &recording.id)?.ok_or_else(|| CatalogueError::NotFound {
                what: "recording",
                name: recording.id.clone(),
            })
        })
    }

    /// The recording with this key or, failing that, this ID.
    pub fn recording(&self, key_or_id: &str) -> Result<Option<RecordingRow>, CatalogueError> {
        recording_in(&self.db, key_or_id)
    }

    /// The recordings `filter` asks for, in its order; those that sort alike, by ID.
    pub fn recordings(
        &self,
        filter: &RecordingFilter,
    ) -> Result<Vec<RecordingRow>, CatalogueError> {
        let mut conditions = Vec::new();
        let mut values = Vec::new();
        device_condition(&filter.device, &mut conditions, &mut values);
        time_conditions(filter.start, filter.end, &mut conditions, &mut values)?;
        if let Some(path) = &filter.path {
            values.push(Value::Text(path.clone()));
            conditions.push(format!("r.path = ?{}", values.len()));
        }
        if let Some(topic) = &filter.topic {
            values.push(Value::Text(topic.clone()));
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM channels c WHERE c.recording_id = r.id AND c.topic = ?{})",
                values.len()
            ));
        }
        // A recording with no device sorts first by device name, as SQLite has it; said
        // outright, since PostgreSQL has it the other way round.
        let (order, nulls) = if filter.descending {
            ("DESC", "NULLS LAST")
        } else {
            ("ASC", "NULLS FIRST")
        };
        values.push(Value::Int(i64::from(filter.limit)));
        let limit = values.len();
        values.push(Value::Int(i64::from(filter.offset)));
        let offset = values.len();
        let sql = format!(
            "SELECT {RECORDING_COLUMNS} FROM recordings r \
             LEFT JOIN devices d ON d.id = r.device_id {} \
             ORDER BY {} {order} {nulls}, r.id {order} LIMIT ?{limit} OFFSET ?{offset}",
            where_clause(&conditions),
            filter.sort.column(),
        );
        self.db
            .rows(&sql, &values)?
            .iter()
            .map(recording_of)
            .collect()
    }

    /// The chunks of the recording `id`, in the order its file holds them.
    pub fn chunks(&self, id: &str) -> Result<Vec<ChunkEntry>, CatalogueError> {
        self.db
            .rows(
                "SELECT record_offset, record_length, message_start_time, message_end_time, \
                 compression, compressed_size, uncompressed_size, message_indexes, \
                 message_index_length FROM chunks WHERE recording_id = ?1 ORDER BY record_offset",
                &values![id],
            )?
            .iter()
            .map(|row| {
                Ok(ChunkEntry {
                    offset: unstored(row.int(0)?),
                    length: unstored(row.int(1)?),
                    message_start_time: unstored(row.int(2)?),
                    message_end_time: unstored(row.int(3)?),
                    compression: row.text(4)?,
                    compressed_size: unstored(row.int(5)?),
                    uncompressed_size: unstored(row.int(6)?),
                    message_indexes: unpack(&row.bytes(7)?),
                    message_index_length: unstored(row.int(8)?),
                })
            })
            .collect()
    }

    /// The channels of the recording `id`, by their ID in the file, with their schemas.
    pub fn channels(
        &self,
        id: &str,
    ) -> Result<Vec<(ChannelEntry, Option<SchemaEntry>)>, CatalogueError> {
        self.db
            .rows(
                "SELECT c.id, c.topic, c.message_encoding, c.metadata, c.message_count, \
                 s.name, s.encoding, s.data FROM channels c \
                 LEFT JOIN schemas s ON s.id = c.schema_id \
                 WHERE c.recording_id = ?1 ORDER BY c.id",
                &values![id],
            )?
            .iter()
            .map(|row| {
                let schema = match row.maybe_text(5)? {
                    Some(name) => Some(SchemaEntry {
                        id: 0,
                        name,
                        encoding: row.text(6)?,
                        data: row.bytes(7)?,
                    }),
                    None => None,
                };
                Ok((
                    ChannelEntry {
                        id: u16::try_from(row.int(0)?).unwrap_or(u16::MAX),
                        topic: row.text(1)?,
                        message_encoding: row.text(2)?,
                        schema_id: None,
                        metadata: serde_json::from_str(&row.text(3)?).unwrap_or_default(),
                        message_count: row.maybe_int(4)?.map(unstored),
                    },
                    schema,
                ))
            })
            .collect()
    }

    /// Takes the recording with this key or ID out of the catalogue, with its index, and
    /// answers where its file is in the bucket, for the caller to delete. `actor` is who
    /// deleted it, for the audit log.
    pub fn delete_recording(
        &self,
        key_or_id: &str,
        actor: &str,
    ) -> Result<RecordingRow, CatalogueError> {
        self.db.transaction(|tx| {
            let recording =
                recording_in(tx, key_or_id)?.ok_or_else(|| CatalogueError::NotFound {
                    what: "recording",
                    name: key_or_id.to_owned(),
                })?;
            tx.run(
                "DELETE FROM recordings WHERE id = ?1",
                &values![&recording.id],
            )?;
            crate::audit::write(
                tx,
                actor,
                crate::action::RECORDING_DELETE,
                Some(&recording.id),
                Some(&serde_json::json!({ "path": recording.path, "size": recording.size })),
            )?;
            Ok(recording)
        })
    }

    /// The topics of the recordings `filter` asks about, each with its encoding and schema
    /// once, by topic. A recording named that is not in the catalogue is an error.
    pub fn topics(
        &self,
        filter: &TopicFilter,
        with_schemas: bool,
    ) -> Result<Vec<TopicRow>, CatalogueError> {
        let mut conditions = Vec::new();
        let mut values = Vec::new();
        if let Some(id) = &filter.recording_id {
            let recording = self
                .recording(id)?
                .ok_or_else(|| CatalogueError::NotFound {
                    what: "recording",
                    name: id.clone(),
                })?;
            values.push(Value::Text(recording.id));
            conditions.push(format!("r.id = ?{}", values.len()));
        }
        device_condition(&filter.device, &mut conditions, &mut values);
        time_conditions(filter.start, filter.end, &mut conditions, &mut values)?;
        // Sorted by what is selected, as PostgreSQL wants of a DISTINCT query.
        let sql = format!(
            "SELECT DISTINCT c.topic, c.message_encoding, COALESCE(s.name, ''), \
             COALESCE(s.encoding, ''), s.id FROM channels c \
             JOIN recordings r ON r.id = c.recording_id \
             LEFT JOIN devices d ON d.id = r.device_id \
             LEFT JOIN schemas s ON s.id = c.schema_id {} \
             ORDER BY 1, 2, 3, 5 NULLS FIRST",
            where_clause(&conditions),
        );
        let mut topics = Vec::new();
        for row in self.db.rows(&sql, &values)? {
            let mut topic = TopicRow {
                topic: row.text(0)?,
                encoding: row.text(1)?,
                schema_name: row.text(2)?,
                schema_encoding: row.text(3)?,
                schema: None,
            };
            if with_schemas && let Some(id) = row.maybe_int(4)? {
                topic.schema = self
                    .db
                    .row("SELECT data FROM schemas WHERE id = ?1", &values![id])?
                    .map(|row| row.bytes(0))
                    .transpose()?;
            }
            topics.push(topic);
        }
        Ok(topics)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use super::*;
    use crate::{NewDevice, fresh_id};

    const T0: u64 = 1_764_000_000_000_000_000;
    const S: u64 = 1_000_000_000;

    fn schema(id: u16, name: &str) -> SchemaEntry {
        SchemaEntry {
            id,
            name: name.into(),
            encoding: "ros2msg".into(),
            data: format!("# {name}\nfloat64 x").into_bytes(),
        }
    }

    fn channel(id: u16, topic: &str, schema_id: u16) -> ChannelEntry {
        ChannelEntry {
            id,
            topic: topic.into(),
            message_encoding: "cdr".into(),
            schema_id: Some(schema_id),
            metadata: BTreeMap::from([("offered_qos_profiles".into(), "- depth: 10".into())]),
            message_count: Some(100),
        }
    }

    /// An index of a file of `topics`, from `start` for `seconds`.
    fn index(start: u64, seconds: u64, topics: &[&str]) -> Index {
        Index {
            start,
            end: start + seconds * S,
            message_count: 100 * topics.len() as u64,
            schemas: vec![
                schema(1, "geometry_msgs/msg/Pose"),
                schema(2, "sensor_msgs/msg/Imu"),
            ],
            channels: topics
                .iter()
                .enumerate()
                .map(|(i, topic)| channel(i as u16 + 1, topic, if i == 0 { 1 } else { 2 }))
                .collect(),
            chunks: vec![ChunkEntry {
                offset: 31,
                length: 4096,
                message_start_time: start,
                message_end_time: start + seconds * S,
                compression: "zstd".into(),
                compressed_size: 4000,
                uncompressed_size: 9000,
                message_indexes: BTreeMap::from([(1, 4127), (2, 4400)]),
                message_index_length: 600,
            }],
            attachments: vec![AttachmentEntry {
                offset: 5000,
                length: 120,
                log_time: start,
                create_time: start,
                data_size: 64,
                name: "calibration.yaml".into(),
                media_type: "application/yaml".into(),
            }],
            metadata: vec![MetadataEntry {
                offset: 5200,
                length: 40,
                name: "device".into(),
            }],
        }
    }

    /// Adds a recording `path` of `device`, from `start` for `seconds`, holding `topics`.
    fn add(
        catalogue: &mut Catalogue,
        path: &str,
        device: Option<&str>,
        start: u64,
        seconds: u64,
        topics: &[&str],
    ) -> RecordingRow {
        let device_id = device.map(|name| catalogue.device_named(name, "local").unwrap().id);
        let id = fresh_id("rec").unwrap();
        catalogue
            .add_recording(
                &NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: None,
                    id,
                    path: path.into(),
                    size: 10_000,
                    device_id,
                    key: None,
                    created_at: now_ns(),
                    index: index(start, seconds, topics),
                },
                None,
                "local",
            )
            .unwrap()
    }

    fn paths(rows: &[RecordingRow]) -> Vec<&str> {
        rows.iter().map(|row| row.path.as_str()).collect()
    }

    /// Three recordings: rover-1 at T0 and T0 + 1 h, rover-2 at T0 + 30 min, each ten
    /// minutes long; the last one alone holds `/gps`.
    fn three() -> Catalogue {
        let mut catalogue = Catalogue::in_memory().unwrap();
        add(
            &mut catalogue,
            "a.mcap",
            Some("rover-1"),
            T0,
            600,
            &["/pose", "/imu"],
        );
        add(
            &mut catalogue,
            "b.mcap",
            Some("rover-2"),
            T0 + 1800 * S,
            600,
            &["/pose", "/imu"],
        );
        add(
            &mut catalogue,
            "c.mcap",
            Some("rover-1"),
            T0 + 3600 * S,
            600,
            &["/pose", "/gps"],
        );
        catalogue
    }

    #[test]
    fn a_recording_should_be_listed_with_its_device_and_time_range() {
        let mut catalogue = Catalogue::in_memory().unwrap();

        let added = add(
            &mut catalogue,
            "a.mcap",
            Some("rover-1"),
            T0,
            600,
            &["/pose"],
        );

        let device = catalogue.device("rover-1").unwrap().unwrap();
        assert_eq!(added.device, Some((device.id, "rover-1".to_owned())));
        assert_eq!((added.start, added.end), (T0, T0 + 600 * S));
        assert_eq!(added.message_count, 100);
        assert_eq!(
            catalogue.recordings(&RecordingFilter::default()).unwrap(),
            [added]
        );
    }

    #[test]
    fn recordings_should_be_listed_by_device_name_and_by_device_id() {
        let catalogue = three();
        let rover_2 = catalogue.device("rover-2").unwrap().unwrap();

        let by_name = catalogue
            .recordings(&RecordingFilter {
                device: DeviceFilter::Name("rover-1".into()),
                ..RecordingFilter::default()
            })
            .unwrap();
        let by_id = catalogue
            .recordings(&RecordingFilter {
                device: DeviceFilter::Id(rover_2.id),
                ..RecordingFilter::default()
            })
            .unwrap();

        assert_eq!(paths(&by_name), ["a.mcap", "c.mcap"]);
        assert_eq!(paths(&by_id), ["b.mcap"]);
    }

    #[test]
    fn recordings_without_a_device_should_be_listed_alone_when_asked_for() {
        let mut catalogue = three();
        add(&mut catalogue, "loose.mcap", None, T0, 60, &["/pose"]);

        let without = catalogue
            .recordings(&RecordingFilter {
                device: DeviceFilter::Without,
                ..RecordingFilter::default()
            })
            .unwrap();

        assert_eq!(paths(&without), ["loose.mcap"]);
    }

    #[test]
    fn recordings_should_be_listed_when_they_hold_data_in_the_time_asked_about() {
        let catalogue = three();
        // From 5 minutes into the first to 5 minutes before the second: only the first
        // has data then.
        let first_only = RecordingFilter {
            start: Some(T0 + 300 * S),
            end: Some(T0 + 1500 * S),
            ..RecordingFilter::default()
        };
        // The very end of the second and the very start of the third, both inclusive.
        let edges = RecordingFilter {
            start: Some(T0 + 2400 * S),
            end: Some(T0 + 3600 * S),
            ..RecordingFilter::default()
        };

        assert_eq!(
            paths(&catalogue.recordings(&first_only).unwrap()),
            ["a.mcap"]
        );
        assert_eq!(
            paths(&catalogue.recordings(&edges).unwrap()),
            ["b.mcap", "c.mcap"]
        );
    }

    #[test]
    fn recordings_should_be_sorted_as_asked_newest_first() {
        let catalogue = three();

        let newest_first = catalogue
            .recordings(&RecordingFilter {
                sort: Sort::Start,
                descending: true,
                ..RecordingFilter::default()
            })
            .unwrap();
        let by_device = catalogue
            .recordings(&RecordingFilter {
                sort: Sort::DeviceName,
                ..RecordingFilter::default()
            })
            .unwrap();

        assert_eq!(paths(&newest_first), ["c.mcap", "b.mcap", "a.mcap"]);
        assert_eq!(paths(&by_device)[2], "b.mcap");
    }

    #[test]
    fn recordings_should_be_listed_a_page_at_a_time() {
        let catalogue = three();

        let page = catalogue
            .recordings(&RecordingFilter {
                sort: Sort::Start,
                limit: 1,
                offset: 1,
                ..RecordingFilter::default()
            })
            .unwrap();

        assert_eq!(paths(&page), ["b.mcap"]);
    }

    #[test]
    fn recordings_should_be_listed_by_a_topic_they_hold() {
        let catalogue = three();

        let with_gps = catalogue
            .recordings(&RecordingFilter {
                topic: Some("/gps".into()),
                ..RecordingFilter::default()
            })
            .unwrap();

        assert_eq!(paths(&with_gps), ["c.mcap"]);
    }

    #[test]
    fn a_recordings_chunks_should_come_back_as_they_were_kept() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let added = add(&mut catalogue, "a.mcap", None, T0, 600, &["/pose", "/imu"]);

        let chunks = catalogue.chunks(&added.id).unwrap();

        assert_eq!(chunks, index(T0, 600, &["/pose", "/imu"]).chunks);
    }

    #[test]
    fn a_recordings_channels_should_come_back_with_their_schemas_and_counts() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let added = add(&mut catalogue, "a.mcap", None, T0, 600, &["/pose", "/imu"]);

        let channels = catalogue.channels(&added.id).unwrap();

        let shown: Vec<_> = channels
            .iter()
            .map(|(c, s)| {
                (
                    c.topic.as_str(),
                    c.message_count,
                    s.as_ref().map(|s| s.name.as_str()),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("/pose", Some(100), Some("geometry_msgs/msg/Pose")),
                ("/imu", Some(100), Some("sensor_msgs/msg/Imu")),
            ]
        );
        assert_eq!(
            channels[0].0.metadata["offered_qos_profiles"],
            "- depth: 10"
        );
    }

    #[test]
    fn a_schema_used_by_many_recordings_should_be_kept_once() {
        let catalogue = three();

        let kept = catalogue
            .db
            .row("SELECT COUNT(*) FROM schemas", &[])
            .unwrap()
            .unwrap()
            .int(0)
            .unwrap();

        assert_eq!(kept, 2);
    }

    #[test]
    fn schemas_alike_in_name_but_not_text_should_be_kept_apart() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let first = add(&mut catalogue, "a.mcap", None, T0, 60, &["/pose"]);
        let id = fresh_id("rec").unwrap();
        let mut changed = index(T0, 60, &["/pose"]);
        changed.schemas[0].data = b"# geometry_msgs/msg/Pose\nfloat32 x".to_vec();
        let second = catalogue
            .add_recording(
                &NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: None,
                    id,
                    path: "b.mcap".into(),
                    size: 1,
                    device_id: None,
                    key: None,
                    created_at: now_ns(),
                    index: changed,
                },
                None,
                "local",
            )
            .unwrap();

        let text = |id: &str| catalogue.channels(id).unwrap()[0].1.clone().unwrap().data;

        assert_eq!(text(&first.id), b"# geometry_msgs/msg/Pose\nfloat64 x");
        assert_eq!(text(&second.id), b"# geometry_msgs/msg/Pose\nfloat32 x");
    }

    #[test]
    fn a_digest_should_not_change_from_one_build_to_the_next() {
        // FNV-1a of "a\0b\0c", worked out apart from this code once; a change of hash
        // would leave schemas kept before it unfound.
        assert_eq!(digest("a", "b", b"c"), 0x3fae_46fc_8499_a3af);
    }

    #[test]
    fn topics_should_be_gathered_once_across_recordings() {
        let catalogue = three();

        let topics = catalogue.topics(&TopicFilter::default(), false).unwrap();

        let names: Vec<_> = topics
            .iter()
            .map(|t| (t.topic.as_str(), t.schema_name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("/gps", "sensor_msgs/msg/Imu"),
                ("/imu", "sensor_msgs/msg/Imu"),
                ("/pose", "geometry_msgs/msg/Pose"),
            ]
        );
        assert!(topics.iter().all(|t| t.schema.is_none()));
    }

    #[test]
    fn a_recordings_topics_should_come_with_their_schemas_when_asked_for() {
        let mut catalogue = three();
        let added = add(&mut catalogue, "d.mcap", None, T0, 60, &["/only"]);

        let topics = catalogue
            .topics(
                &TopicFilter {
                    recording_id: Some(added.id),
                    ..TopicFilter::default()
                },
                true,
            )
            .unwrap();

        assert_eq!(topics.len(), 1);
        assert_eq!(topics[0].topic, "/only");
        assert_eq!(
            topics[0].schema.as_deref(),
            Some(&b"# geometry_msgs/msg/Pose\nfloat64 x"[..])
        );
    }

    #[test]
    fn the_topics_of_a_recording_not_kept_should_be_an_error() {
        let catalogue = three();

        let topics = catalogue.topics(
            &TopicFilter {
                recording_id: Some("rec_missing".into()),
                ..TopicFilter::default()
            },
            false,
        );

        assert!(matches!(topics, Err(CatalogueError::NotFound { .. })));
    }

    #[test]
    fn an_upload_should_be_found_by_its_token_until_its_recording_is_added() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let device = catalogue
            .add_device(
                &NewDevice {
                    name: "rover-1".into(),
                    properties: "{}".into(),
                },
                "local",
            )
            .unwrap();
        let upload = catalogue
            .add_upload("drive.mcap", Some(&device.id), Some("drive-1"), "local")
            .unwrap();
        assert_eq!(
            catalogue.upload(&upload.token).unwrap().as_ref(),
            Some(&upload)
        );
        let id = fresh_id("rec").unwrap();

        catalogue
            .add_recording(
                &NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: None,
                    id,
                    path: upload.filename.clone(),
                    size: 1,
                    device_id: upload.device_id.clone(),
                    key: upload.key.clone(),
                    created_at: now_ns(),
                    index: index(T0, 60, &["/pose"]),
                },
                Some(&upload.token),
                "local",
            )
            .unwrap();

        assert_eq!(catalogue.upload(&upload.token).unwrap(), None);
        assert_eq!(
            catalogue.recording("drive-1").unwrap().unwrap().path,
            "drive.mcap"
        );
    }

    #[test]
    fn an_upload_should_say_when_its_link_was_given_out() {
        let catalogue = Catalogue::in_memory().unwrap();
        let before = now_ns();

        let upload = catalogue
            .add_upload("drive.mcap", None, Some("drive-1"), "local")
            .unwrap();
        let found = catalogue.upload(&upload.token).unwrap().unwrap();

        assert!(
            (before..=now_ns()).contains(&found.created_at),
            "{} not between {before} and now",
            found.created_at
        );
    }

    #[test]
    fn a_key_already_taken_should_be_refused_when_the_upload_is_announced() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let id = fresh_id("rec").unwrap();
        catalogue
            .add_recording(
                &NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: None,
                    id,
                    path: "a.mcap".into(),
                    size: 1,
                    device_id: None,
                    key: Some("drive-1".into()),
                    created_at: now_ns(),
                    index: index(T0, 60, &["/pose"]),
                },
                None,
                "local",
            )
            .unwrap();

        let again = catalogue.add_upload("a.mcap", None, Some("drive-1"), "local");

        assert!(matches!(again, Err(CatalogueError::Conflict(_))));
    }

    #[test]
    fn where_a_recordings_message_indexes_are_kept_should_come_back_with_it() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let id = fresh_id("rec").unwrap();

        let added = catalogue
            .add_recording(
                &NewRecording {
                    object: format!("recordings/{id}.mcap"),
                    indexes: Some(format!("recordings/{id}.indexes")),
                    id: id.clone(),
                    path: "a.mcap".into(),
                    size: 10_000,
                    device_id: None,
                    key: None,
                    created_at: now_ns(),
                    index: index(T0, 1, &["/pose"]),
                },
                None,
                "local",
            )
            .unwrap();

        let found = catalogue.recording(&id).unwrap().unwrap();
        assert_eq!(added.indexes, Some(format!("recordings/{id}.indexes")));
        assert_eq!(found.indexes, added.indexes);
    }

    #[test]
    fn a_deleted_recording_should_take_its_index_with_it() {
        let mut catalogue = Catalogue::in_memory().unwrap();
        let added = add(&mut catalogue, "a.mcap", None, T0, 60, &["/pose"]);

        let deleted = catalogue.delete_recording(&added.id, "local").unwrap();

        assert_eq!(deleted.object, added.object);
        assert!(
            catalogue
                .recordings(&RecordingFilter::default())
                .unwrap()
                .is_empty()
        );
        assert!(catalogue.chunks(&added.id).unwrap().is_empty());
        assert!(catalogue.channels(&added.id).unwrap().is_empty());
        assert!(matches!(
            catalogue.delete_recording(&added.id, "local"),
            Err(CatalogueError::NotFound { .. })
        ));
    }

    #[test]
    fn packed_message_indexes_should_unpack_as_they_were() {
        let indexes = BTreeMap::from([(1, 4127), (7, 1 << 40), (65535, 9)]);

        assert_eq!(unpack(&pack(&indexes)), indexes);
    }

    #[test]
    fn every_sort_should_be_found_by_foxgloves_name() {
        for (name, sort) in [
            ("createdAt", Sort::CreatedAt),
            ("start", Sort::Start),
            ("end", Sort::End),
            ("duration", Sort::Duration),
            ("path", Sort::Path),
            ("deviceName", Sort::DeviceName),
            ("device.name", Sort::DeviceName),
            ("importedAt", Sort::ImportedAt),
        ] {
            assert_eq!(Sort::from_name(name), Some(sort), "{name}");
        }
        assert_eq!(Sort::from_name("size"), None);
    }
}
