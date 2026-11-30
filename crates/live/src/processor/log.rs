//! Log: every log message of the topics its panels want (`/rosout` and the like), read as
//! it arrives and kept as rows, the newest [`MOST_ROWS`] of each topic, so a panel is sent
//! only the rows it shows however long the log grows.
//!
//! It reads `rcl_interfaces/msg/Log` (ROS 2), `rosgraph_msgs/Log` (ROS 1) and
//! `foxglove.Log` by their fields, not their names, and puts their levels on one scale as
//! Foxglove's Log panel does: 1 debug, 2 info, 3 warn, 4 error, 5 fatal.
//!
//! Asked `{"topic":"/rosout","min_level":2,"terms":["arm"],"hidden":["/camera"],
//! "start":120,"count":40,"after":"812"}`, it answers `{"seq","total","start","rows",
//! "names","kept","dropped"}`: the rows that pass the filter (at least `min_level`, from
//! no node in `hidden`, and with any of `terms` in the node's name or the text, in any
//! case, as Foxglove's filter does), counted in `total`, and `count` of them from
//! `start`; without `start`, the last `count`, for a panel following the newest. Each row
//! is `{"seq","stamp_ns","level","name","msg","file","function","line"}`. `names` is
//! every node heard on the topic with how many rows it sent, for the panel's node filter.
//! Given `after`, the `seq` the panel shows, it waits up to [`NEWER_WAIT`] for a newer
//! row and otherwise answers `{"seq","unchanged":true}`; a panel that changed its filter
//! or scrolled asks without it. A restart forgets every row. A message that does not
//! read as a log message is counted in Problems. Messages of other types, which other
//! panels want, are passed over unread.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use disrupt_decode::Value;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind, Level, Problem};

use super::{Answer, Asked, Context, Message, Processor, Restart};

/// The most rows kept of each topic; older ones are let go of, and counted.
pub const MOST_ROWS: usize = 50_000;

/// The most rows sent in one answer.
pub const MOST_SENT: usize = 2_000;

