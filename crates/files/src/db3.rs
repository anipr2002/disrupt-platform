//! ROS 2 bags in rosbag2's SQLite storage (`.db3`), read through SQLite itself, built
//! into this crate by `rusqlite`.
//!
//! What such a file holds, as Jazzy writes it:
//!
//! - `topics`: an id, the name, the type (`geometry_msgs/msg/PoseStamped`), how messages
//!   are serialized (`cdr`), the QoS profiles offered, as YAML, and a hash of the type's
//!   description. Older files leave out the last columns.
//! - `message_definitions`: each type's definition with its dependencies, as `ros2msg` or
//!   `ros2idl` text, or `unknown` with no text for a type rosbag2 could not find. rosbag2
//!   added the table for Iron; earlier files have none.
//! - `messages`: an id, the topic's id, when the message was received, in nanoseconds,
//!   and its bytes, with an index on the time.
//! - `metadata`: the bag's metadata as YAML, written when recording starts and again
//!   when it stops; a recording that was killed keeps only the first, which counts
//!   nothing. It says whether messages were compressed one by one with zstd.
//!
//! A topic whose type has no definition is listed and said to be unreadable
//! ([`Unreadable::NoDefinition`]), as Foxglove lists it; its messages still come back,
//! as bytes. The others come back as `cdr` with `ros2msg` or `ros2idl` schemas, as an
//! MCAP file recorded by rosbag2 holds them.
//!
//! The file has no chunks, so its time is cut into spans of about [`SPAN_BYTES`] each,
//! and each span is one block, read with one query on a connection of its own, so the
//! read-ahead reads several at once. A query asks only for the topics wanted, so SQLite
//! leaves other topics' bytes beyond a row's first page unread. Spans are equal lengths of
//! time, so a file whose messages crowd into one part of its time has larger blocks there.
//!
//! [`Unreadable::NoDefinition`]: crate::Unreadable::NoDefinition

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::disk::Disk;
use crate::index::{Block, Index, Key, Stored};
use crate::read::{Damage, Raw};
use crate::recording::Opened;
use crate::{Channel, ChannelSummary, FileError, Schema, Summary, Unreadable};

/// What every SQLite database starts with.
pub(crate) const MAGIC: &[u8] = b"SQLite format 3\0";
/// About how many bytes of the file each block covers.
pub(crate) const SPAN_BYTES: u64 = 2 << 20;
/// What every zstd frame starts with. CDR starts with its encapsulation, `00 0x`, so a
/// message that starts with this is compressed.
const ZSTD_MAGIC: &[u8] = &[0x28, 0xb5, 0x2f, 0xfd];
/// The most a message compressed on its own may decompress to. More is taken to be
/// damage rather than reserved.
const MOST_MESSAGE: u64 = 1 << 30;
/// A message in a block's bytes: its topic's id, its time and its length, before it.
const ROW_HEADER: usize = 4 + 8 + 8;

/// A bag's SQLite file, and connections to it that no thread is using. Each thread that
/// reads a block takes a connection of its own, since one may not be shared.
#[derive(Debug)]
pub(crate) struct Database {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
    /// Whether the file says its messages were compressed one by one with zstd, or
    /// `None` when it does not say.
    compressed: Option<bool>,
}

/// What went wrong reading the database: SQLite's error, or something it held that
/// cannot be right.
#[derive(Debug)]
enum Failed {
    Sql(rusqlite::Error),
    Damaged(String),
}

impl From<rusqlite::Error> for Failed {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl Failed {
    fn into_error(self, disk: &Disk) -> FileError {
        match self {
            Self::Sql(error) => FileError::Database {
                path: disk.path().to_owned(),
                what: error.to_string(),
            },
            // A database has no offsets that would help; where is said in words.
            Self::Damaged(what) => disk.damaged(0, what),
        }
    }
}

impl Database {
    /// Runs `f` on a connection no other thread is using, opening one if none is idle.
    /// Blocks.
    fn with<T>(
        &self,
        disk: &Disk,
        f: impl FnOnce(&Connection) -> Result<T, Failed>,
    ) -> Result<T, FileError> {
        let idle = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let connection = match idle {
            Some(connection) => connection,
            None => connect(&self.path).map_err(|e| Failed::from(e).into_error(disk))?,
        };
        let result = f(&connection);
        self.idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(connection);
        result.map_err(|failed| failed.into_error(disk))
    }

