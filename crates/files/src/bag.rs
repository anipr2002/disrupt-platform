//! ROS 1 bags, version 2.0, by a reader of our own. The format is at
//! <http://wiki.ros.org/Bags/Format/2.0>.
//!
//! A bag is records, each a header of `name=value` fields and then data. Messages and
//! the connections they arrive on sit in chunks, stored plain or compressed with bz2 or
//! lz4. When rosbag closes a bag it writes an index at the end (every connection, then
//! where each chunk is, its times and how many messages it holds per connection) and
//! puts the index's position in the bag's header at the start. A bag whose recording was
//! killed has no index, and its last chunk may still be open.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;

use crate::compression::{Compression, decompress};
use crate::disk::Disk;
use crate::index::{Block, Index, Key, Stored, Tally};
use crate::read::{Damage, Raw, undone};
use crate::recording::Opened;
use crate::{Channel, ChannelSummary, FileError, ReadThrough, Schema, Summary, Unindexed};

/// What every ROS 1 bag of version 2.0 starts with.
pub(crate) const MAGIC: &[u8] = b"#ROSBAG V2.0\n";

/// The kinds of record, from each header's `op` field.
mod op {
    pub(super) const MESSAGE_DATA: u8 = 0x02;
    pub(super) const BAG_HEADER: u8 = 0x03;
    pub(super) const CHUNK: u8 = 0x05;
    pub(super) const CHUNK_INFO: u8 = 0x06;
    pub(super) const CONNECTION: u8 = 0x07;
}

/// The message encoding of every channel in a bag.
const ENCODING: &str = "ros1";
/// How a bag's message definitions are written.
const SCHEMA_ENCODING: &str = "ros1msg";

/// Opens a bag by its index, or reads it through. Blocks.
pub(crate) fn open(disk: &Disk) -> Result<Opened, FileError> {
    let started = Instant::now();
    match head(disk)? {
        Ok(head) => match indexed(disk, &head)? {
            Ok(opened) => Ok(opened),
            Err(why) => through(disk, why, Some(head.index_pos), started),
        },
        Err(why) => through(disk, why, None, started),
    }
}

/// What the bag's header says of its index.
struct Head {
    index_pos: u64,
    connections: u32,
    chunks: u32,
}

/// The bag's header, or why it gives no index to use. Blocks.
fn head(disk: &Disk) -> Result<Result<Head, Unindexed>, FileError> {
    let at = len_of(MAGIC);
    let Some(header_len) = disk.len().checked_sub(at + 4).and_then(|left| {
        let read = disk.read(at, 4).ok()?;
        let header_len = u64::from(u32_of(&read));
        (header_len <= left).then_some(header_len)
    }) else {
        return Ok(Err(Unindexed::CutOff));
    };
    let bytes = disk.read(at + 4, header_len)?;
    let head = Header::parse(&bytes).and_then(|header| {
        if header.op()? != op::BAG_HEADER {
            return Err("the bag does not start with its header".into());
        }
        Ok(Head {
            index_pos: header.u64("index_pos")?,
            connections: header.u32("conn_count")?,
            chunks: header.u32("chunk_count")?,
        })
    });
    Ok(match head {
        Err(what) => Err(Unindexed::BadIndex(what)),
        // rosbag writes where the index is when it closes the bag, and the index goes
        // at the end.
        Ok(head) if head.index_pos == 0 || head.index_pos >= disk.len() => Err(Unindexed::CutOff),
        Ok(head) => Ok(head),
    })
}

