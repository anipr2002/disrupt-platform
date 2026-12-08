//! Filmstrips: a camera's pictures along its track, at the track's height.
//!
//! The timeline asks for the pictures at a row of times across its view, one row of
//! slots a track. Each slot shows the latest picture logged at or before its time: for
//! pictures (`sensor_msgs/Image`, `CompressedImage`, Foxglove's `RawImage` and
//! `CompressedImage`) found among the message times the timeline already holds, read
//! from the file by its time, and decoded and scaled through `disrupt_images` to fit the
//! height asked; for compressed video, the latest keyframe, as it was recorded, for the
//! timeline to decode with WebCodecs as the Image panel does (nothing decodes video
//! here). Which of a video topic's messages are keyframes is found by reading the topic
//! once, on a thread of its own, the first time its strip is asked for.
//!
//! What was made is kept, up to [`KEPT_BYTES`], so scrubbing back costs nothing; the
//! least recently used goes first. At most [`MOST_MADE`] pictures are made for one
//! answer: the rest are left for the next question, so no answer holds the timeline up.
//!
//! A live source's cameras have filmstrips too, from what arrives while a panel takes
//! them ([`LiveFilm`]): a picture at most every [`LIVE_EVERY_NS`], or each keyframe of a
//! video, as it arrived, made only when a strip asks for it. They are kept as long as
//! the timeline keeps the source's times, within [`LIVE_KEPT_BYTES`] across cameras:
//! past that, the camera holding most lets go of every other picture and keeps them
//! twice as far apart from then on, so a long history stays covered, more thinly.
//!
//! Asked `{"what": "film", "topic", "times_ns": ["…"], "height": 44, "have": ["…"]}`,
//! it answers `DFS1`, little-endian:
//!
//! | Bytes | What |
//! |---|---|
//! | 4 | `DFS1` |
//! | 4 | `u32` slots, as many as times asked |
//! | 4 | `u32` pictures that follow |
//! | 4 | `u32` flags: [`FINDING_KEYS`] while a video topic's keyframes are being found |
//! | 8 × slots | `u64` the log time of the picture each slot shows, 0 for none |
//!
//! then each picture not in `have` (log times the timeline holds already), once:
//!
//! | Bytes | What |
//! |---|---|
//! | 8 | `u64` its log time |
//! | 4 | `u32` 1: pixels, 2: a video keyframe |
//! | 4 | `u32` width, pixels; 0 for video |
//! | 4 | `u32` height, pixels; 0 for video |
//! | 4 | `u32` length of the codec string, video only |
//! | 4 | `u32` length of the data |
//! | 4 | `u32` zero |
//! | | the codec string, ASCII, for `VideoDecoder.configure` |
//! | | the data: rows of red, green, blue and alpha, or the frame as recorded |
//! | | zeros to a multiple of four bytes |

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use disrupt_files::Topics;
use disrupt_images::{Picture, Renderer, Request};

use crate::processor::video::bitstream::{self, Format};
use crate::processor::video::{frame_of, is_video};
use crate::source::{Recorded, SourceView};
use crate::topic::Topic;

use super::{lock, partition};

/// What a filmstrip answer starts with.
pub const FILM_MAGIC: &[u8; 4] = b"DFS1";
/// An answer's flag: the video topic's keyframes are still being found, so ask again.
pub const FINDING_KEYS: u32 = 1;
/// The most slots one question asks for: more than a screen holds at any height.
pub const MOST_SLOTS: usize = 512;
/// The most pictures made for one answer; the rest wait for the next question.
pub const MOST_MADE: usize = 12;
/// The tallest picture made, in pixels: a track is far shorter.
pub const MOST_HEIGHT: u32 = 512;
/// How many bytes of pictures made are kept.
pub const KEPT_BYTES: usize = 48 << 20;
/// How close together a live camera's pictures are kept, at first.
pub const LIVE_EVERY_NS: u64 = 250_000_000;
/// How many bytes of a live source's pictures and keyframes are kept, across cameras.
pub const LIVE_KEPT_BYTES: usize = 128 << 20;