    /// Whether a message's bytes are compressed: as the file says, or, when it does not
    /// say, as the bytes look.
    fn compressed(&self, data: &[u8]) -> bool {
        self.compressed
            .unwrap_or_else(|| data.starts_with(ZSTD_MAGIC))
    }

    /// A message's bytes, decompressed if they were compressed.
    fn message(&self, data: &[u8]) -> Result<Vec<u8>, Failed> {
        if self.compressed(data) {
            decompress(data, MOST_MESSAGE)
        } else {
            Ok(data.to_vec())
        }
    }
}

/// A message compressed on its own with zstd, decompressed, if it comes to no more than
/// `most` bytes.
fn decompress(data: &[u8], most: u64) -> Result<Vec<u8>, Failed> {
    let mut out = Vec::new();
    zstd::stream::read::Decoder::with_buffer(data)
        .and_then(|decoder| decoder.take(most.saturating_add(1)).read_to_end(&mut out))
        .map_err(|e| Failed::Damaged(format!("a message cannot be decompressed: {e}")))?;
    if out.len() as u64 > most {
        return Err(Failed::Damaged(format!(
            "a message decompresses to more than {most} bytes"
        )));
    }
    Ok(out)
}

/// Opens a read-only connection to the database at `path`. Blocks.
fn connect(path: &Path) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// A topic as the `topics` table has it.
struct Topic {
    id: Key,
    name: String,
    type_name: String,
    serialization: String,
    metadata: BTreeMap<String, String>,
}

/// What the bag's metadata says that is used here.
#[derive(Debug, Default, PartialEq, Eq)]
struct Metadata {
    message_count: Option<u64>,
    counts: BTreeMap<String, u64>,
    compression_format: Option<String>,
    compression_mode: Option<String>,
}

/// Opens a bag's SQLite file: its topics, their definitions, its time, and, when its
/// metadata can be trusted, how many messages each topic holds. Reads no messages but
/// the first and last by time, through the index. Blocks.
pub(crate) fn open(disk: &Disk) -> Result<(Opened, Database), FileError> {
    let connection = connect(disk.path()).map_err(|e| Failed::from(e).into_error(disk))?;
    let opened = describe(disk, &connection).map_err(|failed| failed.into_error(disk))?;
    let Some((opened, compressed)) = opened else {
        return Err(FileError::Unrecognised {
            path: disk.path().to_owned(),
        });
    };
    let database = Database {
        path: disk.path().to_owned(),
        idle: Mutex::new(vec![connection]),
        compressed,
    };
    Ok((opened, database))
}

/// The index and summary of the bag, and whether it says its messages are compressed,
/// or `None` when the database is not a bag.
fn describe(
    disk: &Disk,
    connection: &Connection,
) -> Result<Option<(Opened, Option<bool>)>, Failed> {
    let tables = tables(connection)?;
    if !tables.contains("topics") || !tables.contains("messages") {
        return Ok(None);
    }
    let definitions = if tables.contains("message_definitions") {
        definitions(connection)?
    } else {
        HashMap::new()
    };
    let metadata = if tables.contains("metadata") {
        metadata(connection)?
    } else {
        None
    };
    let topics = topics(connection)?;
    let time = time(connection)?;
    let rows = rows(connection)?;

    let mut schemas: HashMap<String, Arc<Schema>> = HashMap::new();
    let mut channels = BTreeMap::new();
    let mut unreadable = BTreeMap::new();
    for topic in topics {
        // rosbag2 writes a type it could not find as `unknown`, with no text.
        let schema = match definitions.get(&topic.type_name) {
            Some((encoding, text)) if !text.is_empty() => Some(
                schemas
                    .entry(topic.type_name.clone())
                    .or_insert_with(|| {
                        Arc::new(Schema {
                            name: topic.type_name.clone(),
                            encoding: encoding.clone(),
                            data: Bytes::from(text.clone().into_bytes()),
                        })
                    })
                    .clone(),
            ),
            _ => {
                unreadable.insert(topic.id, Unreadable::NoDefinition);
                None
            }
        };
        channels.insert(
            topic.id,
            Arc::new(Channel {
                topic: topic.name,
                message_encoding: topic.serialization,
                schema,
                metadata: topic.metadata,
            }),
        );
    }

    // The metadata counts messages only when it was written as recording stopped, and
    // only for the whole bag, which may be split across files; it is trusted when it
    // counts as many messages as this file's ids number.
    let counts = metadata
        .as_ref()
        .filter(|m| m.message_count == Some(rows))
        .map(|m| &m.counts);
    let summary = Summary {
        channels: channels
            .iter()
            .map(|(key, channel)| ChannelSummary {
                channel: channel.clone(),
                message_count: counts.and_then(|counts| counts.get(&channel.topic).copied()),
                unreadable: unreadable.get(key).cloned(),
            })
            .collect(),
        time: time.map(|(start, end)| start..=end),
        message_count: counts.map(|_| rows),
        read_through: Vec::new(),
    };
    let blocks = match time {
        Some((start, end)) => {
            let count = (disk.len() / SPAN_BYTES).clamp(1, rows.max(1));
            spans(start, end, count)
                .into_iter()
                .enumerate()
                .map(|(i, (from, to))| Block {
                    stored: Stored::Rows {
                        from,
                        to,
                        guess: disk.len() / count,
                    },
                    order: i as u64,
                    start: from,
                    end: to,
                    channels: None,
                })
                .collect()
        }
        None => Vec::new(),
    };
    let compressed = metadata.map(|m| {
        m.compression_mode.as_deref() == Some("MESSAGE")
            && m.compression_format.as_deref() == Some("zstd")
    });
    Ok(Some((
        Opened {
            index: Index {
                channels,
                blocks,
                ..Index::default()
            },
            summary,
        },
        compressed,
    )))
}

/// The names of the database's tables.
fn tables(connection: &Connection) -> Result<BTreeSet<String>, Failed> {
    let mut statement =
        connection.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let names = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

/// The names of `table`'s columns.
fn columns(connection: &Connection, table: &str) -> Result<BTreeSet<String>, Failed> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = statement
        .query_map([], |row| row.get(1))?
        .collect::<Result<_, _>>()?;
    Ok(names)
}

/// Each type's definition: its encoding and text.
fn definitions(connection: &Connection) -> Result<HashMap<String, (String, String)>, Failed> {
    let mut statement = connection.prepare(
        "SELECT topic_type, encoding, encoded_message_definition FROM message_definitions",
    )?;
    let definitions = statement
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<Result<_, _>>()?;
    Ok(definitions)
}

/// The topics, with whichever columns the file has beyond the four every version has.
fn topics(connection: &Connection) -> Result<Vec<Topic>, Failed> {
    let columns = columns(connection, "topics")?;
    let optional: Vec<&str> = ["offered_qos_profiles", "type_description_hash"]
        .into_iter()
        .filter(|name| columns.contains(*name))
        .collect();
    let sql = format!(
        "SELECT id, name, type, serialization_format{} FROM topics ORDER BY id",
        optional
            .iter()
            .map(|c| format!(", {c}"))
            .collect::<String>()
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query([])?;
    let mut topics = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let id = Key::try_from(id).map_err(|_| {
            Failed::Damaged(format!("a topic has the id {id}, which cannot be one"))
        })?;
        let mut metadata = BTreeMap::new();
        for (i, name) in optional.iter().enumerate() {
            let value: String = row.get(4 + i)?;
            if !value.is_empty() {
                metadata.insert((*name).to_owned(), value);
            }
        }
        topics.push(Topic {
            id,
            name: row.get(1)?,
            type_name: row.get(2)?,
            serialization: row.get(3)?,
            metadata,
        });
    }
    Ok(topics)
}

/// What the last metadata written says, or `None` when there is none.
fn metadata(connection: &Connection) -> Result<Option<Metadata>, Failed> {
    let text: Option<String> = connection
        .query_row(
            "SELECT metadata FROM metadata ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(text.as_deref().map(parse_metadata))
}

/// Reads what is used here from rosbag2's metadata: the count of messages in all and on
/// each topic, and the compression. rosbag2 writes it with yaml-cpp in one layout, so
/// it is read line by line, and anything not found is left out.
fn parse_metadata(text: &str) -> Metadata {
    let mut metadata = Metadata::default();
    let mut in_topics = false;
    let mut name: Option<String> = None;
    for line in text.lines() {
        let top = !line.starts_with(' ');
        let trimmed = line.trim_start().trim_start_matches("- ");
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        if top {
            in_topics = key == "topics_with_message_count";
            match key {
                "message_count" => metadata.message_count = value.parse().ok(),
                "compression_format" if !value.is_empty() => {
                    metadata.compression_format = Some(value.to_owned());
                }
                "compression_mode" if !value.is_empty() => {
                    metadata.compression_mode = Some(value.to_owned());
                }
                _ => {}
            }
        } else if in_topics {
            match key {
                "name" => name = Some(value.to_owned()),
                "message_count" => {
                    if let (Some(name), Ok(count)) = (name.take(), value.parse()) {
                        metadata.counts.insert(name, count);
                    }
                }
                _ => {}
            }
        }
    }
    metadata
}

/// The times of the first and last messages, through the index on time, or `None` when
/// there are none. Each in a query of its own, since SQLite reads one end of an index
/// for a lone `min` or `max` but goes through the whole table for both.
fn time(connection: &Connection) -> Result<Option<(u64, u64)>, Failed> {
    let first: Option<i64> =
        connection.query_row("SELECT min(timestamp) FROM messages", [], |row| row.get(0))?;
    let last: Option<i64> =
        connection.query_row("SELECT max(timestamp) FROM messages", [], |row| row.get(0))?;
    first
        .zip(last)
        .map(|(first, last)| Ok((nanoseconds(first)?, nanoseconds(last)?)))
        .transpose()
}

/// How many messages the ids number, from the first to the last; rosbag2 numbers
/// messages from 1 as it writes them and never takes any out.
fn rows(connection: &Connection) -> Result<u64, Failed> {
    let first: Option<i64> =
        connection.query_row("SELECT min(id) FROM messages", [], |row| row.get(0))?;
    let last: Option<i64> =
        connection.query_row("SELECT max(id) FROM messages", [], |row| row.get(0))?;
    Ok(first
        .zip(last)
        .map_or(0, |(first, last)| last.abs_diff(first) + 1))
}

/// A time as rosbag2 stores it, signed, in nanoseconds since the Unix epoch.
fn nanoseconds(time: i64) -> Result<u64, Failed> {
    u64::try_from(time)
        .map_err(|_| Failed::Damaged(format!("a message has the time {time}, before 1970")))
}

/// A time as SQLite compares it.
fn sqlite_time(time: u64) -> i64 {
    i64::try_from(time).unwrap_or(i64::MAX)
}

/// `count` spans of equal length from `start` to `end`, both included, leaving out any
/// too short to hold a nanosecond.
fn spans(start: u64, end: u64, count: u64) -> Vec<(u64, u64)> {
    let width = u128::from(end - start) + 1;
    let count = u128::from(count.max(1));
    // Where span `i` starts, in a type that holds the start of the span after the last.
    let at = |i: u128| u128::from(start) + width * i / count;
    let time = |t: u128| u64::try_from(t).unwrap_or(u64::MAX);
    (0..count)
        .map(|i| (at(i), at(i + 1) - 1))
        .filter(|(from, to)| from <= to)
        .map(|(from, to)| (time(from), time(to)))
        .collect()
}

/// The messages on `keys` (every topic when `None`) received from `from` to `to`, both
/// included, in order of time and then of id, decompressed, as one block of bytes that
/// [`walk`] reads. Blocks.
pub(crate) fn load(
    database: &Database,
    disk: &Disk,
    from: u64,
    to: u64,
    keys: Option<&BTreeSet<Key>>,
) -> Result<Bytes, FileError> {
    let topics = match keys {
        None => String::new(),
        Some(keys) => format!(
            " AND topic_id IN ({})",
            keys.iter()
                .map(Key::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ),
    };
    let sql = format!(
        "SELECT topic_id, timestamp, data FROM messages \
         WHERE timestamp >= ?1 AND timestamp <= ?2{topics} ORDER BY timestamp, id"
    );
    database.with(disk, |connection| {
        let mut statement = connection.prepare_cached(&sql)?;
        let mut rows = statement.query([sqlite_time(from), sqlite_time(to)])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let key: i64 = row.get(0)?;
            let key = Key::try_from(key).map_err(|_| {
                Failed::Damaged(format!("a message is on topic {key}, which cannot be one"))
            })?;
            let time = nanoseconds(row.get(1)?)?;
            let data =
                database.message(row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?)?;
            let len = data.len() as u64;
            out.reserve(ROW_HEADER + data.len());
            out.extend(key.to_le_bytes());
            out.extend(time.to_le_bytes());
            out.extend(len.to_le_bytes());
            out.extend(data);
        }
        Ok(Bytes::from(out))
    })
}

/// Calls `each` with every message in a block of bytes made by [`load`], in order.
pub(crate) fn walk(plain: &Bytes, mut each: impl FnMut(Raw)) -> Result<(), Damage> {
    let mut at = 0;
    while at < plain.len() {
        let header = plain.get(at..at + ROW_HEADER).ok_or_else(|| Damage {
            at,
            what: "a message stops part way".into(),
        })?;
        let key = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let number = |at: usize| {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&header[at..at + 8]);
            u64::from_le_bytes(bytes)
        };
        let (time, len) = (number(4), number(12));
        let start = at + ROW_HEADER;
        let Some(len) = usize::try_from(len)
            .ok()
            .filter(|&len| len <= plain.len() - start)
        else {
            return Err(Damage {
                at,
                what: "a message runs past the end of its block".into(),
            });
        };
        each(Raw {
            key,
            log_time: time,
            publish_time: time,
            data: plain.slice(start..start + len),
        });
        at = start + len;
    }
    Ok(())
}

/// The last message on a topic, as SQLite found it.
pub(crate) struct Latest {
    pub(crate) time: u64,
    /// Its id, which orders messages received at once as they were written.
    pub(crate) id: i64,
    pub(crate) data: Bytes,
}

/// The last message on topic `key` received at or before `at`: of messages received at
/// once, the last written. SQLite finds it by going back from `at` through the index on
/// time. Blocks.
pub(crate) fn latest(
    database: &Database,
    disk: &Disk,
    key: Key,
    at: u64,
) -> Result<Option<Latest>, FileError> {
    database.with(disk, |connection| {
        let mut statement = connection.prepare_cached(
            "SELECT timestamp, id, data FROM messages \
             WHERE topic_id = ?1 AND timestamp <= ?2 \
             ORDER BY timestamp DESC, id DESC LIMIT 1",
        )?;
        let row = statement
            .query_row([i64::from(key), sqlite_time(at)], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, Vec<u8>>(2)?))
            })
            .optional()?;
        row.map(|(time, id, data)| {
            Ok(Latest {
                time: nanoseconds(time)?,
                id,
                data: Bytes::from(database.message(&data)?),
            })
        })
        .transpose()
    })
}