/// The index and summary of a bag from the index at its end, or why that index cannot
/// be used. Reads the index in one read. Blocks.
fn indexed(disk: &Disk, head: &Head) -> Result<Result<Opened, Unindexed>, FileError> {
    let bytes = disk.read(head.index_pos, disk.len() - head.index_pos)?;
    let mut index = Index::default();
    let mut schemas = HashMap::new();
    let mut counts: BTreeMap<Key, u64> = BTreeMap::new();
    let mut at = 0;
    while at < bytes.len() {
        let Record { header, data, end } = match record_at(&bytes, at) {
            Ok(Some(record)) => record,
            Ok(None) => return Ok(Err(Unindexed::CutOff)),
            Err(damage) => return Ok(Err(Unindexed::BadIndex(damage.what))),
        };
        let taken = header.op().and_then(|opcode| match opcode {
            op::CONNECTION => connection(&mut schemas, &mut index, header, data),
            op::CHUNK_INFO => {
                let (block, held) = chunk_info(header, data)?;
                if block.order >= disk.len() {
                    return Err(format!(
                        "it puts a chunk at byte {}, past the end of the file",
                        block.order
                    ));
                }
                for (key, count) in held {
                    *counts.entry(key).or_default() += u64::from(count);
                }
                index.blocks.push(block);
                Ok(())
            }
            _ => Ok(()),
        });
        if let Err(what) = taken {
            return Ok(Err(Unindexed::BadIndex(what)));
        }
        at = end;
    }
    if index.channels.len() != head.connections as usize
        || index.blocks.len() != head.chunks as usize
    {
        return Ok(Err(Unindexed::BadIndex(format!(
            "it lists {} of {} connections and {} of {} chunks",
            index.channels.len(),
            head.connections,
            index.blocks.len(),
            head.chunks
        ))));
    }
    let start = index.blocks.iter().map(|b| b.start).min();
    let end = index.blocks.iter().map(|b| b.end).max();
    let summary = Summary {
        channels: index
            .channels
            .iter()
            .map(|(key, channel)| ChannelSummary {
                channel: channel.clone(),
                message_count: Some(counts.get(key).copied().unwrap_or(0)),
            })
            .collect(),
        time: start.zip(end).map(|(start, end)| start..=end),
        message_count: Some(counts.values().sum()),
        read_through: Vec::new(),
    };
    Ok(Ok(Opened { index, summary }))
}

/// A chunk information record: where a chunk is, the times of its first and last
/// messages, and how many it holds on each connection.
fn chunk_info(header: Header<'_>, data: &[u8]) -> Result<(Block, Vec<(Key, u32)>), String> {
    let version = header.u32("ver")?;
    if version != 1 {
        return Err(format!("chunk information of version {version}, not 1"));
    }
    let pos = header.u64("chunk_pos")?;
    let count = header.u32("count")?;
    if data.len() != count as usize * 8 {
        return Err(format!(
            "chunk information for {count} connections in {} bytes",
            data.len()
        ));
    }
    let held: Vec<(Key, u32)> = data
        .as_chunks::<8>()
        .0
        .iter()
        .map(|pair| (u32_of(&pair[..4]), u32_of(&pair[4..])))
        .collect();
    let block = Block {
        stored: Stored::BagChunk { pos },
        order: pos,
        start: header.time("start_time")?,
        end: header.time("end_time")?,
        channels: Some(held.iter().map(|&(key, _)| key).collect()),
    };
    Ok((block, held))
}

/// Takes in a connection record: a topic and the type of message on it. Connections
/// that share a type and definition share one schema. The first record of a connection
/// is kept; a bag repeats them in its index.
fn connection(
    schemas: &mut HashMap<(String, Bytes), Arc<Schema>>,
    index: &mut Index,
    header: Header<'_>,
    data: &[u8],
) -> Result<(), String> {
    let key = header.u32("conn")?;
    if index.channels.contains_key(&key) {
        return Ok(());
    }
    let topic = header.string("topic")?;
    let fields = Header::parse(data)?;
    let name = fields.string("type")?;
    let definition = Bytes::copy_from_slice(fields.bytes("message_definition")?);
    let schema = schemas
        .entry((name.clone(), definition.clone()))
        .or_insert_with(|| {
            Arc::new(Schema {
                name,
                encoding: SCHEMA_ENCODING.to_owned(),
                data: definition,
            })
        })
        .clone();
    let metadata = ["md5sum", "callerid", "latching"]
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), fields.string(name).ok()?)))
        .collect();
    index.channels.insert(
        key,
        Arc::new(Channel {
            topic,
            message_encoding: ENCODING.to_owned(),
            schema: Some(schema),
            metadata,
        }),
    );
    Ok(())
}

