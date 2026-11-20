//! Reading a recording back: its summary, for listing it, and everything in it, for
//! playing it back.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use disrupt_agent::Call;
use disrupt_engine::Engine;
use disrupt_engine::cloud::Cloud;
use disrupt_machine::{Image, LogEntry, LogFilter, Seen};
use mcap::Summary;
use mcap::records::Record;
use mcap::sans_io::indexed_reader::{
    IndexedReadEvent, IndexedReader, IndexedReaderOptions, ReadOrder,
};
use mcap::sans_io::summary_reader::{SummaryReadEvent, SummaryReader};

use crate::RecordError;
use crate::cloud::{CLOUDS, CloudMessage};
use crate::drawn::{DRAWN_POINTS, DrawnTimeline};
use crate::format::{
    ABOUT, CALLS, CAMERAS, CallMessage, FRAMES, LOG, LogMessage, PictureMessage, SIGNALS,
    SampleMessage, SeenMessage, VISION, from_log_time, log_time,
};
use crate::moves::{Moves, RecordedPlan};
use crate::segments::{SEGMENT_POINTS, SEGMENTS, SceneMessage, read_back};
use crate::world_state::WorldStateTimeline;

/// What the index at the end of a recording says about it.
pub(crate) struct Index {
    pub(crate) summary: Summary,
    /// The `disrupt` metadata record.
    pub(crate) about: BTreeMap<String, String>,
}

impl Index {
    /// When the first and last thing in it happened, or `None` for an empty recording.
    pub(crate) fn span(&self) -> Option<(i64, i64)> {
        self.summary
            .stats
            .as_ref()
            .filter(|stats| stats.message_count > 0)
            .map(|stats| {
                (
                    from_log_time(stats.message_start_time),
                    from_log_time(stats.message_end_time),
                )
            })
    }
}

/// Reads the index at the end of the recording at `path`, or `None` when it has none
/// because writing it never finished.
pub(crate) fn read_index(path: &Path) -> Result<Option<Index>, RecordError> {
    let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
    let mut reader = SummaryReader::new();
    while let Some(event) = reader.next_event() {
        let event = match event {
            Ok(event) => event,
            // A finished file ends with the magic number; one cut off while being
            // written does not.
            Err(mcap::McapError::BadMagic) => return Ok(None),
            Err(e) => return Err(RecordError::mcap(path, e)),
        };
        match event {
            SummaryReadEvent::ReadRequest(need) => {
                let read = file
                    .read(reader.insert(need))
                    .map_err(|e| RecordError::io(path, e))?;
                reader.notify_read(read);
            }
            SummaryReadEvent::SeekRequest(to) => {
                let at = file.seek(to).map_err(|e| RecordError::io(path, e))?;
                reader.notify_seeked(at);
            }
        }
    }
    let Some(summary) = reader.finish() else {
        return Ok(None);
    };
    let mut about = BTreeMap::new();
    for index in summary
        .metadata_indexes
        .iter()
        .filter(|index| index.name == ABOUT)
    {
        let length = usize::try_from(index.length).unwrap_or(0);
        // A record is its opcode, its length in eight bytes, then its body.
        if length < 9 {
            continue;
        }
        let mut record = vec![0; length];
        file.seek(SeekFrom::Start(index.offset))
            .and_then(|_| file.read_exact(&mut record))
            .map_err(|e| RecordError::io(path, e))?;
        if let Ok(Record::Metadata(metadata)) = mcap::parse_record(record[0], &record[9..]) {
            about = metadata.metadata;
        }
    }
    Ok(Some(Index { summary, about }))
}

