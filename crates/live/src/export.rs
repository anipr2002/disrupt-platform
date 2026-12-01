//! Exporting a stretch of a recording to a new MCAP file: the range chosen on the
//! timeline, with every topic or those chosen. Trimming a recording is the same thing: a
//! copy holding only the range. The recording itself is never written to.
//!
//! What the copy holds:
//!
//! - **Each message in the range as it was stored**: its bytes untouched, on a channel
//!   with the original topic, message encoding, schema and channel metadata, at its
//!   original log and publish times. A bag's, a `.db3`'s and a ULog file's messages are
//!   written with the schemas and encodings `disrupt_files` hands back (`ros1msg` and
//!   `ros1`; `ros2msg` or `ros2idl` and `cdr`; ULog's formats as `ros1msg`), which is how
//!   `mcap convert` and rosbag2's own MCAP storage write them, so Foxglove reads the copy
//!   as it reads any ROS recording in MCAP. The header's profile is `ros1` or `ros2`
//!   when every channel written is in that encoding, as those writers set it.
//! - **What a late subscriber would be given at the range's start**: the latest message
//!   before the range on each latched topic chosen ([`is_latched`]), so the 3D panel has
//!   the robot and its static transforms from the copy's first moment. Each is logged at
//!   the range's start, as a recorder started then would have logged it on subscribing,
//!   and keeps its own publish time; so the copy's time is the range's and no more.
//! - **The recording's metadata records**: those the app reads as events
//!   ([`crate::events::in_metadata`]) when the event is in or overlaps the range, every
//!   other record whole (such as this app's own note of which machine it recorded, which
//!   brings the machine's episodes along). And the events made in this app over the
//!   range, as metadata records the app reads back as the same events.
//! - **Chunks and an index** as the recorder writes them: zstd chunks of 1 MiB, with
//!   message indexes, chunk indexes and statistics in a summary, so the copy opens by
//!   its index like any other MCAP here.
//!
//! Messages are written in log-time order as `disrupt_files` reads them, decompressing
//! ahead across cores, and the writer compresses each chunk on several threads. The
//! sequence numbers in the copy count each channel's messages from zero: `disrupt_files`
//! does not hand back the original ones.
//!
//! Writing is to a hidden file beside the destination, renamed over it only once the
//! copy is whole and on disk; an export cancelled or failed leaves nothing at the
//! destination and removes the partial file. [`Exports`] runs one export at a time on a
//! thread of its own and says how far it has got.

use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::io::BufWriter;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use disrupt_files::{Channel, Message, Metadata, Source, Topics};
use mcap::records::MessageHeader;
use mcap::{Compression, WriteOptions, Writer};

use crate::events::{self, Event};
use crate::sources::lock;

/// What to export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Export {
    /// The file to write: a whole path.
    pub path: PathBuf,
    /// The stretch of log time to copy, in nanoseconds since the epoch, both ends in it.
    pub range: RangeInclusive<u64>,
    /// The topics to copy, or `None` for every topic of the recording.
    pub topics: Option<BTreeSet<String>>,
    /// Whether a file already at `path` may be replaced, as when the system's save
    /// dialog has asked the person already. The recording exported from never is.
    pub replace: bool,
}

/// What an export reads from: the recording and what it carries beside its messages.
#[derive(Debug)]
pub struct Held<'a> {
    /// Its files, merged by log time. Only the topics of `channels` are read from them,
    /// so recordings compared with it, whose topics are behind `//B`, are left out.
    pub source: &'a Source,
    /// Its channels, as its files' summaries list them.
    pub channels: Vec<Arc<Channel>>,
    /// Its files' metadata records, in order.
    pub records: Vec<Metadata>,
    /// The events made in this app for it.
    pub kept: Vec<Event>,
    /// Its files on this computer, which an export never writes over.
    pub originals: Vec<PathBuf>,
}

/// How far an export has got, shared with whoever is watching, and the way to cancel it.
#[derive(Debug, Default)]
pub struct Progress {
    cancelled: AtomicBool,
    /// How far through the range the messages written have reached, in millionths.
    through: AtomicU64,
    messages: AtomicU64,
    bytes: AtomicU64,
}

impl Progress {
    /// Asks the export to stop at the next message.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Whether it has been asked to stop.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// How far through the range the messages written have reached, from 0 to 1.
    pub fn done(&self) -> f64 {
        self.through.load(Ordering::Relaxed) as f64 / 1e6
    }

    /// How many messages have been written.
    pub fn messages(&self) -> u64 {
        self.messages.load(Ordering::Relaxed)
    }

    /// How many bytes of messages have been written, before compression.
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    fn wrote(&self, message: &Message, range: &RangeInclusive<u64>) {
        self.messages.fetch_add(1, Ordering::Relaxed);
        self.bytes
            .fetch_add(message.data.len() as u64, Ordering::Relaxed);
        let length = range.end().saturating_sub(*range.start()).max(1);
        let into = message.log_time.saturating_sub(*range.start()).min(length);
        let through = (u128::from(into) * 1_000_000 / u128::from(length)) as u64;
        self.through.fetch_max(through, Ordering::Relaxed);
    }
}

