//! Video: compressed video for the Image panel, handed over as the frames that arrived,
//! untouched, from the last keyframe on. The panel decodes them with WebCodecs'
//! `VideoDecoder`, which the window's browser engine runs on the computer's own video
//! decoder; nothing is decoded here.
//!
//! Reads `foxglove.CompressedVideo` (`foxglove_msgs/CompressedVideo` on ROS 1 and 2) in
//! the four formats Foxglove names: `h264` and `h265` in Annex B, `vp9` and `av1`. The
//! frames go on as they came, but for one change Foxglove makes too: an H.264 keyframe's
//! SPS that does not say how many frames are reordered is rewritten to say none
//! (`bitstream::no_reordering`), or the decoder holds frames back. For
//! each topic a panel wants it holds the frames since the latest keyframe
//! ([`bitstream`]), up to [`MOST_HELD`] bytes. A live topic's first picture waits for
//! its next keyframe. In a recording, after a seek and when a topic is first wanted
//! (paused or playing), the frames from the keyframe before the moment shown are read
//! from the file, looking back 5 s and doubling to 60 s as Foxglove does, so the panel
//! can decode up to that moment instead of waiting for the next keyframe.
//!
//! Asked `{"topic":"/camera/h264","after":"41"}`, it answers with the frames after
//! `after`, the `seq` of the last frame the panel was given, waiting up to
//! [`LATEST_WAIT`] for one; or, when the panel has none yet or missed a frame it would
//! need, every frame from the latest keyframe. The bytes, little endian:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DVD1` |
//! | 4 | 4 | how many frames follow |
//! | 8 | 1 | 1 when the first frame starts over from a keyframe, 0 when it follows `after` |
//! | 9 | 3 | zero |
//!
//! then for each frame:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 8 | its number, `seq`; later frames larger |
//! | 8 | 8 | its log time, in nanoseconds |
//! | 16 | 8 | its own timestamp, in nanoseconds since 1970; the log time when it has none |
//! | 24 | 1 | 1 for a keyframe |
//! | 25 | 1 | length of the codec string: a keyframe's, else 0 |
//! | 26 | 2 | zero |
//! | 28 | 4 | length of the frame |
//! | 32 | | the codec string, for `VideoDecoder.configure`, in ASCII |
//! | | | the frame, as the message carried it |
//!
//! An answer holds at most [`MOST_ANSWER`] bytes of frames, and the panel asks again for
//! the rest. With nothing newer it answers `{"seq":"41","waiting":null,"problem":null}`.
//! With no keyframe to start from, it answers `"waiting":"keyframe"`, at once and with a
//! `seq` to ask after when the panel's `after` comes from before the topic's frames
//! began (a seek to before its first keyframe), so the panel shows nothing rather than a
//! picture from another moment. A topic whose frames cannot be read answers `"problem"`
//! saying why, counted in Problems. A topic the source does not offer is refused, saying
//! so.

pub(super) mod bitstream;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use disrupt_decode::Value;
use disrupt_files::Topics;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind, Level, Problem};
use crate::source::SourceView;
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Processor, Restart, Why};
use bitstream::Format;

/// The longest a request for newer frames waits for one.
pub const LATEST_WAIT: Duration = Duration::from_secs(1);

/// The most bytes of frames held for one topic. Keyframes further apart than this leave
/// the panel waiting for the next.
pub const MOST_HELD: usize = 64 << 20;

/// The most bytes of frames in one answer; the panel asks again for the rest.
pub const MOST_ANSWER: usize = 16 << 20;

/// How far back a seek first looks for a keyframe, and the furthest, as Foxglove looks.
const LOOK_BACK: Duration = Duration::from_secs(5);
const LOOK_BACK_MOST: Duration = Duration::from_secs(60);

/// The first four bytes of an answer of frames: `DVD1`.
pub const VIDEO_MAGIC: u32 = u32::from_le_bytes(*b"DVD1");

/// The schemas of compressed video.
pub const VIDEO_SCHEMAS: &[&str] = &[
    "foxglove.CompressedVideo",
    "foxglove_msgs/CompressedVideo",
    "foxglove_msgs/msg/CompressedVideo",
];

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `topic` carries compressed video.
pub(super) fn is_video(topic: &Topic) -> bool {
    VIDEO_SCHEMAS.contains(&topic.schema.as_str())
}

/// One frame, kept as it arrived.
#[derive(Debug, Clone)]
struct Frame {
    seq: u64,
    /// The `seq` of the frame before it on its topic, so a panel that had that one is
    /// known to need nothing before this.
    prev: Option<u64>,
    log_time: u64,
    stamp: u64,
    key: bool,
    codec: Option<Arc<str>>,
    data: Bytes,
}

