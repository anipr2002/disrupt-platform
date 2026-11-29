//! A live source on the data link: connecting to a ROS bridge (or anything else that
//! serves the Foxglove WebSocket protocol), its topics and problems, a topic's latest
//! message, checking a path to plot, and what each renderer shows (see `disrupt_live`).
//!
//! The source belongs to the data link, not to a renderer: it outlives a page reloaded,
//! as a machine connection does. What each renderer wants of it (the topics its Raw
//! Messages panels show, the paths it plots, whether its topic list is open) is that
//! renderer's own, said with `bridge_wants` and taken back when its connection closes.
//!
//! These requests are told apart from the rest by their `type`, which starts with
//! `bridge`, and are answered out of order, each on a task of its own: a request for a
//! newer message waits up to a second for one, and must hold up nothing.

use std::borrow::Cow;
use std::sync::Arc;

use disrupt_live::{
    Bridges, LATEST_WAIT, Latest, Opened, PathCheck, PlotStatus, Problem, Status, TopicInfo,
    Viewer, Wants,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::protocol::Reply;

/// Every request of this module, by `type`.
const TYPES: [&str; 8] = [
    "bridge_connect",
    "bridge_disconnect",
    "bridge",
    "bridge_topics",
    "bridge_problems",
    "bridge_wants",
    "bridge_latest",
    "bridge_path",
];

/// An array a Raw Messages panel opened further, as it travels.
#[derive(Debug, Deserialize)]
pub(crate) struct WireOpened {
    path: Vec<String>,
    count: usize,
}

/// One request about the live source.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
    BridgeConnect {
        id: u32,
        url: String,
    },
    BridgeDisconnect {
        id: u32,
    },
    Bridge {
        id: u32,
    },
    BridgeTopics {
        id: u32,
    },
    BridgeProblems {
        id: u32,
    },
    BridgeWants {
        id: u32,
        #[serde(default)]
        topics: Vec<String>,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        all: bool,
    },
    BridgeLatest {
        id: u32,
        topic: String,
        /// The number of the message the renderer has, as a decimal string.
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        open: Vec<WireOpened>,
    },
    BridgePath {
        id: u32,
        text: String,
    },
}

/// The request in `text`, if it is one of this module's: `None` for any other.
pub(crate) fn parse(text: &str) -> Option<Result<Request, Reply>> {
    #[derive(Deserialize)]
    struct Tag<'a> {
        #[serde(rename = "type", borrow)]
        kind: Cow<'a, str>,
    }
    let tag: Tag<'_> = serde_json::from_str(text).ok()?;
    if !TYPES.contains(&tag.kind.as_ref()) {
        return None;
    }
    Some(serde_json::from_str(text).map_err(|e| error(None, format!("malformed request: {e}"))))
}

fn error(id: Option<u32>, message: impl Into<String>) -> Reply {
    text(&serde_json::json!({"type": "error", "id": id, "message": message.into()}))
}

fn text(value: &impl Serialize) -> Reply {
    match serde_json::to_string(value) {
        Ok(json) => Reply::Text(json),
        Err(e) => Reply::Text(format!(
            r#"{{"type":"error","id":null,"message":"could not write the reply: {e}"}}"#
        )),
    }
}

#[derive(Serialize)]
struct WireServer<'a> {
    name: &'a str,
    protocol: &'a str,
    ros_distro: Option<&'a str>,
    capabilities: &'a [String],
}

#[derive(Serialize)]
struct WirePlot<'a> {
    path: &'a str,
    signal: Option<u32>,
    problem: Option<&'a str>,
}

fn plots(statuses: &[PlotStatus]) -> Vec<WirePlot<'_>> {
    statuses
        .iter()
        .map(|status| WirePlot {
            path: &status.path,
            signal: status.signal.map(|signal| signal.0),
            problem: status.problem.as_deref(),
        })
        .collect()
}

fn status_reply(id: u32, status: &Status, viewer: &Viewer) -> Reply {
    let statuses = viewer.plots();
    text(&serde_json::json!({
        "type": "bridge",
        "id": id,
        "state": status.state.name(),
        "url": status.url,
        "problem": status.problem,
        "server": status.server.as_ref().map(|server| WireServer {
            name: &server.name,
            protocol: server.protocol,
            ros_distro: server.ros_distro.as_deref(),
            capabilities: &server.capabilities,
        }),
        "since_ns": status.since_ns.map(|ns| ns.to_string()),
        "topics": status.topics,
        "problems": status.problems,
        "plots": plots(&statuses),
    }))
}

#[derive(Serialize)]
struct WireTopic<'a> {
    topic: &'a str,
    schema: &'a str,
    encoding: &'a str,
    schema_encoding: &'a str,
    problem: Option<&'a str>,
    subscribed: bool,
    rate_hz: Option<f64>,
    messages: u64,
}

fn topics_reply(id: u32, topics: &[TopicInfo]) -> Reply {
    let topics: Vec<WireTopic<'_>> = topics
        .iter()
        .map(|topic| WireTopic {
            topic: &topic.topic,
            schema: &topic.schema,
            encoding: &topic.encoding,
            schema_encoding: &topic.schema_encoding,
            problem: topic.problem.as_deref(),
            subscribed: topic.subscribed,
            rate_hz: topic.rate_hz,
            messages: topic.messages,
        })
        .collect();
    text(&serde_json::json!({"type": "bridge_topics", "id": id, "topics": topics}))
}