/// A finished export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// Where the copy is.
    pub path: PathBuf,
    /// How many messages it holds, those carried from before the range among them.
    pub messages: u64,
    /// How many bytes of messages, before compression.
    pub bytes: u64,
    /// How large the file is.
    pub file_bytes: u64,
    /// How many topics were asked for.
    pub topics: usize,
    /// The latched topics whose latest message from before the range was carried in.
    pub latched: Vec<String>,
    /// How many events it carries as metadata records.
    pub events: usize,
    /// How long writing it took.
    pub took: Duration,
}

/// Why an export could not be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    /// The range ends before it starts.
    #[error("the range ends before it starts")]
    Backwards,
    /// No topic was chosen.
    #[error("choose at least one topic to export")]
    NoTopics,
    /// A topic chosen is not in the recording.
    #[error("the recording has no topic `{0}`")]
    UnknownTopic(String),
    /// The destination is not a whole path.
    #[error("`{}` is not a whole path: give the folder too", .0.display())]
    Relative(PathBuf),
    /// The destination is the recording exported from.
    #[error("{} is the recording being exported: choose another file", .0.display())]
    Original(PathBuf),
    /// A file is at the destination, and replacing it was not asked for.
    #[error("{} already exists: choose another name, or replace it", .0.display())]
    Exists(PathBuf),
    /// The copy could not be written.
    #[error("could not write {}: {what}", path.display())]
    Write {
        /// Where.
        path: PathBuf,
        /// What went wrong.
        what: String,
    },
    /// The recording could not be read.
    #[error("could not read the recording: {0}")]
    Read(String),
    /// It was cancelled.
    #[error("the export was cancelled")]
    Cancelled,
    /// Another export is being written.
    #[error("an export is being written already: cancel it or wait for it to finish")]
    Busy,
}

/// Whether the latest message of `channel` from before a range belongs in a copy of the
/// range, because a subscriber joining then would be given it: a topic published once
/// and held for those who join later.
///
/// Recordings say so in two ways, which are trusted first: a ROS 1 bag's connection
/// header (`latching: 1`), and rosbag2's offered QoS profiles (`durability:
/// transient_local`, or `1` as Humble and earlier write the policy), which both its
/// SQLite and MCAP storage keep as `offered_qos_profiles`. Recordings that say neither,
/// such as those foxglove_bridge's clients make, are judged by name: `/tf_static` and
/// `/robot_description`, under any namespace, which robot_state_publisher and tf2
/// always latch, and without which the 3D panel shows no robot.
pub fn is_latched(channel: &Channel) -> bool {
    let said = |key: &str| channel.metadata.get(key).map(|value| value.trim());
    if matches!(said("latching"), Some("1" | "true")) {
        return true;
    }
    if let Some(profiles) = said("offered_qos_profiles") {
        let transient = profiles.lines().any(|line| {
            let line = line.trim().trim_start_matches("- ").trim();
            line.strip_prefix("durability:").is_some_and(|value| {
                let value = value.trim().trim_matches(|c| c == '"' || c == '\'');
                value == "1" || value.eq_ignore_ascii_case("transient_local")
            })
        });
        if transient {
            return true;
        }
    }
    let name = channel.topic.rsplit('/').next().unwrap_or("");
    name == "tf_static" || name == "robot_description"
}

/// The MCAP profile for channels in these message encodings: `ros1` or `ros2` when every
/// one is in that encoding, as `mcap convert` and rosbag2 write them; otherwise none.
fn profile<'a>(encodings: impl IntoIterator<Item = &'a str>) -> &'static str {
    let encodings: BTreeSet<&str> = encodings.into_iter().collect();
    match encodings.iter().copied().collect::<Vec<_>>().as_slice() {
        ["ros1"] => "ros1",
        ["cdr"] => "ros2",
        _ => "",
    }
}

/// Whether an event over `start..=end` is in or overlaps `range`.
fn overlaps(start: u64, end: u64, range: &RangeInclusive<u64>) -> bool {
    start <= *range.end() && end >= *range.start()
}

/// The metadata record an event made in this app is written as: its properties, with
/// its times as `start_ns` and `end_ns`, named by its `name` when it has one, so that
/// [`events::in_metadata`] reads back the same event.
fn record_of(event: &Event) -> mcap::records::Metadata {
    let mut metadata = event.metadata.clone();
    metadata.insert("start_ns".to_owned(), event.start_ns.to_string());
    metadata.insert("end_ns".to_owned(), event.end_ns.to_string());
    mcap::records::Metadata {
        name: event.metadata.get("name").cloned().unwrap_or_default(),
        metadata,
    }
}

/// The hidden file an export to `path` is written to before it is renamed into place:
/// beside it, so the rename does not cross file systems.
fn partial_path(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map_or_else(|| "export".into(), |name| name.to_string_lossy());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}-{n}.partial", std::process::id()))
}

