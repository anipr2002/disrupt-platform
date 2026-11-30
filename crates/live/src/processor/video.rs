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

mod bitstream;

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
fn is_video(topic: &Topic) -> bool {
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
fn frame_of(topic: &Topic, data: &[u8]) -> Result<(Format, u64, Vec<u8>), String> {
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
                return Ok(Answer::Json(json!({
                    "seq": stream.mark.to_string(),
                    "waiting": "keyframe",
                    "problem": Json::Null,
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
            })
            .collect()
    }
}