/// Reads a chunk's bytes, decompressed, from the chunk record at `pos`. Blocks.
pub(crate) fn load_chunk(disk: &Disk, pos: u64) -> Result<Bytes, FileError> {
    let header_len = u64::from(u32_of(&disk.read(pos, 4)?));
    let head = disk.read(pos + 4, header_len + 4)?;
    let (header, data_len) = head.split_at(head.len() - 4);
    let (compression, size) = Header::parse(header)
        .and_then(|header| {
            if header.op()? != op::CHUNK {
                return Err(
                    "the index puts a chunk here, but this is another kind of record".into(),
                );
            }
            Ok((
                Compression::bag(&header.string("compression")?),
                header.u32("size")?,
            ))
        })
        .map_err(|what| disk.damaged(pos, what))?;
    let stored = disk.read(pos + 8 + header_len, u64::from(u32_of(data_len)))?;
    decompress(&compression, stored, u64::from(size))
        .map(Bytes::from)
        .map_err(|e| undone(disk, pos, e))
}

/// Reads the whole bag in order and indexes what it holds, as far as it holds whole
/// records. A chunk left open when the recording stopped is read too, if it was stored
/// plain. Decompresses every chunk once. Blocks.
///
/// Stops where the bag's header says its index starts, when a record starts exactly
/// there: the index repeats what the chunks hold, and may be what was found damaged.
fn through(
    disk: &Disk,
    why: Unindexed,
    index_pos: Option<u64>,
    started: Instant,
) -> Result<Opened, FileError> {
    let mut through = disk.through(len_of(MAGIC))?;
    let mut tally = Tally::default();
    let mut schemas = HashMap::new();
    let unread = loop {
        let at = through.pos();
        if index_pos == Some(at) {
            break 0;
        }
        let cut = disk.len() - at;
        let Some(header_len) = through.u32()? else {
            break cut;
        };
        let Some(header) = through.take(u64::from(header_len))? else {
            break cut;
        };
        let Some(data_len) = through.u32()? else {
            break cut;
        };
        let header = Header::parse(&header).map_err(|what| disk.damaged(at, what))?;
        let opcode = header.op().map_err(|what| disk.damaged(at, what))?;
        match opcode {
            op::CHUNK => {
                let (compression, size) = header
                    .string("compression")
                    .map(|name| Compression::bag(&name))
                    .and_then(|compression| Ok((compression, header.u32("size")?)))
                    .map_err(|what| disk.damaged(at, what))?;
                let data_at = through.pos();
                // rosbag writes a chunk's header when it opens it and its sizes when it
                // closes it. While it is open, plain records follow it in the file; a
                // compressed chunk is still in memory and was lost with the recorder.
                if data_len == 0 && size == 0 {
                    if compression != Compression::None {
                        break through.left();
                    }
                    let Some(rest) = through.take(through.left())? else {
                        break through.left();
                    };
                    let rest = Bytes::from(rest);
                    let whole = whole_records(&rest).map_err(|damage| {
                        disk.damaged(data_at + len_of(&rest[..damage.at]), damage.what)
                    })?;
                    index_chunk(
                        disk,
                        &mut schemas,
                        &mut tally,
                        at,
                        rest.slice(..whole),
                        |len| Stored::At {
                            offset: data_at,
                            len,
                            plain: len,
                            compression: Compression::None,
                        },
                    )?;
                    break len_of(&rest[whole..]);
                }
                let Some(stored) = through.take(u64::from(data_len))? else {
                    break cut;
                };
                let plain = decompress(&compression, stored, u64::from(size))
                    .map(Bytes::from)
                    .map_err(|e| undone(disk, at, e))?;
                index_chunk(disk, &mut schemas, &mut tally, at, plain, |_| Stored::At {
                    offset: data_at,
                    len: u64::from(data_len),
                    plain: u64::from(size),
                    compression,
                })?;
            }
            op::CONNECTION => {
                let Some(data) = through.take(u64::from(data_len))? else {
                    break cut;
                };
                connection(&mut schemas, &mut tally.index, header, &data)
                    .map_err(|what| disk.damaged(at, what))?;
            }
            _ => {
                if !through.skip(u64::from(data_len))? {
                    break cut;
                }
            }
        }
    };
    let read_through = ReadThrough {
        path: disk.path().to_owned(),
        why,
        took: started.elapsed(),
        bytes: disk.len() - unread,
        unread,
    };
    Ok(tally.opened(Some(read_through)))
}