/// The partial file, removed when dropped unless it was renamed into place.
struct Partial {
    path: PathBuf,
    kept: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Whether `a` and `b` are the same file on this computer.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Writes the copy `export` asks for of the recording `held`, reporting to `progress`
/// and stopping when it is cancelled. Blocks until the copy is whole and renamed into
/// place, or until it fails or is cancelled, which leave nothing at the destination.
pub fn write(
    held: &Held<'_>,
    export: &Export,
    progress: &Progress,
) -> Result<Exported, ExportError> {
    let started = Instant::now();
    let range = &export.range;
    if range.start() > range.end() {
        return Err(ExportError::Backwards);
    }
    let every: BTreeSet<&str> = held.channels.iter().map(|c| c.topic.as_str()).collect();
    let topics: BTreeSet<String> = match &export.topics {
        None => every.iter().map(|&topic| topic.to_owned()).collect(),
        Some(chosen) => {
            if let Some(unknown) = chosen.iter().find(|t| !every.contains(t.as_str())) {
                return Err(ExportError::UnknownTopic(unknown.clone()));
            }
            chosen.clone()
        }
    };
    if topics.is_empty() {
        return Err(ExportError::NoTopics);
    }
    let path = &export.path;
    if !path.is_absolute() {
        return Err(ExportError::Relative(path.clone()));
    }
    if path.exists() {
        if held
            .originals
            .iter()
            .any(|original| same_file(original, path))
        {
            return Err(ExportError::Original(path.clone()));
        }
        if !export.replace {
            return Err(ExportError::Exists(path.clone()));
        }
    }
    let failed = |what: &dyn std::fmt::Display| ExportError::Write {
        path: path.clone(),
        what: what.to_string(),
    };

    let chosen: Vec<&Arc<Channel>> = held
        .channels
        .iter()
        .filter(|channel| topics.contains(&channel.topic))
        .collect();
    let partial = Partial {
        path: partial_path(path),
        kept: false,
    };
    let file = File::create_new(&partial.path).map_err(|e| failed(&e))?;
    let mut writer = WriteOptions::new()
        .compression(Some(Compression::Zstd))
        .profile(profile(
            chosen
                .iter()
                .map(|channel| channel.message_encoding.as_str()),
        ))
        .create(BufWriter::new(file))
        .map_err(|e| failed(&e))?;

    // The recording's records: its events only over the range, the rest whole.
    let mut events = 0;
    for record in &held.records {
        if let Some(event) = events::in_metadata(std::slice::from_ref(record)).first() {
            if !overlaps(event.start_ns, event.end_ns, range) {
                continue;
            }
            events += 1;
        }
        writer
            .write_metadata(&mcap::records::Metadata {
                name: record.name.clone(),
                metadata: record.metadata.clone(),
            })
            .map_err(|e| failed(&e))?;
    }
    for event in &held.kept {
        if overlaps(event.start_ns, event.end_ns, range) {
            writer
                .write_metadata(&record_of(event))
                .map_err(|e| failed(&e))?;
            events += 1;
        }
    }

    // Every channel chosen, even one quiet over the range: that it went quiet is the
    // data, and the copy lists the same topics as the recording.
    let mut channels = Channels::default();
    for channel in &chosen {
        channels.id(&mut writer, channel).map_err(|e| failed(&e))?;
    }
    let read = |e: disrupt_files::FileError| ExportError::Read(e.to_string());

    // What a subscriber joining at the range's start would be given at once.
    let latched: BTreeSet<String> = chosen
        .iter()
        .filter(|channel| is_latched(channel))
        .map(|channel| channel.topic.clone())
        .collect();
    let mut carried = Vec::new();
    if let (false, Some(before)) = (latched.is_empty(), range.start().checked_sub(1)) {
        for message in held
            .source
            .latest(&Topics::Only(latched), before)
            .map_err(read)?
        {
            let id = channels
                .id(&mut writer, &message.channel)
                .map_err(|e| failed(&e))?;
            let sequence = channels.next(id);
            writer
                .write_to_known_channel(
                    &MessageHeader {
                        channel_id: id,
                        sequence,
                        log_time: *range.start(),
                        publish_time: message.publish_time,
                    },
                    &message.data,
                )
                .map_err(|e| failed(&e))?;
            progress.messages.fetch_add(1, Ordering::Relaxed);
            progress
                .bytes
                .fetch_add(message.data.len() as u64, Ordering::Relaxed);
            carried.push(message.channel.topic.clone());
        }
    }

    for message in held
        .source
        .messages(&Topics::Only(topics.clone()), range.clone())
    {
        if progress.cancelled() {
            return Err(ExportError::Cancelled);
        }
        let message = message.map_err(read)?;
        let id = channels
            .id(&mut writer, &message.channel)
            .map_err(|e| failed(&e))?;
        let sequence = channels.next(id);
        writer
            .write_to_known_channel(
                &MessageHeader {
                    channel_id: id,
                    sequence,
                    log_time: message.log_time,
                    publish_time: message.publish_time,
                },
                &message.data,
            )
            .map_err(|e| failed(&e))?;
        progress.wrote(&message, range);
    }
    if progress.cancelled() {
        return Err(ExportError::Cancelled);
    }

    writer.finish().map_err(|e| failed(&e))?;
    let file = writer
        .into_inner()
        .into_inner()
        .map_err(|e| failed(&e.into_error()))?;
    // On disk before it takes the destination's name, so a crash leaves the old file or
    // the whole new one.
    file.sync_all().map_err(|e| failed(&e))?;
    drop(file);
    if progress.cancelled() {
        return Err(ExportError::Cancelled);
    }
    let mut partial = partial;
    std::fs::rename(&partial.path, path).map_err(|e| failed(&e))?;
    partial.kept = true;
    progress.through.store(1_000_000, Ordering::Relaxed);
    let file_bytes = std::fs::metadata(path).map_err(|e| failed(&e))?.len();
    Ok(Exported {
        path: path.clone(),
        messages: progress.messages(),
        bytes: progress.bytes(),
        file_bytes,
        topics: topics.len(),
        latched: carried,
        events,
        took: started.elapsed(),
    })
}

/// The channels written so far, by the channel each was read from.
#[derive(Default)]
struct Channels {
    /// By the address of the channel read, which each file hands out once per channel,
    /// so a message costs no hashing of its channel; the writer itself merges channels
    /// that are the same in two files.
    ids: HashMap<*const Channel, u16>,
    /// The next sequence number of each channel written, by its id.
    sequences: HashMap<u16, u32>,
}

impl Channels {
    fn id<W: std::io::Write + std::io::Seek>(
        &mut self,
        writer: &mut Writer<W>,
        channel: &Arc<Channel>,
    ) -> Result<u16, mcap::McapError> {
        if let Some(&id) = self.ids.get(&Arc::as_ptr(channel)) {
            return Ok(id);
        }
        let schema = match &channel.schema {
            Some(schema) => writer.add_schema(&schema.name, &schema.encoding, &schema.data)?,
            None => 0,
        };
        let id = writer.add_channel(
            schema,
            &channel.topic,
            &channel.message_encoding,
            &channel.metadata,
        )?;
        self.ids.insert(Arc::as_ptr(channel), id);
        Ok(id)
    }

