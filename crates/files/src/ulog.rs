//! PX4 ULog files, by a reader of our own. The format is at
//! <https://docs.px4.io/main/en/dev_log/ulog_file_format.html>.
//!
//! A ULog file is a header and then messages, each its size, its kind and its bytes:
//! formats (`F`) that say how a topic's samples are laid out; subscriptions (`A`) that
//! number a format's instance; samples (`D`) on a subscription, each a packed
//! little-endian struct that starts with its time in microseconds; strings logged (`L`,
//! `C`); and parameters, information and markers, which are not read here. Data may be
//! appended after a log that stopped part way, at offsets its flags give. The file has no
//! index, so it is read through once when it is opened, and each run of about [`RUN`]
//! bytes of messages becomes a block.
//!
//! A sample is laid out as ROS 1 serializes a message of fixed-size fields, so each
//! format becomes a `ros1msg` definition (`px4/vehicle_attitude`, with the formats it holds
//! after it) and samples come back as `ros1` messages, slices of the file, which
//! `disrupt-decode` reads unchanged. Where the two differ they are made to agree: a
//! format's `char` fields are text, which ROS 1 writes with its length first, so the
//! samples of a format with any are rewritten, each text cut at its first NUL, and they
//! read as strings, as in Foxglove; and padding at the end of a sample may be left out
//! of the file, so the definition leaves it out too. Padding elsewhere stays, as fields
//! named `_padding0`, as pyulog shows it.
//!
//! Topics are named by their format, as Foxglove names them; instances after the first,
//! such as a second IMU's `sensor_accel`, add their number after an underscore
//! (`sensor_accel_1`), as pyulog's `ulog2csv` names them, where Foxglove puts every
//! instance on one topic. Times are the samples' own, microseconds since the autopilot
//! started, as Foxglove takes them. Strings logged come back on the topic `Log` as
//! `rosgraph_msgs/Log`, as in Foxglove.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use bytes::Bytes;

use crate::compression::Compression;
use crate::disk::Disk;
use crate::index::{Block, Key, Stored, Tally};
use crate::read::{Damage, Raw};
use crate::recording::Opened;
use crate::{Channel, FileError, ReadThrough, Schema, Unindexed, Unreadable};

/// What every ULog file starts with, before its version.
pub(crate) const MAGIC: &[u8] = b"ULog\x01\x12\x35";
/// The magic, the version and the time logging started.
const HEADER: u64 = 16;
/// A message's size and kind, before its bytes.
const MESSAGE_HEAD: u64 = 3;
/// About how many bytes of messages each block covers.
pub(crate) const RUN: u64 = 4 << 20;
/// The file is read through in steps of about this many bytes.
const WINDOW: u64 = 8 << 20;
/// The channel strings logged come on: past every subscription's number, which is 16 bits.
pub(crate) const LOG_KEY: Key = 1 << 16;
const LOG_TOPIC: &str = "Log";
const LOG_TYPE: &str = "rosgraph_msgs/Log";
/// `rosgraph_msgs/Log` with its dependency, as ROS 1 Noetic's `genpy` writes it.
const LOG_DEFINITION: &str = include_str!("rosgraph_log.msg");
/// The package ROS names give a format.
const PACKAGE: &str = "px4";
const SEPARATOR: &str =
    "================================================================================";
/// The one incompatible flag known: data was appended at the offsets given.
const DATA_APPENDED: u8 = 1;
/// A sample is one message, whose size is 16 bits; a format larger than this cannot be
/// one, and laying one out goes no further.
const MOST_SAMPLE: u64 = u16::MAX as u64;
/// How deep formats may hold one another before they are taken to hold themselves.
const MOST_NESTING: usize = 32;

/// The kinds of message, by the letter each is marked with.
mod kind {
    pub(super) const FLAG_BITS: u8 = b'B';
    pub(super) const FORMAT: u8 = b'F';
    pub(super) const ADD_LOGGED: u8 = b'A';
    pub(super) const DATA: u8 = b'D';
    pub(super) const LOGGING: u8 = b'L';
    pub(super) const LOGGING_TAGGED: u8 = b'C';
}

/// A field's type, when it is a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Primitive {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Bool,
}

