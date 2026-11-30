//! The log on the timeline: `/rosout` and its kin (`rcl_interfaces/Log`,
//! `rosgraph_msgs/Log`, `foxglove.Log`, read as the Log panel reads them) as ticks in the
//! colour of their level, and the message under the pointer.
//!
//! A recording's log topic is read once, on a thread of its own, the first time its
//! track is drawn: each message decoded for its level and kept as its log time and level,
//! nine bytes. Until it is read the track says so and draws its messages as any other.
//! A live log topic's messages are kept whole as they arrive, the newest
//! [`LIVE_MOST_SAID`] and the last [`super::LIVE_KEPT_NS`], so the one under the pointer
//! can be shown without asking the source again.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use disrupt_files::Topics;
use serde_json::{Value as Json, json};

use crate::processor::log::{is_log, row_of};
use crate::source::{Recorded, SourceView};
use crate::topic::Topic;

use super::{count_columns, lock, partition};

/// The most messages of one live log topic kept, as many as the Log panel keeps.
pub const LIVE_MOST_SAID: usize = crate::processor::log::MOST_ROWS;

/// Whether messages of `schema` are log messages the timeline draws as ticks.
pub fn is_log_schema(schema: &str) -> bool {
    is_log(schema)
}

/// A log message as the timeline keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// When it was logged, in nanoseconds.
    pub log_ns: u64,
    /// Its own time, in nanoseconds; its log time when it has none.
    pub stamp_ns: i64,
    /// 1 debug, 2 info, 3 warn, 4 error, 5 fatal; 0 when not known.
    pub level: u8,
    /// Who said it.
    pub name: Arc<str>,
    pub msg: String,
}

impl Said {
    /// A decoded log message, or why it is not one.
    pub(super) fn of(topic: &Topic, data: &[u8], log_ns: u64) -> Result<Self, String> {
        let decoder = topic.decoder.as_ref().map_err(Clone::clone)?;
        let value = decoder.decode(data).map_err(|e| e.to_string())?;
        let row = row_of(&value, &topic.schema, log_ns, 0)?;
        Ok(Self {
            log_ns,
            stamp_ns: row.stamp_ns,
            level: row.level,
            name: row.name,
            msg: row.msg,
        })
    }

    /// As the pointer's question is answered.
    pub(super) fn json(&self) -> Json {
        json!({
            "log_ns": self.log_ns.to_string(),
            "stamp_ns": self.stamp_ns.to_string(),
            "level": self.level,
            "name": &*self.name,
            "msg": self.msg,
        })
    }
}

/// The highest level among the messages in each of `columns` equal stretches of
/// `[from, to)`, 0 where there are none: `at(i)` is the `i`th message's log time and
/// level, in order of time.
pub fn levels_of(
    len: usize,
    at: impl Fn(usize) -> (u64, u8),
    from: u64,
    to: u64,
    columns: usize,
) -> Vec<u8> {
    let time = |i: usize| at(i).0;
    let counts = count_columns(len, time, from, to, columns);
    let mut i = partition(len, &time, from);
    counts
        .iter()
        .map(|&n| {
            let end = i + n as usize;
            let most = (i..end).map(|j| at(j).1).max().unwrap_or(0);
            i = end;
            most
        })
        .collect()
}

/// Which message of `[from, to)` the pointer shows, and how many are there: the most
/// severe, and of those the nearest the middle.
pub fn pick(
    len: usize,
    at: impl Fn(usize) -> (u64, u8),
    from: u64,
    to: u64,
) -> Option<(usize, usize)> {
    let time = |i: usize| at(i).0;
    let start = partition(len, &time, from);
    let end = partition(len, &time, to);
    let middle = from / 2 + to / 2;
    let best = (start..end).max_by_key(|&i| {
        let (t, level) = at(i);
        (level, std::cmp::Reverse(t.abs_diff(middle)))
    })?;
    Some((best, end - start))
}

/// A recording's log topic as read so far.
#[derive(Debug, Default)]
pub(super) struct Read {
    /// The source opened when it was read.
    generation: u64,
    pub(super) done: bool,
    /// Each message's log time and level, in order.
    pub(super) levels: Vec<(u64, u8)>,
    /// Why some messages did not read as log messages.
    pub(super) problem: Option<String>,
}

/// The recording's log topics, read once each.
pub(super) type Reads = Arc<Mutex<HashMap<String, Read>>>;

