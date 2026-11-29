//! Diagnostics: the latest status of every hardware id and name heard on the
//! `diagnostic_msgs/DiagnosticArray` topics panels want, for Foxglove's Diagnostics
//! Summary and Detail panels.
//!
//! Asked `{"topic":"/diagnostics","stale_ns":"5000000000"}`, it answers
//! `{"statuses":[{"id","hardware_id","name","level","message","values":[[key,value]…],
//! "last_ns","seen","stale"}]}`, worst first (stale, error, warn, ok, as Foxglove's
//! levels 3, 2, 1, 0) and then by id. `id` is `hardware_id: name`, as Foxglove names a
//! status. A status not heard for `stale_ns` (by this computer's clock, from when it
//! arrived) is `stale` and counts as level 3. `seen` counts the messages that carried
//! it. A restart forgets every status.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use disrupt_decode::Value;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The level Foxglove gives a status that has gone quiet.
const STALE: u8 = 3;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone)]
struct Status {
    hardware_id: String,
    name: String,
    level: u8,
    message: String,
    values: Vec<(String, String)>,
    /// The message's log time.
    last_ns: u64,
    /// When this app received it.
    received_ns: i64,
    seen: u64,
}

#[derive(Default)]
struct State {
    /// Each topic's statuses, by hardware id and name.
    topics: HashMap<Arc<str>, BTreeMap<(String, String), Status>>,
}

/// Diagnostics' processor.
pub(crate) struct Diagnostics {
    state: Mutex<State>,
}

pub(crate) fn make(_: &Context) -> Arc<dyn Processor> {
    Arc::new(Diagnostics {
        state: Mutex::new(State::default()),
    })
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_json().to_string(),
        None => String::new(),
    }
}

fn level_of(value: Option<&Value>) -> u8 {
    match value {
        Some(Value::Int(n)) => u8::try_from(*n).unwrap_or(STALE),
        Some(Value::UInt(n)) => u8::try_from(*n).unwrap_or(STALE),
        Some(Value::Bytes(bytes)) => bytes.first().copied().unwrap_or(0),
        _ => 0,
    }
}

#[derive(Deserialize)]
struct Question {
    topic: String,
    #[serde(default)]
    stale_ns: Option<String>,
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

impl Processor for Diagnostics {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        for message in messages {
            // Every topic some panel wants comes here; only diagnostics are read.
            if !message.topic.schema.ends_with("DiagnosticArray") {
                continue;
            }
            let Ok(decoder) = &message.topic.decoder else {
                continue;
            };
            let Ok(decoded) = decoder.decode(&message.data) else {
                continue;
            };
            let Some(Value::Array(statuses)) = decoded.get("status") else {
                continue;
            };
            let kept = state
                .topics
                .entry(Arc::clone(&message.topic.name))
                .or_default();
            for status in statuses {
                let hardware_id = text(status.get("hardware_id"));
                let name = text(status.get("name"));
                let values = match status.get("values") {
                    Some(Value::Array(pairs)) => pairs
                        .iter()
                        .map(|pair| (text(pair.get("key")), text(pair.get("value"))))
                        .collect(),
                    _ => Vec::new(),
                };
                let seen = kept
                    .get(&(hardware_id.clone(), name.clone()))
                    .map_or(0, |was| was.seen);
                kept.insert(
                    (hardware_id.clone(), name.clone()),
                    Status {
                        hardware_id,
                        name,
                        level: level_of(status.get("level")),
                        message: text(status.get("message")),
                        values,
                        last_ns: message.log_time,
                        received_ns: message.received_ns,
                        seen: seen + 1,
                    },
                );
            }
        }
    }

    fn restart(&self, _: &Restart) {
        lock(&self.state).topics.clear();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let stale_ns = question
            .stale_ns
            .as_deref()
            .map(str::parse::<i64>)
            .transpose()
            .map_err(|_| "stale_ns must be a whole number in a string".to_string())?
            .unwrap_or(5_000_000_000);
        let now = now_ns();
        let state = lock(&self.state);
        let mut statuses: Vec<(u8, bool, &Status)> = state
            .topics
            .get(question.topic.as_str())
            .map(|kept| {
                kept.values()
                    .map(|status| {
                        let stale = now.saturating_sub(status.received_ns) > stale_ns;
                        (if stale { STALE } else { status.level }, stale, status)
                    })
                    .collect()
            })
            .unwrap_or_default();
        statuses.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.2.hardware_id.cmp(&b.2.hardware_id))
                .then_with(|| a.2.name.cmp(&b.2.name))
        });
        let statuses: Vec<Json> = statuses
            .into_iter()
            .map(|(level, stale, status)| {
                json!({
                    "id": format!("{}: {}", status.hardware_id, status.name),
                    "hardware_id": status.hardware_id,
                    "name": status.name,
                    "level": level,
                    "reported_level": status.level,
                    "message": status.message,
                    "values": status.values,
                    "last_ns": status.last_ns.to_string(),
                    "seen": status.seen,
                    "stale": stale,
                })
            })
            .collect();
        Ok(Answer::Json(json!({ "statuses": statuses })))
    }
}
