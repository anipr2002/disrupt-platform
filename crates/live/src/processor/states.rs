//! State Transitions: each message path a panel asks for, read from every message of its
//! topic from then on, kept as the times its value changed, so the panel draws runs of
//! states over the time it shows without being sent a message.
//!
//! Asked `{"paths":[{"value":"/robot.mode","timestamp":"receive"}],"window_ns":"30000000000"}`
//! (or `"from_ns"` and `"to_ns"` in place of `window_ns`), it answers
//! `{"latest_ns","paths":[{"path","problem","runs":[["<start_ns>","<label>"]…],
//! "last_ns","cut"}]}`: each path's runs that overlap the window, the first being the
//! state in force at its start, and `last_ns`, the time of the path's latest message, to
//! which its last run reaches. A window of `window_ns` ends at `latest_ns`, the latest
//! time any asked path was read. `timestamp` is `receive` (the message's log time, as
//! Foxglove's "receive time") or `header` (its `header.stamp`). A path is read from the
//! first time a panel asks for it until no panel asks for it any more; a restart forgets
//! every change. A path that does not parse or fit its topic has `problem`. More than
//! [`MOST_RUNS_SENT`] runs in a window are cut to the latest, with `cut` true.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use disrupt_decode::Value;
use disrupt_paths::{Checked, Path, Variables};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::source::SourceView;
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Panel, Processor, Restart};

/// The most changes kept of each path; older ones are let go of.
pub const MOST_CHANGES: usize = 100_000;

/// The most runs of one path sent in one answer.
pub const MOST_RUNS_SENT: usize = 5_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stamp {
    Receive,
    Header,
}

/// A path as read, with the times its value changed.
struct Track {
    topic: Arc<str>,
    /// The topic it was checked against, so it is checked again when offered anew.
    checked_for: Option<Arc<Topic>>,
    checked: Result<Arc<Checked>, String>,
    /// When its value changed, and to what, oldest first.
    changes: VecDeque<(i64, Arc<str>)>,
    last_ns: Option<i64>,
}

impl Track {
    fn new(text: &str) -> Self {
        let parsed = Path::parse(text.trim());
        let topic = match &parsed {
            Ok(path) => Arc::from(path.topic()),
            Err(_) => Arc::from(""),
        };
        Self {
            topic,
            checked_for: None,
            checked: parsed
                .map_err(|error| error.message)
                .and_then(|_| Err("its topic has sent nothing yet".to_string())),
            changes: VecDeque::new(),
            last_ns: None,
        }
    }

    /// Checks the path against `topic` if it was not checked against it already.
    fn check(&mut self, text: &str, topic: &Arc<Topic>) {
        if self
            .checked_for
            .as_ref()
            .is_some_and(|was| Arc::ptr_eq(was, topic))
        {
            return;
        }
        self.checked_for = Some(Arc::clone(topic));
        self.checked = (|| {
            let path = Path::parse(text.trim()).map_err(|error| error.message)?;
            let decoder = topic
                .decoder
                .as_ref()
                .map_err(|why| format!("`{}` cannot be read: {why}", topic.name))?;
            path.check(decoder.definitions())
                .map(Arc::new)
                .map_err(|error| error.message)
        })();
    }

    fn push(&mut self, t_ns: i64, label: Arc<str>) {
        self.last_ns = Some(self.last_ns.map_or(t_ns, |last| last.max(t_ns)));
        if self.changes.back().is_some_and(|(_, last)| *last == label) {
            return;
        }
        self.changes.push_back((t_ns, label));
        while self.changes.len() > MOST_CHANGES {
            self.changes.pop_front();
        }
    }
}

/// A value as the label its run shows.
fn label_of(values: &[Value]) -> Arc<str> {
    let text = match values {
        [] => "(none)".to_string(),
        [one] => match one {
            Value::String(text) => text.clone(),
            other => other.to_json().to_string(),
        },
        many => Json::Array(many.iter().map(Value::to_json).collect()).to_string(),
    };
    Arc::from(text)
}

fn header_stamp_ns(message: &Value) -> Option<i64> {
    let stamp = message.get("header")?.get("stamp")?;
    let whole = |value: Option<&Value>| match value? {
        Value::Int(n) => Some(*n),
        Value::UInt(n) => i64::try_from(*n).ok(),
        _ => None,
    };
    let sec = whole(stamp.get("sec"))?;
    let nsec = whole(stamp.get("nsec").or_else(|| stamp.get("nanosec"))).unwrap_or(0);
    Some(sec.saturating_mul(1_000_000_000).saturating_add(nsec))
}

#[derive(Default)]
struct State {
    /// Each path read, by its text and how it is timed.
    tracks: HashMap<(String, Stamp), Track>,
    /// What each panel asked for last.
    asked: BTreeMap<Panel, HashSet<(String, Stamp)>>,
}

impl State {
    /// Lets go of paths no panel asks for any more.
    fn tidy(&mut self) {
        let wanted: HashSet<&(String, Stamp)> = self.asked.values().flatten().collect();
        self.tracks.retain(|key, _| wanted.contains(key));
    }
}

/// State Transitions' processor.
pub(crate) struct States {
    source: SourceView,
    state: Mutex<State>,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(States {
        source: context.source.clone(),
        state: Mutex::new(State::default()),
    })
}