/// The picture schemas the Image panel decodes, without `/msg/`.
const PICTURES: &[&str] = &[
    "sensor_msgs/Image",
    "sensor_msgs/CompressedImage",
    "foxglove.RawImage",
    "foxglove.CompressedImage",
    "foxglove_msgs/RawImage",
    "foxglove_msgs/CompressedImage",
];

/// Whether `topic` carries pictures a filmstrip shows.
pub fn is_picture(topic: &Topic) -> bool {
    PICTURES.contains(&topic.schema.replace("/msg/", "/").as_str())
}

/// Whether `topic` has a filmstrip: pictures or compressed video.
pub fn is_filmed(topic: &Topic) -> bool {
    is_video(topic) || is_picture(topic)
}

/// Refuses a topic with no filmstrip, saying why.
fn check(topic: &Topic) -> Result<(), String> {
    if is_filmed(topic) {
        Ok(())
    } else {
        Err(format!(
            "`{}` ({}) holds no pictures or video",
            topic.name, topic.schema
        ))
    }
}

/// A live camera's pictures, or a live video's keyframes, as they arrived, in log-time
/// order.
#[derive(Debug)]
pub(super) struct LiveFilm {
    kept: VecDeque<(u64, Bytes)>,
    /// How close together pictures are kept, doubled each time the strip is thinned.
    every: u64,
    bytes: usize,
}

impl Default for LiveFilm {
    fn default() -> Self {
        LiveFilm {
            kept: VecDeque::new(),
            every: LIVE_EVERY_NS,
            bytes: 0,
        }
    }
}

impl LiveFilm {
    /// Keeps `data`, a message of `topic` logged at `log_ns`, if it is at least
    /// [`LiveFilm::every`] after the newest kept and, for video, a keyframe. One that
    /// arrives out of order is passed over: the strip is thinned anyway.
    pub(super) fn take(&mut self, topic: &Topic, log_ns: u64, data: &Bytes) {
        if self
            .kept
            .back()
            .is_some_and(|(newest, _)| log_ns < newest.saturating_add(self.every))
        {
            return;
        }
        if is_video(topic) {
            let Ok((format, _, frame)) = frame_of(topic, data) else {
                return;
            };
            if !bitstream::read(format, &frame).key {
                return;
            }
        }
        self.bytes += data.len();
        self.kept.push_back((log_ns, data.clone()));
    }

    /// Lets go of what was logged before `oldest`.
    pub(super) fn forget_before(&mut self, oldest: u64) {
        while self.kept.front().is_some_and(|(t, _)| *t < oldest) {
            if let Some((_, gone)) = self.kept.pop_front() {
                self.bytes -= gone.len();
            }
        }
    }

    /// Lets go of every other picture, keeping the newest, and keeps them twice as far
    /// apart from now on. Whether anything was let go of.
    pub(super) fn thin(&mut self) -> bool {
        if self.kept.len() < 2 {
            return false;
        }
        let newest = self.kept.len() - 1;
        let mut at = 0;
        let bytes = &mut self.bytes;
        self.kept.retain(|(_, data)| {
            let keep = (newest - at).is_multiple_of(2);
            at += 1;
            if !keep {
                *bytes -= data.len();
            }
            keep
        });
        self.every = self.every.saturating_mul(2);
        true
    }

    /// The bytes kept.
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    /// The log times kept, and the message kept at each.
    pub(super) fn copy(&self) -> (Vec<u64>, Vec<Bytes>) {
        self.kept.iter().cloned().unzip()
    }
}

/// A picture made for a filmstrip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Made {
    /// Pixels, `width × height × 4` bytes of red, green, blue and alpha.
    Pixels {
        width: u32,
        height: u32,
        pixels: Arc<[u8]>,
    },
    /// A video keyframe as recorded, and how to configure a decoder for it.
    Key { codec: Arc<str>, data: Bytes },
}

impl Made {
    fn bytes(&self) -> usize {
        match self {
            Made::Pixels { pixels, .. } => pixels.len(),
            Made::Key { data, codec } => data.len() + codec.len(),
        }
    }
}

