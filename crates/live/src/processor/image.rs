//! Image: each wanted topic's latest picture, kept as the bytes that arrived, and
//! decoded and scaled only when a panel asks, to the size it shows it at
//! (`disrupt_images`): a 1080p camera in a panel 640 pixels wide sends 640 × 360 pixels,
//! never more (rule 1 of `docs/plan.md`).
//!
//! Reads `sensor_msgs/Image` and `sensor_msgs/CompressedImage` (ROS 1 and 2), and
//! `foxglove.RawImage` and `foxglove.CompressedImage`, in every encoding
//! `disrupt_images` reads. Compressed video, annotations and calibration are not shown.
//!
//! Asked
//! `{"topic":"/camera","after":"41","width":640,"height":480,"colors":{"mode":"colormap",
//! "map":"turbo","gradient":["#000000","#ffffff"],"min":0,"max":10000}}`, it answers with
//! the topic's latest picture fitted inside `width × height`, as bytes laid out so,
//! little endian:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DIM1` |
//! | 4 | 8 | the message's number, `seq`; later messages larger |
//! | 12 | 8 | its log time, in nanoseconds |
//! | 20 | 4 | width of the pixels sent |
//! | 24 | 4 | height of the pixels sent |
//! | 28 | 4 | the picture's own width |
//! | 32 | 4 | the picture's own height |
//! | 36 | 4 | the message's size in bytes |
//! | 40 | width × height × 4 | the pixels: rows of red, green, blue and alpha |
//!
//! Given `after`, the `seq` of the picture the panel shows, it waits up to
//! [`LATEST_WAIT`] for a newer one and otherwise answers `{"seq":"41","problem":null}`
//! with no pixels; without it, it waits as long for a first picture, and answers
//! `{"seq":null,"problem":null}` if none came. A picture that cannot be shown answers
//! `{"seq","problem"}` saying why, and is counted in Problems. `colors` is for pictures
//! of one channel (`mono8`, `mono16`, `32FC1` and their kin); left out, they are gray
//! over Foxglove's default range for their encoding. A topic the source does not offer
//! is refused, saying so.
//!
//! A restart forgets every picture, so after a seek the panel is shown the latest one
//! before the new time, which the source sends next.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use disrupt_images::{ColorMap, ColorMode, Colors, Picture, Renderer, Request};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind, Level, Problem};
use crate::source::SourceView;
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Panel, Processor, Restart};

/// The longest a request for a newer picture waits for one.
pub const LATEST_WAIT: Duration = Duration::from_secs(1);

/// The first four bytes of a picture: `DIM1`.
pub const IMAGE_MAGIC: u32 = u32::from_le_bytes(*b"DIM1");

/// Bytes before the pixels.
const HEADER_LEN: usize = 40;

/// The widest or tallest box a panel may ask for; no screen is larger.
const MOST_SIDE: u32 = 8192;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The latest message of a topic, kept as it arrived.
#[derive(Debug, Clone)]
struct Kept {
    seq: u64,
    topic: Arc<Topic>,
    log_time: u64,
    data: Bytes,
}

/// Pictures of a topic that could not be shown.
#[derive(Debug, Default)]
struct Failures {
    count: u64,
    last: Option<String>,
    /// The message last counted, so asking again for it counts it once.
    seq: Option<u64>,
}

#[derive(Default)]
struct State {
    latest: HashMap<Arc<str>, Kept>,
    failures: HashMap<Arc<str>, Failures>,
    /// Counts restarts, so a panel waiting for a newer picture is answered at once.
    restarts: u64,
}

/// Image's processor.
pub(crate) struct Images {
    source: SourceView,
    state: Mutex<State>,
    arrived: Condvar,
    seq: AtomicU64,
    /// Each panel's renderer, which keeps its working memory from picture to picture.
    renderers: Mutex<HashMap<Panel, Arc<Mutex<Renderer>>>>,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Images::new(context.source.clone()))
}

#[derive(Deserialize, Default)]
struct WireColors {
    /// `gradient` or `colormap`, as Foxglove's `colorMode`.
    #[serde(default)]
    mode: Option<String>,
    /// `turbo` or `rainbow`, as Foxglove's `colorMap`.
    #[serde(default)]
    map: Option<String>,
    /// Two colours, `#rrggbb` or `#rrggbbaa`, as Foxglove's `gradient`.
    #[serde(default)]
    gradient: Option<Vec<String>>,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
}

#[derive(Deserialize)]
struct Question {
    topic: String,
    /// The number of the picture the panel shows, as a decimal string.
    #[serde(default)]
    after: Option<String>,
    width: u32,
    height: u32,
    #[serde(default)]
    colors: Option<WireColors>,
}

/// `#rrggbb` or `#rrggbbaa` as red, green and blue; the alpha is not shown.
fn hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn colors_of(wire: Option<WireColors>) -> Result<Colors, String> {
    let Some(wire) = wire else {
        return Ok(Colors::default());
    };
    let finite = |value: Option<f64>, name: &str| match value {
        Some(v) if !v.is_finite() => Err(format!("{name} must be a finite number")),
        other => Ok(other),
    };
    let mode = match wire.mode.as_deref() {
        Some("colormap") => ColorMode::Map(match wire.map.as_deref() {
            None | Some("turbo") => ColorMap::Turbo,
            Some("rainbow") => ColorMap::Rainbow,
            Some(other) => return Err(format!("no colour map is called `{other}`")),
        }),
        None | Some("gradient") => match wire.gradient.as_deref() {
            None => Colors::default().mode,
            Some([from, to]) => {
                let from = hex(from).ok_or_else(|| format!("`{from}` is not a colour"))?;
                let to = hex(to).ok_or_else(|| format!("`{to}` is not a colour"))?;
                ColorMode::Gradient(from, to)
            }
            Some(_) => return Err("a gradient takes two colours".to_string()),
        },
        Some(other) => return Err(format!("no colour mode is called `{other}`")),
    };
    Ok(Colors {
        mode,
        min: finite(wire.min, "min")?,
        max: finite(wire.max, "max")?,
    })
}