impl Primitive {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "int8_t" => Self::I8,
            "uint8_t" => Self::U8,
            "int16_t" => Self::I16,
            "uint16_t" => Self::U16,
            "int32_t" => Self::I32,
            "uint32_t" => Self::U32,
            "int64_t" => Self::I64,
            "uint64_t" => Self::U64,
            "float" => Self::F32,
            "double" => Self::F64,
            "bool" => Self::Bool,
            _ => return None,
        })
    }

    fn size(self) -> u64 {
        match self {
            Self::I8 | Self::U8 | Self::Bool => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
        }
    }

    /// Its name in a ROS message definition.
    fn ros(self) -> &'static str {
        match self {
            Self::I8 => "int8",
            Self::U8 => "uint8",
            Self::I16 => "int16",
            Self::U16 => "uint16",
            Self::I32 => "int32",
            Self::U32 => "uint32",
            Self::I64 => "int64",
            Self::U64 => "uint64",
            Self::F32 => "float32",
            Self::F64 => "float64",
            Self::Bool => "bool",
        }
    }
}

/// A field's type.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Type {
    Primitive(Primitive),
    /// Text, one byte a character.
    Char,
    /// Another format, by its name.
    Nested(String),
}

/// A field of a format.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Field {
    ty: Type,
    /// How many, when it is an array.
    count: Option<u64>,
    name: String,
}

impl Field {
    fn is_padding(&self) -> bool {
        self.name.starts_with("_padding")
    }
}

/// A format's fields, in order.
type Format = Vec<Field>;