/// Writes a bag in SQLite for tests: `count` messages of `size` bytes on one topic, a
/// millisecond apart.
#[cfg(test)]
pub(crate) fn write_test_bag(path: &Path, count: u64, size: usize) {
    let mut connection = Connection::open(path).expect("opens");
    connection
        .execute_batch(
            "CREATE TABLE topics(id INTEGER PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,serialization_format TEXT NOT NULL);
             CREATE TABLE messages(id INTEGER PRIMARY KEY,topic_id INTEGER NOT NULL,timestamp INTEGER NOT NULL, data BLOB NOT NULL);
             CREATE INDEX timestamp_idx ON messages (timestamp ASC);
             INSERT INTO topics VALUES (1, '/blob', 'blob/msg/Blob', 'cdr');",
        )
        .expect("tables");
    let transaction = connection.transaction().expect("transaction");
    for i in 0..count {
        transaction
            .execute(
                "INSERT INTO messages (topic_id, timestamp, data) VALUES (1, ?1, ?2)",
                rusqlite::params![
                    i64::try_from(i * 1_000_000).expect("fits"),
                    vec![i as u8; size]
                ],
            )
            .expect("inserted");
    }
    transaction.commit().expect("committed");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(path: &Path) -> (Disk, Opened, Database) {
        let disk = Disk::open(path).expect("opens");
        let (opened, database) = open(&disk).expect("a bag");
        (disk, opened, database)
    }

    /// The metadata rosbag2 for Jazzy wrote as it stopped recording the fixture
    /// `plain.db3`, cut to what is read here and what sits around it.
    const FINAL: &str = r#"rosbag2_bagfile_information:
version: 9
storage_identifier: sqlite3
duration:
  nanoseconds: 3505298532
starting_time:
  nanoseconds_since_epoch: 1795916611987808668
message_count: 72
topics_with_message_count:
  - topic_metadata:
      name: /fixture/pose
      type: geometry_msgs/msg/PoseStamped
      serialization_format: cdr
      offered_qos_profiles:
        - history: unknown
          depth: 0
      type_description_hash: RIHS01_10f3786d7d40fd2b54367835614bff85d4ad3b5dab62bf8bca0cc232d73b4cd8
    message_count: 36
  - topic_metadata:
      name: /fixture/greeting
      type: std_msgs/msg/String
      serialization_format: cdr
      offered_qos_profiles:
        - history: unknown
          depth: 0
      type_description_hash: RIHS01_df668c740482bbd48fb39d76a70dfd4bd59db1288021743503259e948f6b1a18
    message_count: 35
compression_format: zstd
compression_mode: MESSAGE
relative_file_paths:
  - fixture_0.db3
files:
  - path: fixture_0.db3
    starting_time:
      nanoseconds_since_epoch: 1795916611987808668
    duration:
      nanoseconds: 3505298532
    message_count: 72
custom_data: ~
ros_distro: jazzy"#;

    /// What rosbag2 writes as recording starts.
    const FIRST: &str = r#"version: 9
storage_identifier: sqlite3
message_count: 0
topics_with_message_count:
  []
compression_format: ""
compression_mode: ""
files:
  - path: fixture_0.db3
    message_count: 0
ros_distro: jazzy"#;

    fn row(key: u32, time: u64, data: &[u8]) -> Vec<u8> {
        let mut out = key.to_le_bytes().to_vec();
        out.extend(time.to_le_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend(data);
        out
    }

    fn walked(bytes: Vec<u8>) -> Result<Vec<Raw>, Damage> {
        let mut found = Vec::new();
        walk(&Bytes::from(bytes), |raw| found.push(raw))?;
        Ok(found)
    }

    #[test]
    fn metadata_should_give_each_topic_its_count() {
        assert_eq!(
            parse_metadata(FINAL).counts,
            BTreeMap::from([
                ("/fixture/pose".to_owned(), 36),
                ("/fixture/greeting".to_owned(), 35)
            ])
        );
    }

    #[test]
    fn metadata_should_count_only_what_its_topics_say() {
        // What a person put in the bag's custom data is theirs, whatever it says.
        let text = FINAL.replace(
            "custom_data: ~",
            "custom_data:\n  name: /fixture/greeting\n  message_count: 9",
        );

        assert_eq!(
            parse_metadata(&text).counts.get("/fixture/greeting"),
            Some(&35)
        );
    }

    #[test]
    fn metadata_should_give_the_count_of_the_bag_not_of_a_file() {
        assert_eq!(parse_metadata(FINAL).message_count, Some(72));
    }

    #[test]
    fn metadata_should_give_its_compression() {
        let metadata = parse_metadata(FINAL);

        assert_eq!(
            (
                metadata.compression_format.as_deref(),
                metadata.compression_mode.as_deref()
            ),
            (Some("zstd"), Some("MESSAGE"))
        );
    }

    #[test]
    fn metadata_written_as_recording_starts_should_count_nothing_and_compress_nothing() {
        assert_eq!(
            parse_metadata(FIRST),
            Metadata {
                message_count: Some(0),
                ..Metadata::default()
            }
        );
    }

    #[test]
    fn spans_should_cover_every_time_from_start_to_end_once() {
        assert_eq!(spans(10, 29, 4), [(10, 14), (15, 19), (20, 24), (25, 29)]);
    }

    #[test]
    fn spans_should_leave_out_those_too_short_to_hold_a_nanosecond() {
        assert_eq!(spans(10, 11, 4), [(10, 10), (11, 11)]);
    }

    #[test]
    fn spans_should_reach_the_last_time_there_is() {
        assert_eq!(spans(u64::MAX - 1, u64::MAX, 1), [(u64::MAX - 1, u64::MAX)]);
    }

    #[test]
    fn walk_should_find_each_message_with_its_topic_time_and_bytes() {
        let mut bytes = row(1, 10, b"abc");
        bytes.extend(row(2, 20, b""));

        assert_eq!(
            walked(bytes).expect("walked"),
            [
                Raw {
                    key: 1,
                    log_time: 10,
                    publish_time: 10,
                    data: Bytes::from_static(b"abc")
                },
                Raw {
                    key: 2,
                    log_time: 20,
                    publish_time: 20,
                    data: Bytes::new()
                }
            ]
        );
    }

    #[test]
    fn walk_should_refuse_a_message_that_stops_in_its_header() {
        let mut bytes = row(1, 10, b"abc");
        bytes.extend([0; ROW_HEADER - 1]);

        assert_eq!(
            walked(bytes).expect_err("stops").what,
            "a message stops part way"
        );
    }

    #[test]
    fn walk_should_refuse_a_message_that_runs_past_its_block() {
        let mut bytes = row(1, 10, b"abc");
        bytes.pop();

        assert_eq!(
            walked(bytes).expect_err("runs past").what,
            "a message runs past the end of its block"
        );
    }

    #[test]
    fn a_time_past_what_sqlite_holds_should_be_compared_as_the_latest_it_holds() {
        assert_eq!([sqlite_time(5), sqlite_time(u64::MAX)], [5, i64::MAX]);
    }

    #[test]
    fn a_connection_should_be_used_again_once_a_read_is_done() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/db3/plain.db3");
        let (disk, _, database) = opened(&path);

        database.with(&disk, |_| Ok(())).expect("reads");
        database.with(&disk, |_| Ok(())).expect("reads");

        assert_eq!(database.idle.lock().expect("unpoisoned").len(), 1);
    }

    #[test]
    fn a_message_decompressing_to_more_than_allowed_should_be_damage() {
        let stored = zstd::encode_all(&[7u8; 100][..], 3).expect("compressed");

        let result = decompress(&stored, 99);

        assert!(
            matches!(&result, Err(Failed::Damaged(what)) if what.contains("more than 99 bytes")),
            "{:?}",
            result.as_ref().map(Vec::len)
        );
    }

    #[test]
    fn a_message_decompressing_to_all_that_is_allowed_should_be_read() {
        let stored = zstd::encode_all(&[7u8; 100][..], 3).expect("compressed");

        assert_eq!(decompress(&stored, 100).ok(), Some(vec![7; 100]));
    }

    #[test]
    fn a_bag_should_be_cut_into_spans_of_about_two_megabytes() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("spans.db3");
        write_test_bag(&path, 5_000, 2_000);

        let (disk, opened, _) = opened(&path);

        assert_eq!(
            opened.index.blocks.len() as u64,
            disk.len() / SPAN_BYTES,
            "{} bytes",
            disk.len()
        );
    }

    #[test]
    fn a_bag_should_have_no_more_spans_than_messages() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("few.db3");
        write_test_bag(&path, 3, 3_000_000);

        let (disk, opened, _) = opened(&path);

        assert!(disk.len() / SPAN_BYTES > 3, "{} bytes", disk.len());
        assert_eq!(opened.index.blocks.len(), 3);
    }

    #[test]
    fn a_span_should_be_guessed_to_hold_its_share_of_the_file() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("spans.db3");
        write_test_bag(&path, 5_000, 2_000);

        let (disk, opened, _) = opened(&path);

        let count = opened.index.blocks.len() as u64;
        assert_eq!(opened.index.blocks[0].plain(), Some(disk.len() / count));
    }
}
