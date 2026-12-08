//! The source open in the app, as the agent tools look at it (`disrupt_agent::SourceLook`):
//! how it stands with its topics and problems, and a topic's latest message, read through
//! Raw Messages' processor by a viewer of its own that wants the topic only while it asks.

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_agent::{Latest, SourceLook};
use disrupt_live::processor::Answer;
use disrupt_live::{Kind, Playback, Problem, Sources, Status, TopicInfo};
use serde_json::{Value, json};

/// The panel a viewer asking for the agent wants its topic as.
const PANEL: &str = "agent-message";

/// The source the app has open, for the agent tools.
pub(crate) struct LookAtSource(pub(crate) Arc<Sources>);

impl SourceLook for LookAtSource {
    fn describe(&self) -> Value {
        described(&self.0.status(), &self.0.topics(), &self.0.problems())
    }

    fn latest(&self, topic: String, patience: Duration) -> Latest {
        let viewer = self.0.viewer();
        Box::pin(async move {
            viewer.want(PANEL, vec![topic.clone()]);
            let until = Instant::now() + patience;
            loop {
                let (_, answer) = viewer
                    .ask(PANEL, "raw_messages", json!({ "topic": topic }))
                    .await
                    .map_err(|error| error.to_string())?;
                let Answer::Json(answer) = answer else {
                    return Err("Raw Messages answered in bytes".to_owned());
                };
                if let Some(message) = arrived(answer) {
                    return Ok(message);
                }
                if Instant::now() >= until {
                    return Err(format!(
                        "No message came on `{topic}` in {} s",
                        patience.as_secs_f64().max(1.0)
                    ));
                }
            }
            // The viewer goes with this future, and the topic is no longer wanted.
        })
    }
}

/// Nanoseconds since 1970 as Unix seconds, to the microsecond, as `read` gives times.
fn unix_s(ns: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "microseconds survive in an f64 for millennia"
    )]
    let seconds = (ns / 1_000) as f64 / 1e6;
    seconds
}

/// A time Raw Messages gives as a string of nanoseconds, in Unix seconds.
fn unix_s_of(text: &Value) -> Option<f64> {
    text.as_str()?.parse::<i64>().ok().map(unix_s)
}

fn playback_value(playback: &Playback) -> Value {
    let at = |ns: u64| i64::try_from(ns).map(unix_s).ok();
    json!({
        "start": at(playback.start_ns),
        "end": at(playback.end_ns),
        "at": at(playback.at_ns),
        "playing": playback.playing,
        "speed": playback.speed,
        "looping": playback.looping,
    })
}

/// How the source stands, its topics and its problems, as the agent is given them.
fn described(status: &Status, topics: &[TopicInfo], problems: &[Problem]) -> Value {
    json!({
        "kind": status.kind.map(Kind::name),
        "state": status.state.name(),
        "name": status.name,
        "url": status.url,
        "paths": status.paths,
        "problem": status.problem,
        "server": status.server.as_ref().map(|server| json!({
            "name": server.name,
            "ros_distro": server.ros_distro,
        })),
        "since": status.since_ns.map(unix_s),
        "playback": status.playback.as_ref().map(playback_value),
        "topics": topics.iter().map(|topic| json!({
            "topic": topic.topic,
            "schema": topic.schema,
            "encoding": topic.encoding,
            "rate_hz": topic.rate_hz.map(|hz| (hz * 100.0).round() / 100.0),
            "messages": topic.messages,
            "problem": topic.problem,
        })).collect::<Vec<_>>(),
        "problems": problems.iter().map(|problem| json!({
            "level": problem.level.name(),
            "kind": problem.kind.name(),
            "topic": problem.topic,
            "message": problem.message,
            "count": problem.count,
            "from": problem.from_ns.map(unix_s),
            "until": problem.until_ns.map(unix_s),
        })).collect::<Vec<_>>(),
    })
}

/// What Raw Messages answered, as the agent is given it, once a message has come: one
/// that decoded, or one that would not with why. `None` while nothing has come.
fn arrived(answer: Value) -> Option<Value> {
    let message = answer.get("message").cloned().unwrap_or(Value::Null);
    let problem = answer.get("problem").cloned().unwrap_or(Value::Null);
    if message.is_null() && problem.is_null() {
        return None;
    }
    Some(json!({
        "topic": answer.get("topic"),
        "logged": answer.get("log_time_ns").and_then(unix_s_of),
        "received": answer.get("received_ns").and_then(unix_s_of),
        "bytes": answer.get("bytes"),
        "message": message,
        "problem": problem,
    }))
}

#[cfg(test)]
mod tests {
    use disrupt_live::State;

    use super::*;

    fn connected() -> Status {
        Status {
            kind: Some(Kind::Foxglove),
            state: State::Connected,
            name: Some("ws://127.0.0.1:8765".to_owned()),
            url: Some("ws://127.0.0.1:8765".to_owned()),
            paths: Vec::new(),
            problem: None,
            server: None,
            since_ns: Some(1_795_000_000_250_000_000),
            topics: 1,
            problems: 0,
            epoch: 3,
            playback: None,
            compared: Vec::new(),
            attempts: 0,
            retry_ns: None,
        }
    }

    fn scan() -> TopicInfo {
        TopicInfo {
            topic: "/scan".to_owned(),
            schema: "sensor_msgs/msg/LaserScan".to_owned(),
            encoding: "cdr".to_owned(),
            schema_encoding: "ros2msg".to_owned(),
            problem: None,
            subscribed: false,
            rate_hz: Some(9.996_1),
            messages: 42,
        }
    }

    #[test]
    fn described_should_give_the_kind_state_and_each_topic_with_its_rate_rounded() {
        let value = described(&connected(), &[scan()], &[]);

        assert_eq!(value["kind"], "foxglove");
        assert_eq!(value["state"], "connected");
        assert_eq!(value["since"], 1_795_000_000.25);
        assert_eq!(
            value["topics"],
            json!([{
                "topic": "/scan",
                "schema": "sensor_msgs/msg/LaserScan",
                "encoding": "cdr",
                "rate_hz": 10.0,
                "messages": 42,
                "problem": null,
            }])
        );
        assert_eq!(value["problems"], json!([]));
    }

    #[test]
    fn arrived_should_wait_while_nothing_has_come() {
        let nothing = json!({"topic": "/scan", "seq": null, "message": null, "problem": null});

        assert_eq!(arrived(nothing), None);
    }

    #[test]
    fn arrived_should_give_a_decoded_message_with_its_times_in_unix_seconds() {
        let answer = json!({
            "topic": "/scan",
            "seq": "4",
            "log_time_ns": "1795000000500000000",
            "received_ns": "1795000000600000000",
            "bytes": 120,
            "message": {"range_min": 0.1},
            "problem": null,
        });

        assert_eq!(
            arrived(answer),
            Some(json!({
                "topic": "/scan",
                "logged": 1_795_000_000.5,
                "received": 1_795_000_000.6,
                "bytes": 120,
                "message": {"range_min": 0.1},
                "problem": null,
            }))
        );
    }

    #[test]
    fn arrived_should_give_a_message_that_would_not_decode_with_why() {
        let answer = json!({
            "topic": "/scan",
            "seq": "1",
            "log_time_ns": "10",
            "received_ns": "20",
            "bytes": 3,
            "message": null,
            "problem": "too short",
        });

        let given = arrived(answer).expect("a message came");
        assert_eq!(given["problem"], "too short");
    }
}