/// Reads a format message: `name:type field;type[N] field;...`.
fn parse_format(text: &str) -> Result<(String, Format), String> {
    let (name, fields) = text
        .split_once(':')
        .ok_or_else(|| format!("a format without a name: `{text}`"))?;
    let fields = fields
        .split(';')
        .filter(|field| !field.trim().is_empty())
        .map(|field| {
            let (ty, field_name) = field
                .trim()
                .split_once(' ')
                .ok_or_else(|| format!("a field of `{name}` without a type: `{field}`"))?;
            let (ty, count) = match ty.split_once('[') {
                Some((ty, count)) => {
                    let count = count
                        .strip_suffix(']')
                        .and_then(|count| count.parse().ok())
                        .ok_or_else(|| {
                            format!("a field of `{name}` with a bad count: `{field}`")
                        })?;
                    (ty, Some(count))
                }
                None => (ty, None),
            };
            let ty = match (ty, Primitive::parse(ty)) {
                (_, Some(primitive)) => Type::Primitive(primitive),
                ("char", None) => Type::Char,
                (nested, None) => Type::Nested(nested.to_owned()),
            };
            Ok(Field {
                ty,
                count,
                name: field_name.trim().to_owned(),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok((name.to_owned(), fields))
}

/// A format's fields as a sample holds them: padding at its end may be left out, so it
/// is not read.
fn without_end_padding(format: &[Field]) -> &[Field] {
    let kept = format
        .iter()
        .rposition(|field| !field.is_padding())
        .map_or(0, |last| last + 1);
    &format[..kept]
}

/// A stretch of a sample: bytes kept as they are, or text of so many bytes, rewritten as
/// ROS writes a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Segment {
    Copy(u64),
    Text(u64),
}

/// How the samples of one subscription are read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Layout {
    /// The stretches of a sample when its format holds text, so it must be rewritten;
    /// `None` when its bytes are already what ROS 1 would write, or when its format
    /// cannot be laid out and they come back as they are.
    text: Option<Vec<Segment>>,
}

/// How the samples of each subscription are read, by its number. A subscription whose
/// format does not start with its time is not here, and its samples are not read.
#[derive(Debug, Default)]
pub(crate) struct Layouts {
    by_key: HashMap<Key, Layout>,
}

/// The stretches of a sample of format `name`, at the top of a sample when `top`.
fn segments(
    formats: &HashMap<String, Format>,
    name: &str,
    top: bool,
    depth: usize,
) -> Result<Vec<Segment>, String> {
    if depth > MOST_NESTING {
        return Err(format!("`{name}` nests too deep, or within itself"));
    }
    let format = formats
        .get(name)
        .ok_or_else(|| format!("no format `{name}` is given"))?;
    let fields = if top {
        without_end_padding(format)
    } else {
        format
    };
    let mut out: Vec<Segment> = Vec::new();
    let mut size = 0u64;
    let mut push = |segment: Segment, out: &mut Vec<Segment>| -> Result<(), String> {
        let (Segment::Copy(n) | Segment::Text(n)) = segment;
        size = size.saturating_add(n);
        if size > MOST_SAMPLE || out.len() as u64 > MOST_SAMPLE {
            return Err(format!("`{name}` is larger than a sample can be"));
        }
        match (out.last_mut(), segment) {
            (Some(Segment::Copy(last)), Segment::Copy(n)) => *last += n,
            (_, Segment::Copy(0)) => {}
            _ => out.push(segment),
        }
        Ok(())
    };
    for field in fields {
        let count = field.count.unwrap_or(1);
        match &field.ty {
            Type::Primitive(primitive) => {
                push(
                    Segment::Copy(primitive.size().saturating_mul(count)),
                    &mut out,
                )?;
            }
            Type::Char => push(Segment::Text(count), &mut out)?,
            Type::Nested(nested) => {
                let inner = segments(formats, nested, false, depth + 1)?;
                if inner.is_empty() {
                    continue;
                }
                for _ in 0..count {
                    for &segment in &inner {
                        push(segment, &mut out)?;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The `ros1msg` definition of format `name`: its fields, then each format it holds,
/// after a separator and its name.
fn definition(formats: &HashMap<String, Format>, name: &str) -> Result<String, String> {
    let mut text = String::new();
    let mut queue = vec![name.to_owned()];
    let mut seen = BTreeSet::from([name.to_owned()]);
    let mut i = 0;
    while let Some(current) = queue.get(i).cloned() {
        let format = formats
            .get(&current)
            .ok_or_else(|| format!("no format `{current}` is given"))?;
        let fields = if i == 0 {
            without_end_padding(format)
        } else {
            text.push_str(&format!("\n{SEPARATOR}\nMSG: {PACKAGE}/{current}\n"));
            format
        };
        for field in fields {
            let array = field.count.map(|n| format!("[{n}]")).unwrap_or_default();
            let ty = match &field.ty {
                Type::Primitive(primitive) => format!("{}{array}", primitive.ros()),
                Type::Char => "string".to_owned(),
                Type::Nested(nested) => {
                    if seen.insert(nested.clone()) {
                        queue.push(nested.clone());
                    }
                    format!("{PACKAGE}/{nested}{array}")
                }
            };
            text.push_str(&format!("{ty} {}\n", field.name));
        }
        i += 1;
    }
    Ok(text)
}

/// Whether a format starts with its time, as every sample must to be placed.
fn starts_with_time(format: &[Field]) -> bool {
    format.first().is_some_and(|field| {
        field.ty == Type::Primitive(Primitive::U64)
            && field.count.is_none()
            && field.name == "timestamp"
    })
}

/// A sample's time, in nanoseconds, from the microseconds it starts with, or `None` when
/// it is too short to hold them.
fn sample_time(data: &[u8]) -> Option<u64> {
    let micros = data.get(..8)?;
    let mut bytes = [0; 8];
    bytes.copy_from_slice(micros);
    Some(u64::from_le_bytes(bytes).saturating_mul(1_000))
}

/// A sample rewritten as ROS 1 writes it, or `None` when it is shorter than its format.
fn rewrite(segments: &[Segment], data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len() + 4 * segments.len());
    let mut at = 0usize;
    for segment in segments {
        let (Segment::Copy(n) | Segment::Text(n)) = *segment;
        let n = usize::try_from(n).ok()?;
        let bytes = data.get(at..at.checked_add(n)?)?;
        match segment {
            Segment::Copy(_) => out.extend_from_slice(bytes),
            Segment::Text(_) => {
                let text = bytes.split(|&b| b == 0).next().unwrap_or_default();
                out.extend((text.len() as u32).to_le_bytes());
                out.extend_from_slice(text);
            }
        }
        at += n;
    }
    Some(out)
}

/// A string logged: its level, when, in nanoseconds, and its text, or `None` when the
/// message is too short to hold them.
fn logged(kind: u8, body: &[u8]) -> Option<(u8, u64, &[u8])> {
    let (&level, rest) = body.split_first()?;
    let rest = if kind == kind::LOGGING_TAGGED {
        rest.get(2..)?
    } else {
        rest
    };
    let time = sample_time(rest)?;
    Some((level, time, &rest[8..]))
}

/// A ULog level, a digit as the Linux kernel writes it ('0' for an emergency to '7' for
/// debugging), as `rosgraph_msgs/Log` gives it, as Foxglove maps it.
fn rosout_level(level: u8) -> u8 {
    match level.wrapping_sub(b'0') {
        0..=2 => 16,
        3 => 8,
        4 => 4,
        5 | 6 => 2,
        _ => 1,
    }
}

/// A string logged, as ROS 1 writes a `rosgraph_msgs/Log` of it: stamped with its time,
/// its level mapped, its text as the message, and nothing else.
fn log_message(level: u8, time: u64, text: &[u8]) -> Vec<u8> {
    let string = |out: &mut Vec<u8>, text: &[u8]| {
        out.extend((text.len() as u32).to_le_bytes());
        out.extend_from_slice(text);
    };
    let mut out = Vec::with_capacity(40 + text.len());
    out.extend(0u32.to_le_bytes());
    out.extend(
        u32::try_from(time / 1_000_000_000)
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend(((time % 1_000_000_000) as u32).to_le_bytes());
    string(&mut out, b"");
    out.push(rosout_level(level));
    string(&mut out, b"");
    string(&mut out, text);
    string(&mut out, b"");
    string(&mut out, b"");
    out.extend(0u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out
}

/// Calls `each` with every sample and string logged in a run of messages, in order.
pub(crate) fn walk(
    layouts: &Layouts,
    plain: &Bytes,
    mut each: impl FnMut(Raw),
) -> Result<(), Damage> {
    let mut at = 0;
    while at < plain.len() {
        let head = plain.get(at..at + 3).ok_or_else(|| Damage {
            at,
            what: "a message stops part way".into(),
        })?;
        let size = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let start = at + 3;
        let body = plain.get(start..start + size).ok_or_else(|| Damage {
            at,
            what: "a message runs past the end of its block".into(),
        })?;
        match head[2] {
            kind::DATA => {
                if let Some((key, data)) = sample(body)
                    && let Some(layout) = layouts.by_key.get(&key)
                    && let Some(time) = sample_time(data)
                {
                    let data = match &layout.text {
                        None => plain.slice(start + 2..start + size),
                        Some(segments) => {
                            Bytes::from(rewrite(segments, data).ok_or_else(|| Damage {
                                at,
                                what: "a sample shorter than its format".into(),
                            })?)
                        }
                    };
                    each(Raw {
                        key,
                        log_time: time,
                        publish_time: time,
                        data,
                    });
                }
            }
            kind @ (kind::LOGGING | kind::LOGGING_TAGGED) => {
                if let Some((level, time, text)) = logged(kind, body) {
                    each(Raw {
                        key: LOG_KEY,
                        log_time: time,
                        publish_time: time,
                        data: Bytes::from(log_message(level, time, text)),
                    });
                }
            }
            _ => {}
        }
        at = start + size;
    }
    Ok(())
}

/// A sample's subscription and bytes, or `None` when it is too short to name one.
fn sample(body: &[u8]) -> Option<(Key, &[u8])> {
    let (id, data) = body.split_first_chunk::<2>()?;
    Some((Key::from(u16::from_le_bytes(*id)), data))
}

/// A message read through: where it starts and ends in the file, its kind and its bytes.
struct Found<'w> {
    at: u64,
    stop: u64,
    kind: u8,
    body: &'w [u8],
}

/// Reads a file in order, in windows of [`WINDOW`] bytes, a message at a time.
struct Cursor<'a> {
    disk: &'a Disk,
    window: Vec<u8>,
    /// Where in the file the window starts.
    window_at: u64,
    pos: u64,
}

impl<'a> Cursor<'a> {
    fn new(disk: &'a Disk) -> Self {
        Self {
            disk,
            window: Vec::new(),
            window_at: 0,
            pos: 0,
        }
    }

    /// The `len` bytes at `at`, reading a new window from `at` if they are not in this
    /// one, or `None` when the file stops before `end` holds them all. Blocks.
    fn bytes(&mut self, at: u64, len: u64, end: u64) -> Result<Option<&[u8]>, FileError> {
        if at.checked_add(len).is_none_or(|stop| stop > end) {
            return Ok(None);
        }
        let in_window =
            at >= self.window_at && at + len <= self.window_at + self.window.len() as u64;
        if !in_window {
            let want = len.max(WINDOW).min(end - at);
            self.window = self.disk.read(at, want)?;
            self.window_at = at;
        }
        let from = (at - self.window_at) as usize;
        Ok(self.window.get(from..from + len as usize))
    }

    /// The message at the cursor, if one is whole before `end`: where it starts, where
    /// it ends, its kind and its bytes. Moves past it. Blocks.
    fn next(&mut self, end: u64) -> Result<Option<Found<'_>>, FileError> {
        let at = self.pos;
        let Some(head) = self.bytes(at, MESSAGE_HEAD, end)? else {
            return Ok(None);
        };
        let (size, kind) = (u64::from(u16::from_le_bytes([head[0], head[1]])), head[2]);
        let stop = at + MESSAGE_HEAD + size;
        if self.bytes(at + MESSAGE_HEAD, size, end)?.is_none() {
            return Ok(None);
        }
        self.pos = stop;
        let from = (at + MESSAGE_HEAD - self.window_at) as usize;
        Ok(Some(Found {
            at,
            stop,
            kind,
            body: &self.window[from..from + size as usize],
        }))
    }
}

/// A run of messages being gathered into a block.
struct Run {
    offset: u64,
    end: u64,
    start: u64,
    last: u64,
    keys: BTreeSet<Key>,
}

impl Run {
    fn close(self, tally: &mut Tally) {
        let len = self.end - self.offset;
        tally.index.blocks.push(Block {
            stored: Stored::At {
                offset: self.offset,
                len,
                plain: len,
                compression: Compression::None,
            },
            order: self.offset,
            start: self.start,
            end: self.last,
            channels: Some(self.keys),
        });
    }
}

/// What reading the file through gathers.
#[derive(Default)]
struct Scan {
    tally: Tally,
    formats: HashMap<String, Format>,
    layouts: Layouts,
    unreadable: BTreeMap<Key, Unreadable>,
    schemas: HashMap<String, Arc<Schema>>,
    run: Option<Run>,
}

impl Scan {
    /// Takes in the message at `at`, which ends at `end`.
    fn message(
        &mut self,
        disk: &Disk,
        at: u64,
        end: u64,
        kind: u8,
        body: &[u8],
    ) -> Result<(), FileError> {
        match kind {
            kind::FORMAT => {
                let text = String::from_utf8_lossy(body);
                let (name, format) = parse_format(&text).map_err(|what| disk.damaged(at, what))?;
                // pyulog keeps the last of formats with one name, and so does this.
                self.formats.insert(name, format);
            }
            kind::ADD_LOGGED => self.subscribe(body),
            kind::DATA => {
                if let Some((key, data)) = sample(body)
                    && self.layouts.by_key.contains_key(&key)
                    && let Some(time) = sample_time(data)
                {
                    self.read(at, end, key, time);
                }
            }
            kind::LOGGING | kind::LOGGING_TAGGED => {
                if let Some((_, time, _)) = logged(kind, body) {
                    self.tally.index.channels.entry(LOG_KEY).or_insert_with(|| {
                        Arc::new(Channel {
                            topic: LOG_TOPIC.to_owned(),
                            message_encoding: "ros1".to_owned(),
                            schema: Some(Arc::new(Schema {
                                name: LOG_TYPE.to_owned(),
                                encoding: "ros1msg".to_owned(),
                                data: Bytes::from_static(LOG_DEFINITION.as_bytes()),
                            })),
                            metadata: BTreeMap::new(),
                        })
                    });
                    self.read(at, end, LOG_KEY, time);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Counts a message on `key` at `time`, from `at` to `end` in the file, and adds it to
    /// the run of messages being gathered.
    fn read(&mut self, at: u64, end: u64, key: Key, time: u64) {
        self.tally.message(key, time);
        match &mut self.run {
            Some(run) if end - run.offset <= RUN => {
                run.end = end;
                run.start = run.start.min(time);
                run.last = run.last.max(time);
                run.keys.insert(key);
            }
            _ => {
                self.close();
                self.run = Some(Run {
                    offset: at,
                    end,
                    start: time,
                    last: time,
                    keys: BTreeSet::from([key]),
                });
            }
        }
    }

    /// Ends the run being gathered, if there is one, as a block.
    fn close(&mut self) {
        if let Some(run) = self.run.take() {
            run.close(&mut self.tally);
        }
    }

    /// Takes in a subscription: an instance of a format, numbered. The first of
    /// subscriptions with the same number is kept.
    fn subscribe(&mut self, body: &[u8]) {
        let Some((&multi, rest)) = body.split_first() else {
            return;
        };
        let Some((id, name)) = rest.split_first_chunk::<2>() else {
            return;
        };
        let key = Key::from(u16::from_le_bytes(*id));
        if self.tally.index.channels.contains_key(&key) {
            return;
        }
        let name = String::from_utf8_lossy(name).into_owned();
        let topic = match multi {
            0 => name.clone(),
            n => format!("{name}_{n}"),
        };
        let format = self.formats.get(&name);
        let timed = format.is_some_and(|format| starts_with_time(format));
        let laid_out = segments(&self.formats, &name, true, 0)
            .and_then(|segments| Ok((segments, definition(&self.formats, &name)?)));
        let schema = match laid_out {
            Ok((segments, text)) => {
                if timed {
                    let text_segments = segments.iter().any(|s| matches!(s, Segment::Text(_)));
                    self.layouts.by_key.insert(
                        key,
                        Layout {
                            text: text_segments.then_some(segments),
                        },
                    );
                } else {
                    self.unreadable.insert(
                        key,
                        Unreadable::Format(format!("`{name}` does not start with its time")),
                    );
                }
                Some(
                    self.schemas
                        .entry(name.clone())
                        .or_insert_with(|| {
                            Arc::new(Schema {
                                name: format!("{PACKAGE}/{name}"),
                                encoding: "ros1msg".to_owned(),
                                data: Bytes::from(text.into_bytes()),
                            })
                        })
                        .clone(),
                )
            }
            Err(what) => {
                if timed {
                    self.layouts.by_key.insert(key, Layout { text: None });
                }
                self.unreadable.insert(key, Unreadable::Format(what));
                None
            }
        };
        self.tally.index.channels.insert(
            key,
            Arc::new(Channel {
                topic,
                message_encoding: "ros1".to_owned(),
                schema,
                metadata: BTreeMap::from([("multi_id".to_owned(), multi.to_string())]),
            }),
        );
    }
}

/// Reads a ULog file through and indexes it: its subscriptions and how many samples
/// each holds, its strings logged, and its runs of messages as blocks. Blocks.
pub(crate) fn open(disk: &Disk) -> Result<(Opened, Layouts), FileError> {
    let started = Instant::now();
    let mut cursor = Cursor::new(disk);
    let mut scan = Scan::default();
    let len = disk.len();
    // Where each stretch of messages starts: the log after the header, then whatever was
    // appended, each up to where the next starts.
    let mut starts = vec![HEADER.min(len)];
    cursor.pos = HEADER;
    if let Some(Found {
        at,
        kind: kind::FLAG_BITS,
        body,
        ..
    }) = cursor.next(len)?
    {
        starts.extend(appended(disk, at, body)?);
    }
    let mut unread = 0;
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(len);
        cursor.pos = start;
        while let Some(found) = cursor.next(end)? {
            scan.message(disk, found.at, found.stop, found.kind, found.body)?;
        }
        scan.close();
        unread += end - cursor.pos;
    }
    let Scan {
        tally,
        layouts,
        unreadable,
        ..
    } = scan;
    let read_through = ReadThrough {
        path: disk.path().to_owned(),
        why: Unindexed::NoIndex,
        took: started.elapsed(),
        bytes: len - unread,
        unread,
    };
    let mut opened = tally.opened(Some(read_through));
    // The summary lists the channels in the index's order.
    for (summary, key) in opened
        .summary
        .channels
        .iter_mut()
        .zip(opened.index.channels.keys())
    {
        summary.unreadable = unreadable.get(key).cloned();
    }
    Ok((opened, layouts))
}

/// Where data was appended, from the flag bits message at `at`, in order, or an error if
/// the file asks for something this reader does not know.
fn appended(disk: &Disk, at: u64, body: &[u8]) -> Result<Vec<u64>, FileError> {
    let (Some(incompatible), Some(offsets)) = (body.get(8..16), body.get(16..40)) else {
        return Err(disk.damaged(at, "flag bits too short to hold their offsets"));
    };
    if incompatible[0] & !DATA_APPENDED != 0 || incompatible[1..].iter().any(|&b| b != 0) {
        return Err(FileError::Unsupported {
            path: disk.path().to_owned(),
            what: format!("ULog flags this reader does not know ({incompatible:02x?})"),
        });
    }
    if incompatible[0] & DATA_APPENDED == 0 {
        return Ok(Vec::new());
    }
    let starts: Vec<u64> = offsets
        .as_chunks::<8>()
        .0
        .iter()
        .map(|offset| u64::from_le_bytes(*offset))
        .filter(|&offset| offset != 0)
        .collect();
    let wrong = |what: &str| disk.damaged(at, format!("data appended {what}: offsets {starts:?}"));
    if starts.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(wrong("at offsets out of order"));
    }
    if starts.last().is_some_and(|&last| last > disk.len()) {
        return Err(wrong("past the end of the file"));
    }
    if starts.first().is_some_and(|&first| first < HEADER) {
        return Err(wrong("inside the header"));
    }
    Ok(starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formats(texts: &[&str]) -> HashMap<String, Format> {
        texts
            .iter()
            .map(|text| parse_format(text).expect("a format"))
            .collect()
    }

    #[test]
    fn a_format_should_give_each_field_its_type_count_and_name() {
        assert_eq!(
            parse_format("pose:uint64_t timestamp;float[4] q;char[3] tag;esc_report[2] esc;"),
            Ok((
                "pose".to_owned(),
                vec![
                    Field {
                        ty: Type::Primitive(Primitive::U64),
                        count: None,
                        name: "timestamp".to_owned()
                    },
                    Field {
                        ty: Type::Primitive(Primitive::F32),
                        count: Some(4),
                        name: "q".to_owned()
                    },
                    Field {
                        ty: Type::Char,
                        count: Some(3),
                        name: "tag".to_owned()
                    },
                    Field {
                        ty: Type::Nested("esc_report".to_owned()),
                        count: Some(2),
                        name: "esc".to_owned()
                    },
                ]
            ))
        );
    }

    #[test]
    fn a_field_with_a_count_that_is_not_one_should_be_refused() {
        assert!(parse_format("pose:float[x] q;").is_err());
    }

    #[test]
    fn a_field_without_a_type_should_be_refused() {
        assert!(parse_format("pose:timestamp;").is_err());
    }

    #[test]
    fn every_number_type_should_have_its_size_and_ros_name() {
        let types = [
            "int8_t", "uint8_t", "int16_t", "uint16_t", "int32_t", "uint32_t", "int64_t",
            "uint64_t", "float", "double", "bool",
        ];

        assert_eq!(
            types.map(|t| Primitive::parse(t).map(|p| (p.size(), p.ros()))),
            [
                Some((1, "int8")),
                Some((1, "uint8")),
                Some((2, "int16")),
                Some((2, "uint16")),
                Some((4, "int32")),
                Some((4, "uint32")),
                Some((8, "int64")),
                Some((8, "uint64")),
                Some((4, "float32")),
                Some((8, "float64")),
                Some((1, "bool")),
            ]
        );
    }

    #[test]
    fn a_definition_should_hold_the_formats_it_nests_after_it() {
        let formats = formats(&[
            "outer:uint64_t timestamp;inner[2] pair;char[4] name;uint8_t[3] _padding0;",
            "inner:float x;uint8_t _padding0;",
        ]);

        assert_eq!(
            definition(&formats, "outer").as_deref(),
            Ok(concat!(
                "uint64 timestamp\n",
                "px4/inner[2] pair\n",
                "string name\n",
                "\n",
                "================================================================================\n",
                "MSG: px4/inner\n",
                "float32 x\n",
                "uint8 _padding0\n",
            ))
        );
    }

    #[test]
    fn a_format_held_twice_should_be_defined_once() {
        let formats = formats(&[
            "outer:uint64_t timestamp;inner a;inner b;",
            "inner:float x;",
        ]);

        let text = definition(&formats, "outer").expect("a definition");

        assert_eq!(text.matches("MSG: px4/inner").count(), 1);
    }

    #[test]
    fn segments_should_join_bytes_kept_and_leave_out_end_padding() {
        let formats = formats(&[
            "outer:uint64_t timestamp;inner[2] pair;char[4] name;uint8_t[3] _padding0;",
            "inner:float x;uint8_t _padding0;",
        ]);

        assert_eq!(
            segments(&formats, "outer", true, 0),
            Ok(vec![Segment::Copy(8 + 2 * 5), Segment::Text(4)])
        );
    }

    #[test]
    fn padding_should_be_left_out_only_at_the_end() {
        let format = parse_format("p:uint8_t _padding0;uint8_t a;uint8_t[2] _padding1;")
            .expect("a format")
            .1;

        assert_eq!(
            without_end_padding(&format)
                .iter()
                .map(|f| f.name.as_str())
                .collect::<Vec<_>>(),
            ["_padding0", "a"]
        );
    }

    #[test]
    fn a_format_should_start_with_its_time_only_as_an_unsigned_64_bit_timestamp() {
        let starts = |text: &str| starts_with_time(&parse_format(text).expect("a format").1);

        assert_eq!(
            [
                starts("a:uint64_t timestamp;float x;"),
                starts("a:int64_t timestamp;"),
                starts("a:uint64_t[1] timestamp;"),
                starts("a:uint64_t time;"),
                starts("a:"),
            ],
            [true, false, false, false, false]
        );
    }

    #[test]
    fn rewriting_should_write_text_as_strings_and_keep_the_rest() {
        let segments = [Segment::Copy(2), Segment::Text(4), Segment::Copy(1)];

        assert_eq!(
            rewrite(&segments, b"\x01\x02ab\0z\x03"),
            Some(b"\x01\x02\x02\0\0\0ab\x03".to_vec())
        );
    }

    #[test]
    fn rewriting_a_sample_shorter_than_its_segments_should_give_nothing() {
        assert_eq!(
            rewrite(&[Segment::Copy(2), Segment::Text(4)], b"\x01\x02ab"),
            None
        );
    }

    #[test]
    fn a_sample_time_should_be_its_microseconds_in_nanoseconds() {
        assert_eq!(
            [sample_time(&5u64.to_le_bytes()), sample_time(&[1, 2, 3])],
            [Some(5_000), None]
        );
    }

    #[test]
    fn each_ulog_level_should_be_given_as_foxglove_gives_it() {
        assert_eq!(
            *b"012345678".map(rosout_level).as_slice(),
            [16, 16, 16, 8, 4, 2, 2, 1, 1]
        );
    }

    #[test]
    fn a_string_logged_should_be_written_as_a_rosgraph_log() {
        let mut expected = 0u32.to_le_bytes().to_vec();
        expected.extend(3u32.to_le_bytes());
        expected.extend(5_000u32.to_le_bytes());
        expected.extend(0u32.to_le_bytes());
        expected.push(4);
        expected.extend(0u32.to_le_bytes());
        expected.extend(2u32.to_le_bytes());
        expected.extend(b"hi");
        expected.extend([0; 16]);

        assert_eq!(log_message(b'4', 3_000_005_000, b"hi"), expected);
    }

    #[test]
    fn a_tagged_string_should_be_read_past_its_tag() {
        let mut body = vec![b'6'];
        body.extend(9u16.to_le_bytes());
        body.extend(2u64.to_le_bytes());
        body.extend(b"up");

        assert_eq!(
            logged(kind::LOGGING_TAGGED, &body),
            Some((b'6', 2_000, &b"up"[..]))
        );
    }

    #[test]
    fn a_long_log_should_be_read_in_runs_of_about_four_megabytes() {
        let mut bytes = MAGIC.to_vec();
        bytes.push(1);
        bytes.extend(0u64.to_le_bytes());
        let mut message = |kind: u8, body: &[u8]| {
            bytes.extend((body.len() as u16).to_le_bytes());
            bytes.push(kind);
            bytes.extend(body);
        };
        message(kind::FORMAT, b"blob:uint64_t timestamp;uint8_t[1000] data;");
        message(kind::ADD_LOGGED, b"\0\x01\0blob");
        for i in 0..10_000u64 {
            let mut body = 1u16.to_le_bytes().to_vec();
            body.extend(i.to_le_bytes());
            body.extend([0; 1_000]);
            message(kind::DATA, &body);
        }
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("long.ulg");
        std::fs::write(&path, &bytes).expect("written");
        let disk = Disk::open(&path).expect("opens");

        let (opened, _) = open(&disk).expect("reads");

        assert_eq!(
            opened.index.blocks.len() as u64,
            disk.len().div_ceil(RUN),
            "{} bytes",
            disk.len()
        );
    }
}