/// An answer, laid out as `DFS1` (see the module's comment).
pub fn encode(slots: &[u64], pictures: &[(u64, Made)], finding: bool) -> Vec<u8> {
    let u32_of = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let mut out = Vec::new();
    out.extend_from_slice(FILM_MAGIC);
    out.extend_from_slice(&u32_of(slots.len()));
    out.extend_from_slice(&u32_of(pictures.len()));
    out.extend_from_slice(&if finding { FINDING_KEYS } else { 0 }.to_le_bytes());
    for slot in slots {
        out.extend_from_slice(&slot.to_le_bytes());
    }
    for (log_ns, made) in pictures {
        out.extend_from_slice(&log_ns.to_le_bytes());
        let (kind, width, height, codec, data): (u32, u32, u32, &[u8], &[u8]) = match made {
            Made::Pixels {
                width,
                height,
                pixels,
            } => (1, *width, *height, &[], pixels),
            Made::Key { codec, data } => (2, 0, 0, codec.as_bytes(), data),
        };
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&u32_of(codec.len()));
        out.extend_from_slice(&u32_of(data.len()));
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(codec);
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// The latest of `times` (in order) at or before each of `slots`, 0 where there is none.
pub fn latest_at(times: &[u64], slots: &[u64]) -> Vec<u64> {
    slots
        .iter()
        .map(|&slot| {
            let after = partition(times.len(), &|i| times[i], slot.saturating_add(1));
            after.checked_sub(1).map_or(0, |i| times[i])
        })
        .collect()
}

/// A video topic's keyframes as found so far.
#[derive(Debug, Default)]
struct Keys {
    generation: u64,
    done: bool,
    times: Arc<[u64]>,
}

/// What filmstrips keep: pictures made, most recently used last, and where each video
/// topic's keyframes are.
#[derive(Default)]
pub(super) struct Film {
    made: Mutex<Kept>,
    keys: Arc<Mutex<HashMap<String, Keys>>>,
    renderer: Mutex<Renderer>,
}

#[derive(Default)]
struct Kept {
    generation: u64,
    pictures: HashMap<(Arc<str>, u64, u32), Made>,
    order: VecDeque<(Arc<str>, u64, u32)>,
    bytes: usize,
}

impl Kept {
    fn get(&mut self, key: &(Arc<str>, u64, u32)) -> Option<Made> {
        let made = self.pictures.get(key)?.clone();
        if let Some(at) = self.order.iter().position(|k| k == key) {
            self.order.remove(at);
        }
        self.order.push_back(key.clone());
        Some(made)
    }

    fn put(&mut self, key: (Arc<str>, u64, u32), made: Made) {
        self.bytes += made.bytes();
        if let Some(old) = self.pictures.insert(key.clone(), made) {
            self.bytes -= old.bytes();
        } else {
            self.order.push_back(key);
        }
        while self.bytes > KEPT_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.pictures.remove(&oldest) {
                self.bytes -= gone.bytes();
            }
        }
    }
}

/// A question for a filmstrip, read.
pub(super) struct Asked<'a> {
    pub topic: &'a Arc<Topic>,
    pub slots: &'a [u64],
    pub height: u32,
    pub have: &'a HashSet<u64>,
}

impl Film {
    /// The answer to `asked` about `recording`, whose message times by topic the
    /// timeline holds (`times`), or `None` while a video topic's keyframes are still
    /// being found.
    pub(super) fn answer(
        &self,
        source: &SourceView,
        recording: &Arc<Recorded>,
        times: &[u64],
        asked: &Asked<'_>,
    ) -> Result<Vec<u8>, String> {
        check(asked.topic)?;
        let keys = if is_video(asked.topic) {
            match self.keys(source, asked.topic, recording) {
                Some(keys) => keys,
                // Nothing to show until the keyframes are found: every slot empty.
                None => return Ok(encode(&vec![0; asked.slots.len()], &[], true)),
            }
        } else {
            Arc::from(times)
        };
        let only = Topics::only([asked.topic.name.to_string()]);
        self.answer_from(source.generation(), &keys, asked, |log_ns| match recording
            .files
            .messages(&only, log_ns..=log_ns)
            .next()
        {
            Some(message) => Ok(Some(message.map_err(|e| e.to_string())?.data)),
            None => Ok(None),
        })
    }

