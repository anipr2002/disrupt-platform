//! MCAP files: opened by the summary at their end when they have a usable one, which
//! takes two reads whatever the file's size, and read through otherwise.
//!
//! The format is at <https://mcap.dev/spec>. The `mcap` crate reads the summary and
//! parses schema and channel records; messages are taken out of chunks here, where a
//! message's 22-byte header is quicker to read by hand than through the crate's parser.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::SeekFrom;
use std::sync::Arc;
use std::time::Instant;

use ::mcap::records::{Record, op};
use ::mcap::sans_io::{SummaryReadEvent, SummaryReader, SummaryReaderOptions};
use bytes::Bytes;

use crate::compression::{Compression, decompress};
use crate::disk::Disk;
use crate::index::{Block, Index, Key, Meta, Stored, Tally};
use crate::read::{Damage, Raw, undone};
use crate::recording::Opened;
use crate::{
    Channel, ChannelSummary, FileError, Metadata, ReadThrough, Schema, Summary, Unindexed,
};

/// What every MCAP file starts and ends with.
pub(crate) const MAGIC: &[u8] = b"\x89MCAP0\r\n";
/// An opcode and a record's length.
const RECORD_HEAD: u64 = 1 + 8;
/// The footer record (its head and a 20-byte body) and the magic after it.
const FOOTER_AND_MAGIC: u64 = RECORD_HEAD + 20 + 8;
/// A message record's channel, sequence, log time and publish time.
const MESSAGE_HEADER: usize = 2 + 4 + 8 + 8;
/// A chunk record's times, sizes, checksum and the length of its compression's name,
/// before that name.
const CHUNK_HEADER: u64 = 8 + 8 + 8 + 4 + 4;
/// Messages outside chunks are read in runs of about this many bytes, so a query of a
/// short time reads a little of such a file, not all of it.
const LOOSE_RUN: u64 = 4 << 20;

/// Opens an MCAP file by its summary, or reads it through. Blocks.
pub(crate) fn open(disk: &Disk) -> Result<Opened, FileError> {
    let started = Instant::now();
    match summary(disk)? {
        Ok(summary) => match indexed(disk, &summary) {
            Ok(opened) => Ok(opened),
            Err(why) => through(disk, why, started),
        },
        Err(why) => through(disk, why, started),
    }
}

/// The file's summary, or why there is none to use. Reads the footer, then the summary
/// section in one read, each exactly, so a file over HTTP fetches no page for them.
/// Blocks.
fn summary(disk: &Disk) -> Result<Result<::mcap::Summary, Unindexed>, FileError> {
    let len = disk.len();
    let Some(footer_at) = len
        .checked_sub(FOOTER_AND_MAGIC)
        .filter(|&at| at >= len_of(MAGIC))
    else {
        return Ok(Err(Unindexed::CutOff));
    };
    let footer = disk.read_exactly(footer_at, FOOTER_AND_MAGIC)?;
    let (head, magic) = footer.split_at(footer.len() - MAGIC.len());
    if magic != MAGIC {
        return Ok(Err(Unindexed::CutOff));
    }
    if head[0] != op::FOOTER {
        return Ok(Err(Unindexed::BadIndex(
            "the file does not end with a footer".into(),
        )));
    }
    let summary_start = u64_at(head, 9);
    if summary_start == 0 {
        return Ok(Err(Unindexed::NoIndex));
    }
    if !(len_of(MAGIC)..=footer_at).contains(&summary_start) {
        return Ok(Err(Unindexed::BadIndex(format!(
            "the footer puts the summary at byte {summary_start}, outside the file"
        ))));
    }
    let tail = disk.read_exactly(summary_start, len - summary_start)?;
    let mut reader =
        SummaryReader::new_with_options(SummaryReaderOptions::default().with_file_size(len));
    let mut pos = 0;
    while let Some(event) = reader.next_event() {
        match event {
            Ok(SummaryReadEvent::SeekRequest(to)) => {
                pos = seek(pos, len, to);
                reader.notify_seeked(pos);
            }
            Ok(SummaryReadEvent::ReadRequest(want)) => {
                // Everything it asks for is in the tail already read: the footer and the
                // summary before it.
                let from = usize::try_from(pos.saturating_sub(summary_start)).unwrap_or(usize::MAX);
                let available = tail.get(from..).unwrap_or_default();
                let n = want.min(available.len());
                reader.insert(n).copy_from_slice(&available[..n]);
                reader.notify_read(n);
                pos += len_of(&available[..n]);
            }
            // It does no reading of its own, so this is what it made of the bytes.
            Err(error) => return Ok(Err(Unindexed::BadIndex(error.to_string()))),
        }
    }
    // It has no summary to give only when the footer says there is none, as checked.
    let summary = reader.finish().unwrap_or_default();
    if summary.chunk_indexes.is_empty()
        && summary
            .stats
            .as_ref()
            .is_none_or(|stats| stats.message_count > 0)
    {
        return Ok(Err(Unindexed::NoIndex));
    }
    if let Some(stats) = &summary.stats
        && u64::from(stats.chunk_count) != len_of(&summary.chunk_indexes)
    {
        return Ok(Err(Unindexed::BadIndex(format!(
            "it indexes {} of the {} chunks it counts",
            summary.chunk_indexes.len(),
            stats.chunk_count
        ))));
    }
    Ok(Ok(summary))
}