/// A topic's frames since its latest keyframe.
#[derive(Debug, Default)]
struct Stream {
    /// A `seq` taken when the stream began, before any of its frames': a panel whose
    /// `after` is older knows nothing of this stream.
    mark: u64,
    frames: VecDeque<Frame>,
    bytes: usize,
    /// The `seq` of the last frame taken, whether held or not.
    last: Option<u64>,
    /// Frames taken while waiting for a keyframe.
    passed: u64,
    /// The latest log time the frames read back after a seek reach; frames the source
    /// sends up to then are those already read.
    read_until: Option<u64>,
}

impl Stream {
    fn new(mark: u64) -> Self {
        Self {
            mark,
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.bytes = 0;
    }

    fn push(&mut self, frame: Frame) {
        if frame.key {
            self.clear();
            self.passed = 0;
        } else if self.frames.is_empty() {
            // Nothing to decode it from: the panel waits for the next keyframe.
            self.passed += 1;
            self.last = Some(frame.seq);
            return;
        }
        self.bytes += frame.data.len();
        self.last = Some(frame.seq);
        self.frames.push_back(frame);
        if self.bytes > MOST_HELD {
            self.clear();
        }
    }
}

/// Frames of a topic that could not be read.
#[derive(Debug, Default)]
struct Failures {
    count: u64,
    last: Option<String>,
}

#[derive(Default)]
struct State {
    streams: HashMap<Arc<str>, Stream>,
    failures: HashMap<Arc<str>, Failures>,
    /// Topics a panel has asked for as video, so a seek reads back only those.
    asked: BTreeSet<Arc<str>>,
    /// Topics read back since the last restart.
    read_back: BTreeSet<Arc<str>>,
    /// The latest moment of the recording known: the last restart's, or a later
    /// message's log time.
    now: Option<u64>,
    /// Counts restarts, so a panel waiting for newer frames is answered at once.
    restarts: u64,
}

impl State {
    /// Whether `topic` has nothing to decode from yet and has not been read back since
    /// the last restart: in a recording, the keyframe before is in the file.
    fn wants_read_back(&self, topic: &str) -> bool {
        !self.read_back.contains(topic)
            && self
                .streams
                .get(topic)
                .is_none_or(|stream| stream.frames.is_empty())
    }
}

/// Video's processor.
pub(crate) struct Videos {
    source: SourceView,
    state: Mutex<State>,
    arrived: Condvar,
    seq: AtomicU64,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Videos {
        source: context.source.clone(),
        state: Mutex::new(State::default()),
        arrived: Condvar::new(),
        seq: AtomicU64::new(0),
    })
}

#[derive(Deserialize)]
struct Question {
    topic: String,
    /// The number of the last frame the panel was given, as a decimal string.
    #[serde(default)]
    after: Option<String>,
}

/// A time as a message carries it, `{sec, nsec}` or its kin, in nanoseconds.
fn time_ns(value: &Value) -> Option<u64> {
    let whole = |names: &[&str]| {
        names.iter().find_map(|name| match value.get(name)? {
            Value::Int(v) => u64::try_from(*v).ok(),
            Value::UInt(v) => Some(*v),
            _ => None,
        })
    };
    let sec = whole(&["sec", "secs", "seconds"])?;
    let nsec = whole(&["nsec", "nanosec", "nsecs", "nanos"]).unwrap_or(0);
    sec.checked_mul(1_000_000_000)?.checked_add(nsec)
}

/// The frame a message carries, or why it cannot be read.
pub(super) fn frame_of(topic: &Topic, data: &[u8]) -> Result<(Format, u64, Vec<u8>), String> {
    let decoder = topic
        .decoder
        .as_ref()
        .map_err(|why| format!("`{}` cannot be read: {why}", topic.name))?;
    let value = decoder.decode(data).map_err(|error| error.to_string())?;
    let format = match value.get("format") {
        Some(Value::String(name)) => Format::of(name)
            .ok_or_else(|| format!("`{name}` is not a video format this app plays"))?,
        _ => return Err("the message has no `format`".to_string()),
    };
    let stamp = value.get("timestamp").and_then(time_ns).unwrap_or(0);
    let Some(Value::Bytes(bytes)) = value.get("data") else {
        return Err("the message has no `data`".to_string());
    };
    Ok((format, stamp, bytes.clone()))
}

