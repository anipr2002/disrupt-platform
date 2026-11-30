//! Raw Messages: each wanted topic's latest message, kept as the bytes that arrived and
//! decoded only when a panel asks, cut down to what a screen can show
//! ([`crate::summary`]): a 6 MB picture or a 100,000-point cloud never reaches the UI
//! whole.
//!
//! Asked `{"topic":"/scan","after":"41","open":[{"path":["ranges"],"count":200}]}`, it
//! answers `{"topic","seq","log_time_ns","received_ns","bytes","message","problem"}`:
//! the topic's latest message, numbered by `seq`, later messages larger. Given `after`,
//! the `seq` of the message the panel shows, it waits up to [`LATEST_WAIT`] for a newer
//! one and otherwise answers with `message` null and `seq` unchanged; without it, it
//! waits as long for a first message. A restart forgets every message, so after a seek
//! the panel is shown the latest message before the new time, which the source sends
//! next. A message that does not decode has `problem`, and is counted in Problems. A
//! topic the source does not offer is refused, saying so.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind, Level, Problem};
use crate::source::SourceView;
use crate::summary::{Opened, summarise};
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The longest a request for a newer message waits for one.
pub const LATEST_WAIT: Duration = Duration::from_secs(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The latest message of a topic, kept as it arrived.
#[derive(Debug, Clone)]
struct Kept {
    seq: u64,
    topic: Arc<Topic>,
    log_time: u64,
    received_ns: i64,
    data: Bytes,
}

/// Messages of a topic that would not decode.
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
    /// Counts restarts, so a panel waiting for a newer message is answered at once.
    restarts: u64,
}

/// Raw Messages' processor.
pub(crate) struct Raw {
    source: SourceView,
    state: Mutex<State>,
    arrived: Condvar,
    seq: AtomicU64,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(Raw::new(context.source.clone()))
}

impl Raw {
    fn new(source: SourceView) -> Self {
        Self {
            source,
            state: Mutex::new(State::default()),
            arrived: Condvar::new(),
            seq: AtomicU64::new(0),
        }
    }
}

#[derive(Deserialize)]
struct WireOpened {
    path: Vec<String>,
    count: usize,
}

#[derive(Deserialize)]
struct Question {
    topic: String,
    /// The number of the message the panel shows, as a decimal string.
    #[serde(default)]
    after: Option<String>,
    #[serde(default)]
    open: Vec<WireOpened>,
}

fn answer(
    topic: &str,
    seq: Option<u64>,
    kept: Option<&Kept>,
    message: Option<Json>,
    problem: Option<String>,
) -> Answer {
    Answer::Json(json!({
        "topic": topic,
        "seq": seq.map(|seq| seq.to_string()),
        "log_time_ns": kept.map(|kept| kept.log_time.to_string()),
        "received_ns": kept.map(|kept| kept.received_ns.to_string()),
        "bytes": kept.map(|kept| kept.data.len()),
        "message": message.unwrap_or(Json::Null),
        "problem": problem,
    }))
}

impl Raw {
    /// The latest message on `topic` newer than `after`, waiting until `deadline` for one.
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
}