/// The index and summary of a file whose summary was read, or why the summary cannot be
/// used after all.
fn indexed(disk: &Disk, summary: &::mcap::Summary) -> Result<Opened, Unindexed> {
    let mut schemas: HashMap<u16, Arc<Schema>> = HashMap::new();
    let mut channels = BTreeMap::new();
    let mut ids: Vec<_> = summary.channels.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        let channel = &summary.channels[&id];
        let schema = channel.schema.as_ref().map(|schema| {
            schemas
                .entry(schema.id)
                .or_insert_with(|| {
                    Arc::new(Schema {
                        name: schema.name.clone(),
                        encoding: schema.encoding.clone(),
                        data: Bytes::copy_from_slice(&schema.data),
                    })
                })
                .clone()
        });
        channels.insert(
            Key::from(id),
            Arc::new(Channel {
                topic: channel.topic.clone(),
                message_encoding: channel.message_encoding.clone(),
                schema,
                metadata: channel.metadata.clone(),
            }),
        );
    }

    let mut blocks = Vec::with_capacity(summary.chunk_indexes.len());
    let mut times = BTreeMap::new();
    for chunk in &summary.chunk_indexes {
        // A chunk's message indexes follow it, one record per channel, together; each
        // lists when every message of its channel in the chunk was logged.
        if let Some(&first) = chunk.message_index_offsets.values().min()
            && first
                .checked_add(chunk.message_index_length)
                .is_some_and(|end| end <= disk.len())
        {
            times.insert(
                chunk.chunk_start_offset,
                (first, chunk.message_index_length),
            );
        }
        let offset = chunk
            .chunk_start_offset
            .checked_add(RECORD_HEAD + CHUNK_HEADER + len_of(chunk.compression.as_bytes()) + 8)
            .filter(|offset| {
                offset
                    .checked_add(chunk.compressed_size)
                    .is_some_and(|end| end <= disk.len())
            })
            .ok_or_else(|| {
                Unindexed::BadIndex(format!(
                    "it puts a chunk at byte {}, which does not fit in the file",
                    chunk.chunk_start_offset
                ))
            })?;
        blocks.push(Block {
            stored: Stored::At {
                offset,
                len: chunk.compressed_size,
                plain: chunk.uncompressed_size,
                compression: Compression::mcap(&chunk.compression),
            },
            order: chunk.chunk_start_offset,
            start: chunk.message_start_time,
            end: chunk.message_end_time,
            // Without message indexes, the chunk index cannot say which channels a
            // chunk holds.
            channels: (!chunk.message_index_offsets.is_empty()).then(|| {
                chunk
                    .message_index_offsets
                    .keys()
                    .map(|&id| Key::from(id))
                    .collect()
            }),
        });
    }

    let metadata = summary
        .metadata_indexes
        .iter()
        .filter(|at| {
            at.offset
                .checked_add(at.length)
                .is_some_and(|end| end <= disk.len())
        })
        .map(|at| Meta::At {
            offset: at.offset,
            len: at.length,
        })
        .collect();
    let stats = summary.stats.as_ref();
    let time = match stats {
        Some(stats) => {
            (stats.message_count > 0).then_some(stats.message_start_time..=stats.message_end_time)
        }
        None => {
            let start = blocks.iter().map(|b| b.start).min();
            let end = blocks.iter().map(|b| b.end).max();
            start.zip(end).map(|(start, end)| start..=end)
        }
    };
    let summary = Summary {
        channels: channels
            .iter()
            .map(|(&key, channel)| ChannelSummary {
                channel: channel.clone(),
                message_count: stats.map(|stats| {
                    u16::try_from(key)
                        .ok()
                        .and_then(|id| stats.channel_message_counts.get(&id))
                        .copied()
                        .unwrap_or(0)
                }),
                unreadable: None,
            })
            .collect(),
        time,
        message_count: stats.map(|stats| stats.message_count),
        read_through: Vec::new(),
    };
    Ok(Opened {
        index: Index {
            channels,
            blocks,
            times,
            metadata,
        },
        summary,
    })
}