/// The levels of `topic` in `recording` as read, starting to read them, on a thread of
/// their own, the first time they are asked for. `None` until they are read.
pub(super) fn levels(
    reads: &Reads,
    source: &SourceView,
    topic: &Arc<Topic>,
    recording: &Arc<Recorded>,
) -> Option<Arc<[(u64, u8)]>> {
    let generation = source.generation();
    {
        let mut held = lock(reads);
        if let Some(read) = held.get(&*topic.name)
            && read.generation == generation
        {
            return read.done.then(|| Arc::from(read.levels.as_slice()));
        }
        held.insert(
            topic.name.to_string(),
            Read {
                generation,
                ..Read::default()
            },
        );
    }
    let kept = Arc::clone(reads);
    let source = source.clone();
    let name = topic.name.to_string();
    let topic = Arc::clone(topic);
    let recording = Arc::clone(recording);
    let spawned = std::thread::Builder::new()
        .name("disrupt-timeline-log".into())
        .spawn(move || {
            let mut levels = Vec::new();
            let mut problem = None;
            if let Some(range) = recording.time.clone() {
                let only = Topics::only([topic.name.to_string()]);
                for message in recording.files.messages(&only, range) {
                    if source.generation() != generation {
                        return;
                    }
                    match message {
                        Ok(message) => match Said::of(&topic, &message.data, message.log_time) {
                            Ok(said) => levels.push((message.log_time, said.level)),
                            Err(why) => {
                                levels.push((message.log_time, 0));
                                problem = Some(why);
                            }
                        },
                        Err(error) => {
                            problem = Some(error.to_string());
                            break;
                        }
                    }
                }
            }
            let mut held = lock(&kept);
            if let Some(read) = held.get_mut(&*topic.name)
                && read.generation == generation
            {
                read.levels = levels;
                read.problem = problem;
                read.done = true;
            }
        });
    if let Err(error) = spawned {
        let mut held = lock(reads);
        if let Some(read) = held.get_mut(&name) {
            read.done = true;
            read.problem = Some(format!("no thread to read it on: {error}"));
        }
    }
    None
}

/// The message of `topic` logged at `log_ns` with `level`, read from `recording`.
pub(super) fn said_at(
    recording: &Recorded,
    topic: &Topic,
    log_ns: u64,
    level: u8,
) -> Result<Option<Said>, String> {
    let only = Topics::only([topic.name.to_string()]);
    let mut first = None;
    for message in recording.files.messages(&only, log_ns..=log_ns) {
        let message = message.map_err(|e| e.to_string())?;
        let Ok(said) = Said::of(topic, &message.data, message.log_time) else {
            continue;
        };
        if said.level == level {
            return Ok(Some(said));
        }
        first.get_or_insert(said);
    }
    Ok(first)
}

/// A live log topic's messages, newest last, letting go of the oldest.
#[derive(Debug, Default)]
pub(super) struct LiveSaid {
    pub(super) said: VecDeque<Said>,
}

impl LiveSaid {
    /// Keeps `said` in order of log time, and no more than the newest kept.
    pub(super) fn take(&mut self, said: Said, oldest_ns: u64) {
        let place = self.said.partition_point(|s| s.log_ns <= said.log_ns);
        self.said.insert(place, said);
        while self.said.len() > LIVE_MOST_SAID
            || self.said.front().is_some_and(|s| s.log_ns < oldest_ns)
        {
            self.said.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_should_be_the_most_severe_in_each_column() {
        let said = [(0, 2), (5, 4), (9, 1), (12, 3), (35, 2)];

        let levels = levels_of(said.len(), |i| said[i], 0, 40, 4);

        assert_eq!(levels, [4, 3, 0, 2]);
    }

    #[test]
    fn pick_should_show_the_most_severe_then_the_nearest_the_middle() {
        let said = [(10, 2), (40, 3), (48, 3), (55, 3), (90, 5)];

        // Of 0..80, three warnings, and the one at 40 is in the middle; of 30..60, the
        // one at 48 is nearest 45.
        assert_eq!(pick(said.len(), |i| said[i], 0, 80), Some((1, 4)));
        assert_eq!(pick(said.len(), |i| said[i], 30, 60), Some((2, 3)));
        assert_eq!(pick(said.len(), |i| said[i], 0, 100), Some((4, 5)));
        assert_eq!(pick(said.len(), |i| said[i], 60, 80), None);
    }

    #[test]
    fn a_live_log_should_keep_order_and_let_go_of_the_oldest() {
        let mut live = LiveSaid::default();
        let said = |log_ns| Said {
            log_ns,
            stamp_ns: 0,
            level: 2,
            name: Arc::from("n"),
            msg: String::new(),
        };

        live.take(said(30), 0);
        live.take(said(10), 0);
        live.take(said(20), 15);

        let times: Vec<u64> = live.said.iter().map(|s| s.log_ns).collect();
        assert_eq!(times, [20, 30]);
    }
}