/// Takes in the connections and messages of the chunk record at `at`, whose records are
/// `plain`, and adds it as a block stored as `stored` says, given its plain length.
fn index_chunk(
    disk: &Disk,
    schemas: &mut HashMap<(String, Bytes), Arc<Schema>>,
    tally: &mut Tally,
    at: u64,
    plain: Bytes,
    stored: impl FnOnce(u64) -> Stored,
) -> Result<(), FileError> {
    let mut keys = BTreeSet::new();
    let mut times: Option<(u64, u64)> = None;
    let mut inner = 0;
    while inner < plain.len() {
        let Record { header, data, end } = record_at(&plain, inner)
            .and_then(|record| {
                record.ok_or_else(|| Damage {
                    at: inner,
                    what: "a record runs past the end of its chunk".into(),
                })
            })
            .map_err(|damage| chunk_damage(disk, at, &damage))?;
        let taken = header.op().and_then(|opcode| match opcode {
            op::CONNECTION => connection(schemas, &mut tally.index, header, data),
            op::MESSAGE_DATA => {
                let (key, log_time) = (header.u32("conn")?, header.time("time")?);
                tally.message(key, log_time);
                keys.insert(key);
                times = Some(times.map_or((log_time, log_time), |(start, end)| {
                    (start.min(log_time), end.max(log_time))
                }));
                Ok(())
            }
            _ => Ok(()),
        });
        taken.map_err(|what| chunk_damage(disk, at, &Damage { at: inner, what }))?;
        inner = end;
    }
    if let Some((start, end)) = times {
        tally.index.blocks.push(Block {
            stored: stored(len_of(&plain)),
            order: at,
            start,
            end,
            channels: Some(keys),
        });
    }
    Ok(())
}

fn chunk_damage(disk: &Disk, at: u64, damage: &Damage) -> FileError {
    disk.damaged(
        at,
        format!(
            "{}, {} bytes into the chunk that starts here",
            damage.what, damage.at
        ),
    )
}

/// Calls `each` with every message in a chunk's records, in the order stored.
pub(crate) fn walk(plain: &Bytes, mut each: impl FnMut(Raw)) -> Result<(), Damage> {
    let mut at = 0;
    while at < plain.len() {
        let Record { header, data, end } = record_at(plain, at)?.ok_or_else(|| Damage {
            at,
            what: "a record runs past the end of its chunk".into(),
        })?;
        let damage = |what| Damage { at, what };
        if header.op().map_err(damage)? == op::MESSAGE_DATA {
            let key = header.u32("conn").map_err(damage)?;
            let log_time = header.time("time").map_err(damage)?;
            each(Raw {
                key,
                log_time,
                publish_time: log_time,
                data: plain.slice(end - data.len()..end),
            });
        }
        at = end;
    }
    Ok(())
}

/// How many bytes at the start of `bytes` are whole records: records written while
/// rosbag still had the chunk open, up to where the recording stopped.
fn whole_records(bytes: &[u8]) -> Result<usize, Damage> {
    let mut at = 0;
    while at < bytes.len() {
        match record_at(bytes, at)? {
            Some(record) => at = record.end,
            None => break,
        }
    }
    Ok(at)
}

/// A record found in a run of bytes.
struct Record<'a> {
    header: Header<'a>,
    data: &'a [u8],
    /// Where it ends in the bytes it was found in.
    end: usize,
}

/// The record at `at` in `bytes`, or `None` when the bytes stop part way through it.
fn record_at(bytes: &[u8], at: usize) -> Result<Option<Record<'_>>, Damage> {
    let length = |from: usize| -> Option<usize> {
        let len = bytes.get(from..from.checked_add(4)?)?;
        usize::try_from(u32_of(len)).ok()
    };
    let Some(header_len) = length(at) else {
        return Ok(None);
    };
    let header_at = at + 4;
    let Some(data_len) = header_at.checked_add(header_len).and_then(length) else {
        return Ok(None);
    };
    let data_at = header_at + header_len + 4;
    let Some(data) = data_at
        .checked_add(data_len)
        .and_then(|end| bytes.get(data_at..end))
    else {
        return Ok(None);
    };
    let header = Header::parse(&bytes[header_at..header_at + header_len])
        .map_err(|what| Damage { at, what })?;
    Ok(Some(Record {
        header,
        data,
        end: data_at + data_len,
    }))
}

/// A record's header: fields of `name=value`, each after its length.
#[derive(Debug, Clone, Copy)]
struct Header<'a>(&'a [u8]);

