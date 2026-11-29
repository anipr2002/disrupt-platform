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
    Arc::new(Values {
        source: context.source.clone(),
        state: Mutex::new(State::default()),
        arrived: Condvar::new(),
        compiled: Mutex::new(HashMap::new()),
    })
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
fn topic_of(text: &str) -> &str {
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
            let decoder = topic.decoder.as_ref().map_err(|why| {
                format!("`{}` cannot be read: {why}", topic.name)
            })?;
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

    fn value_of(&self, text: &str, most: usize, variables: &Variables) -> Json {
        let topic_name = topic_of(text);
        let fail = |problem: String| {
            json!({ "path": text, "value": null, "found": false, "log_time_ns": null, "problem": problem })
        };
        if topic_name.is_empty() {
            return fail("a path starts with its topic, as `/odom.pose`".to_string());
        }
        let Some(topic) = self.source.topic(topic_name) else {
            return fail(format!("The source offers no topic `{topic_name}` now"));
        };
        let checked = match self.checked(text, &topic) {
            Ok(checked) => checked,
            Err(problem) => return fail(problem),
        };
        let kept = lock(&self.state).latest.get(topic_name).cloned();
        let Some(kept) = kept else {
            return json!({ "path": text, "value": null, "found": false, "log_time_ns": null, "problem": null });
        };
        let Ok(decoder) = &kept.topic.decoder else {
            return fail(format!("`{topic_name}` cannot be read"));
        };
        // A topic offered anew since the path was checked: check it against this one.
        let checked = if Arc::ptr_eq(&kept.topic, &topic) {
            checked
        } else {
            match self.checked(text, &kept.topic) {
                Ok(checked) => checked,
                Err(problem) => return fail(problem),
            }
        };
        let decoded = match decoder.decode(&kept.data) {
            Ok(decoded) => decoded,
            Err(error) => return fail(error.to_string()),
        };
        let selected = checked.evaluate(&decoded, variables);
        let (value, found) = if checked.path().is_multi() {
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
            "log_time_ns": kept.log_time.to_string(),
            "problem": null,
        })
    }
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
        let seq = {
            let state = lock(&self.state);
            topics
                .iter()
                .filter_map(|topic| state.latest.get(*topic))
                .map(|kept| kept.seq)
                .max()
                .unwrap_or(0)
        };
        let most = question.most.unwrap_or(DEFAULT_MOST).clamp(1, 10_000);
        let variables = Variables::new();
        let values: Vec<Json> = question
            .paths
            .iter()
            .map(|text| self.value_of(text, most, &variables))
            .collect();
        Ok(Answer::Json(json!({ "seq": seq.to_string(), "values": values })))
    }
}