impl Videos {
    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Makes a frame of a message on `topic`, or counts why it cannot be read.
    fn frame(
        &self,
        state: &mut State,
        topic: &Arc<Topic>,
        log_time: u64,
        data: &[u8],
        prev: Option<u64>,
    ) -> Option<Frame> {
        match frame_of(topic, data) {
            Ok((format, stamp, mut bytes)) => {
                let kind = bitstream::read(format, &bytes);
                // Said to reorder no frames, a decoder shows each as soon as it is decoded.
                if format == Format::H264
                    && kind.key
                    && let Some(rewritten) = bitstream::no_reordering(&bytes)
                {
                    bytes = rewritten;
                }
                Some(Frame {
                    seq: self.next_seq(),
                    prev,
                    log_time,
                    stamp: if stamp == 0 { log_time } else { stamp },
                    key: kind.key,
                    codec: kind.codec.map(Arc::from),
                    data: Bytes::from(bytes),
                })
            }
            Err(why) => {
                let failures = state.failures.entry(Arc::clone(&topic.name)).or_default();
                failures.count += 1;
                failures.last = Some(why);
                None
            }
        }
    }

    /// Reads `topic`'s frames from the recording, from the last keyframe at or before
    /// `at` up to `at`, looking back 5 s and doubling to 60 s.
    fn read_back(&self, state: &mut State, topic: &Arc<Topic>, at: u64) {
        state.read_back.insert(Arc::clone(&topic.name));
        let Some(recording) = self.source.recording() else {
            return;
        };
        let topics = Topics::only([topic.name.to_string()]);
        let mut back = LOOK_BACK;
        loop {
            let from = at.saturating_sub(u64::try_from(back.as_nanos()).unwrap_or(u64::MAX));
            let range: RangeInclusive<u64> = from..=at;
            let mut stream = Stream::new(self.next_seq());
            let mut found = false;
            for message in recording.files.messages(&topics, range) {
                let message = match message {
                    Ok(message) => message,
                    Err(error) => {
                        let failures = state.failures.entry(Arc::clone(&topic.name)).or_default();
                        failures.count += 1;
                        failures.last = Some(error.to_string());
                        break;
                    }
                };
                let prev = stream.last;
                if let Some(frame) = self.frame(state, topic, message.log_time, &message.data, prev)
                {
                    found |= frame.key;
                    stream.push(frame);
                }
            }
            let reached_start = recording
                .time
                .as_ref()
                .is_some_and(|time| from <= *time.start());
            if found || back >= LOOK_BACK_MOST || reached_start {
                stream.read_until = Some(at);
                state.streams.insert(Arc::clone(&topic.name), stream);
                return;
            }
            back = (back * 2).min(LOOK_BACK_MOST);
        }
    }

    /// The frames to send a panel that was last given `after`, or why there are none.
    fn frames_after(&self, stream: &Stream, after: Option<u64>) -> Option<(bool, Vec<Frame>)> {
        let first = stream.frames.front()?;
        if !first.key {
            return None;
        }
        let follows = after.and_then(|after| {
            if stream.last.is_some_and(|last| last <= after) {
                return Some(stream.frames.len());
            }
            stream
                .frames
                .iter()
                .position(|frame| frame.seq > after)
                .filter(|&at| stream.frames[at].prev == Some(after))
        });
        let (fresh, from) = match follows {
            Some(at) => (false, at),
            None => (true, 0),
        };
        let mut out = Vec::new();
        let mut bytes = 0;
        for frame in stream.frames.iter().skip(from) {
            if !out.is_empty() && bytes + frame.data.len() > MOST_ANSWER {
                break;
            }
            bytes += frame.data.len();
            out.push(frame.clone());
        }
        Some((fresh, out))
    }
}