    fn next(&mut self, id: u16) -> u32 {
        let sequence = self.sequences.entry(id).or_insert(0);
        let this = *sequence;
        *sequence = sequence.wrapping_add(1);
        this
    }
}

/// How the export under way, or the last one, stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportState {
    /// None has been asked for since the app started.
    Idle,
    /// One is being written.
    Writing {
        /// Where it goes.
        path: PathBuf,
        /// How far through the range, from 0 to 1.
        done: f64,
        /// How many messages have been written.
        messages: u64,
        /// How many bytes of messages, before compression.
        bytes: u64,
    },
    /// The last one finished.
    Done(Exported),
    /// The last one failed.
    Failed {
        /// Where it was going.
        path: PathBuf,
        /// Why, in words.
        problem: String,
    },
    /// The last one was cancelled, and nothing was left at its destination.
    Cancelled {
        /// Where it was going.
        path: PathBuf,
    },
}

/// One export.
struct Job {
    path: PathBuf,
    progress: Arc<Progress>,
    outcome: Arc<Mutex<Option<Result<Exported, ExportError>>>>,
    thread: Option<JoinHandle<()>>,
}

impl Job {
    fn state(&self) -> ExportState {
        match lock(&self.outcome).as_ref() {
            None => ExportState::Writing {
                path: self.path.clone(),
                done: self.progress.done(),
                messages: self.progress.messages(),
                bytes: self.progress.bytes(),
            },
            Some(Ok(exported)) => ExportState::Done(exported.clone()),
            Some(Err(ExportError::Cancelled)) => ExportState::Cancelled {
                path: self.path.clone(),
            },
            Some(Err(error)) => ExportState::Failed {
                path: self.path.clone(),
                problem: error.to_string(),
            },
        }
    }
}

/// The app's exports: one at a time, each on a thread of its own, the last one's outcome
/// kept to be asked for.
#[derive(Default)]
pub struct Exports {
    job: Mutex<Option<Job>>,
}

impl std::fmt::Debug for Exports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exports")
            .field("state", &self.state())
            .finish()
    }
}

impl Exports {
    /// Starts `run`, an export to `path`, on a thread of its own, and returns at once;
    /// refused while another is being written.
    pub fn start(
        &self,
        path: PathBuf,
        run: impl FnOnce(&Progress) -> Result<Exported, ExportError> + Send + 'static,
    ) -> Result<ExportState, ExportError> {
        let mut job = lock(&self.job);
        if job
            .as_ref()
            .is_some_and(|job| matches!(job.state(), ExportState::Writing { .. }))
        {
            return Err(ExportError::Busy);
        }
        let progress = Arc::new(Progress::default());
        let outcome = Arc::new(Mutex::new(None));
        let thread = {
            let progress = Arc::clone(&progress);
            let outcome = Arc::clone(&outcome);
            std::thread::Builder::new()
                .name("export".into())
                .spawn(move || {
                    let result = run(&progress);
                    *lock(&outcome) = Some(result);
                })
                .map_err(|e| ExportError::Write {
                    path: path.clone(),
                    what: format!("could not start writing: {e}"),
                })?
        };
        let started = Job {
            path,
            progress,
            outcome,
            thread: Some(thread),
        };
        let state = started.state();
        *job = Some(started);
        Ok(state)
    }

