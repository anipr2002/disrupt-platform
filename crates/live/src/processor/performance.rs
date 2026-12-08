//! Playback Performance: how much of the source reaches the panels, and how long the
//! last seek took to bring anything, as Foxglove's Playback Performance panel shows.
//!
//! It counts what every processor is given (the topics some panel wants, as Foxglove
//! counts what its player subscribed to) over the last [`WINDOW`]: messages and bytes a
//! second, in all and for each topic. A seek of a recording starts a stopwatch that the
//! first messages after it stop. What the page itself does (its frame rate, the playback
//! speed it shows) the panel measures in the page.
//!
//! Asked anything (`{}`), it answers
//! `{"window_ms", "messages_per_s", "bytes_per_s", "last_seek_ms", "topics": [{"topic",
//! "messages_per_s", "bytes_per_s"}]}`: rates `null` until a quarter of a second of
//! messages has been counted, `last_seek_ms` `null` before any seek has brought
//! messages, and at most [`MOST_TOPICS`] topics, the most bytes first.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};

use super::{Answer, Asked, Context, Message, Processor, Restart, Why};

/// How far back rates are counted.
pub const WINDOW: Duration = Duration::from_secs(2);

/// The shortest stretch a rate is given for: less says nothing steady.
const SHORTEST: Duration = Duration::from_millis(250);

/// The most topics an answer lists.
pub const MOST_TOPICS: usize = 50;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What arrived at one moment on one topic.
struct Arrival {
    at: Instant,
    topic: Arc<str>,
    messages: u64,
    bytes: u64,
}

#[derive(Default)]
struct State {
    arrivals: VecDeque<Arrival>,
    /// When counting began: the first messages since the source opened or was sought.
    since: Option<Instant>,
    /// When the seek being timed was asked for.
    seeking: Option<Instant>,
    last_seek: Option<Duration>,
}

impl State {
    fn take(&mut self, messages: &[Message], at: Instant) {
        if messages.is_empty() {
            return;
        }
        if let Some(asked) = self.seeking.take() {
            self.last_seek = Some(at.saturating_duration_since(asked));
        }
        self.since.get_or_insert(at);
        let mut by_topic: HashMap<&Arc<str>, (u64, u64)> = HashMap::new();
        for message in messages {
            let counted = by_topic.entry(&message.topic.name).or_default();
            counted.0 += 1;
            counted.1 += message.data.len() as u64;
        }
        for (topic, (messages, bytes)) in by_topic {
            self.arrivals.push_back(Arrival {
                at,
                topic: Arc::clone(topic),
                messages,
                bytes,
            });
        }
        self.forget(at);
    }

    fn forget(&mut self, at: Instant) {
        while self
            .arrivals
            .front()
            .is_some_and(|a| at.saturating_duration_since(a.at) > WINDOW)
        {
            self.arrivals.pop_front();
        }
    }

    fn answer(&mut self, at: Instant) -> Json {
        self.forget(at);
        let span = self
            .since
            .map(|since| at.saturating_duration_since(since).min(WINDOW))
            .filter(|span| *span >= SHORTEST);
        let rate = |n: u64| span.map(|span| n as f64 / span.as_secs_f64());
        let mut topics: HashMap<&Arc<str>, (u64, u64)> = HashMap::new();
        let (mut messages, mut bytes) = (0, 0);
        for arrival in &self.arrivals {
            let counted = topics.entry(&arrival.topic).or_default();
            counted.0 += arrival.messages;
            counted.1 += arrival.bytes;
            messages += arrival.messages;
            bytes += arrival.bytes;
        }
        let mut topics: Vec<_> = topics.into_iter().collect();
        topics.sort_by(|a, b| b.1.1.cmp(&a.1.1).then_with(|| a.0.cmp(b.0)));
        topics.truncate(MOST_TOPICS);
        json!({
            "window_ms": WINDOW.as_millis() as u64,
            "messages_per_s": rate(messages),
            "bytes_per_s": rate(bytes),
            "last_seek_ms": self.last_seek.map(|d| d.as_secs_f64() * 1e3),
            "topics": topics
                .into_iter()
                .map(|(topic, (messages, bytes))| json!({
                    "topic": topic.as_ref(),
                    "messages_per_s": rate(messages),
                    "bytes_per_s": rate(bytes),
                }))
                .collect::<Vec<_>>(),
        })
    }