/// Feeds `reader` the chunks it asks for from `file` and hands each message to `each`.
pub(crate) fn read_messages(
    path: &Path,
    file: &mut File,
    mut reader: IndexedReader,
    mut each: impl FnMut(&mcap::records::MessageHeader, &[u8]) -> bool,
) -> Result<(), RecordError> {
    let mut buffer = Vec::new();
    while let Some(event) = reader.next_event() {
        match event.map_err(|e| RecordError::mcap(path, e))? {
            IndexedReadEvent::ReadChunkRequest { offset, length } => {
                buffer.resize(length, 0);
                file.seek(SeekFrom::Start(offset))
                    .and_then(|_| file.read_exact(&mut buffer))
                    .map_err(|e| RecordError::io(path, e))?;
                reader
                    .insert_chunk_record_data(offset, &buffer)
                    .map_err(|e| RecordError::mcap(path, e))?;
            }
            IndexedReadEvent::Message { header, data } => {
                if !each(&header, data) {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// A recording opened to play back. Its samples are in an engine of their own, which
/// answers queries exactly as the live one does; its pictures stay in the file and are
/// read when asked for.
pub struct Replay {
    path: PathBuf,
    summary: Summary,
    engine: std::sync::Arc<Engine>,
    calls: Vec<Call>,
    log: Vec<LogEntry>,
    machine: String,
    span: Option<(i64, i64)>,
    /// The last frame system the machine had while it was recorded.
    frames: Option<disrupt_machine::FrameSystem>,
    /// The plans made while it was recorded, each with what became of it.
    plans: Vec<RecordedPlan>,
    /// What programs drew, change by change.
    drawn: DrawnTimeline,
    /// What the world state stores held, change by change.
    world_state: WorldStateTimeline,
}

/// A picture read back from a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedPicture {
    /// When it was taken.
    pub t_ns: i64,
    /// The picture.
    pub image: Image,
    /// The camera's sensors seen near it, so a renderer can offer the others.
    pub sources: Vec<String>,
    /// What a vision service found in it, when one took it.
    pub seen: Option<Seen>,
}

/// What a vision service found in 3D, read back from a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedSegments {
    /// When it was taken.
    pub t_ns: i64,
    /// The objects, as they were kept.
    pub segments: disrupt_machine::Segments,
}

/// A point cloud read back from a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedCloud {
    /// When it was taken.
    pub t_ns: i64,
    /// The cloud, as it was kept.
    pub cloud: Cloud,
}

impl Replay {
    /// Reads everything but the pictures in the recording at `path`.
    pub(crate) fn open(path: &Path) -> Result<Self, RecordError> {
        let index = read_index(path)?.ok_or_else(|| RecordError::Unfinished {
            path: path.to_owned(),
        })?;
        let span = index.span();
        let summary = index.summary;
        let machine = index.about.get("machine").cloned().unwrap_or_default();
        let stats = summary.stats.as_ref();

        // Each signal gets room for exactly the samples it has, so nothing is lost.
        let engine = Engine::new(1);
        let mut signals = HashMap::new();
        let mut topics = Vec::new();
        // In the order they were first written, as they were found live, so the list
        // of signals is the same every time the recording is opened.
        let mut channels: Vec<_> = summary.channels.iter().collect();
        channels.sort_by_key(|(id, _)| **id);
        for (id, channel) in channels {
            let topic = &channel.topic;
            // Pictures, what vision services found in them, and point clouds are read
            // when asked for.
            if topic.starts_with(CAMERAS)
                || topic.starts_with(VISION)
                || topic.starts_with(CLOUDS)
                || topic.starts_with(DRAWN_POINTS)
                || topic.starts_with(SEGMENTS)
                || topic.starts_with(SEGMENT_POINTS)
            {
                continue;
            }
            topics.push(topic.clone());
            if let Some(name) = topic.strip_prefix(SIGNALS) {
                let count = stats
                    .and_then(|stats| stats.channel_message_counts.get(id))
                    .copied()
                    .unwrap_or(0);
                let meta = &channel.metadata;
                let signal = engine.signal(
                    meta.get("source").map_or("", String::as_str),
                    meta.get("name").map_or(name, String::as_str),
                    meta.get("unit").map_or("", String::as_str),
                    usize::try_from(count).unwrap_or(usize::MAX),
                );
                signals.insert(*id, signal);
            }
        }

        let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
        let reader = IndexedReader::new_with_options(
            &summary,
            IndexedReaderOptions::new()
                .with_order(ReadOrder::LogTime)
                .include_topics(topics),
        )
        .map_err(|e| RecordError::mcap(path, e))?;
        let mut calls = Vec::new();
        let mut log = Vec::new();
        let mut frames = None;
        let mut moves = Moves::default();
        let mut drawn = DrawnTimeline::default();
        let mut world_state = WorldStateTimeline::default();
        let mut broken = 0_usize;
        read_messages(path, &mut file, reader, |header, data| {
            let t_ns = from_log_time(header.log_time);
            if let Some(&signal) = signals.get(&header.channel_id) {
                match serde_json::from_slice::<SampleMessage>(data) {
                    // In log-time order, so each signal's samples arrive in order.
                    Ok(sample) => {
                        if engine.append(signal, &[t_ns], &[sample.value()]).is_err() {
                            broken += 1;
                        }
                    }
                    Err(_) => broken += 1,
                }
                return true;
            }
            let topic = summary
                .channels
                .get(&header.channel_id)
                .map_or("", |channel| channel.topic.as_str());
            match topic {
                CALLS => match serde_json::from_slice::<CallMessage>(data) {
                    Ok(call) => calls.push(Call::from(call)),
                    Err(_) => broken += 1,
                },
                LOG => match serde_json::from_slice::<LogMessage>(data) {
                    Ok(entry) => log.push(LogEntry::from(entry)),
                    Err(_) => broken += 1,
                },
                // In log-time order, so the last read is the last the machine had.
                FRAMES => match serde_json::from_slice(data) {
                    Ok(system) => frames = Some(system),
                    Err(_) => broken += 1,
                },
                _ => {
                    let read = moves
                        .take(topic, t_ns, data)
                        .or_else(|| drawn.take(topic, t_ns, data))
                        .or_else(|| world_state.take(topic, t_ns, data));
                    if read == Some(false) {
                        broken += 1;
                    }
                }
            }
            true
        })?;
        if broken > 0 {
            tracing::warn!(path = %path.display(), broken, "messages in a recording could not be read");
        }
        calls.sort_by_key(|call| call.t_start_ns);
        log.sort_by_key(|entry| entry.t_ns);
        Ok(Self {
            path: path.to_owned(),
            summary,
            engine: std::sync::Arc::new(engine),
            calls,
            log,
            machine,
            span,
            frames,
            plans: moves.finish(),
            drawn: drawn.finish(),
            world_state: world_state.finish(),
        })
    }

    /// The plans made while it was recorded, in the order recorded, each with what
    /// became of its runs. Only to be looked at: none can be run.
    pub fn plans(&self) -> &[RecordedPlan] {
        &self.plans
    }

    /// What programs drew while it was recorded, to see at any moment.
    pub fn drawn(&self) -> &DrawnTimeline {
        &self.drawn
    }

    /// What the machine's world state stores held, change by change.
    pub fn world_state(&self) -> &WorldStateTimeline {
        &self.world_state
    }

    /// The points of the thing drawn with id `uuid`, as they were at `at_ns`: the
    /// newest written for it by then, thinned as recorded. `None` when it had none.
    ///
    /// Reads from the file, so it blocks.
    pub fn drawn_cloud(
        &self,
        uuid: &str,
        at_ns: i64,
    ) -> Result<Option<RecordedCloud>, RecordError> {
        self.newest_cloud(format!("{DRAWN_POINTS}{uuid}"), at_ns)
    }

    /// The frame system the machine had when its recording ended, to show its scene;
    /// `None` when its parts had no frames, or for a recording made before frame
    /// systems were kept.
    pub fn frame_system(&self) -> Option<&disrupt_machine::FrameSystem> {
        self.frames.as_ref()
    }

    /// The recording's samples, to query as the live engine is queried.
    pub fn engine(&self) -> &std::sync::Arc<Engine> {
        &self.engine
    }

    /// The address of the machine recorded.
    pub fn machine(&self) -> &str {
        &self.machine
    }

    /// When the first and last thing in it happened, or `None` when it is empty.
    pub fn span(&self) -> Option<(i64, i64)> {
        self.span
    }

    /// The newest `limit` agent calls under way at some point in `[t0_ns, t1_ns]`,
    /// oldest first, and how many there were in all. The same as the live
    /// `Desk::calls`.
    pub fn calls(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<Call>, usize) {
        let within: Vec<&Call> = self
            .calls
            .iter()
            .filter(|c| c.t_start_ns <= t1_ns && c.t_end_ns.is_none_or(|end| end >= t0_ns))
            .collect();
        let total = within.len();
        let shown = within
            .into_iter()
            .skip(total.saturating_sub(limit))
            .cloned()
            .collect();
        (shown, total)
    }

    /// The newest `limit` log entries written from `t0_ns` to `t1_ns`, oldest first,
    /// and how many the stretch holds. The same as the live `Connector::logs`.
    pub fn logs(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize) {
        let start = self.log.partition_point(|e| e.t_ns < t0_ns);
        let end = self.log.partition_point(|e| e.t_ns <= t1_ns);
        let total = end.saturating_sub(start);
        let first = end.saturating_sub(limit).max(start);
        (self.log[first..end.max(first)].to_vec(), total)
    }

    /// As [`Replay::logs`], with only the entries `filter` lets through, and the total
    /// counting only those. The same as the live `Connector::logs_matching`.
    pub fn logs_matching(
        &self,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
        filter: &LogFilter,
    ) -> (Vec<LogEntry>, usize) {
        if filter.is_everything() {
            return self.logs(t0_ns, t1_ns, limit);
        }
        let start = self.log.partition_point(|e| e.t_ns < t0_ns);
        let end = self.log.partition_point(|e| e.t_ns <= t1_ns);
        filter.newest(self.log[start..end.max(start)].iter(), limit)
    }

    /// The cameras with point clouds in the recording, by name.
    pub fn clouds(&self) -> Vec<String> {
        let mut cameras: Vec<String> = self
            .summary
            .channels
            .values()
            .filter_map(|channel| channel.topic.strip_prefix(CLOUDS).map(str::to_owned))
            .collect();
        cameras.sort();
        cameras
    }

    /// The newest cloud `camera` took at or before `at_ns`. `None` when the camera has
    /// no cloud that old.
    ///
    /// Reads from the file, only the part of it that holds that moment, and makes the
    /// cloud ready to thin, so it blocks.
    pub fn cloud(&self, camera: &str, at_ns: i64) -> Result<Option<RecordedCloud>, RecordError> {
        self.newest_cloud(format!("{CLOUDS}{camera}"), at_ns)
    }

    /// The cameras with what vision services found in 3D in the recording, by name.
    pub fn segmented(&self) -> Vec<String> {
        let mut cameras: Vec<String> = self
            .summary
            .channels
            .values()
            .filter_map(|channel| channel.topic.strip_prefix(SEGMENTS).map(str::to_owned))
            .collect();
        cameras.sort();
        cameras
    }

    /// The newest objects a vision service found in `camera`'s view at or before
    /// `at_ns`, with their points. `None` when the camera has none that old.
    ///
    /// Reads from the file, only the part of it that holds that moment, and makes each
    /// object's points ready to thin, so it blocks.
    pub fn segments(
        &self,
        camera: &str,
        at_ns: i64,
    ) -> Result<Option<RecordedSegments>, RecordError> {
        let Some((t_ns, scene)) = self.newest(&format!("{SEGMENTS}{camera}"), at_ns, |data| {
            serde_json::from_slice::<SceneMessage>(data).ok()
        })?
        else {
            return Ok(None);
        };
        // Written at the very same time as the objects.
        let points = self
            .newest(&format!("{SEGMENT_POINTS}{camera}"), t_ns, |data| {
                serde_json::from_slice::<CloudMessage>(data).ok()
            })?
            .filter(|(at, _)| *at == t_ns)
            .map(|(_, points)| points);
        Ok(read_back(&scene, points.as_ref()).map(|segments| RecordedSegments { t_ns, segments }))
    }

    /// The newest message under `topic` at or before `at_ns` that `read` can read, and
    /// its time.
    fn newest<T>(
        &self,
        topic: &str,
        at_ns: i64,
        mut read: impl FnMut(&[u8]) -> Option<T>,
    ) -> Result<Option<(i64, T)>, RecordError> {
        if !self.summary.channels.values().any(|c| c.topic == topic) {
            return Ok(None);
        }
        let path = &self.path;
        let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
        let reader = IndexedReader::new_with_options(
            &self.summary,
            IndexedReaderOptions::new()
                .with_order(ReadOrder::ReverseLogTime)
                .include_topics([topic.to_owned()])
                .ending_at(log_time(at_ns)),
        )
        .map_err(|e| RecordError::mcap(path, e))?;
        let mut found = None;
        read_messages(path, &mut file, reader, |header, data| {
            found = read(data).map(|read| (from_log_time(header.log_time), read));
            // The newest readable one is the one wanted.
            found.is_none()
        })?;
        Ok(found)
    }

    /// The newest cloud under `topic` at or before `at_ns`.
    fn newest_cloud(
        &self,
        topic: String,
        at_ns: i64,
    ) -> Result<Option<RecordedCloud>, RecordError> {
        if !self.summary.channels.values().any(|c| c.topic == topic) {
            return Ok(None);
        }
        let path = &self.path;
        let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
        let reader = IndexedReader::new_with_options(
            &self.summary,
            IndexedReaderOptions::new()
                .with_order(ReadOrder::ReverseLogTime)
                .include_topics([topic])
                .ending_at(log_time(at_ns)),
        )
        .map_err(|e| RecordError::mcap(path, e))?;
        let mut found = None;
        read_messages(path, &mut file, reader, |header, data| {
            let points = serde_json::from_slice::<CloudMessage>(data)
                .ok()
                .and_then(|message| message.points());
            if let Some(points) = points
                && let Ok(cloud) = Cloud::new(points)
            {
                found = Some(RecordedCloud {
                    t_ns: from_log_time(header.log_time),
                    cloud,
                });
            }
            // The newest readable one is the one wanted.
            found.is_none()
        })?;
        Ok(found)
    }

    /// The cameras with pictures in the recording, by name.
    pub fn cameras(&self) -> Vec<String> {
        let mut cameras: Vec<String> = self
            .summary
            .channels
            .values()
            .filter_map(|channel| channel.topic.strip_prefix(CAMERAS).map(str::to_owned))
            .collect();
        cameras.sort();
        cameras
    }

    /// The newest picture `camera` took at or before `at_ns`, from the sensor called
    /// `source` when it has pictures from that sensor nearby, else from whichever took
    /// the newest. `None` when the camera has no picture that old.
    ///
    /// Reads from the file, only the part of it that holds that moment.
    pub fn picture(
        &self,
        camera: &str,
        source: Option<&str>,
        at_ns: i64,
    ) -> Result<Option<RecordedPicture>, RecordError> {
        let path = &self.path;
        let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
        let reader = IndexedReader::new_with_options(
            &self.summary,
            IndexedReaderOptions::new()
                .with_order(ReadOrder::ReverseLogTime)
                .include_topics([format!("{CAMERAS}{camera}")])
                .ending_at(log_time(at_ns)),
        )
        .map_err(|e| RecordError::mcap(path, e))?;
        // Looked at newest first. A sensor wanted but not among the last few pictures
        // is taken to be missing, and the newest picture stands in for it.
        const NEARBY: usize = 16;
        let mut seen = 0;
        let mut newest: Option<(i64, PictureMessage)> = None;
        let mut wanted: Option<(i64, PictureMessage)> = None;
        let mut sources: Vec<String> = Vec::new();
        read_messages(path, &mut file, reader, |header, data| {
            seen += 1;
            if let Ok(message) = serde_json::from_slice::<PictureMessage>(data) {
                let t_ns = from_log_time(header.log_time);
                if !sources.iter().any(|s| s == message.source()) {
                    sources.push(message.source().to_owned());
                }
                if wanted.is_none() && source.is_some_and(|s| s == message.source()) {
                    wanted = Some((t_ns, message));
                } else if newest.is_none() {
                    newest = Some((t_ns, message));
                }
            }
            let looking = match source {
                Some(_) => wanted.is_none(),
                None => newest.is_none(),
            };
            seen < NEARBY && looking
        })?;
        sources.sort();
        let Some((t_ns, message)) = wanted.or(newest) else {
            return Ok(None);
        };
        let Some(image) = message.image() else {
            return Ok(None);
        };
        let seen = self.seen(camera, t_ns, &image.source)?;
        Ok(Some(RecordedPicture {
            t_ns,
            image,
            sources,
            seen,
        }))
    }

    /// What a vision service found in the picture `camera`'s sensor `source` took at
    /// `t_ns`, which is recorded at that very time.
    fn seen(&self, camera: &str, t_ns: i64, source: &str) -> Result<Option<Seen>, RecordError> {
        let topic = format!("{VISION}{camera}");
        if !self.summary.channels.values().any(|c| c.topic == topic) {
            return Ok(None);
        }
        let path = &self.path;
        let mut file = File::open(path).map_err(|e| RecordError::io(path, e))?;
        let reader = IndexedReader::new_with_options(
            &self.summary,
            IndexedReaderOptions::new()
                .include_topics([topic])
                .starting_at(log_time(t_ns))
                .ending_at(log_time(t_ns)),
        )
        .map_err(|e| RecordError::mcap(path, e))?;
        let mut found = None;
        read_messages(path, &mut file, reader, |_, data| {
            if let Ok(message) = serde_json::from_slice::<SeenMessage>(data)
                && message.source() == source
            {
                found = Some(message.seen());
            }
            found.is_none()
        })?;
        Ok(found)
    }
}