/// Reads the whole file in order and indexes what it holds, as far as it holds whole
/// records. Decompresses every chunk once. Blocks.
fn through(disk: &Disk, why: Unindexed, started: Instant) -> Result<Opened, FileError> {
    let mut through = disk.through(len_of(MAGIC))?;
    let mut tally = Tally::default();
    let mut schemas = HashMap::new();
    let mut run: Option<Run> = None;
    let unread = loop {
        let at = through.pos();
        let Some(head) = through.take(RECORD_HEAD)? else {
            break through.left();
        };
        let opcode = head[0];
        let len = u64_at(&head, 1);
        let Some(body) = through.take(len)? else {
            break RECORD_HEAD + through.left();
        };
        let end = through.pos();
        match opcode {
            op::MESSAGE => {
                let (key, log_time, _) = message_header(&body)
                    .ok_or_else(|| disk.damaged(at, "a message too short to hold its header"))?;
                tally.message(key, log_time);
                match &mut run {
                    Some(current) if end - current.offset <= LOOSE_RUN => {
                        current.add(end, key, log_time);
                    }
                    _ => {
                        close(&mut run, &mut tally);
                        run = Some(Run::new(at, end, key, log_time));
                    }
                }
            }
            op::SCHEMA | op::CHANNEL => {
                describe(&mut schemas, &mut tally.index, opcode, &body)
                    .map_err(|what| disk.damaged(at, what))?;
                // Between messages outside chunks, these become part of the run when a
                // message follows, and the reader skips over them.
            }
            op::CHUNK => {
                close(&mut run, &mut tally);
                chunk(disk, &mut schemas, &mut tally, at, &body)?;
            }
            op::METADATA => {
                close(&mut run, &mut tally);
                tally.index.metadata.push(Meta::Held(
                    metadata(&body).map_err(|what| disk.damaged(at, what))?,
                ));
            }
            // What follows is the summary, which repeats what has been read.
            op::DATA_END | op::FOOTER => break 0,
            _ => close(&mut run, &mut tally),
        }
    };
    close(&mut run, &mut tally);
    let read_through = ReadThrough {
        path: disk.path().to_owned(),
        why,
        took: started.elapsed(),
        bytes: disk.len() - unread,
        unread,
    };
    Ok(tally.opened(Some(read_through)))
}

/// A run of messages outside chunks, read as one block.
struct Run {
    offset: u64,
    end: u64,
    start: u64,
    last: u64,
    keys: BTreeSet<Key>,
}