impl<'a> Header<'a> {
    /// The header in `bytes`, once every field is found to fit and to have a name.
    fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let field = field(rest).ok_or("a header field runs past the end of its header")?;
            if !field.contains(&b'=') {
                return Err("a header field has no `=`".into());
            }
            rest = &rest[4 + field.len()..];
        }
        Ok(Self(bytes))
    }

    /// The value of the field `name`.
    fn bytes(self, name: &str) -> Result<&'a [u8], String> {
        let mut rest = self.0;
        while let Some(field) = field(rest) {
            rest = &rest[4 + field.len()..];
            if let Some((found, value)) = field.split_at_checked(name.len())
                && found == name.as_bytes()
                && let Some((b'=', value)) = value.split_first()
            {
                return Ok(value);
            }
        }
        Err(format!("a header has no `{name}`"))
    }

    fn op(self) -> Result<u8, String> {
        match self.bytes("op")? {
            [op] => Ok(*op),
            other => Err(format!("an `op` of {} bytes", other.len())),
        }
    }

    fn u32(self, name: &str) -> Result<u32, String> {
        self.bytes(name)?
            .try_into()
            .map(u32::from_le_bytes)
            .map_err(|_| format!("`{name}` is not 4 bytes"))
    }

    fn u64(self, name: &str) -> Result<u64, String> {
        self.bytes(name)?
            .try_into()
            .map(u64::from_le_bytes)
            .map_err(|_| format!("`{name}` is not 8 bytes"))
    }

    /// A time, stored as seconds and nanoseconds, in nanoseconds.
    fn time(self, name: &str) -> Result<u64, String> {
        let value = self.u64(name)?;
        let (secs, nsecs) = (value & 0xffff_ffff, value >> 32);
        Ok(secs * 1_000_000_000 + nsecs)
    }

    fn string(self, name: &str) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.bytes(name)?).into_owned())
    }
}

/// The field at the start of `bytes`, after its length, if it fits.
fn field(bytes: &[u8]) -> Option<&[u8]> {
    let len = usize::try_from(u32_of(bytes.get(..4)?)).ok()?;
    bytes.get(4..4usize.checked_add(len)?)
}