    fn restart(&mut self, why: Why, at: Instant) {
        match why {
            Why::Seek => {
                self.arrivals.clear();
                self.since = None;
                self.seeking = Some(at);
            }
            Why::Opened => *self = State::default(),
            // A connection made again goes on counting.
            Why::Reconnected => {}
        }
    }
}

/// The processor for Playback Performance.
struct Performance(Mutex<State>);

pub(super) fn make(_: &Context) -> Arc<dyn Processor> {
    Arc::new(Performance(Mutex::new(State::default())))
}

impl Processor for Performance {
    fn take(&self, messages: &[Message]) {
        lock(&self.0).take(messages, Instant::now());
    }

    fn restart(&self, restart: &Restart) {
        lock(&self.0).restart(restart.why, Instant::now());
    }

    fn ask(&self, _: &Asked<'_>) -> Result<Answer, String> {
        Ok(Answer::Json(lock(&self.0).answer(Instant::now())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    const MS: Duration = Duration::from_millis(1);

    fn messages(topic: &str, count: usize, bytes: usize) -> Vec<Message> {
        let topic = testing::ros1_topic(topic, "pkg/V", testing::V);
        (0..count)
            .map(|i| testing::message(&topic, i as u64 + 1, vec![0; bytes]))
            .collect()
    }

    #[test]
    fn rates_should_count_each_topics_messages_and_bytes_over_the_window() {
        let start = Instant::now();
        let mut state = State::default();
        state.take(&messages("/small", 10, 4), start);
        state.take(&messages("/big", 5, 1_000), start + 500 * MS);
        state.take(&messages("/small", 10, 4), start + 1_000 * MS);

        let answer = state.answer(start + 1_000 * MS);

        assert_eq!(answer["messages_per_s"], 25.0);
        assert_eq!(answer["bytes_per_s"], 5_080.0);
        assert_eq!(
            answer["topics"],
            json!([
                {"topic": "/big", "messages_per_s": 5.0, "bytes_per_s": 5_000.0},
                {"topic": "/small", "messages_per_s": 20.0, "bytes_per_s": 80.0},
            ])
        );
    }

    #[test]
    fn rates_should_leave_out_what_arrived_before_the_window() {
        let start = Instant::now();
        let mut state = State::default();
        state.take(&messages("/a", 100, 1), start);
        state.take(&messages("/a", 4, 1), start + 3_000 * MS);

        let answer = state.answer(start + 4_000 * MS);

        assert_eq!(answer["messages_per_s"], 2.0);
    }

    #[test]
    fn rates_should_be_null_until_a_quarter_second_has_been_counted() {
        let start = Instant::now();
        let mut state = State::default();
        state.take(&messages("/a", 4, 1), start);

        let answer = state.answer(start + 100 * MS);

        assert_eq!(answer["messages_per_s"], Json::Null);
        assert_eq!(answer["topics"][0]["bytes_per_s"], Json::Null);
    }

    #[test]
    fn a_seek_should_be_timed_until_its_first_messages_and_start_the_rates_again() {
        let start = Instant::now();
        let mut state = State::default();
        state.take(&messages("/a", 100, 1), start);

        state.restart(Why::Seek, start + 1_000 * MS);
        state.take(&[], start + 1_010 * MS);
        let waiting = state.answer(start + 1_020 * MS);
        state.take(&messages("/a", 3, 1), start + 1_042 * MS);
        let answer = state.answer(start + 1_542 * MS);

        assert_eq!(waiting["last_seek_ms"], Json::Null);
        assert_eq!(waiting["topics"], json!([]));
        assert_eq!(answer["last_seek_ms"], 42.0);
        assert_eq!(answer["messages_per_s"], 6.0);
    }

    #[test]
    fn another_source_should_forget_the_last_seek_and_a_new_connection_should_not() {
        let start = Instant::now();
        let mut state = State::default();
        state.restart(Why::Seek, start);
        state.take(&messages("/a", 1, 1), start + 5 * MS);

        state.restart(Why::Reconnected, start + 10 * MS);
        assert_eq!(state.answer(start + 10 * MS)["last_seek_ms"], 5.0);
        state.restart(Why::Opened, start + 20 * MS);
        assert_eq!(state.answer(start + 20 * MS)["last_seek_ms"], Json::Null);
    }
}
