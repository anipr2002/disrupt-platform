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
                    track.checked =
                        Err(format!("The source offers no topic `{}` now", track.topic));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Feed;
    use crate::testing::{self, Ros1};

    const MODE: &str = "Header header\nstring mode\nuint8 level\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";

    fn robot() -> Arc<Topic> {
        testing::ros1_topic("/robot", "pkg/Mode", MODE)
    }

    fn mode(stamp_ns: u64, mode: &str, level: u8) -> Vec<u8> {
        Ros1::default()
            .u32(0)
            .time(stamp_ns)
            .string("")
            .string(mode)
            .u8(level)
            .done()
    }

    /// Modes logged at 1, 2, 3, … ns, stamped a second later.
    fn modes(names: &[&str]) -> Vec<Message> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let t = i as u64 + 1;
                testing::message(&robot(), t, mode(1_000_000_000 + t, name, 0))
            })
            .collect()
    }

    fn states() -> (Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(Some("ws://robot:8765".into()), None, vec![robot()]);
        let states = make(&testing::context(&feed));
        (feed, states)
    }

    fn window(paths: Json, window_ns: &str) -> Json {
        json!({"paths": paths, "window_ns": window_ns})
    }

    fn runs(answer: &Json, i: usize) -> Vec<(String, String)> {
        answer["paths"][i]["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .map(|run| {
                (
                    run[0].as_str().expect("a time").to_string(),
                    run[1].as_str().expect("a label").to_string(),
                )
            })
            .collect()
    }

    fn run(t: &str, label: &str) -> (String, String) {
        (t.to_string(), label.to_string())
    }

    #[test]
    fn path_should_be_kept_as_the_times_its_value_changed() {
        let (_feed, states) = states();
        let asked = window(json!([{"value": "/robot.mode"}]), "100");
        testing::ask_json(&*states, asked.clone());
        states.take(&modes(&["idle", "idle", "moving", "moving", "idle"]));

        let answer = testing::ask_json(&*states, asked);

        assert_eq!(
            runs(&answer, 0),
            [run("1", "idle"), run("3", "moving"), run("5", "idle")]
        );
        assert_eq!(answer["paths"][0]["last_ns"], "5");
        assert_eq!(answer["latest_ns"], "5");
        assert_eq!(answer["paths"][0]["problem"], Json::Null);
    }

    #[test]
    fn path_should_be_read_only_from_when_a_panel_first_asks_for_it() {
        let (_feed, states) = states();
        states.take(&modes(&["idle"]));
        let asked = window(json!([{"value": "/robot.mode"}]), "100");
        testing::ask_json(&*states, asked.clone());

        let answer = testing::ask_json(&*states, asked);

        assert!(runs(&answer, 0).is_empty());
    }

    #[test]
    fn window_should_start_with_the_run_in_force_at_its_start() {
        let (_feed, states) = states();
        let asked = window(json!([{"value": "/robot.mode"}]), "1");
        testing::ask_json(&*states, asked.clone());
        states.take(&modes(&["idle", "moving", "moving", "stopped", "stopped"]));

        let last_two = testing::ask_json(&*states, asked);
        let between = testing::ask_json(
            &*states,
            json!({"paths": [{"value": "/robot.mode"}], "from_ns": "3", "to_ns": "3"}),
        );

        // The window is 4 to 5: `stopped` came at 4.
        assert_eq!(runs(&last_two, 0), [run("4", "stopped")]);
        assert_eq!(runs(&between, 0), [run("2", "moving")]);
    }

    #[test]
    fn header_timestamp_should_time_each_change_by_its_stamp() {
        let (_feed, states) = states();
        let asked = window(
            json!([{"value": "/robot.mode", "timestamp": "header"}]),
            "100",
        );
        testing::ask_json(&*states, asked.clone());
        states.take(&modes(&["idle", "moving"]));

        let answer = testing::ask_json(&*states, asked);

        assert_eq!(
            runs(&answer, 0),
            [run("1000000001", "idle"), run("1000000002", "moving")]
        );
    }

    #[test]
    fn value_that_is_not_text_should_be_labelled_as_json() {
        let (_feed, states) = states();
        let asked = window(
            json!([{"value": "/robot.level"}, {"value": "/robot{mode==\"x\"}.mode"}]),
            "100",
        );
        testing::ask_json(&*states, asked.clone());
        states.take(&[testing::message(&robot(), 1, mode(0, "idle", 2))]);

        let answer = testing::ask_json(&*states, asked);

        assert_eq!(runs(&answer, 0), [run("1", "2")]);
        // A filter matching nothing reads as no value.
        assert_eq!(runs(&answer, 1), [run("1", "(none)")]);
    }

    #[test]
    fn path_that_cannot_be_read_should_say_why() {
        let (_feed, states) = states();

        let answer = testing::ask_json(
            &*states,
            window(
                json!([{"value": "/odom.mode"}, {"value": "/robot.speed"}, {"value": ".mode"}]),
                "1",
            ),
        );

        assert_eq!(
            answer["paths"][0]["problem"],
            "The source offers no topic `/odom` now"
        );
        assert!(
            answer["paths"][1]["problem"]
                .as_str()
                .is_some_and(|p| p.contains("speed")),
            "{answer}"
        );
        assert!(answer["paths"][2]["problem"].is_string(), "{answer}");
    }

    #[test]
    fn question_without_a_window_should_be_refused() {
        let (_feed, states) = states();

        let refused = testing::ask(&*states, json!({"paths": [{"value": "/robot.mode"}]})).err();

        assert_eq!(
            refused.as_deref(),
            Some("say window_ns, or from_ns and to_ns")
        );
    }

    #[test]
    fn path_no_panel_asks_for_any_more_should_be_let_go_of() {
        let (_feed, states) = states();
        let asked = window(json!([{"value": "/robot.mode"}]), "100");
        testing::ask_json(&*states, asked.clone());
        states.take(&modes(&["idle"]));

        states.forget(&Panel {
            viewer: 1,
            id: Arc::from("p"),
        });
        let answer = testing::ask_json(&*states, asked);

        assert!(runs(&answer, 0).is_empty());
    }

    #[test]
    fn restart_should_forget_every_change() {
        let (_feed, states) = states();
        let asked = window(json!([{"value": "/robot.mode"}]), "100");
        testing::ask_json(&*states, asked.clone());
        states.take(&modes(&["idle"]));

        states.restart(&Restart {
            why: crate::processor::Why::Seek,
            at_ns: Some(0),
            epoch: 2,
        });
        let answer = testing::ask_json(&*states, asked);

        assert!(runs(&answer, 0).is_empty());
        assert_eq!(answer["paths"][0]["last_ns"], Json::Null);
    }

    #[test]
    fn runs_past_the_most_sent_should_be_cut_to_the_latest() {
        let (_feed, states) = states();
        let asked = window(json!([{"value": "/robot.mode"}]), "1000000");
        testing::ask_json(&*states, asked.clone());
        let names: Vec<&str> = (0..MOST_RUNS_SENT + 10)
            .map(|i| if i % 2 == 0 { "a" } else { "b" })
            .collect();
        states.take(&modes(&names));

        let answer = testing::ask_json(&*states, asked);

        let runs = runs(&answer, 0);
        assert_eq!(answer["paths"][0]["cut"], true);
        assert_eq!(runs.len(), MOST_RUNS_SENT);
        assert_eq!(
            runs.last().map(|r| r.0.clone()),
            Some((MOST_RUNS_SENT + 10).to_string())
        );
    }
}