    /// How the export under way, or the last one, stands.
    pub fn state(&self) -> ExportState {
        lock(&self.job)
            .as_ref()
            .map_or(ExportState::Idle, Job::state)
    }

    /// Cancels the export under way, if one is, and waits until it has stopped and taken
    /// its partial file away. Blocks.
    pub fn cancel(&self) -> ExportState {
        let thread = {
            let mut job = lock(&self.job);
            let Some(job) = job.as_mut() else {
                return ExportState::Idle;
            };
            job.progress.cancel();
            job.thread.take()
        };
        if let Some(thread) = thread {
            let _ = thread.join();
        }
        self.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;

    use crate::events::EventFrom;

    const S: u64 = 1_000_000_000;
    const T0: u64 = 1_700_000_000 * S;

    fn channel(topic: &str, metadata: &[(&str, &str)]) -> Channel {
        Channel {
            topic: topic.to_owned(),
            message_encoding: "ros1".into(),
            schema: None,
            metadata: metadata
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    /// A recording to export from: `/imu` at 10 Hz for ten seconds as JSON, `/tf_static`
    /// once at the start and `/robot_description` once a second in, in ROS 1, with a
    /// metadata record of this app's and two events, one inside the range the tests
    /// export (3 s to 6 s) and one outside it.
    fn recording(folder: &Path) -> PathBuf {
        let path = folder.join("run.mcap");
        let out = BufWriter::new(File::create(&path).expect("a file"));
        let mut writer = mcap::Writer::new(out).expect("a writer");
        let json = writer
            .add_schema("Imu", "jsonschema", br#"{"type":"object"}"#)
            .expect("a schema");
        let tf = writer
            .add_schema(
                "tf2_msgs/TFMessage",
                "ros1msg",
                b"geometry_msgs/TransformStamped[] transforms",
            )
            .expect("a schema");
        let text = writer
            .add_schema("std_msgs/String", "ros1msg", b"string data")
            .expect("a schema");
        let imu = writer
            .add_channel(
                json,
                "/imu",
                "json",
                &BTreeMap::from([("rate".into(), "10".into())]),
            )
            .expect("a channel");
        let tf_static = writer
            .add_channel(tf, "/tf_static", "ros1", &BTreeMap::new())
            .expect("a channel");
        let description = writer
            .add_channel(text, "/robot_description", "ros1", &BTreeMap::new())
            .expect("a channel");
        let mut put = |channel_id: u16, log_time: u64, data: &[u8]| {
            writer
                .write_to_known_channel(
                    &MessageHeader {
                        channel_id,
                        sequence: 0,
                        log_time,
                        publish_time: log_time - 1_000,
                    },
                    data,
                )
                .expect("a message");
        };
        put(tf_static, T0, b"tf");
        put(description, T0 + S, b"urdf");
        for i in 0..100 {
            put(imu, T0 + i * S / 10, format!(r#"{{"i":{i}}}"#).as_bytes());
        }
        writer
            .write_metadata(&mcap::records::Metadata {
                name: "disrupt".into(),
                metadata: BTreeMap::from([("machine".into(), "localhost:8080".into())]),
            })
            .expect("a record");
        for (name, start) in [("inside", T0 + 4 * S), ("outside", T0 + 8 * S)] {
            writer
                .write_metadata(&mcap::records::Metadata {
                    name: name.into(),
                    metadata: BTreeMap::from([
                        ("start_ns".into(), start.to_string()),
                        ("end_ns".into(), (start + S).to_string()),
                    ]),
                })
                .expect("a record");
        }
        writer.finish().expect("finished");
        path
    }

    fn held(source: &Source, kept: Vec<Event>) -> Held<'_> {
        let mut channels = Vec::new();
        for recording in source.recordings() {
            channels.extend(
                recording
                    .summary()
                    .channels
                    .iter()
                    .map(|c| Arc::clone(&c.channel)),
            );
        }
        Held {
            source,
            channels,
            records: source.metadata().expect("records"),
            kept,
            originals: source
                .recordings()
                .iter()
                .map(|r| r.path().to_owned())
                .collect(),
        }
    }

    fn export(path: PathBuf, range: RangeInclusive<u64>) -> Export {
        Export {
            path,
            range,
            topics: None,
            replace: false,
        }
    }

    /// Every message as `(topic, log time, publish time, bytes)`.
    fn messages(path: &Path) -> Vec<(String, u64, u64, Vec<u8>)> {
        let source = Source::open([path]).expect("the copy opens");
        source
            .messages(&Topics::All, ..)
            .map(|m| {
                let m = m.expect("a message");
                (
                    m.channel.topic.clone(),
                    m.log_time,
                    m.publish_time,
                    m.data.to_vec(),
                )
            })
            .collect()
    }

    #[test]
    fn export_should_copy_every_message_in_the_range_as_it_was_stored() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");
        let range = T0 + 3 * S..=T0 + 6 * S;

        write(
            &held(&source, vec![]),
            &export(to.clone(), range.clone()),
            &Progress::default(),
        )
        .expect("written");

        let want: Vec<_> = source
            .messages(&Topics::only(["/imu"]), range)
            .map(|m| {
                let m = m.expect("a message");
                (
                    m.channel.topic.clone(),
                    m.log_time,
                    m.publish_time,
                    m.data.to_vec(),
                )
            })
            .collect();
        let got: Vec<_> = messages(&to)
            .into_iter()
            .filter(|m| m.0 == "/imu")
            .collect();
        assert_eq!((got.len(), got), (31, want));
    }

    #[test]
    fn export_should_keep_each_channels_schema_encoding_and_metadata() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");

        write(
            &held(&source, vec![]),
            &export(to.clone(), T0..=T0 + 10 * S),
            &Progress::default(),
        )
        .expect("written");

        let describe = |source: &Source| {
            let mut channels: Vec<_> = source
                .summary()
                .channels
                .iter()
                .map(|c| {
                    let c = &c.channel;
                    let schema = c
                        .schema
                        .as_ref()
                        .map(|s| (s.name.clone(), s.encoding.clone(), s.data.to_vec()));
                    (
                        c.topic.clone(),
                        c.message_encoding.clone(),
                        schema,
                        c.metadata.clone(),
                    )
                })
                .collect();
            channels.sort();
            channels
        };
        let copy = Source::open([&to]).expect("the copy opens");
        assert_eq!(describe(&copy), describe(&source));
    }

    #[test]
    fn export_should_carry_each_latched_topics_latest_message_to_the_ranges_start() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");

        let done = write(
            &held(&source, vec![]),
            &export(to.clone(), T0 + 3 * S..=T0 + 6 * S),
            &Progress::default(),
        )
        .expect("written");

        let carried: Vec<_> = messages(&to)
            .into_iter()
            .filter(|m| m.0 != "/imu")
            .collect();
        assert_eq!(
            (done.latched, carried),
            (
                vec!["/robot_description".to_owned(), "/tf_static".to_owned()],
                vec![
                    (
                        "/robot_description".into(),
                        T0 + 3 * S,
                        T0 + S - 1_000,
                        b"urdf".to_vec()
                    ),
                    ("/tf_static".into(), T0 + 3 * S, T0 - 1_000, b"tf".to_vec()),
                ]
            )
        );
    }

    #[test]
    fn export_should_carry_nothing_from_before_for_a_topic_not_chosen() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");
        let mut asked = export(to.clone(), T0 + 3 * S..=T0 + 6 * S);
        asked.topics = Some(BTreeSet::from(["/imu".to_owned()]));

        write(&held(&source, vec![]), &asked, &Progress::default()).expect("written");

        let copy = Source::open([&to]).expect("the copy opens");
        assert_eq!(copy.summary().topics(), BTreeSet::from(["/imu"]));
    }

    #[test]
    fn export_should_keep_the_events_over_the_range_and_every_other_record() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");
        let made = |id: &str, start: u64, name: Option<&str>| Event {
            id: format!("kept:{id}"),
            start_ns: start,
            end_ns: start + S / 2,
            metadata: name
                .map(|n| BTreeMap::from([("name".to_owned(), n.to_owned())]))
                .unwrap_or_else(|| BTreeMap::from([("note".to_owned(), "x".to_owned())])),
            from: EventFrom::Kept,
            slot: None,
        };
        let kept = vec![
            made("1", T0 + 5 * S, Some("slip")),
            made("2", T0 + 2 * S + S / 2 + 1, None),
            made("3", T0 + 9 * S, Some("late")),
        ];

        let done = write(
            &held(&source, kept),
            &export(to.clone(), T0 + 3 * S..=T0 + 6 * S),
            &Progress::default(),
        )
        .expect("written");

        let copy = Source::open([&to]).expect("the copy opens");
        let records = copy.metadata().expect("records");
        let read: Vec<_> = events::in_metadata(&records)
            .into_iter()
            .map(|e| (e.start_ns, e.end_ns, e.metadata))
            .collect();
        assert_eq!(
            (done.events, records[0].name.as_str(), read),
            (
                3,
                "disrupt",
                vec![
                    (
                        T0 + 4 * S,
                        T0 + 5 * S,
                        BTreeMap::from([("name".to_owned(), "inside".to_owned())])
                    ),
                    (
                        T0 + 5 * S,
                        T0 + 5 * S + S / 2,
                        BTreeMap::from([("name".to_owned(), "slip".to_owned())])
                    ),
                    (
                        T0 + 2 * S + S / 2 + 1,
                        T0 + 3 * S + 1,
                        BTreeMap::from([("note".to_owned(), "x".to_owned())])
                    ),
                ]
            )
        );
    }