#[derive(Serialize)]
struct WireProblem<'a> {
    level: &'a str,
    kind: &'a str,
    topic: Option<&'a str>,
    message: &'a str,
    count: Option<u64>,
    from_ns: Option<String>,
    until_ns: Option<String>,
}

fn problems_reply(id: u32, problems: &[Problem]) -> Reply {
    let problems: Vec<WireProblem<'_>> = problems
        .iter()
        .map(|problem| WireProblem {
            level: problem.level.name(),
            kind: problem.kind.name(),
            topic: problem.topic.as_deref(),
            message: &problem.message,
            count: problem.count,
            from_ns: problem.from_ns.map(|ns| ns.to_string()),
            until_ns: problem.until_ns.map(|ns| ns.to_string()),
        })
        .collect();
    text(&serde_json::json!({"type": "bridge_problems", "id": id, "problems": problems}))
}

fn latest_reply(id: u32, latest: Latest) -> Reply {
    text(&serde_json::json!({
        "type": "bridge_latest",
        "id": id,
        "topic": latest.topic,
        "seq": latest.seq.map(|seq| seq.to_string()),
        "log_time_ns": latest.log_time_ns.map(|ns| ns.to_string()),
        "received_ns": latest.received_ns.map(|ns| ns.to_string()),
        "bytes": latest.bytes,
        "message": latest.message.unwrap_or(Value::Null),
        "problem": latest.problem,
    }))
}

/// A byte offset into `text` as an offset in UTF-16 code units, as JavaScript counts.
fn utf16_at(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].encode_utf16().count()
}

fn path_reply(id: u32, text_typed: &str, check: &PathCheck) -> Reply {
    let at = |byte| utf16_at(text_typed, byte);
    text(&serde_json::json!({
        "type": "bridge_path",
        "id": id,
        "problem": check.problem.as_ref().map(|problem| serde_json::json!({
            "message": problem.message,
            "start": at(problem.start),
            "end": at(problem.end),
        })),
        "type_name": check.type_name,
        "replace": [at(check.replace.0), at(check.replace.1)],
        "suggestions": check.suggestions.iter().map(|s| serde_json::json!({
            "text": s.text,
            "detail": s.detail,
        })).collect::<Vec<_>>(),
    }))
}

/// Answers one request about the live source, for `viewer`'s renderer.
pub(crate) async fn answer(bridges: Arc<Bridges>, viewer: Arc<Viewer>, request: Request) -> Reply {
    match request {
        Request::BridgeConnect { id, url } => match bridges.connect(&url) {
            Ok(status) => status_reply(id, &status, &viewer),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::BridgeDisconnect { id } => {
            bridges.disconnect();
            status_reply(id, &bridges.status(), &viewer)
        }
        Request::Bridge { id } => status_reply(id, &bridges.status(), &viewer),
        Request::BridgeTopics { id } => topics_reply(id, &bridges.topics()),
        Request::BridgeProblems { id } => problems_reply(id, &bridges.problems()),
        Request::BridgeWants {
            id,
            topics,
            paths,
            all,
        } => {
            let statuses = viewer.want(Wants { topics, paths, all });
            text(&serde_json::json!({"type": "bridge_wants", "id": id, "plots": plots(&statuses)}))
        }
        Request::BridgeLatest {
            id,
            topic,
            after,
            open,
        } => {
            let after = match after.as_deref().map(str::parse::<u64>).transpose() {
                Ok(after) => after,
                Err(_) => return error(Some(id), "after must be a whole number in a string"),
            };
            let opened = open
                .into_iter()
                .map(|opened| Opened {
                    path: opened.path,
                    count: opened.count,
                })
                .collect();
            match bridges.latest(&topic, after, opened, LATEST_WAIT).await {
                Ok(latest) => latest_reply(id, latest),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::BridgePath { id, text: typed } => {
            let check = bridges.check(&typed);
            path_reply(id, &typed, &check)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_should_leave_other_requests_alone() {
        assert!(parse(r#"{"type":"frame","id":1,"signals":[],"span_ns":1,"buckets":1}"#).is_none());
        assert!(parse(r#"{"type":"catalog"}"#).is_none());
        assert!(parse("not json").is_none());
    }

    #[test]
    fn parse_should_take_its_own_requests() {
        let parsed = parse(r#"{"type":"bridge_wants","id":3,"topics":["/a"],"all":true}"#);

        assert!(matches!(
            parsed,
            Some(Ok(Request::BridgeWants { id: 3, ref topics, ref paths, all: true }))
                if topics == &["/a"] && paths.is_empty()
        ));
    }

    #[test]
    fn parse_should_say_what_is_wrong_with_a_malformed_request_of_its_own() {
        let parsed = parse(r#"{"type":"bridge_latest","id":3}"#);

        let Some(Err(Reply::Text(reply))) = parsed else {
            panic!("{parsed:?}");
        };
        assert!(reply.contains("malformed request"), "{reply}");
    }

    #[test]
    fn utf16_at_should_count_as_javascript_does() {
        // é is two bytes in UTF-8 and one unit in UTF-16; 𝑥 is four and two.
        let text = "/é.𝑥.y";

        assert_eq!(utf16_at(text, 0), 0);
        assert_eq!(utf16_at(text, 3), 2);
        assert_eq!(utf16_at(text, 8), 5);
        assert_eq!(utf16_at(text, text.len()), 7);
        // Inside a character, its start.
        assert_eq!(utf16_at(text, 2), 1);
    }
}