impl Images {
    fn new(source: SourceView) -> Self {
        Self {
            source,
            state: Mutex::new(State::default()),
            arrived: Condvar::new(),
            seq: AtomicU64::new(0),
            renderers: Mutex::new(HashMap::new()),
        }
    }

    /// The latest picture on `topic` newer than `after`, waiting until `deadline` for one.
    fn newer(&self, topic: &str, after: Option<u64>, deadline: Instant) -> Option<Kept> {
        let mut state = lock(&self.state);
        let restarts = state.restarts;
        loop {
            if let Some(kept) = state.latest.get(topic)
                && after.is_none_or(|after| kept.seq > after)
            {
                return Some(kept.clone());
            }
            if state.restarts != restarts {
                return None;
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            state = self
                .arrived
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn renderer(&self, panel: &Panel) -> Arc<Mutex<Renderer>> {
        Arc::clone(
            lock(&self.renderers)
                .entry(panel.clone())
                .or_insert_with(|| Arc::new(Mutex::new(Renderer::new()))),
        )
    }

    /// Counts a picture that could not be shown, once however often it is asked for.
    fn failed(&self, kept: &Kept, why: &str) {
        let mut state = lock(&self.state);
        let failures = state
            .failures
            .entry(Arc::clone(&kept.topic.name))
            .or_default();
        if failures.seq != Some(kept.seq) {
            failures.seq = Some(kept.seq);
            failures.count += 1;
            failures.last = Some(why.to_string());
        }
    }

    /// `kept` as pixels fitted inside `request`'s box, or why it cannot be shown.
    fn render(&self, panel: &Panel, kept: &Kept, request: &Request) -> Result<Vec<u8>, String> {
        let decoder = kept
            .topic
            .decoder
            .as_ref()
            .map_err(|why| format!("`{}` cannot be read: {why}", kept.topic.name))?;
        let value = decoder
            .decode(&kept.data)
            .map_err(|error| error.to_string())?;
        let picture = Picture::from_message(&value).map_err(|error| error.to_string())?;
        let renderer = self.renderer(panel);
        let shown = lock(&renderer)
            .render(&picture, request)
            .map_err(|error| error.to_string())?;
        let mut out = Vec::with_capacity(HEADER_LEN + shown.pixels.len());
        out.extend_from_slice(&IMAGE_MAGIC.to_le_bytes());
        out.extend_from_slice(&kept.seq.to_le_bytes());
        out.extend_from_slice(&kept.log_time.to_le_bytes());
        out.extend_from_slice(&shown.width.to_le_bytes());
        out.extend_from_slice(&shown.height.to_le_bytes());
        out.extend_from_slice(&shown.full_width.to_le_bytes());
        out.extend_from_slice(&shown.full_height.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(kept.data.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(&shown.pixels);
        Ok(out)
    }
}

impl Processor for Images {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        for message in messages {
            let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
            state.latest.insert(
                Arc::clone(&message.topic.name),
                Kept {
                    seq,
                    topic: Arc::clone(&message.topic),
                    log_time: message.log_time,
                    data: message.data.clone(),
                },
            );
        }
        drop(state);
        self.arrived.notify_all();
    }

    fn restart(&self, _: &Restart) {
        let mut state = lock(&self.state);
        state.latest.clear();
        state.restarts += 1;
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
        if question.width == 0
            || question.height == 0
            || question.width > MOST_SIDE
            || question.height > MOST_SIDE
        {
            return Err(format!(
                "a picture is shown in a box from 1 to {MOST_SIDE} pixels on a side, not {} × {}",
                question.width, question.height
            ));
        }
        let colors = colors_of(question.colors)?;
        let topic = question.topic.as_str();
        if self.source.topic(topic).is_none() {
            return Err(format!("The source offers no topic `{topic}` now"));
        }
        let Some(kept) = self.newer(topic, after, Instant::now() + LATEST_WAIT) else {
            return Ok(Answer::Json(json!({
                "seq": after.map(|seq| seq.to_string()),
                "problem": Json::Null,
            })));
        };
        let request = Request {
            width: question.width,
            height: question.height,
            colors,
            correction: None,
        };
        match self.render(asked.panel, &kept, &request) {
            Ok(bytes) => Ok(Answer::Binary(bytes)),
            Err(why) => {
                self.failed(&kept, &why);
                Ok(Answer::Json(json!({
                    "seq": kept.seq.to_string(),
                    "problem": why,
                })))
            }
        }
    }

    fn forget(&self, panel: &Panel) {
        lock(&self.renderers).remove(panel);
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
                    "{} {} on `{topic}` could not be shown: {}",
                    failures.count,
                    if failures.count == 1 {
                        "picture"
                    } else {
                        "pictures"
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