#[derive(Deserialize)]
struct WirePath {
    value: String,
    #[serde(default = "receive")]
    timestamp: Stamp,
}

fn receive() -> Stamp {
    Stamp::Receive
}

#[derive(Deserialize)]
struct Question {
    paths: Vec<WirePath>,
    #[serde(default)]
    window_ns: Option<String>,
    #[serde(default)]
    from_ns: Option<String>,
    #[serde(default)]
    to_ns: Option<String>,
}

fn number(text: Option<&str>, name: &str) -> Result<Option<i64>, String> {
    text.map(|text| {
        text.parse::<i64>()
            .map_err(|_| format!("{name} must be a whole number in a string"))
    })
    .transpose()
}

impl Processor for States {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        if state.tracks.is_empty() {
            return;
        }
        let variables = Variables::new();
        for message in messages {
            let topic = &message.topic;
            if !state
                .tracks
                .values()
                .any(|track| *track.topic == *topic.name)
            {
                continue;
            }
            let Ok(decoder) = &topic.decoder else {
                continue;
            };
            let Ok(decoded) = decoder.decode(&message.data) else {
                continue;
            };
            let receive_ns = i64::try_from(message.log_time).unwrap_or(i64::MAX);
            let header_ns = header_stamp_ns(&decoded);
            for ((text, stamp), track) in state.tracks.iter_mut() {
                if *track.topic != *topic.name {
                    continue;
                }
                track.check(text, topic);
                let Ok(checked) = &track.checked else {
                    continue;
                };
                let t_ns = match stamp {
                    Stamp::Receive => receive_ns,
                    Stamp::Header => match header_ns {
                        Some(ns) => ns,
                        None => continue,
                    },
                };
                let values = checked.evaluate(&decoded, &variables);
                track.push(t_ns, label_of(&values));
            }
        }
    }

    fn restart(&self, _: &Restart) {
        let mut state = lock(&self.state);
        for track in state.tracks.values_mut() {
            track.changes.clear();
            track.last_ns = None;
            track.checked_for = None;
        }
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let window = number(question.window_ns.as_deref(), "window_ns")?;
        let from = number(question.from_ns.as_deref(), "from_ns")?;
        let to = number(question.to_ns.as_deref(), "to_ns")?;
        let keys: Vec<(String, Stamp)> = question
            .paths
            .iter()
            .map(|path| (path.value.trim().to_string(), path.timestamp))
            .collect();
        let mut state = lock(&self.state);
        state
            .asked
            .insert(asked.panel.clone(), keys.iter().cloned().collect());
        for key in &keys {
            if !state.tracks.contains_key(key) && !key.0.is_empty() {
                let mut track = Track::new(&key.0);
                // Check it now against the topic as offered, so a mistake shows at once.
                if let Some(topic) = self.source.topic(&track.topic) {
                    track.check(&key.0, &topic);
                } else if track.checked.is_err() && !track.topic.is_empty() {
                    track.checked = Err(format!(
                        "The source offers no topic `{}` now",
                        track.topic
                    ));
                }
                state.tracks.insert(key.clone(), track);
            }
        }
        state.tidy();
        let latest = keys
            .iter()
            .filter_map(|key| state.tracks.get(key)?.last_ns)
            .max();
        let (from, to) = match (window, from, to) {
            (Some(window), _, _) => {
                let end = latest.unwrap_or(0);
                (end.saturating_sub(window), end)
            }
            (None, Some(from), Some(to)) => (from, to),
            _ => return Err("say window_ns, or from_ns and to_ns".to_string()),
        };
        let paths: Vec<Json> = keys
            .iter()
            .map(|key| {
                let Some(track) = state.tracks.get(key) else {
                    return json!({ "path": key.0, "problem": "a path starts with its topic, as `/robot.mode`", "runs": [], "last_ns": null, "cut": false });
                };
                // The run in force at `from`, then every change up to `to`.
                let first = track.changes.partition_point(|(t, _)| *t <= from);
                let start = first.saturating_sub(1);
                let end = track.changes.partition_point(|(t, _)| *t <= to);
                let mut runs: Vec<Json> = track
                    .changes
                    .range(start..end.max(start))
                    .map(|(t, label)| json!([t.to_string(), &**label]))
                    .collect();
                let cut = runs.len() > MOST_RUNS_SENT;
                if cut {
                    runs.drain(..runs.len() - MOST_RUNS_SENT);
                }
                let problem = match &track.checked {
                    Err(why) if track.changes.is_empty() => Some(why.clone()),
                    _ => None,
                };
                json!({
                    "path": key.0,
                    "problem": problem,
                    "runs": runs,
                    "last_ns": track.last_ns.map(|ns| ns.to_string()),
                    "cut": cut,
                })
            })
            .collect();
        Ok(Answer::Json(json!({
            "latest_ns": latest.map(|ns| ns.to_string()),
            "from_ns": from.to_string(),
            "to_ns": to.to_string(),
            "paths": paths,
        })))
    }

    fn forget(&self, panel: &Panel) {
        let mut state = lock(&self.state);
        state.asked.remove(panel);
        state.tidy();
    }
}