impl Run {
    fn new(offset: u64, end: u64, key: Key, log_time: u64) -> Self {
        Self {
            offset,
            end,
            start: log_time,
            last: log_time,
            keys: BTreeSet::from([key]),
        }
    }

    fn add(&mut self, end: u64, key: Key, log_time: u64) {
        self.end = end;
        self.start = self.start.min(log_time);
        self.last = self.last.max(log_time);
        self.keys.insert(key);
    }
}

/// Ends the run of messages outside chunks, if there is one, as a block.
fn close(run: &mut Option<Run>, tally: &mut Tally) {
    if let Some(run) = run.take() {
        let len = run.end - run.offset;
        tally.index.blocks.push(Block {
            stored: Stored::At {
                offset: run.offset,
                len,
                plain: len,
                compression: Compression::None,
            },
            order: run.offset,
            start: run.start,
            end: run.last,
            channels: Some(run.keys),
        });
    }
}

/// Decompresses the chunk record at `at`, whose body is `body`, and indexes it.
fn chunk(
    disk: &Disk,
    schemas: &mut HashMap<u16, Arc<Schema>>,
    tally: &mut Tally,
    at: u64,
    body: &[u8],
) -> Result<(), FileError> {
    let Ok(Record::Chunk { header, data }) = ::mcap::parse_record(op::CHUNK, body) else {
        return Err(disk.damaged(at, "a chunk whose header cannot be read"));
    };
    let compression = Compression::mcap(&header.compression);
    let plain = decompress(&compression, data.to_vec(), header.uncompressed_size)
        .map(Bytes::from)
        .map_err(|e| undone(disk, at, e))?;
    let mut keys = BTreeSet::new();
    let mut times: Option<(u64, u64)> = None;
    records(&plain, |opcode, inner, record| {
        match opcode {
            op::MESSAGE => {
                let (key, log_time, _) = message_header(record).ok_or_else(|| Damage {
                    at: inner,
                    what: "a message too short to hold its header".into(),
                })?;
                tally.message(key, log_time);
                keys.insert(key);
                times = Some(times.map_or((log_time, log_time), |(start, end)| {
                    (start.min(log_time), end.max(log_time))
                }));
            }
            op::SCHEMA | op::CHANNEL => describe(schemas, &mut tally.index, opcode, record)
                .map_err(|what| Damage { at: inner, what })?,
            _ => {}
        }
        Ok(())
    })
    .map_err(|damage| {
        disk.damaged(
            at,
            format!(
                "{}, {} bytes into the chunk that starts here",
                damage.what, damage.at
            ),
        )
    })?;
    if let Some((start, end)) = times {
        tally.index.blocks.push(Block {
            stored: Stored::At {
                offset: at + RECORD_HEAD + CHUNK_HEADER + len_of(header.compression.as_bytes()) + 8,
                len: header.compressed_size,
                plain: header.uncompressed_size,
                compression,
            },
            order: at,
            start,
            end,
            channels: Some(keys),
        });
    }
    Ok(())
}

/// Takes in a schema or channel record. A channel's schema must come before it, as MCAP
/// requires. The first of records repeated with the same id is kept.
/// A metadata record's body.
fn metadata(body: &[u8]) -> Result<Metadata, String> {
    match ::mcap::parse_record(op::METADATA, body).map_err(|e| e.to_string())? {
        Record::Metadata(record) => Ok(Metadata {
            name: record.name,
            metadata: record.metadata,
        }),
        _ => Err("a metadata record that is not one".into()),
    }
}

/// The metadata record of `len` bytes at `offset`, its opcode and length included. Blocks.
pub(crate) fn metadata_at(disk: &Disk, offset: u64, len: u64) -> Result<Metadata, FileError> {
    let bytes = disk.read(offset, len)?;
    match bytes.split_first() {
        Some((&op::METADATA, rest)) if rest.len() >= 8 => {
            metadata(&rest[8..]).map_err(|what| disk.damaged(offset, what))
        }
        _ => Err(disk.damaged(
            offset,
            "the summary points at a metadata record that is not there",
        )),
    }
}