fn encode(fresh: bool, frames: &[Frame]) -> Vec<u8> {
    let size: usize = frames
        .iter()
        .map(|f| 32 + f.codec.as_ref().map_or(0, |c| c.len()) + f.data.len())
        .sum();
    let mut out = Vec::with_capacity(12 + size);
    out.extend_from_slice(&VIDEO_MAGIC.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(frames.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&[u8::from(fresh), 0, 0, 0]);
    for frame in frames {
        let codec = frame.codec.as_deref().unwrap_or("").as_bytes();
        let codec = &codec[..codec.len().min(255)];
        out.extend_from_slice(&frame.seq.to_le_bytes());
        out.extend_from_slice(&frame.log_time.to_le_bytes());
        out.extend_from_slice(&frame.stamp.to_le_bytes());
        out.push(u8::from(frame.key));
        out.push(u8::try_from(codec.len()).unwrap_or(u8::MAX));
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(
            &u32::try_from(frame.data.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(codec);
        out.extend_from_slice(&frame.data);
    }
    out
}

impl Processor for Videos {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        let mut any = false;
        let recording = self.source.recording().is_some();
        for message in messages {
            if !is_video(&message.topic) {
                continue;
            }
            state.now = Some(
                state
                    .now
                    .map_or(message.log_time, |now| now.max(message.log_time)),
            );
            let name = Arc::clone(&message.topic.name);
            // A topic first wanted in a recording starts at a frame the decoder cannot
            // start from: read back from the keyframe before it, this frame included,
            // rather than wait for the next keyframe, which may be seconds away.
            if recording && state.wants_read_back(&name) {
                self.read_back(&mut state, &message.topic, message.log_time);
                any = true;
                continue;
            }
            let stream = state
                .streams
                .entry(Arc::clone(&name))
                .or_insert_with(|| Stream::new(self.next_seq()));
            if stream
                .read_until
                .is_some_and(|until| message.log_time <= until)
            {
                continue;
            }
            let prev = stream.last;
            if let Some(frame) = self.frame(
                &mut state,
                &message.topic,
                message.log_time,
                &message.data,
                prev,
            ) {
                state.streams.entry(name).or_default().push(frame);
                any = true;
            }
        }
        drop(state);
        if any {
            self.arrived.notify_all();
        }
    }

    fn restart(&self, restart: &Restart) {
        let mut state = lock(&self.state);
        state.streams.clear();
        state.read_back.clear();
        state.restarts += 1;
        state.now = restart.at_ns;
        if restart.why != Why::Reconnected
            && let Some(at) = restart.at_ns
            && self.source.recording().is_some()
        {
            let wanted = self.source.wanted();
            let asked: Vec<Arc<str>> = state
                .asked
                .iter()
                .filter(|name| wanted.contains(&***name))
                .cloned()
                .collect();
            for name in asked {
                if let Some(topic) = self.source.topic(&name).filter(|t| is_video(t)) {
                    self.read_back(&mut state, &topic, at);
                }
            }
        }
        drop(state);
        self.arrived.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let after = question
            .after
            .as_deref()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "after must be a whole number in a string".to_string())?;
        let name = question.topic.as_str();
        let Some(topic) = self.source.topic(name) else {
            return Err(format!("The source offers no topic `{name}` now"));
        };
        if !is_video(&topic) {
            return Err(format!(
                "`{name}` is {}, not compressed video",
                if topic.schema.is_empty() {
                    "of no schema"
                } else {
                    &topic.schema
                }
            ));
        }
        let deadline = Instant::now() + LATEST_WAIT;
        let mut state = lock(&self.state);
        if !state.asked.contains(&topic.name) {
            state.asked.insert(Arc::clone(&topic.name));
        }
        // A recording shown before this panel asked, or whose frames since then hold no
        // keyframe: read back to the moment shown.
        if self.source.recording().is_some()
            && state.wants_read_back(&topic.name)
            && let Some(now) = state.now
        {
            self.read_back(&mut state, &topic, now);
        }
        let restarts = state.restarts;
        loop {
            let stream = state.streams.get(&topic.name);
            if let Some(stream) = stream
                && let Some((fresh, frames)) = self.frames_after(stream, after)
                && !frames.is_empty()
            {
                return Ok(Answer::Binary(encode(fresh, &frames)));
            }
            // No keyframe to start from: a panel that knows nothing of this stream yet
            // (a seek before the topic's first keyframe, a live topic just wanted) is
            // told at once, so it does not show a picture from another moment; told,
            // it waits for one like any other.
            let waiting_for_key = stream.is_some_and(|s| s.frames.is_empty());
            if let Some(stream) = stream
                && waiting_for_key
                && after.is_none_or(|after| after < stream.mark)
            {
                // Frames that could not be read are why none is a keyframe yet.
                let problem = state
                    .failures
                    .get(&topic.name)
                    .and_then(|failures| failures.last.clone());
                return Ok(Answer::Json(json!({
                    "seq": stream.mark.to_string(),
                    "waiting": "keyframe",
                    "problem": problem,
                })));
            }
            let left = deadline.checked_duration_since(Instant::now());
            if state.restarts != restarts || left.is_none() {
                let problem = state
                    .failures
                    .get(&topic.name)
                    .and_then(|failures| failures.last.clone());
                return Ok(Answer::Json(json!({
                    "seq": after.map(|seq| seq.to_string()),
                    "waiting": if waiting_for_key { Json::from("keyframe") } else { Json::Null },
                    "problem": problem,
                })));
            }
            state = self
                .arrived
                .wait_timeout(state, left.unwrap_or_default())
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut failed: Vec<(&Arc<str>, &Failures)> = state
            .failures
            .iter()
            .filter(|(_, failures)| failures.count > 0)
            .collect();
        failed.sort_by(|a, b| a.0.cmp(b.0));
        failed
            .into_iter()
            .map(|(topic, failures)| Problem {
                level: Level::Error,
                kind: Kind::Decoding,
                topic: Some(topic.to_string()),
                message: format!(
                    "{} {} on `{topic}` could not be read: {}",
                    failures.count,
                    if failures.count == 1 {
                        "video frame"
                    } else {
                        "video frames"
                    },
                    failures.last.as_deref().unwrap_or("no reason given"),
                ),
                count: Some(failures.count),
                from_ns: None,
                until_ns: None,
                action: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::bitstream::tests::{access_units, fixture};
    use super::*;
    use crate::source::Feed;
    use crate::testing::{self, Ros1};

    const DEFINITION: &str = "time timestamp\nstring frame_id\nuint8[] data\nstring format\n";
    const SCHEMA: &str = "foxglove_msgs/CompressedVideo";
    const TOPIC: &str = "/camera/h264";
    /// Log times of the frames of a recording: a frame every 100 ms from 1 s.
    const START: u64 = 1_000_000_000;
    const EVERY: u64 = 100_000_000;

    fn topic() -> Arc<Topic> {
        testing::ros1_topic(TOPIC, SCHEMA, DEFINITION)
    }

    fn frame_message(format: &str, stamp_ns: u64, data: &[u8]) -> Vec<u8> {
        Ros1::default()
            .time(stamp_ns)
            .string("camera")
            .bytes(data)
            .string(format)
            .done()
    }

    /// Video seeing a live source offering `topic` and `/greeting`.
    fn live() -> (Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(
            Some("ws://robot:8765".into()),
            None,
            vec![
                topic(),
                testing::ros1_topic("/greeting", "std_msgs/String", "string data\n"),
            ],
        );
        let videos = make(&testing::context(&feed));
        (feed, videos)
    }

    /// The frames of `file`, an H.264 stream from a real encoder, as messages of
    /// `topic` stamped 5 ms before they were logged.
    fn h264(file: &str, topic: &Arc<Topic>) -> Vec<Message> {
        access_units(&fixture(file), false)
            .into_iter()
            .enumerate()
            .map(|(i, unit)| {
                let log_time = START + EVERY * i as u64;
                let data = frame_message("h264", log_time - 5_000_000, &unit);
                testing::message(topic, log_time, data)
            })
            .collect()
    }

    /// One frame of an answer, as the panel reads it.
    #[derive(Debug, PartialEq)]
    struct Sent {
        seq: u64,
        log_time: u64,
        stamp: u64,
        key: bool,
        codec: String,
        data: Vec<u8>,
    }

    /// An answer of frames read back as `DVD1` lays it out: whether it starts over
    /// from a keyframe, and its frames.
    fn frames(bytes: &[u8]) -> (bool, Vec<Sent>) {
        let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4"));
        let u64_at = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8"));
        assert_eq!(&bytes[..4], b"DVD1");
        let count = u32_at(4);
        assert_eq!(&bytes[9..12], &[0, 0, 0]);
        let fresh = match bytes[8] {
            0 => false,
            1 => true,
            other => panic!("fresh is {other}"),
        };
        let mut at = 12;
        let mut sent = Vec::new();
        for _ in 0..count {
            let codec_len = usize::from(bytes[at + 25]);
            assert_eq!(&bytes[at + 26..at + 28], &[0, 0]);
            let length = usize::try_from(u32_at(at + 28)).expect("fits");
            let codec = &bytes[at + 32..at + 32 + codec_len];
            let data = &bytes[at + 32 + codec_len..at + 32 + codec_len + length];
            sent.push(Sent {
                seq: u64_at(at),
                log_time: u64_at(at + 8),
                stamp: u64_at(at + 16),
                key: bytes[at + 24] == 1,
                codec: String::from_utf8(codec.to_vec()).expect("ASCII"),
                data: data.to_vec(),
            });
            at += 32 + codec_len + length;
        }
        assert_eq!(at, bytes.len(), "nothing after the frames");
        (fresh, sent)
    }

    /// Each frame's log time, as a frame number of the recording.
    fn numbers(sent: &[Sent]) -> Vec<u64> {
        sent.iter().map(|f| (f.log_time - START) / EVERY).collect()
    }

    fn unit_of(message: &Message) -> Vec<u8> {
        match frame_of(&message.topic, &message.data) {
            Ok((_, _, data)) => data,
            Err(why) => panic!("{why}"),
        }
    }

    #[test]
    fn live_topic_should_say_it_waits_for_a_keyframe_until_one_comes() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        // Frames 1 to 4 follow a keyframe this app never had.
        videos.take(&messages[1..5]);

        let answer = testing::ask_json(&*videos, json!({"topic": TOPIC}));

        assert_eq!(answer["waiting"], "keyframe");
        assert_eq!(answer["problem"], Json::Null);
        assert!(answer["seq"].is_string());
    }

    #[test]
    fn keyframe_should_be_sent_with_its_codec_and_the_frames_after_it_as_they_came() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[1..8]);

        let (fresh, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert!(fresh);
        assert_eq!(numbers(&sent), [5, 6, 7]);
        assert!(sent[0].key);
        assert_eq!(sent[0].codec, "avc1.42c00d");
        assert!(!sent[1].key && sent[1].codec.is_empty());
        for (frame, message) in sent.iter().zip(&messages[5..8]) {
            assert_eq!(frame.data, unit_of(message));
            assert_eq!(frame.stamp, message.log_time - 5_000_000);
        }
        assert!(sent.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    }

    #[test]
    fn frame_without_a_timestamp_should_be_stamped_with_its_log_time() {
        let (_feed, videos) = live();
        let unit = access_units(&fixture("h264-x264.h264"), false).remove(0);
        videos.take(&[testing::message(
            &topic(),
            START,
            frame_message("h264", 0, &unit),
        )]);

        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert_eq!(sent[0].stamp, START);
    }

    #[test]
    fn panel_that_has_the_last_frame_sent_should_be_sent_only_the_newer_ones() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..2]);
        let (_, first) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        videos.take(&messages[2..4]);

        let after = first[1].seq.to_string();
        let (fresh, sent) = frames(&testing::ask_binary(
            &*videos,
            json!({"topic": TOPIC, "after": after}),
        ));

        assert!(!fresh);
        assert_eq!(numbers(&sent), [2, 3]);
    }

    #[test]
    fn panel_that_missed_the_last_frame_before_a_keyframe_should_start_again_from_it() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..4]);
        let (_, first) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        // Frame 4 comes and goes before the panel asks again: it never has it.
        videos.take(&messages[4..7]);

        let after = first[3].seq.to_string();
        let answer = testing::ask_binary(&*videos, json!({"topic": TOPIC, "after": after}));
        let (fresh, sent) = frames(&answer);

        assert!(fresh);
        assert_eq!(numbers(&sent), [5, 6]);
    }

    #[test]
    fn panel_that_had_the_last_frame_before_a_keyframe_should_go_on_from_it() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..5]);
        let (_, first) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        videos.take(&messages[5..7]);

        let after = first[4].seq.to_string();
        let answer = testing::ask_binary(&*videos, json!({"topic": TOPIC, "after": after}));
        let (fresh, sent) = frames(&answer);

        assert!(!fresh);
        assert_eq!(numbers(&sent), [5, 6]);
    }

    #[test]
    fn next_keyframe_should_let_go_of_the_frames_before_it() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages);

        let (fresh, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert!(fresh);
        assert_eq!(numbers(&sent), [5, 6, 7, 8, 9]);
    }

    #[test]
    fn keyframe_from_videotoolbox_should_be_sent_saying_no_frame_is_reordered() {
        let (_feed, videos) = live();
        let messages = h264("h264-videotoolbox.h264", &topic());
        videos.take(&messages[..2]);

        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        let key = unit_of(&messages[0]);
        assert_ne!(sent[0].data, key);
        assert_eq!(Some(sent[0].data.clone()), bitstream::no_reordering(&key));
        assert_eq!(sent[0].codec, "avc1.4d000d");
        assert_eq!(sent[1].data, unit_of(&messages[1]));
    }

    #[test]
    fn panel_with_every_frame_should_be_told_nothing_newer_came() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..2]);
        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        let after = sent[1].seq.to_string();
        let started = Instant::now();

        let answer = testing::ask_json(&*videos, json!({"topic": TOPIC, "after": after}));

        assert!(started.elapsed() >= LATEST_WAIT - Duration::from_millis(50));
        assert_eq!(
            answer,
            json!({"seq": after, "waiting": null, "problem": null})
        );
    }

    #[test]
    fn panel_waiting_for_newer_frames_should_be_answered_as_soon_as_one_comes() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..1]);
        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        let later = Arc::clone(&videos);
        let next = messages[1].clone();
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            later.take(&[next]);
        });
        let started = Instant::now();

        let after = sent[0].seq.to_string();
        let answer = testing::ask_binary(&*videos, json!({"topic": TOPIC, "after": after}));

        sender.join().expect("sent");
        assert!(started.elapsed() < LATEST_WAIT);
        assert_eq!(numbers(&frames(&answer).1), [1]);
    }

    #[test]
    fn restart_should_answer_a_waiting_panel_at_once_with_nothing() {
        let (_feed, videos) = live();
        let messages = h264("h264-x264.h264", &topic());
        videos.take(&messages[..1]);
        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));
        let after = sent[0].seq.to_string();
        let later = Arc::clone(&videos);
        let restarting = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            later.restart(&Restart {
                why: Why::Reconnected,
                at_ns: None,
                epoch: 2,
            });
        });
        let started = Instant::now();

        let answer = testing::ask_json(&*videos, json!({"topic": TOPIC, "after": after}));

        restarting.join().expect("restarted");
        assert!(started.elapsed() < LATEST_WAIT);
        assert_eq!(answer["waiting"], Json::Null);
    }

    #[test]
    fn frame_that_cannot_be_read_should_be_counted_and_said() {
        let (_feed, videos) = live();
        let topic = topic();
        videos.take(&[
            testing::message(&topic, START, frame_message("mjpeg", 0, &[1, 2])),
            testing::message(&topic, START + 1, vec![1, 2, 3]),
        ]);

        let problems = videos.problems();
        let started = Instant::now();
        let answer = testing::ask_json(&*videos, json!({"topic": TOPIC}));

        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].count, Some(2));
        assert_eq!(problems[0].topic.as_deref(), Some(TOPIC));
        assert!(
            problems[0]
                .message
                .starts_with("2 video frames on `/camera/h264` could not be read: "),
            "{}",
            problems[0].message
        );
        assert!(started.elapsed() < LATEST_WAIT / 2);
        assert_eq!(answer["waiting"], "keyframe");
        assert!(answer["problem"].is_string(), "{answer}");
    }

    #[test]
    fn format_this_app_does_not_play_should_say_so() {
        let topic = topic();

        let why = frame_of(&topic, &frame_message("mjpeg", 0, &[1])).err();

        assert_eq!(
            why.as_deref(),
            Some("`mjpeg` is not a video format this app plays")
        );
    }

    #[test]
    fn topic_the_source_does_not_offer_should_be_refused_naming_it() {
        let (_feed, videos) = live();

        let refused = testing::ask(&*videos, json!({"topic": "/nowhere"})).err();

        assert_eq!(
            refused.as_deref(),
            Some("The source offers no topic `/nowhere` now")
        );
    }

    #[test]
    fn topic_that_is_not_video_should_be_refused_naming_its_type() {
        let (_feed, videos) = live();

        let refused = testing::ask(&*videos, json!({"topic": "/greeting"})).err();

        assert_eq!(
            refused.as_deref(),
            Some("`/greeting` is std_msgs/String, not compressed video")
        );
    }

    #[test]
    fn messages_of_other_topics_should_be_passed_over() {
        let (_feed, videos) = live();
        let greeting = testing::ros1_topic("/greeting", "std_msgs/String", "string data\n");

        videos.take(&[testing::message(
            &greeting,
            START,
            Ros1::default().string("hi").done(),
        )]);

        assert!(videos.problems().is_empty());
    }

    /// Video seeing a recording of `messages` on `topic`, kept in `folder`.
    fn recording(folder: &tempfile::TempDir, messages: &[Message]) -> (Feed, Arc<dyn Processor>) {
        let file = folder.path().join("video.mcap");
        let frames: Vec<(u64, Vec<u8>)> = messages
            .iter()
            .map(|message| (message.log_time, message.data.to_vec()))
            .collect();
        testing::write_mcap_ros1(&file, &[(TOPIC, SCHEMA, DEFINITION, frames)]);
        let path = file.to_string_lossy().into_owned();
        let recorded = crate::files::open_recorded(std::slice::from_ref(&path)).expect("opens");
        let feed = testing::feed();
        feed.open(Some(path), Some(Arc::new(recorded)), vec![topic()]);
        feed.set_wanted([TOPIC.to_string()].into());
        let videos = make(&testing::context(&feed));
        (feed, videos)
    }

    #[test]
    fn topic_first_wanted_in_a_recording_should_be_read_back_from_the_keyframe_before() {
        let folder = tempfile::tempdir().expect("a folder");
        let messages = h264("h264-x264.h264", &topic());
        let (_feed, videos) = recording(&folder, &messages);

        // Playing, the first frame handed on is frame 7.
        videos.take(&messages[7..8]);
        let (fresh, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert!(fresh);
        assert_eq!(numbers(&sent), [5, 6, 7]);
        assert_eq!(sent[0].codec, "avc1.42c00d");
    }

    #[test]
    fn frames_read_back_should_not_be_taken_again_when_the_source_hands_them_on() {
        let folder = tempfile::tempdir().expect("a folder");
        let messages = h264("h264-x264.h264", &topic());
        let (_feed, videos) = recording(&folder, &messages);
        videos.take(&messages[7..8]);

        videos.take(&messages[7..9]);
        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert_eq!(numbers(&sent), [5, 6, 7, 8]);
    }

    #[test]
    fn recording_shown_before_the_panel_asked_should_be_read_back_to_the_moment_shown() {
        let folder = tempfile::tempdir().expect("a folder");
        let messages = h264("h264-x264.h264", &topic());
        let (_feed, videos) = recording(&folder, &messages);
        videos.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(START + 3 * EVERY),
            epoch: 2,
        });

        let (fresh, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert!(fresh);
        assert_eq!(numbers(&sent), [0, 1, 2, 3]);
    }

    #[test]
    fn seek_should_read_back_a_topic_a_panel_asked_for_from_the_keyframe_before() {
        let folder = tempfile::tempdir().expect("a folder");
        let messages = h264("h264-x264.h264", &topic());
        let (_feed, videos) = recording(&folder, &messages);
        videos.take(&messages[..2]);
        let _ = testing::ask_binary(&*videos, json!({"topic": TOPIC}));

        videos.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(START + 8 * EVERY),
            epoch: 2,
        });
        let (fresh, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        assert!(fresh);
        assert_eq!(numbers(&sent), [5, 6, 7, 8]);
    }

    #[test]
    fn seek_to_before_the_first_keyframe_should_say_at_once_that_it_waits_for_one() {
        let folder = tempfile::tempdir().expect("a folder");
        let messages = h264("h264-x264.h264", &topic());
        let (_feed, videos) = recording(&folder, &messages);
        videos.take(&messages[..2]);
        let (_, before) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        videos.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(START - EVERY),
            epoch: 2,
        });
        let started = Instant::now();
        let after = before[1].seq.to_string();
        let answer = testing::ask_json(&*videos, json!({"topic": TOPIC, "after": after}));

        assert!(started.elapsed() < LATEST_WAIT / 2);
        assert_eq!(answer["waiting"], "keyframe");
        let mark: u64 = answer["seq"]
            .as_str()
            .expect("a seq")
            .parse()
            .expect("a number");
        assert!(mark > before[1].seq);
    }

    #[test]
    fn keyframe_further_back_than_five_seconds_should_be_found_by_looking_further() {
        let folder = tempfile::tempdir().expect("a folder");
        // A frame every 2 s: the keyframes are 10 s apart.
        let messages: Vec<Message> = h264("h264-x264.h264", &topic())
            .into_iter()
            .enumerate()
            .map(|(i, message)| Message {
                log_time: START + 2_000_000_000 * i as u64,
                ..message
            })
            .collect();
        let (_feed, videos) = recording(&folder, &messages);

        videos.take(&messages[9..10]);
        let (_, sent) = frames(&testing::ask_binary(&*videos, json!({"topic": TOPIC})));

        let numbers: Vec<u64> = sent
            .iter()
            .map(|f| (f.log_time - START) / 2_000_000_000)
            .collect();
        assert_eq!(numbers, [5, 6, 7, 8, 9]);
    }

    /// A frame answer starting over from a keyframe with its codec string, then two
    /// frames after it, one with a timestamp of its own and one without. The frames are
    /// cut down to their parameter sets and a few bytes of each slice, so the file stays
    /// small: the layout carries them untouched. The desktop app's reader is tested
    /// against the same bytes; after a deliberate change to the layout, write it again
    /// with `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture`.
    #[test]
    fn frames_should_match_the_fixture_shared_with_the_reader() {
        let (_feed, videos) = live();
        let key = access_units(&fixture("h264-x264.h264"), false).remove(0);
        // The access unit delimiter, SPS and PPS of x264's first frame, and its IDR
        // slice's first bytes.
        let idr = key
            .windows(4)
            .position(|w| w == [0, 0, 1, 0x65])
            .expect("an IDR slice");
        let mut keyframe = key[..idr].to_vec();
        keyframe.extend_from_slice(&[0, 0, 1, 0x65, 0x88, 0x84, 0x00, 0x21]);
        let topic = topic();
        videos.take(&[
            testing::message(
                &topic,
                START,
                frame_message("h264", START - 5_000_000, &keyframe),
            ),
            testing::message(
                &topic,
                START + EVERY,
                frame_message("h264", START + 95_000_000, &[0, 0, 0, 1, 0x41, 0x9a, 0x02]),
            ),
            testing::message(
                &topic,
                START + 2 * EVERY,
                frame_message("h264", 0, &[0, 0, 0, 1, 0x41, 0x9a, 0x04, 0x08, 0x10]),
            ),
        ]);

        let bytes = testing::ask_binary(&*videos, json!({"topic": TOPIC}));

        let (fresh, sent) = frames(&bytes);
        assert!(fresh && sent[0].key && sent[0].codec == "avc1.42c00d");
        testing::fixture("answers/video.bin", &bytes);
    }
}