/// The longest a request for newer rows waits for one.
pub const NEWER_WAIT: Duration = Duration::from_secs(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One log message, as read.
#[derive(Debug, Clone)]
struct Row {
    seq: u64,
    /// The message's own time, in nanoseconds since 1970; its log time when it has none.
    stamp_ns: i64,
    /// 1 debug, 2 info, 3 warn, 4 error, 5 fatal; 0 when not known.
    level: u8,
    name: Arc<str>,
    msg: String,
    file: String,
    function: String,
    line: u64,
    /// The name and text in lower case, for the filter.
    lower: String,
}

/// One topic's rows.
#[derive(Debug, Default)]
struct Kept {
    rows: VecDeque<Row>,
    /// Rows let go of to keep within [`MOST_ROWS`].
    dropped: u64,
    /// Every node heard, with how many rows it sent.
    names: BTreeMap<Arc<str>, u64>,
    /// Messages that did not read as log messages, and the last reason.
    failed: u64,
    last_failure: Option<String>,
}

#[derive(Default)]
struct State {
    topics: HashMap<Arc<str>, Kept>,
    seq: u64,
    restarts: u64,
}

/// Log's processor.
pub(crate) struct Log {
    state: Mutex<State>,
    arrived: Condvar,
}

pub(crate) fn make(_: &Context) -> Arc<dyn Processor> {
    Arc::new(Log {
        state: Mutex::new(State::default()),
        arrived: Condvar::new(),
    })
}

/// Whether messages of `schema` are log messages Log reads: every processor is given
/// every topic some panel wants, and the rest are not this panel's.
fn is_log(schema: &str) -> bool {
    matches!(
        schema.replace("/msg/", "/").as_str(),
        "rcl_interfaces/Log" | "rosgraph_msgs/Log" | "foxglove_msgs/Log" | "foxglove.Log"
    )
}

/// A whole number from a decoded value.
fn whole(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Int(n) => Some(*n),
        Value::UInt(n) => i64::try_from(*n).ok(),
        Value::Float(f) => Some(*f as i64),
        Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

/// A `{sec, nsec}` or `{sec, nanosec}` time, in nanoseconds.
fn time_ns(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    let sec = whole(value.get("sec").or_else(|| value.get("secs")))?;
    let nsec = whole(
        value
            .get("nsec")
            .or_else(|| value.get("nanosec"))
            .or_else(|| value.get("nsecs")),
    )
    .unwrap_or(0);
    Some(sec.saturating_mul(1_000_000_000).saturating_add(nsec))
}

/// A level on Foxglove's one scale, from the scale of the message's type.
fn normalised(level: i64, schema: &str) -> u8 {
    let schema = schema.replace("/msg/", "/");
    if schema.ends_with("rcl_interfaces/Log") {
        // ROS 2: 10 debug, 20 info, 30 warn, 40 error, 50 fatal.
        return (level / 10).clamp(0, 5) as u8;
    }
    if schema.starts_with("rosgraph_msgs/") {
        // ROS 1: 1 debug, 2 info, 4 warn, 8 error, 16 fatal.
        return match level {
            ..=0 => 0,
            1 => 1,
            2..=3 => 2,
            4..=7 => 3,
            8..=15 => 4,
            _ => 5,
        };
    }
    if schema.contains("foxglove") {
        return level.clamp(0, 5) as u8;
    }
    // Not known by name: guess the scale from the number.
    match level {
        10.. => (level / 10).clamp(0, 5) as u8,
        8 => 4,
        _ => level.clamp(0, 5) as u8,
    }
}

/// A decoded message as a row, or why it is not a log message.
fn row_of(value: &Value, schema: &str, log_time: u64, seq: u64) -> Result<Row, String> {
    let level = whole(value.get("level")).ok_or("it has no `level`")?;
    let msg = match value.get("msg").or_else(|| value.get("message")) {
        Some(Value::String(text)) => text.clone(),
        _ => return Err("it has no `msg` or `message` text".to_string()),
    };
    let stamp_ns = time_ns(value.get("stamp"))
        .or_else(|| time_ns(value.get("timestamp")))
        .or_else(|| time_ns(value.get("header").and_then(|h| h.get("stamp"))))
        .filter(|&ns| ns > 0)
        .unwrap_or_else(|| i64::try_from(log_time).unwrap_or(i64::MAX));
    let name = text(value.get("name"));
    let lower = format!("{}\n{}", name.to_lowercase(), msg.to_lowercase());
    Ok(Row {
        seq,
        stamp_ns,
        level: normalised(level, schema),
        name: Arc::from(name),
        msg,
        file: text(value.get("file")),
        function: text(value.get("function")),
        line: whole(value.get("line"))
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0),
        lower,
    })
}

#[derive(Deserialize)]
struct Question {
    topic: String,
    #[serde(default)]
    min_level: u8,
    #[serde(default)]
    terms: Vec<String>,
    #[serde(default)]
    hidden: Vec<String>,
    #[serde(default)]
    start: Option<usize>,
    #[serde(default = "default_count")]
    count: usize,
    #[serde(default)]
    after: Option<String>,
}

fn default_count() -> usize {
    200
}

fn row_json(row: &Row) -> Json {
    json!({
        "seq": row.seq.to_string(),
        "stamp_ns": row.stamp_ns.to_string(),
        "level": row.level,
        "name": &*row.name,
        "msg": row.msg,
        "file": row.file,
        "function": row.function,
        "line": row.line,
    })
}

impl Log {
    /// The newest row's number on `topic`, once it is newer than `after`, waiting until
    /// `deadline`; `None` when nothing newer came.
    fn wait_newer(&self, topic: &str, after: u64, deadline: Instant) -> bool {
        let mut state = lock(&self.state);
        let restarts = state.restarts;
        loop {
            let newest = state
                .topics
                .get(topic)
                .and_then(|kept| kept.rows.back())
                .map_or(0, |row| row.seq);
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
}

impl Processor for Log {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        for message in messages {
            if !is_log(&message.topic.schema) {
                continue;
            }
            let Ok(decoder) = &message.topic.decoder else {
                continue;
            };
            state.seq += 1;
            let seq = state.seq;
            let read = decoder
                .decode(&message.data)
                .map_err(|error| error.to_string())
                .and_then(|value| row_of(&value, &message.topic.schema, message.log_time, seq));
            let kept = state
                .topics
                .entry(Arc::clone(&message.topic.name))
                .or_default();
            match read {
                Ok(row) => {
                    *kept.names.entry(Arc::clone(&row.name)).or_default() += 1;
                    kept.rows.push_back(row);
                    while kept.rows.len() > MOST_ROWS {
                        kept.rows.pop_front();
                        kept.dropped += 1;
                    }
                }
                Err(why) => {
                    kept.failed += 1;
                    kept.last_failure = Some(why);
                }
            }
        }
        drop(state);
        self.arrived.notify_all();
    }

    fn restart(&self, _: &Restart) {
        let mut state = lock(&self.state);
        state.topics.clear();
        state.restarts += 1;
        drop(state);
        self.arrived.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let topic = question.topic.as_str();
        if let Some(after) = question.after.as_deref() {
            let after = after
                .parse::<u64>()
                .map_err(|_| "after must be a whole number in a string".to_string())?;
            if !self.wait_newer(topic, after, Instant::now() + NEWER_WAIT) {
                return Ok(Answer::Json(
                    json!({ "seq": after.to_string(), "unchanged": true }),
                ));
            }
        }
        let terms: Vec<String> = question
            .terms
            .iter()
            .map(|term| term.trim().to_lowercase())
            .filter(|term| !term.is_empty())
            .collect();
        let state = lock(&self.state);
        let Some(kept) = state.topics.get(topic) else {
            return Ok(Answer::Json(json!({
                "seq": "0",
                "total": 0,
                "start": 0,
                "rows": [],
                "names": [],
                "kept": 0,
                "dropped": 0,
            })));
        };
        let passes = |row: &&Row| {
            row.level >= question.min_level
                && !question.hidden.iter().any(|name| **name == *row.name)
                && (terms.is_empty() || terms.iter().any(|term| row.lower.contains(term)))
        };
        let filtering = question.min_level > 0 || !question.hidden.is_empty() || !terms.is_empty();
        let count = question.count.min(MOST_SENT);
        let (total, start, rows): (usize, usize, Vec<Json>) = if filtering {
            let matched: Vec<&Row> = kept.rows.iter().filter(passes).collect();
            let total = matched.len();
            let start = question
                .start
                .unwrap_or_else(|| total.saturating_sub(count))
                .min(total);
            let end = (start + count).min(total);
            (
                total,
                start,
                matched[start..end]
                    .iter()
                    .map(|row| row_json(row))
                    .collect(),
            )
        } else {
            let total = kept.rows.len();
            let start = question
                .start
                .unwrap_or_else(|| total.saturating_sub(count))
                .min(total);
            let end = (start + count).min(total);
            (
                total,
                start,
                kept.rows.range(start..end).map(row_json).collect(),
            )
        };
        let seq = kept.rows.back().map_or(0, |row| row.seq);
        Ok(Answer::Json(json!({
            "seq": seq.to_string(),
            "total": total,
            "start": start,
            "rows": rows,
            "names": kept
                .names
                .iter()
                .map(|(name, count)| json!({ "name": &**name, "count": count }))
                .collect::<Vec<_>>(),
            "kept": kept.rows.len(),
            "dropped": kept.dropped,
        })))
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut failed: Vec<(&Arc<str>, &Kept)> = state
            .topics
            .iter()
            .filter(|(_, kept)| kept.failed > 0)
            .collect();
        failed.sort_by(|a, b| a.0.cmp(b.0));
        failed
            .into_iter()
            .map(|(topic, kept)| Problem {
                level: Level::Warning,
                kind: Kind::Decoding,
                topic: Some(topic.to_string()),
                message: format!(
                    "{} {} on `{topic}` could not be shown in Log: {}",
                    kept.failed,
                    if kept.failed == 1 {
                        "message"
                    } else {
                        "messages"
                    },
                    kept.last_failure.as_deref().unwrap_or("no reason given"),
                ),
                count: Some(kept.failed),
                from_ns: None,
                until_ns: None,
                action: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Ros1};
    use crate::topic::Topic;

    /// `rosgraph_msgs/Log` as ROS 1 defines it.
    const ROS1_LOG: &str = "byte DEBUG=1\nbyte INFO=2\nbyte WARN=4\nbyte ERROR=8\nbyte FATAL=16\n\
        Header header\nbyte level\nstring name\nstring msg\nstring file\nstring function\n\
        uint32 line\nstring[] topics\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";

    fn rosout() -> Arc<Topic> {
        testing::ros1_topic("/rosout", "rosgraph_msgs/Log", ROS1_LOG)
    }

    /// A ROS 1 log message stamped `stamp_ns`.
    fn ros1_log(stamp_ns: u64, level: i8, name: &str, msg: &str) -> Vec<u8> {
        Ros1::default()
            .u32(0)
            .time(stamp_ns)
            .string("")
            .i8(level)
            .string(name)
            .string(msg)
            .string("arm.py")
            .string("move")
            .u32(42)
            .len(0)
            .done()
    }

    fn log() -> Arc<dyn Processor> {
        make(&testing::context(&testing::feed()))
    }

    /// `/rosout` with messages from `/arm` and `/camera` at each level.
    fn filled() -> Arc<dyn Processor> {
        let log = log();
        let topic = rosout();
        let rows = [
            (1, "/arm", "starting"),
            (2, "/arm", "moving to pick"),
            (4, "/camera", "frame dropped"),
            (8, "/arm", "Joint limit reached"),
            (16, "/camera", "device lost"),
        ];
        let messages: Vec<Message> = rows
            .iter()
            .enumerate()
            .map(|(i, (level, name, msg))| {
                let t = 1_000_000_000 * (i as u64 + 1);
                testing::message(&topic, t, ros1_log(t + 5, *level, name, msg))
            })
            .collect();
        log.take(&messages);
        log
    }

    fn texts(answer: &Json) -> Vec<&str> {
        answer["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["msg"].as_str().expect("msg"))
            .collect()
    }

    #[test]
    fn ros1_message_should_become_a_row_on_foxgloves_scale() {
        let log = filled();

        let answer = testing::ask_json(&*log, json!({"topic": "/rosout"}));

        let levels: Vec<u64> = answer["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["level"].as_u64().expect("a level"))
            .collect();
        assert_eq!(levels, [1, 2, 3, 4, 5]);
        let first = &answer["rows"][0];
        assert_eq!(first["name"], "/arm");
        assert_eq!(first["stamp_ns"], "1000000005");
        assert_eq!(
            (
                first["file"].clone(),
                first["function"].clone(),
                first["line"].clone()
            ),
            (json!("arm.py"), json!("move"), json!(42))
        );
        assert_eq!(answer["total"], 5);
        assert_eq!(answer["kept"], 5);
        assert_eq!(
            answer["names"],
            json!([{"name": "/arm", "count": 3}, {"name": "/camera", "count": 2}])
        );
    }

    #[test]
    fn ros2_and_foxglove_levels_should_be_put_on_one_scale() {
        assert_eq!(normalised(10, "rcl_interfaces/msg/Log"), 1);
        assert_eq!(normalised(30, "rcl_interfaces/msg/Log"), 3);
        assert_eq!(normalised(50, "rcl_interfaces/msg/Log"), 5);
        assert_eq!(normalised(4, "foxglove.Log"), 4);
        assert_eq!(normalised(3, "rosgraph_msgs/Log"), 2);
        assert_eq!(normalised(40, "my/Log"), 4);
        assert_eq!(normalised(8, "my/Log"), 4);
    }

    #[test]
    fn foxglove_log_should_be_read_by_its_fields() {
        let log = log();
        let topic = testing::json_topic("/log", "foxglove.Log");
        let message = json!({
            "timestamp": {"sec": 3, "nsec": 4},
            "level": 4,
            "message": "gripper stalled",
            "name": "gripper",
            "file": "g.cpp",
            "line": 7,
        });
        log.take(&[testing::message(
            &topic,
            1,
            message.to_string().into_bytes(),
        )]);

        let answer = testing::ask_json(&*log, json!({"topic": "/log"}));

        let row = &answer["rows"][0];
        assert_eq!(row["msg"], "gripper stalled");
        assert_eq!(row["level"], 4);
        assert_eq!(row["stamp_ns"], "3000000004");
    }

    #[test]
    fn message_without_a_stamp_should_be_stamped_with_its_log_time() {
        let log = log();
        let topic = testing::json_topic("/log", "foxglove.Log");
        let message = json!({"level": 2, "message": "hi"});
        log.take(&[testing::message(
            &topic,
            77,
            message.to_string().into_bytes(),
        )]);

        let answer = testing::ask_json(&*log, json!({"topic": "/log"}));

        assert_eq!(answer["rows"][0]["stamp_ns"], "77");
    }

    #[test]
    fn filter_should_keep_rows_at_the_level_from_shown_nodes_with_a_term_in_any_case() {
        let log = filled();

        let warn = testing::ask_json(&*log, json!({"topic": "/rosout", "min_level": 3}));
        let arm = testing::ask_json(&*log, json!({"topic": "/rosout", "hidden": ["/camera"]}));
        let joint = testing::ask_json(&*log, json!({"topic": "/rosout", "terms": ["JOINT", " "]}));
        let by_name = testing::ask_json(&*log, json!({"topic": "/rosout", "terms": ["camera"]}));

        assert_eq!(
            texts(&warn),
            ["frame dropped", "Joint limit reached", "device lost"]
        );
        assert_eq!(
            texts(&arm),
            ["starting", "moving to pick", "Joint limit reached"]
        );
        assert_eq!(texts(&joint), ["Joint limit reached"]);
        assert_eq!(texts(&by_name), ["frame dropped", "device lost"]);
        assert_eq!(warn["total"], 3);
    }

    #[test]
    fn panel_following_the_newest_should_be_sent_the_last_rows() {
        let log = filled();

        let last = testing::ask_json(&*log, json!({"topic": "/rosout", "count": 2}));
        let scrolled =
            testing::ask_json(&*log, json!({"topic": "/rosout", "start": 1, "count": 2}));
        let filtered = testing::ask_json(
            &*log,
            json!({"topic": "/rosout", "min_level": 2, "start": 1, "count": 2}),
        );

        assert_eq!(texts(&last), ["Joint limit reached", "device lost"]);
        assert_eq!(last["start"], 3);
        assert_eq!(texts(&scrolled), ["moving to pick", "frame dropped"]);
        assert_eq!(texts(&filtered), ["frame dropped", "Joint limit reached"]);
    }

    #[test]
    fn rows_past_the_most_kept_should_let_the_oldest_go_and_count_them() {
        let log = log();
        let topic = testing::json_topic("/log", "foxglove.Log");
        let messages: Vec<Message> = (0..=MOST_ROWS as u64)
            .map(|i| {
                let message = json!({"level": 2, "message": i.to_string()});
                testing::message(&topic, i, message.to_string().into_bytes())
            })
            .collect();
        log.take(&messages);

        let answer = testing::ask_json(&*log, json!({"topic": "/log", "start": 0, "count": 1}));

        assert_eq!(answer["kept"], MOST_ROWS);
        assert_eq!(answer["dropped"], 1);
        assert_eq!(texts(&answer), ["1"]);
    }

    #[test]
    fn answer_should_carry_at_most_the_most_sent() {
        let log = log();
        let topic = testing::json_topic("/log", "foxglove.Log");
        let messages: Vec<Message> = (0..MOST_SENT as u64 + 10)
            .map(|i| {
                let message = json!({"level": 2, "message": i.to_string()});
                testing::message(&topic, i, message.to_string().into_bytes())
            })
            .collect();
        log.take(&messages);

        let answer = testing::ask_json(&*log, json!({"topic": "/log", "count": 100_000}));

        assert_eq!(answer["rows"].as_array().map(Vec::len), Some(MOST_SENT));
    }

    #[test]
    fn panel_with_the_newest_row_should_be_told_nothing_changed_after_waiting() {
        let log = filled();
        let seq = testing::ask_json(&*log, json!({"topic": "/rosout"}))["seq"].clone();
        let started = Instant::now();

        let answer = testing::ask_json(&*log, json!({"topic": "/rosout", "after": seq}));

        assert!(started.elapsed() >= NEWER_WAIT - Duration::from_millis(50));
        assert_eq!(answer, json!({"seq": seq, "unchanged": true}));
    }

    #[test]
    fn panel_waiting_for_a_newer_row_should_be_answered_as_soon_as_one_comes() {
        let log = filled();
        let seq = testing::ask_json(&*log, json!({"topic": "/rosout"}))["seq"].clone();
        let later = Arc::clone(&log);
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let message = testing::message(&rosout(), 9, ros1_log(9, 2, "/arm", "done"));
            later.take(&[message]);
        });
        let started = Instant::now();

        let answer = testing::ask_json(&*log, json!({"topic": "/rosout", "after": seq}));

        sender.join().expect("sent");
        assert!(started.elapsed() < NEWER_WAIT);
        assert_eq!(answer["total"], 6);
    }

    #[test]
    fn restart_should_forget_every_row() {
        let log = filled();

        log.restart(&Restart {
            why: crate::processor::Why::Seek,
            at_ns: Some(0),
            epoch: 2,
        });
        let answer = testing::ask_json(&*log, json!({"topic": "/rosout"}));

        assert_eq!(answer["total"], 0);
        assert_eq!(answer["rows"], json!([]));
    }

    #[test]
    fn message_that_is_not_a_log_message_should_be_counted_in_problems() {
        let log = log();
        let topic = testing::json_topic("/log", "foxglove.Log");
        log.take(&[
            testing::message(&topic, 1, br#"{"message": "no level"}"#.to_vec()),
            testing::message(&topic, 2, br#"{"level": 2}"#.to_vec()),
        ]);

        let problems = log.problems();

        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].count, Some(2));
        assert_eq!(
            problems[0].message,
            "2 messages on `/log` could not be shown in Log: it has no `msg` or `message` text"
        );
    }

    #[test]
    fn messages_of_other_types_should_be_passed_over_unread() {
        let log = log();
        let other = testing::json_topic("/odom", "nav_msgs/Odometry");
        log.take(&[testing::message(&other, 1, b"{}".to_vec())]);

        let answer = testing::ask_json(&*log, json!({"topic": "/odom"}));

        assert_eq!(answer["total"], 0);
        assert!(log.problems().is_empty());
    }
}