fn describe(
    schemas: &mut HashMap<u16, Arc<Schema>>,
    index: &mut Index,
    opcode: u8,
    body: &[u8],
) -> Result<(), String> {
    match ::mcap::parse_record(opcode, body).map_err(|e| e.to_string())? {
        Record::Schema { header, data } => {
            schemas.entry(header.id).or_insert_with(|| {
                Arc::new(Schema {
                    name: header.name,
                    encoding: header.encoding,
                    data: Bytes::copy_from_slice(&data),
                })
            });
        }
        Record::Channel(channel) => {
            let schema = match channel.schema_id {
                0 => None,
                id => Some(schemas.get(&id).cloned().ok_or_else(|| {
                    format!(
                        "channel {} names schema {id}, which does not come before it",
                        channel.id
                    )
                })?),
            };
            index
                .channels
                .entry(Key::from(channel.id))
                .or_insert_with(|| {
                    Arc::new(Channel {
                        topic: channel.topic,
                        message_encoding: channel.message_encoding,
                        schema,
                        metadata: channel.metadata,
                    })
                });
        }
        _ => {}
    }
    Ok(())
}

/// Calls `each` with the channel and log time of every entry in a chunk's message index
/// records, `bytes`, which lie one after another after the chunk.
pub(crate) fn index_times(bytes: &[u8], mut each: impl FnMut(Key, u64)) -> Result<(), Damage> {
    records(bytes, |opcode, at, body| {
        if opcode != op::MESSAGE_INDEX {
            return Err(Damage {
                at,
                what: format!("a record of opcode {opcode:#04x} among the message indexes"),
            });
        }
        let list = body
            .split_first_chunk::<2>()
            .and_then(|(channel, rest)| {
                let (len, rest) = rest.split_first_chunk::<4>()?;
                let len = usize::try_from(u32::from_le_bytes(*len)).ok()?;
                Some((u16::from_le_bytes(*channel), rest.get(..len)?))
            })
            .ok_or_else(|| Damage {
                at,
                what: "a message index's entries run past its record".into(),
            })?;
        let (channel, entries) = list;
        // Each entry is a log time and where its message is in the chunk.
        for entry in entries.as_chunks::<16>().0 {
            each(Key::from(channel), u64_at(entry, 0));
        }
        Ok(())
    })
}

/// Calls `each` with every message in a block of MCAP records, in the order stored.
pub(crate) fn walk(plain: &Bytes, mut each: impl FnMut(Raw)) -> Result<(), Damage> {
    records(plain, |opcode, at, body| {
        if opcode == op::MESSAGE {
            let (key, log_time, publish_time) = message_header(body).ok_or_else(|| Damage {
                at,
                what: "a message too short to hold its header".into(),
            })?;
            let start = at + RECORD_HEAD as usize + MESSAGE_HEADER;
            each(Raw {
                key,
                log_time,
                publish_time,
                data: plain.slice(start..start + body.len() - MESSAGE_HEADER),
            });
        }
        Ok(())
    })
}

/// Calls `each` with every record in `bytes`: its opcode, where it starts, and its body.
fn records(
    bytes: &[u8],
    mut each: impl FnMut(u8, usize, &[u8]) -> Result<(), Damage>,
) -> Result<(), Damage> {
    let mut at = 0;
    while let Some((&opcode, rest)) = bytes[at..].split_first() {
        let Some((len, rest)) = rest.split_first_chunk::<8>() else {
            return Err(Damage {
                at,
                what: "a record stops part way".into(),
            });
        };
        let body = usize::try_from(u64::from_le_bytes(*len))
            .ok()
            .and_then(|len| rest.get(..len))
            .ok_or_else(|| Damage {
                at,
                what: "a record runs past the end of its block".into(),
            })?;
        each(opcode, at, body)?;
        at += RECORD_HEAD as usize + body.len();
    }
    Ok(())
}