/// The little-endian `u32` that `bytes` starts with; zero if there are fewer than four.
fn u32_of(bytes: &[u8]) -> u32 {
    bytes
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

fn len_of(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field_bytes(name: &str, value: &[u8]) -> Vec<u8> {
        let mut field = name.as_bytes().to_vec();
        field.push(b'=');
        field.extend(value);
        let mut out = (field.len() as u32).to_le_bytes().to_vec();
        out.extend(field);
        out
    }

    fn header(fields: &[(&str, &[u8])]) -> Vec<u8> {
        fields
            .iter()
            .flat_map(|(name, value)| field_bytes(name, value))
            .collect()
    }

    fn record(fields: &[(&str, &[u8])], data: &[u8]) -> Vec<u8> {
        let header = header(fields);
        let mut out = (header.len() as u32).to_le_bytes().to_vec();
        out.extend(header);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    fn time(secs: u32, nsecs: u32) -> Vec<u8> {
        let mut out = secs.to_le_bytes().to_vec();
        out.extend(nsecs.to_le_bytes());
        out
    }

    fn message(conn: u32, secs: u32, nsecs: u32, data: &[u8]) -> Vec<u8> {
        record(
            &[
                ("op", &[op::MESSAGE_DATA]),
                ("conn", &conn.to_le_bytes()),
                ("time", &time(secs, nsecs)),
            ],
            data,
        )
    }

    fn walked(bytes: Vec<u8>) -> Result<Vec<Raw>, Damage> {
        let mut found = Vec::new();
        walk(&Bytes::from(bytes), |raw| found.push(raw))?;
        Ok(found)
    }

    #[test]
    fn a_header_should_give_each_field_by_name() {
        let bytes = header(&[
            ("op", &[5]),
            ("compression", b"lz4"),
            ("size", &7u32.to_le_bytes()),
        ]);
        let header = Header::parse(&bytes).expect("parsed");

        assert_eq!(
            (
                header.op(),
                header.string("compression"),
                header.u32("size")
            ),
            (Ok(5), Ok("lz4".to_owned()), Ok(7))
        );
    }

    #[test]
    fn a_header_field_should_be_found_only_by_its_whole_name() {
        let bytes = header(&[
            ("conn_count", &2u32.to_le_bytes()),
            ("conn", &9u32.to_le_bytes()),
        ]);

        assert_eq!(Header::parse(&bytes).expect("parsed").u32("conn"), Ok(9));
    }

    #[test]
    fn a_value_may_hold_equals_signs() {
        let bytes = header(&[("message_definition", b"string data\nint8 A=1")]);

        assert_eq!(
            Header::parse(&bytes)
                .expect("parsed")
                .string("message_definition"),
            Ok("string data\nint8 A=1".to_owned())
        );
    }

    #[test]
    fn a_header_field_without_a_name_should_be_refused() {
        let mut bytes = 3u32.to_le_bytes().to_vec();
        bytes.extend(b"abc");

        assert!(Header::parse(&bytes).is_err());
    }

    #[test]
    fn a_header_field_past_its_header_should_be_refused() {
        let mut bytes = field_bytes("op", &[2]);
        bytes.pop();

        assert!(Header::parse(&bytes).is_err());
    }

    #[test]
    fn a_missing_field_should_be_named() {
        let bytes = header(&[("op", &[2])]);

        assert_eq!(
            Header::parse(&bytes).expect("parsed").u32("conn"),
            Err("a header has no `conn`".to_owned())
        );
    }

    #[test]
    fn numbers_of_the_wrong_width_should_be_refused() {
        let bytes = header(&[("op", &[2, 3]), ("conn", &[1, 2]), ("index_pos", &[1])]);
        let header = Header::parse(&bytes).expect("parsed");

        assert_eq!(
            (
                header.op().is_err(),
                header.u32("conn").is_err(),
                header.u64("index_pos").is_err()
            ),
            (true, true, true)
        );
    }

    #[test]
    fn a_time_should_be_seconds_and_nanoseconds() {
        let bytes = header(&[("time", &time(1_795_908_088, 527_738_112))]);

        assert_eq!(
            Header::parse(&bytes).expect("parsed").time("time"),
            Ok(1_795_908_088_527_738_112)
        );
    }

    #[test]
    fn walk_should_find_each_message_with_its_connection_time_and_bytes() {
        let mut bytes = message(0, 1, 2, b"abc");
        bytes.extend(record(&[("op", &[op::CONNECTION]), ("conn", &[0; 4])], b""));
        bytes.extend(message(1, 3, 4, b""));

        assert_eq!(
            walked(bytes).expect("walked"),
            [
                Raw {
                    key: 0,
                    log_time: 1_000_000_002,
                    publish_time: 1_000_000_002,
                    data: Bytes::from_static(b"abc")
                },
                Raw {
                    key: 1,
                    log_time: 3_000_000_004,
                    publish_time: 3_000_000_004,
                    data: Bytes::new()
                }
            ]
        );
    }

    #[test]
    fn walk_should_refuse_a_record_that_runs_past_its_chunk() {
        let mut bytes = message(0, 1, 2, b"abc");
        bytes.pop();

        assert!(walked(bytes).is_err());
    }

    #[test]
    fn walk_should_refuse_a_message_without_a_time() {
        let bytes = record(&[("op", &[op::MESSAGE_DATA]), ("conn", &[0; 4])], b"x");

        assert_eq!(
            walked(bytes).expect_err("no time").what,
            "a header has no `time`"
        );
    }

    #[test]
    fn walk_should_refuse_a_record_without_an_op() {
        let bytes = record(&[("conn", &[0; 4])], b"x");

        assert!(walked(bytes).is_err());
    }

    #[test]
    fn whole_records_should_stop_before_a_record_cut_off() {
        let first = message(0, 1, 2, b"abc");
        let mut bytes = first.clone();
        bytes.extend(&message(0, 1, 2, b"abc")[..9]);

        assert_eq!(whole_records(&bytes), Ok(first.len()));
    }

    #[test]
    fn a_record_cut_off_in_its_data_length_should_not_be_whole() {
        let mut bytes = message(0, 1, 2, b"abc");
        bytes.truncate(4 + u32_of(&bytes) as usize + 2);

        assert!(record_at(&bytes, 0).expect("no damage").is_none());
    }
}
