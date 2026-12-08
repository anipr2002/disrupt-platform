//! The latest value at a message path, for Gauge, Indicator and Table: each wanted
//! topic's latest message kept as the bytes that arrived, and read at a path only when a
//! panel asks.
//!
//! Asked `{"paths":["/battery.percentage","/odom.pose"],"most":200,"after":"41"}`, it
//! answers `{"seq","values":[{"path","value","found","log_time_ns","problem"}]}`, one for
//! each path, in order. `value` is what the path selects from its topic's latest message,
//! as JSON: one value for a path without a slice (`found` false and `value` null when the
//! message has none there, as when a filter matches nothing), a list for one with. A list
//! longer than `most` (200 when left out) is cut to its first `most` items and sent as
//! `{"$cut":true,"items":[…],"length":n}`, so a picture's bytes never reach the screen
//! whole. Numbers JSON cannot hold (NaN, the infinities) are sent as their names. A path
//! that does not parse or fit its topic's definition, or a topic the source does not
//! offer, has `problem` and no value. Given `after`, the `seq` the panel shows, it waits
//! up to [`NEWER_WAIT`] for a newer message on any of the paths' topics and otherwise
//! answers `{"seq","unchanged":true}`. A restart forgets every message.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use disrupt_decode::Value;
use disrupt_paths::{Checked, Path, Variables};
use serde::Deserialize;
use serde_json::{Map, Value as Json, json};

use crate::source::SourceView;
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The longest a request for a newer value waits for one.
pub const NEWER_WAIT: Duration = Duration::from_secs(1);

/// The most items of a list sent when the panel does not say.
const DEFAULT_MOST: usize = 200;

/// The most paths asked for at once.
const MOST_PATHS: usize = 64;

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

/// A path checked against the topic it was checked for.
struct Compiled {
    topic: Arc<Topic>,
    checked: Result<Arc<Checked>, String>,
}

#[derive(Default)]
struct State {
    latest: HashMap<Arc<str>, Kept>,
    seq: u64,
    restarts: u64,
}

/// The processor for Gauge, Indicator and Table.
pub(crate) struct Values {
    source: SourceView,
    state: Mutex<State>,
    arrived: Condvar,
    compiled: Mutex<HashMap<String, Compiled>>,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Values::new(context))
}

impl Values {
    /// A store of each wanted topic's latest message, for this and other processors.
    pub(crate) fn new(context: &Context) -> Values {
        Values {
            source: context.source.clone(),
            state: Mutex::new(State::default()),
            arrived: Condvar::new(),
            compiled: Mutex::new(HashMap::new()),
        }
    }
}

#[derive(Deserialize)]
struct Question {
    paths: Vec<String>,
    #[serde(default)]
    most: Option<usize>,
    #[serde(default)]
    after: Option<String>,
}

/// `value` as JSON, every list cut to its first `most` items.
pub(crate) fn shown(value: &Value, most: usize) -> Json {
    match value {
        Value::Bytes(bytes) if bytes.len() > most => json!({
            "$cut": true,
            "items": bytes[..most].iter().map(|b| Json::from(*b)).collect::<Vec<_>>(),
            "length": bytes.len(),
        }),
        Value::Array(items) if items.len() > most => json!({
            "$cut": true,
            "items": items[..most].iter().map(|item| shown(item, most)).collect::<Vec<_>>(),
            "length": items.len(),
        }),
        Value::Array(items) => Json::Array(items.iter().map(|item| shown(item, most)).collect()),
        Value::Message(fields) => Json::Object(
            fields
                .iter()
                .map(|(name, value)| (name.to_string(), shown(value, most)))
                .collect::<Map<_, _>>(),
        ),
        other => other.to_json(),
    }
}

/// The topic a path's text names, without parsing the rest.
pub(crate) fn topic_of(text: &str) -> &str {
    let trimmed = text.trim_start();
    let end = trimmed
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/')))
        .unwrap_or(trimmed.len());
    &trimmed[..end]
}

impl Values {
    /// `text` checked against `topic`, made again when the topic was offered anew.
    fn checked(&self, text: &str, topic: &Arc<Topic>) -> Result<Arc<Checked>, String> {
        let mut compiled = lock(&self.compiled);
        if let Some(found) = compiled.get(text)
            && Arc::ptr_eq(&found.topic, topic)
        {
            return found.checked.clone();
        }
        let checked = (|| {
            let path = Path::parse(text.trim()).map_err(|error| error.message)?;
            let decoder = topic
                .decoder
                .as_ref()
                .map_err(|why| format!("`{}` cannot be read: {why}", topic.name))?;
            path.check(decoder.definitions())
                .map(Arc::new)
                .map_err(|error| error.message)
        })();
        if compiled.len() > 1024 {
            compiled.clear();
        }
        compiled.insert(
            text.to_string(),
            Compiled {
                topic: Arc::clone(topic),
                checked: checked.clone(),
            },
        );
        checked
    }