/// Where a seek the summary reader asks for lands, in a file of `len` bytes read up to
/// `pos`.
fn seek(pos: u64, len: u64, to: SeekFrom) -> u64 {
    match to {
        SeekFrom::Start(at) => at,
        SeekFrom::End(back) => len.saturating_add_signed(back),
        SeekFrom::Current(step) => pos.saturating_add_signed(step),
    }
}

/// A message record's channel, log time and publish time, or `None` when it is too short
/// to hold them.
fn message_header(body: &[u8]) -> Option<(Key, u64, u64)> {
    let header = body.get(..MESSAGE_HEADER)?;
    let channel = u16::from_le_bytes([header[0], header[1]]);
    Some((Key::from(channel), u64_at(header, 6), u64_at(header, 14)))
}

/// The little-endian `u64` at `at` in `bytes`, which the caller has made long enough.
fn u64_at(bytes: &[u8], at: usize) -> u64 {
    bytes
        .get(at..at + 8)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u64::from_le_bytes)
}

fn len_of<T>(items: &[T]) -> u64 {
    u64::try_from(items.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(opcode: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![opcode];
        out.extend((body.len() as u64).to_le_bytes());
        out.extend(body);
        out
    }

    fn message(channel: u16, log_time: u64, publish_time: u64, data: &[u8]) -> Vec<u8> {
        let mut body = channel.to_le_bytes().to_vec();
        body.extend(7u32.to_le_bytes());
        body.extend(log_time.to_le_bytes());
        body.extend(publish_time.to_le_bytes());
        body.extend(data);
        record(op::MESSAGE, &body)
    }

    fn walked(bytes: Vec<u8>) -> Result<Vec<Raw>, Damage> {
        let mut found = Vec::new();
        walk(&Bytes::from(bytes), |raw| found.push(raw))?;
        Ok(found)
    }

    #[test]
    fn a_seek_should_land_from_the_start_the_end_or_where_it_is() {
        assert_eq!(
            [
                seek(10, 100, SeekFrom::Start(3)),
                seek(10, 100, SeekFrom::End(-37)),
                seek(10, 100, SeekFrom::Current(5)),
                seek(10, 100, SeekFrom::Current(-50)),
            ],
            [3, 63, 15, 0]
        );
    }

    #[test]
    fn walk_should_find_each_message_with_its_times_and_bytes() {
        let mut bytes = message(3, 10, 11, b"abc");
        bytes.extend(message(4, 20, 21, b""));

        assert_eq!(
            walked(bytes).expect("walked"),
            [
                Raw {
                    key: 3,
                    log_time: 10,
                    publish_time: 11,
                    data: Bytes::from_static(b"abc")
                },
                Raw {
                    key: 4,
                    log_time: 20,
                    publish_time: 21,
                    data: Bytes::new()
                }
            ]
        );
    }

    #[test]
    fn walk_should_pass_over_records_that_are_not_messages() {
        let mut bytes = record(op::METADATA, b"whatever");
        bytes.extend(message(3, 10, 11, b"x"));

        assert_eq!(walked(bytes).expect("walked").len(), 1);
    }

    #[test]
    fn walk_should_refuse_a_message_too_short_for_its_header() {
        let bytes = record(op::MESSAGE, &[0; MESSAGE_HEADER - 1]);

        assert_eq!(walked(bytes).expect_err("too short").at, 0);
    }

    #[test]
    fn walk_should_refuse_a_record_whose_length_runs_past_the_block() {
        let mut bytes = message(3, 10, 11, b"abc");
        bytes.pop();

        assert!(walked(bytes).is_err());
    }

    #[test]
    fn walk_should_refuse_a_record_that_stops_in_its_length() {
        let mut bytes = message(3, 10, 11, b"abc");
        bytes.extend([op::MESSAGE, 1, 0]);

        let damage = walked(bytes).expect_err("stops part way");

        assert_eq!(damage.what, "a record stops part way");
    }
}