    #[test]
    fn export_should_write_a_copy_with_an_index_and_compressed_chunks() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");

        write(
            &held(&source, vec![]),
            &export(to.clone(), T0..=T0 + 10 * S),
            &Progress::default(),
        )
        .expect("written");

        let bytes = std::fs::read(&to).expect("the copy");
        let summary = mcap::Summary::read(&bytes)
            .expect("readable")
            .expect("a summary");
        let compressions: BTreeSet<_> = summary
            .chunk_indexes
            .iter()
            .map(|chunk| chunk.compression.clone())
            .collect();
        let copy = Source::open([&to]).expect("the copy opens");
        assert_eq!(
            (
                compressions,
                summary.stats.map(|s| s.message_count),
                copy.summary().read_through.is_empty()
            ),
            (BTreeSet::from(["zstd".to_owned()]), Some(102), true)
        );
    }

    #[test]
    fn export_should_leave_nothing_at_the_destination_when_cancelled() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");
        let progress = Progress::default();
        progress.cancel();

        let done = write(
            &held(&source, vec![]),
            &export(to.clone(), T0..=T0 + 10 * S),
            &progress,
        );

        let left: Vec<_> = std::fs::read_dir(folder.path())
            .expect("the folder")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(
            (done, left),
            (Err(ExportError::Cancelled), vec!["run.mcap".into()])
        );
    }

    #[test]
    fn export_should_refuse_to_write_over_the_recording_it_reads() {
        let folder = tempfile::tempdir().expect("a folder");
        let original = recording(folder.path());
        let source = Source::open([&original]).expect("opens");
        let mut asked = export(original.clone(), T0..=T0 + S);
        asked.replace = true;

        let done = write(&held(&source, vec![]), &asked, &Progress::default());

        assert_eq!(done, Err(ExportError::Original(original)));
    }

    #[test]
    fn export_should_refuse_to_replace_a_file_unless_asked_and_replace_it_when_asked() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let to = folder.path().join("copy.mcap");
        std::fs::write(&to, b"old").expect("a file");
        let mut asked = export(to.clone(), T0..=T0 + S);

        let refused = write(&held(&source, vec![]), &asked, &Progress::default());
        asked.replace = true;
        let replaced = write(&held(&source, vec![]), &asked, &Progress::default());

        assert_eq!(
            (refused, replaced.map(|d| d.messages)),
            (Err(ExportError::Exists(to)), Ok(13))
        );
    }

    #[test]
    fn export_should_refuse_a_topic_the_recording_does_not_have_and_none_at_all() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let ask = |topics: &[&str]| {
            let mut asked = export(folder.path().join("copy.mcap"), T0..=T0 + S);
            asked.topics = Some(topics.iter().map(|t| (*t).to_owned()).collect());
            write(&held(&source, vec![]), &asked, &Progress::default())
        };

        assert_eq!(
            (ask(&["/nope"]), ask(&[])),
            (
                Err(ExportError::UnknownTopic("/nope".into())),
                Err(ExportError::NoTopics)
            )
        );
    }

    #[test]
    fn export_should_refuse_a_path_without_its_folder_and_a_backwards_range() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let held = held(&source, vec![]);

        let relative = write(
            &held,
            &export("copy.mcap".into(), T0..=T0 + S),
            &Progress::default(),
        );
        #[allow(clippy::reversed_empty_ranges)]
        let backwards = write(
            &held,
            &export(folder.path().join("copy.mcap"), T0 + S..=T0),
            &Progress::default(),
        );

        assert_eq!(
            (relative, backwards),
            (
                Err(ExportError::Relative("copy.mcap".into())),
                Err(ExportError::Backwards)
            )
        );
    }

    #[test]
    fn progress_should_reach_the_whole_range_and_count_what_was_written() {
        let folder = tempfile::tempdir().expect("a folder");
        let source = Source::open([recording(folder.path())]).expect("opens");
        let progress = Progress::default();

        let done = write(
            &held(&source, vec![]),
            &export(folder.path().join("copy.mcap"), T0 + 3 * S..=T0 + 6 * S),
            &progress,
        )
        .expect("written");

        assert_eq!(
            (
                progress.done(),
                progress.messages(),
                done.messages,
                done.topics
            ),
            (1.0, 33, 33, 3)
        );
    }

    /// What a recording holds, read back through `disrupt_files`: each channel's topic,
    /// encodings, schema and metadata, and every message.
    /// A message as `(topic, log time, publish time, bytes)`.
    type Stored = (String, u64, u64, Vec<u8>);

    /// What a recording holds: each channel described in words, and every message.
    type Holds = (Vec<String>, Vec<Stored>);

    fn everything(source: &Source) -> Holds {
        let mut channels: Vec<String> = source
            .summary()
            .channels
            .iter()
            .map(|c| {
                let c = &c.channel;
                let schema = c
                    .schema
                    .as_ref()
                    .map(|s| (s.name.clone(), s.encoding.clone(), s.data.to_vec()));
                format!(
                    "{} {} {schema:?} {:?}",
                    c.topic, c.message_encoding, c.metadata
                )
            })
            .collect();
        channels.sort();
        channels.dedup();
        let messages = source
            .messages(&Topics::All, ..)
            .map(|m| {
                let m = m.expect("a message");
                (
                    m.channel.topic.clone(),
                    m.log_time,
                    m.publish_time,
                    m.data.to_vec(),
                )
            })
            .collect();
        (channels, messages)
    }

    /// Exports the whole of the fixture `name` of `disrupt_files` and says what the copy
    /// holds, what the original holds, and the copy's profile.
    fn round_trip(name: &str) -> (Holds, Holds, String) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../files/fixtures")
            .join(name);
        let source = Source::open([&fixture]).expect("the fixture opens");
        let time = source.summary().time.expect("it has messages");
        let folder = tempfile::tempdir().expect("a folder");
        let to = folder.path().join("copy.mcap");

        write(
            &held(&source, vec![]),
            &export(to.clone(), time),
            &Progress::default(),
        )
        .expect("written");

        let copy = Source::open([&to]).expect("the copy opens");
        let bytes = std::fs::read(&to).expect("the copy");
        let profile = mcap::read::LinearReader::new(&bytes)
            .expect("readable")
            .find_map(|record| match record {
                Ok(mcap::records::Record::Header(header)) => Some(header.profile),
                _ => None,
            })
            .unwrap_or_default();
        (everything(&copy), everything(&source), profile)
    }

    #[test]
    fn export_of_a_ros1_bag_should_read_back_as_the_bag_does_with_the_ros1_profile() {
        let (copy, original, profile) = round_trip("bags/lz4.bag");

        assert_eq!((copy, profile.as_str()), (original, "ros1"));
    }

    #[test]
    fn export_of_a_ros2_bag_in_sqlite_should_read_back_as_the_bag_does_with_the_ros2_profile() {
        let (copy, original, profile) = round_trip("db3/zstd.db3");

        assert_eq!((copy, profile.as_str()), (original, "ros2"));
    }

    #[test]
    fn export_of_a_ulog_file_should_read_back_as_the_file_does() {
        let (copy, original, profile) = round_trip("ulog/sample_log_small.ulg");

        assert_eq!((copy, profile.as_str()), (original, "ros1"));
    }

    #[test]
    fn latched_should_be_read_from_a_bags_header_rosbag2s_profiles_or_the_topics_name() {
        let profiles = |durability: &str| {
            format!(
                "- history: 3\n  depth: 0\n  reliability: 1\n  durability: {durability}\n  lifespan:\n    sec: 0"
            )
        };
        let cases = [
            channel("/map", &[("latching", "1")]),
            channel("/map", &[("latching", "0")]),
            channel(
                "/map",
                &[("offered_qos_profiles", &profiles("transient_local"))],
            ),
            channel("/map", &[("offered_qos_profiles", &profiles("1"))]),
            channel("/map", &[("offered_qos_profiles", &profiles("volatile"))]),
            channel("/map", &[("offered_qos_profiles", &profiles("2"))]),
            channel("/robot1/tf_static", &[]),
            channel("/robot_description", &[]),
            channel("/tf", &[]),
            channel("/not_tf_static_really", &[]),
        ];

        assert_eq!(
            cases.iter().map(is_latched).collect::<Vec<_>>(),
            [
                true, false, true, true, false, false, true, true, false, false
            ]
        );
    }

    #[test]
    fn profile_should_be_ros_only_when_every_channel_is_in_its_encoding() {
        assert_eq!(
            [
                profile(["ros1", "ros1"]),
                profile(["cdr"]),
                profile(["cdr", "json"]),
                profile([]),
            ],
            ["ros1", "ros2", "", ""]
        );
    }

    #[test]
    fn exports_should_run_one_at_a_time_and_say_how_the_last_ended() {
        let exports = Exports::default();
        let path = PathBuf::from("/tmp/a.mcap");

        let first = exports.start(path.clone(), |progress| {
            while !progress.cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(ExportError::Cancelled)
        });
        let second = exports.start(path.clone(), |_| Err(ExportError::NoTopics));
        let cancelled = exports.cancel();
        let third = exports.start(path.clone(), |_| Err(ExportError::NoTopics));
        let _ = exports.cancel();

        assert_eq!(
            (
                matches!(first, Ok(ExportState::Writing { .. })),
                second.err(),
                cancelled,
                third.is_ok(),
                exports.state(),
            ),
            (
                true,
                Some(ExportError::Busy),
                ExportState::Cancelled { path: path.clone() },
                true,
                ExportState::Failed {
                    path,
                    problem: "choose at least one topic to export".into()
                },
            )
        );
    }
}