    /// Waits until a message newer than `after` came on any of `topics`, or `deadline`.
    fn wait_newer(&self, topics: &[&str], after: u64, deadline: Instant) -> bool {
        let mut state = lock(&self.state);
        let restarts = state.restarts;
        loop {
            let newest = topics
                .iter()
                .filter_map(|topic| state.latest.get(*topic))
                .map(|kept| kept.seq)
                .max()
                .unwrap_or(0);
            if newest > after || state.restarts != restarts {
                return true;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            state = self
                .arrived
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// What `text` selects from its topic's latest message.
    pub(crate) fn select(&self, text: &str, variables: &Variables) -> Selected {
        let topic_name = topic_of(text);
        if topic_name.is_empty() {
            return Selected::Problem("a path starts with its topic, as `/odom.pose`".to_string());
        }
        let Some(topic) = self.source.topic(topic_name) else {
            return Selected::Problem(format!("The source offers no topic `{topic_name}` now"));
        };
        let checked = match self.checked(text, &topic) {
            Ok(checked) => checked,
            Err(problem) => return Selected::Problem(problem),
        };
        let kept = lock(&self.state).latest.get(topic_name).cloned();
        let Some(kept) = kept else {
            return Selected::Nothing;
        };
        let Ok(decoder) = &kept.topic.decoder else {
            return Selected::Problem(format!("`{topic_name}` cannot be read"));
        };
        // A topic offered anew since the path was checked: check it against this one.
        let checked = if Arc::ptr_eq(&kept.topic, &topic) {
            checked
        } else {
            match self.checked(text, &kept.topic) {
                Ok(checked) => checked,
                Err(problem) => return Selected::Problem(problem),
            }
        };
        let decoded = match decoder.decode(&kept.data) {
            Ok(decoded) => decoded,
            Err(error) => return Selected::Problem(error.to_string()),
        };
        Selected::Found {
            values: checked.evaluate(&decoded, variables),
            multi: checked.path().is_multi(),
            log_time: kept.log_time,
        }
    }

    fn value_of(&self, text: &str, most: usize, variables: &Variables) -> Json {
        let fail = |problem: String| json!({ "path": text, "value": null, "found": false, "log_time_ns": null, "problem": problem });
        let (selected, multi, log_time) = match self.select(text, variables) {
            Selected::Problem(problem) => return fail(problem),
            Selected::Nothing => {
                return json!({ "path": text, "value": null, "found": false, "log_time_ns": null, "problem": null });
            }
            Selected::Found {
                values,
                multi,
                log_time,
            } => (values, multi, log_time),
        };
        let (value, found) = if multi {
            (
                Json::Array(selected.iter().map(|v| shown(v, most)).collect()),
                true,
            )
        } else {
            match selected.first() {
                Some(value) => (shown(value, most), true),
                None => (Json::Null, false),
            }
        };
        json!({
            "path": text,
            "value": value,
            "found": found,
            "log_time_ns": log_time.to_string(),
            "problem": null,
        })
    }

    /// The `seq` of the newest message on any of `topics`; 0 for none.
    pub(crate) fn newest(&self, topics: &[&str]) -> u64 {
        let state = lock(&self.state);
        topics
            .iter()
            .filter_map(|topic| state.latest.get(*topic))
            .map(|kept| kept.seq)
            .max()
            .unwrap_or(0)
    }

    /// Waits up to [`NEWER_WAIT`] for a message newer than `after` on any of `topics`.
    pub(crate) fn wait_for_newer(&self, topics: &[&str], after: u64) -> bool {
        self.wait_newer(topics, after, Instant::now() + NEWER_WAIT)
    }
}

/// What a path selects from its topic's latest message.
pub(crate) enum Selected {
    /// The path cannot be read: it does not parse or fit, or its topic is not offered.
    Problem(String),
    /// No message has come on its topic.
    Nothing,
    /// What it selected: one value, none, or for a path with a slice, a list.
    Found {
        values: Vec<Value>,
        multi: bool,
        log_time: u64,
    },
}

impl Processor for Values {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        for message in messages {
            state.seq += 1;
            let seq = state.seq;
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
        if question.paths.len() > MOST_PATHS {
            return Err(format!("ask for at most {MOST_PATHS} paths at once"));
        }
        let topics: Vec<&str> = question.paths.iter().map(|p| topic_of(p)).collect();
        if let Some(after) = question.after.as_deref() {
            let after = after
                .parse::<u64>()
                .map_err(|_| "after must be a whole number in a string".to_string())?;
            if !self.wait_newer(&topics, after, Instant::now() + NEWER_WAIT) {
                return Ok(Answer::Json(
                    json!({ "seq": after.to_string(), "unchanged": true }),
                ));
            }
        }
        let seq = self.newest(&topics);
        let most = question.most.unwrap_or(DEFAULT_MOST).clamp(1, 10_000);
        let variables = Variables::new();
        let values: Vec<Json> = question
            .paths
            .iter()
            .map(|text| self.value_of(text, most, &variables))
            .collect();
        Ok(Answer::Json(
            json!({ "seq": seq.to_string(), "values": values }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Feed;
    use crate::testing::{self, Ros1};

    const BATTERY: &str = "float64 percentage\nfloat64[] cells\nuint8[] raw\nstring name\n";

    fn battery() -> Arc<Topic> {
        testing::ros1_topic("/battery", "pkg/Battery", BATTERY)
    }

    fn reading(percentage: f64, cells: &[f64], raw: &[u8]) -> Vec<u8> {
        let mut message = Ros1::default().f64(percentage).len(cells.len());
        for cell in cells {
            message = message.f64(*cell);
        }
        message.bytes(raw).string("main").done()
    }

    fn values() -> (Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(Some("ws://robot:8765".into()), None, vec![battery()]);
        let values = make(&testing::context(&feed));
        (feed, values)
    }

    fn one(values: &dyn Processor, path: &str) -> Json {
        testing::ask_json(values, json!({"paths": [path]}))["values"][0].clone()
    }

    #[test]
    fn path_should_read_the_topics_latest_message() {
        let (_feed, values) = values();
        values.take(&[
            testing::message(&battery(), 10, reading(80.0, &[], &[])),
            testing::message(&battery(), 20, reading(79.5, &[], &[])),
        ]);

        let value = one(&*values, "/battery.percentage");

        assert_eq!(
            value,
            json!({"path": "/battery.percentage", "value": 79.5, "found": true,
                   "log_time_ns": "20", "problem": null})
        );
    }

    #[test]
    fn path_with_a_slice_should_give_a_list() {
        let (_feed, values) = values();
        values.take(&[testing::message(
            &battery(),
            1,
            reading(1.0, &[3.9, 4.0, 4.1], &[]),
        )]);

        let value = one(&*values, "/battery.cells[:]");

        assert_eq!(value["value"], json!([3.9, 4.0, 4.1]));
        assert_eq!(value["found"], true);
    }

    #[test]
    fn list_longer_than_the_most_should_be_cut_to_its_first_items() {
        let (_feed, values) = values();
        let raw: Vec<u8> = (0..10).collect();
        values.take(&[testing::message(
            &battery(),
            1,
            reading(1.0, &[1.0, 2.0, 3.0], &raw),
        )]);

        let answer = testing::ask_json(
            &*values,
            json!({"paths": ["/battery.raw", "/battery.cells"], "most": 2}),
        );

        assert_eq!(
            answer["values"][0]["value"],
            json!({"$cut": true, "items": [0, 1], "length": 10})
        );
        assert_eq!(
            answer["values"][1]["value"],
            json!({"$cut": true, "items": [1.0, 2.0], "length": 3})
        );
    }

    #[test]
    fn whole_message_should_be_sent_with_its_lists_cut() {
        let raw: Vec<u8> = (0..5).collect();
        let topic = battery();
        let decoded = topic
            .decoder
            .as_ref()
            .expect("reads")
            .decode(&reading(1.0, &[], &raw))
            .expect("decodes");

        let json = shown(&decoded, 3);

        assert_eq!(
            json["raw"],
            json!({"$cut": true, "items": [0, 1, 2], "length": 5})
        );
        assert_eq!(json["name"], "main");
    }

    #[test]
    fn number_json_cannot_hold_should_be_sent_as_its_name() {
        let (_feed, values) = values();
        values.take(&[testing::message(
            &battery(),
            1,
            reading(f64::NAN, &[f64::INFINITY, f64::NEG_INFINITY], &[]),
        )]);

        let answer = testing::ask_json(
            &*values,
            json!({"paths": ["/battery.percentage", "/battery.cells[0]", "/battery.cells[1]"]}),
        );

        assert_eq!(answer["values"][0]["value"], "NaN");
        // As JavaScript and Foxglove name it, which is how `Value::to_json` writes every
        // non-finite number.
        assert_eq!(answer["values"][1]["value"], "Infinity");
        assert_eq!(answer["values"][2]["value"], "-Infinity");
    }

    #[test]
    fn path_the_message_has_nothing_at_should_not_be_found() {
        let (_feed, values) = values();
        values.take(&[testing::message(&battery(), 1, reading(1.0, &[4.0], &[]))]);

        let value = one(&*values, "/battery.cells[5]");

        assert_eq!(
            (value["found"].clone(), value["value"].clone()),
            (json!(false), Json::Null)
        );
        assert_eq!(value["problem"], Json::Null);
    }

    #[test]
    fn topic_that_has_sent_nothing_should_have_no_value_and_no_problem() {
        let (_feed, values) = values();

        let value = one(&*values, "/battery.percentage");

        assert_eq!(value["value"], Json::Null);
        assert_eq!(value["found"], false);
        assert_eq!(value["problem"], Json::Null);
    }

    #[test]
    fn path_that_cannot_be_read_should_say_why() {
        let (_feed, values) = values();

        let missing = one(&*values, "/odom.pose");
        let unfit = one(&*values, "/battery.voltage");
        let bare = one(&*values, ".percentage");

        assert_eq!(missing["problem"], "The source offers no topic `/odom` now");
        assert!(
            unfit["problem"]
                .as_str()
                .is_some_and(|p| p.contains("voltage")),
            "{unfit}"
        );
        assert_eq!(
            bare["problem"],
            "a path starts with its topic, as `/odom.pose`"
        );
    }

    #[test]
    fn panel_with_the_latest_should_be_told_nothing_changed_after_waiting() {
        let (_feed, values) = values();
        values.take(&[testing::message(&battery(), 1, reading(1.0, &[], &[]))]);
        let seq =
            testing::ask_json(&*values, json!({"paths": ["/battery.percentage"]}))["seq"].clone();
        let started = Instant::now();

        let answer = testing::ask_json(
            &*values,
            json!({"paths": ["/battery.percentage"], "after": seq}),
        );

        assert!(started.elapsed() >= NEWER_WAIT - Duration::from_millis(50));
        assert_eq!(answer, json!({"seq": seq, "unchanged": true}));
    }

    #[test]
    fn panel_waiting_should_be_answered_as_soon_as_a_newer_message_comes() {
        let (_feed, values) = values();
        values.take(&[testing::message(&battery(), 1, reading(1.0, &[], &[]))]);
        let seq =
            testing::ask_json(&*values, json!({"paths": ["/battery.percentage"]}))["seq"].clone();
        let later = Arc::clone(&values);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            later.take(&[testing::message(&battery(), 2, reading(2.0, &[], &[]))]);
        });
        let started = Instant::now();

        let answer = testing::ask_json(
            &*values,
            json!({"paths": ["/battery.percentage"], "after": seq}),
        );

        sender.join().expect("sent");
        assert!(started.elapsed() < NEWER_WAIT);
        assert_eq!(answer["values"][0]["value"], 2.0);
    }

    #[test]
    fn restart_should_forget_every_message() {
        let (_feed, values) = values();
        values.take(&[testing::message(&battery(), 1, reading(1.0, &[], &[]))]);

        values.restart(&Restart {
            why: crate::processor::Why::Seek,
            at_ns: Some(0),
            epoch: 2,
        });

        assert_eq!(one(&*values, "/battery.percentage")["found"], false);
    }

    #[test]
    fn topic_offered_anew_should_be_read_by_its_new_definition() {
        let (feed, values) = values();
        let _ = one(&*values, "/battery.percentage");
        let anew = testing::ros1_topic("/battery", "pkg/Battery", "float32 percentage\n");
        feed.set_topics([Arc::clone(&anew)]);
        values.take(&[testing::message(&anew, 1, 0.5f32.to_le_bytes().to_vec())]);

        let value = one(&*values, "/battery.percentage");

        assert_eq!(value["value"], 0.5);
    }

    #[test]
    fn path_should_be_checked_again_against_a_topic_offered_anew() {
        let (feed, values) = values();
        let first = one(&*values, "/battery.percentage");
        let anew = testing::ros1_topic("/battery", "pkg/Battery", "float32 voltage\n");
        feed.set_topics([anew]);

        let again = one(&*values, "/battery.percentage");

        assert_eq!(first["problem"], Json::Null);
        assert!(
            again["problem"]
                .as_str()
                .is_some_and(|p| p.contains("percentage")),
            "{again}"
        );
    }

    #[test]
    fn more_paths_than_the_most_should_be_refused() {
        let (_feed, values) = values();
        let paths: Vec<String> = (0..65).map(|i| format!("/t{i}.x")).collect();

        assert!(testing::ask(&*values, json!({"paths": paths})).is_err());
    }
}