impl Processor for Raw {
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
                    received_ns: message.received_ns,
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
        let opened: Vec<Opened> = question
            .open
            .into_iter()
            .map(|opened| Opened {
                path: opened.path,
                count: opened.count,
            })
            .collect();
        let topic = question.topic.as_str();
        if self.source.topic(topic).is_none() {
            return Err(format!("The source offers no topic `{topic}` now"));
        }
        let Some(kept) = self.newer(topic, after, Instant::now() + LATEST_WAIT) else {
            return Ok(answer(topic, after, None, None, None));
        };
        let decoder = match &kept.topic.decoder {
            Ok(decoder) => decoder,
            Err(why) => {
                let problem = format!("`{topic}` cannot be read: {why}");
                return Ok(answer(
                    topic,
                    Some(kept.seq),
                    Some(&kept),
                    None,
                    Some(problem),
                ));
            }
        };
        match decoder.decode(&kept.data) {
            Ok(value) => {
                let message = summarise(&value, &opened);
                Ok(answer(
                    topic,
                    Some(kept.seq),
                    Some(&kept),
                    Some(message),
                    None,
                ))
            }
            Err(error) => {
                let why = error.to_string();
                let mut state = lock(&self.state);
                let failures = state
                    .failures
                    .entry(Arc::clone(&kept.topic.name))
                    .or_default();
                if failures.seq != Some(kept.seq) {
                    failures.seq = Some(kept.seq);
                    failures.count += 1;
                    failures.last = Some(why.clone());
                }
                Ok(answer(topic, Some(kept.seq), Some(&kept), None, Some(why)))
            }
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
                    "{} {} on `{topic}` could not be decoded: {}",
                    failures.count,
                    if failures.count == 1 {
                        "message"
                    } else {
                        "messages"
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
    use std::collections::BTreeSet;

    use super::*;
    use crate::processor::dispatch::Dispatch;
    use crate::processor::{Panel, Why};
    use crate::source::{Board, Feed};
    use crate::topic::SchemaRef;

    /// Raw Messages on a source offering `/greeting` and `/blob`.
    fn raw() -> Raw {
        let board = Arc::new(Board::default());
        let feed = Feed {
            board: Arc::clone(&board),
            dispatch: Arc::new(Dispatch::start(Vec::new()).expect("starts")),
        };
        feed.set_topics([
            greeting(),
            Arc::new(Topic::unreadable(
                "/blob",
                "the source gave no schema for it",
            )),
        ]);
        Raw::new(SourceView::new(board))
    }

    fn greeting() -> Arc<Topic> {
        Arc::new(Topic::new(
            "/greeting",
            "ros1",
            Some(SchemaRef {
                name: "std_msgs/String",
                encoding: "ros1msg",
                data: b"string data\n",
            }),
        ))
    }

    fn text(topic: &Arc<Topic>, log_time: u64, words: &str) -> Message {
        let mut data = (words.len() as u32).to_le_bytes().to_vec();
        data.extend_from_slice(words.as_bytes());
        Message {
            topic: Arc::clone(topic),
            log_time,
            received_ns: 5,
            data: Bytes::from(data),
        }
    }

    fn ask(raw: &Raw, body: Json) -> Json {
        let panel = Panel {
            viewer: 1,
            id: Arc::from("p"),
        };
        let wants = BTreeSet::new();
        match raw.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &wants,
        }) {
            Ok(Answer::Json(json)) => json,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ask_should_decode_the_topics_latest_message() {
        let raw = raw();
        let topic = greeting();
        raw.take(&[text(&topic, 10, "one"), text(&topic, 20, "two")]);

        let answer = ask(&raw, json!({"topic": "/greeting"}));

        assert_eq!(answer["seq"], "2");
        assert_eq!(answer["log_time_ns"], "20");
        assert_eq!(answer["bytes"], 7);
        assert_eq!(
            answer["message"],
            json!({"t": "message", "fields": [["data", {"t": "string", "v": "two"}]]})
        );
        assert_eq!(answer["problem"], Json::Null);
    }

    #[test]
    fn ask_after_the_latest_should_wait_and_say_nothing_newer_came() {
        let raw = raw();
        let topic = greeting();
        raw.take(&[text(&topic, 10, "one")]);
        let started = Instant::now();

        let answer = ask(&raw, json!({"topic": "/greeting", "after": "1"}));

        assert!(started.elapsed() >= LATEST_WAIT - Duration::from_millis(50));
        assert_eq!(answer["seq"], "1");
        assert_eq!(answer["message"], Json::Null);
    }

    #[test]
    fn ask_after_the_latest_should_be_answered_as_soon_as_a_newer_one_comes() {
        let raw = Arc::new(raw());
        let topic = greeting();
        raw.take(&[text(&topic, 10, "one")]);
        let later = Arc::clone(&raw);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            later.take(&[text(&topic, 20, "two")]);
        });
        let started = Instant::now();

        let answer = ask(&raw, json!({"topic": "/greeting", "after": "1"}));

        sender.join().expect("sent");
        assert!(started.elapsed() < LATEST_WAIT);
        assert_eq!(answer["seq"], "2");
    }

    #[test]
    fn restart_should_forget_every_message_and_answer_a_waiting_panel_at_once() {
        let raw = Arc::new(raw());
        let topic = greeting();
        raw.take(&[text(&topic, 10, "one")]);
        let later = Arc::clone(&raw);
        let restarting = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            later.restart(&Restart {
                why: Why::Seek,
                at_ns: Some(0),
                epoch: 2,
            });
        });
        let started = Instant::now();

        let waited = ask(&raw, json!({"topic": "/greeting", "after": "1"}));
        restarting.join().expect("restarted");

        assert!(started.elapsed() < LATEST_WAIT);
        assert_eq!(waited["message"], Json::Null);
    }

    #[test]
    fn message_that_does_not_decode_should_say_why_and_be_counted_once() {
        let raw = raw();
        let topic = greeting();
        raw.take(&[Message {
            data: Bytes::from_static(&[9, 0, 0, 0, b'x']),
            ..text(&topic, 10, "")
        }]);

        let answer = ask(&raw, json!({"topic": "/greeting"}));
        ask(&raw, json!({"topic": "/greeting"}));

        assert!(answer["problem"].is_string());
        let problems = raw.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(
            (problems[0].kind, problems[0].count),
            (Kind::Decoding, Some(1))
        );
    }

    #[test]
    fn unreadable_topic_should_say_why() {
        let raw = raw();
        let topic = Arc::new(Topic::unreadable(
            "/blob",
            "the source gave no schema for it",
        ));
        raw.take(&[Message {
            topic,
            log_time: 1,
            received_ns: 1,
            data: Bytes::from_static(b"?"),
        }]);

        let answer = ask(&raw, json!({"topic": "/blob"}));

        assert_eq!(
            answer["problem"],
            "`/blob` cannot be read: the source gave no schema for it"
        );
    }

    #[test]
    fn topic_not_offered_should_be_refused_saying_so() {
        let raw = raw();
        let panel = Panel {
            viewer: 1,
            id: Arc::from("p"),
        };
        let wants = BTreeSet::new();
        let body = json!({"topic": "/nowhere"});

        let refused = raw.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &wants,
        });

        assert_eq!(
            refused,
            Err("The source offers no topic `/nowhere` now".to_string())
        );
    }

    #[test]
    fn malformed_question_should_be_refused_saying_why() {
        let raw = raw();
        let panel = Panel {
            viewer: 1,
            id: Arc::from("p"),
        };
        let wants = BTreeSet::new();
        let body = json!({"after": "x"});

        let refused = raw.ask(&Asked {
            panel: &panel,
            body: &body,
            wants: &wants,
        });

        assert!(matches!(refused, Err(why) if why.contains("malformed question")));
    }
}