    /// The answer to `asked` about a live source's camera, from what its strip kept
    /// (`kept`, as [`LiveFilm::copy`] gives it; `None` for a camera nothing took).
    pub(super) fn answer_live(
        &self,
        generation: u64,
        kept: Option<(Vec<u64>, Vec<Bytes>)>,
        asked: &Asked<'_>,
    ) -> Result<Vec<u8>, String> {
        check(asked.topic)?;
        let (times, data) = kept.unwrap_or_default();
        self.answer_from(generation, &times, asked, |log_ns| {
            Ok(times.binary_search(&log_ns).ok().map(|at| data[at].clone()))
        })
    }

    /// The answer to `asked`, each slot showing the latest of `keys` at or before it,
    /// whose message `read` gives.
    fn answer_from(
        &self,
        generation: u64,
        keys: &[u64],
        asked: &Asked<'_>,
        read: impl Fn(u64) -> Result<Option<Bytes>, String>,
    ) -> Result<Vec<u8>, String> {
        let slots = latest_at(keys, asked.slots);
        let mut sent = HashSet::new();
        let mut pictures = Vec::new();
        let mut made_now = 0;
        for &log_ns in &slots {
            if log_ns == 0 || asked.have.contains(&log_ns) || !sent.insert(log_ns) {
                continue;
            }
            let key = (Arc::clone(&asked.topic.name), log_ns, asked.height);
            let kept = {
                let mut kept = lock(&self.made);
                if kept.generation != generation {
                    *kept = Kept {
                        generation,
                        ..Kept::default()
                    };
                }
                kept.get(&key)
            };
            let made = match kept {
                Some(made) => made,
                None if made_now < MOST_MADE => {
                    made_now += 1;
                    let Some(data) = read(log_ns)? else {
                        continue;
                    };
                    let Some(made) = self.make(asked.topic, &data, asked.height)? else {
                        continue;
                    };
                    lock(&self.made).put(key, made.clone());
                    made
                }
                None => continue,
            };
            pictures.push((log_ns, made));
        }
        Ok(encode(&slots, &pictures, false))
    }

    /// The picture or keyframe in `data`, a message of `topic`, made to fit `height`.
    fn make(&self, topic: &Topic, data: &[u8], height: u32) -> Result<Option<Made>, String> {
        if is_video(topic) {
            let (format, _, data) = frame_of(topic, data)?;
            let kind = bitstream::read(format, &data);
            let Some(codec) = kind.codec.filter(|_| kind.key) else {
                return Ok(None);
            };
            // As the Image panel's frames are: a decoder told nothing is reordered
            // shows the picture as soon as it is decoded.
            let data = if format == Format::H264 {
                bitstream::no_reordering(&data).unwrap_or(data)
            } else {
                data
            };
            return Ok(Some(Made::Key {
                codec: Arc::from(codec),
                data: Bytes::from(data),
            }));
        }
        let decoder = topic.decoder.as_ref().map_err(Clone::clone)?;
        let value = decoder.decode(data).map_err(|e| e.to_string())?;
        let picture = Picture::from_message(&value).map_err(|e| e.to_string())?;
        let shown = lock(&self.renderer)
            .render(&picture, &Request::fit(u32::MAX, height))
            .map_err(|e| e.to_string())?;
        Ok(Some(Made::Pixels {
            width: shown.width,
            height: shown.height,
            pixels: Arc::from(shown.pixels),
        }))
    }

    /// The log times of `topic`'s keyframes, starting to find them on a thread of their
    /// own the first time they are asked for; `None` until they are found.
    fn keys(
        &self,
        source: &SourceView,
        topic: &Arc<Topic>,
        recording: &Arc<Recorded>,
    ) -> Option<Arc<[u64]>> {
        let generation = source.generation();
        {
            let mut held = lock(&self.keys);
            if let Some(keys) = held.get(&*topic.name)
                && keys.generation == generation
            {
                return keys.done.then(|| Arc::clone(&keys.times));
            }
            held.insert(
                topic.name.to_string(),
                Keys {
                    generation,
                    done: false,
                    times: Arc::from([]),
                },
            );
        }
        let kept = Arc::clone(&self.keys);
        let source = source.clone();
        let topic = Arc::clone(topic);
        let name = topic.name.to_string();
        let recording = Arc::clone(recording);
        let spawned = std::thread::Builder::new()
            .name("disrupt-timeline-keys".into())
            .spawn(move || {
                let mut times = Vec::new();
                if let Some(range) = recording.time.clone() {
                    let only = Topics::only([topic.name.to_string()]);
                    for message in recording.files.messages(&only, range) {
                        if source.generation() != generation {
                            return;
                        }
                        let Ok(message) = message else { break };
                        if let Ok((format, _, data)) = frame_of(&topic, &message.data)
                            && bitstream::read(format, &data).key
                        {
                            times.push(message.log_time);
                        }
                    }
                }
                if let Some(keys) = lock(&kept).get_mut(&*topic.name)
                    && keys.generation == generation
                {
                    keys.times = Arc::from(times);
                    keys.done = true;
                }
            });
        if spawned.is_err()
            && let Some(keys) = lock(&self.keys).get_mut(&name)
        {
            keys.done = true;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_slot_should_show_the_latest_picture_at_or_before_it() {
        let times = [10, 20, 30];

        assert_eq!(latest_at(&times, &[5, 10, 15, 30, 99]), [0, 10, 10, 30, 30]);
    }

    #[test]
    fn encode_should_lay_out_slots_then_each_picture_padded_to_four_bytes() {
        let pictures = [
            (
                10,
                Made::Pixels {
                    width: 1,
                    height: 1,
                    pixels: Arc::from(&[1u8, 2, 3, 255][..]),
                },
            ),
            (
                30,
                Made::Key {
                    codec: Arc::from("avc1"),
                    data: Bytes::from_static(&[9, 9, 9]),
                },
            ),
        ];

        let bytes = encode(&[0, 10, 30], &pictures, false);

        let mut expected = b"DFS1".to_vec();
        for n in [3u32, 2, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [0u64, 10, 30, 10] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        for n in [1u32, 1, 1, 0, 4, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        expected.extend_from_slice(&[1, 2, 3, 255]);
        expected.extend_from_slice(&30u64.to_le_bytes());
        for n in [2u32, 0, 0, 4, 3, 0] {
            expected.extend_from_slice(&n.to_le_bytes());
        }
        expected.extend_from_slice(b"avc1");
        expected.extend_from_slice(&[9, 9, 9, 0]);
        assert_eq!(bytes, expected);
    }

    /// The bytes `apps/desktop/src/lib/timeline/film.ts` is tested against: three slots,
    /// a 2 × 1 picture and a keyframe whose data needs padding, at times past what a
    /// JavaScript number holds. After a deliberate change to the layout, write it again
    /// with `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture`.
    #[test]
    fn film_should_match_the_fixture_shared_with_the_reader() {
        let t = 1_700_000_000_123_456_789;
        let pictures = [
            (
                t,
                Made::Pixels {
                    width: 2,
                    height: 1,
                    pixels: Arc::from(&[255u8, 0, 0, 255, 0, 0, 255, 255][..]),
                },
            ),
            (
                t + 1,
                Made::Key {
                    codec: Arc::from("avc1.42c00d"),
                    data: Bytes::from_static(&[0, 0, 0, 1, 9, 16, 0]),
                },
            ),
        ];

        let bytes = encode(&[0, t, t + 1], &pictures, false);

        crate::testing::fixture("answers/film.bin", &bytes);
    }

    #[test]
    fn kept_pictures_should_let_the_least_recently_used_go_past_the_most_kept() {
        let mut kept = Kept::default();
        let big = |n: u8| Made::Pixels {
            width: 0,
            height: 0,
            pixels: Arc::from(vec![n; KEPT_BYTES / 2]),
        };
        let key = |t: u64| (Arc::<str>::from("/c"), t, 44);

        kept.put(key(1), big(1));
        kept.put(key(2), big(2));
        kept.get(&key(1));
        kept.put(key(3), big(3));

        assert!(kept.get(&key(1)).is_some());
        assert!(kept.get(&key(2)).is_none());
        assert!(kept.get(&key(3)).is_some());
        assert!(kept.bytes <= KEPT_BYTES);
    }
}
