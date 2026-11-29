//! What goes over a connection to rosbridge, with no I/O: the requests this client sends,
//! what rosbridge sends back, the topics `rosapi` lists, and rosbridge's own log lines.
//!
//! rosbridge's v2 protocol is JSON: every message is an object with an `op`. This client
//! sends `call_service`, `subscribe`, `unsubscribe`, `advertise`, `unadvertise` and
//! `publish`, each with an `id` of its own making (see [`Ids`]). rosbridge answers a
//! service call with `service_response`, sends the messages of a topic as `publish`, and
//! splits anything longer than the client's `fragment_size` (or its own
//! `max_message_size`) into `fragment`s, which [`Decoder`] puts back together.
//!
//! A subscription made with `compression: "cbor-raw"` comes as a binary frame of CBOR:
//! `{op: "publish", topic, msg: {secs, nsecs, bytes}}`, where `bytes` is the message as
//! ROS serialized it (CDR with its 4-byte header on ROS 2, ROS 1's own serialization on
//! ROS 1) and `secs`/`nsecs` is rosbridge's clock when it sent the message on, which is
//! ROS time, so simulated time when rosbridge runs on it. So the bytes go to the same
//! decoders as a Foxglove bridge's, with no JSON in between.
//!
//! Neither rosbridge 2.7 (ROS 2) nor 0.11 (ROS 1) sends the protocol's `status` op: what it
//! refuses (a subscription it cannot make, a message it cannot publish, an op it does not
//! know) goes only to its own log, as `[Client <its id>] [id: <the request's id>] <op>:
//! <why>`. Its log is published on `/rosout`, which is how [`crate::client`] finds out.
//! [`log_line`] reads such a line.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use bytes::Bytes;
use serde::Serialize;
use serde_json::Value as Json;

use crate::cbor::{CborError, Reader};

/// This client's id for a topic as `rosapi` lists it. A topic keeps its id while its type
/// and definition stay the same.
pub type ChannelId = u64;
/// This client's id for one of its subscriptions.
pub type SubscriptionId = u32;
/// This client's id for a topic it advertised to publish on.
pub type PublicationId = u32;

/// How many fragmented messages may be half-received at once. rosbridge sends one at a
/// time; more than this means fragments that will never be completed.
const MOST_PARTIAL_MESSAGES: usize = 16;

/// Which ROS rosbridge is running on, which says how its messages are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RosVersion {
    /// ROS 1: messages in `ros1`, described by `ros1msg`.
    Ros1,
    /// ROS 2: messages in `cdr`, described by `ros2msg`.
    Ros2,
}

impl RosVersion {
    /// How messages are written: `ros1` or `cdr`.
    pub fn encoding(self) -> &'static str {
        match self {
            RosVersion::Ros1 => "ros1",
            RosVersion::Ros2 => "cdr",
        }
    }

    /// How their definitions are written: `ros1msg` or `ros2msg`.
    pub fn schema_encoding(self) -> &'static str {
        match self {
            RosVersion::Ros1 => "ros1msg",
            RosVersion::Ros2 => "ros2msg",
        }
    }

    /// The type of `/rosout` on this version.
    pub fn log_type(self) -> &'static str {
        match self {
            RosVersion::Ros1 => "rosgraph_msgs/Log",
            RosVersion::Ros2 => "rcl_interfaces/msg/Log",
        }
    }

    /// Tells the version by which log type is among a robot's topic types, as Foxglove's own
    /// rosbridge source did: every ROS node logs, so the type is nearly always there.
    pub fn from_types<'a>(types: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        types.into_iter().find_map(|name| match name {
            "rcl_interfaces/msg/Log" => Some(RosVersion::Ros2),
            "rosgraph_msgs/Log" => Some(RosVersion::Ros1),
            _ => None,
        })
    }

    /// Reads `/rosapi/get_ros_version`'s answer, `{version, distro}`. Only rosapi on ROS 2
    /// has that service.
    pub fn from_get_ros_version(values: &Json) -> Option<Self> {
        match values.get("version").and_then(Json::as_u64) {
            Some(1) => Some(RosVersion::Ros1),
            Some(2) => Some(RosVersion::Ros2),
            _ => None,
        }
    }
}

/// What a topic's messages are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    /// The type's name, as rosapi gives it: `std_msgs/msg/String` on ROS 2,
    /// `std_msgs/String` on ROS 1.
    pub name: String,
    /// How the definition is written: `ros2msg` or `ros1msg`.
    pub encoding: String,
    /// The definition: the type's text, then each type it uses after a line of `=` and
    /// `MSG: package/Type`, as rosapi's `typedefs_full_text` has it.
    pub data: Bytes,
}

/// A topic rosbridge offers, described as `crates/foxglove-ws` describes a channel, so the
/// same decoders read its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// This client's id for it.
    pub id: ChannelId,
    /// The topic, such as `/joint_states`.
    pub topic: String,
    /// How each message is written: `cdr` or `ros1`.
    pub encoding: String,
    /// What the messages are. Always present: a topic rosapi cannot describe is
    /// [`Unreadable`] instead.
    pub schema: Option<Arc<Schema>>,
    /// Anything else known about it. Nothing yet; kept so a channel reads the same as one
    /// from `crates/foxglove-ws`.
    pub metadata: BTreeMap<String, String>,
}

/// A topic rosapi listed but could not describe, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The topic.
    pub topic: String,
    /// Why its messages cannot be read.
    pub reason: String,
}

/// One topic as `/rosapi/topics_and_raw_types` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The topic.
    pub topic: String,
    /// Its type, or empty when rosapi knows none, as for a topic that only has
    /// subscribers on ROS 1.
    pub type_name: String,
    /// The type's full definition, or empty when rosapi could not find it.
    pub definition: String,
}

impl Listed {
    /// What the topic's messages are on `version`, or why that cannot be said.
    pub fn schema(&self, version: RosVersion) -> Result<Schema, String> {
        if self.type_name.is_empty() {
            return Err("rosapi gave no type for it".into());
        }
        if self.definition.trim().is_empty() {
            return Err(format!("rosapi gave no definition of {}", self.type_name));
        }
        Ok(Schema {
            name: self.type_name.clone(),
            encoding: version.schema_encoding().into(),
            data: Bytes::from(self.definition.clone().into_bytes()),
        })
    }
}

/// Reads `/rosapi/topics_and_raw_types`'s answer: three lists of the same length,
/// `topics`, `types` and `typedefs_full_text`.
pub fn parse_listing(values: &Json) -> Result<Vec<Listed>, ProtocolError> {
    let list = |key: &'static str| -> Result<Vec<String>, ProtocolError> {
        values
            .get(key)
            .and_then(Json::as_array)
            .ok_or(ProtocolError::Listing(key))?
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or(ProtocolError::Listing(key))
            })
            .collect()
    };
    let topics = list("topics")?;
    let types = list("types")?;
    let definitions = list("typedefs_full_text")?;
    if types.len() != topics.len() || definitions.len() != topics.len() {
        return Err(ProtocolError::ListingLengths {
            topics: topics.len(),
            types: types.len(),
            definitions: definitions.len(),
        });
    }
    Ok(topics
        .into_iter()
        .zip(types)
        .zip(definitions)
        .map(|((topic, type_name), definition)| Listed {
            topic,
            type_name,
            definition,
        })
        .collect())
}

/// How serious a line in rosbridge's log is, or a `status` message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// For whoever is debugging rosbridge.
    Debug,
    /// For information.
    Info,
    /// Something may be wrong.
    Warning,
    /// Something is wrong.
    Error,
    /// Something is wrong and the node cannot carry on.
    Fatal,
}

impl Level {
    /// The level of a `/rosout` message: ROS 1 numbers them 1, 2, 4, 8, 16 and ROS 2 10, 20,
    /// 30, 40, 50.
    pub fn from_rosout(level: u64, version: RosVersion) -> Self {
        let step = match version {
            RosVersion::Ros1 => match level {
                0..=1 => 0,
                2..=3 => 1,
                4..=7 => 2,
                8..=15 => 3,
                _ => 4,
            },
            RosVersion::Ros2 => match level {
                0..=19 => 0,
                20..=29 => 1,
                30..=39 => 2,
                40..=49 => 3,
                _ => 4,
            },
        };
        [
            Level::Debug,
            Level::Info,
            Level::Warning,
            Level::Error,
            Level::Fatal,
        ][step]
    }

    /// The level a `status` message names: `info`, `warning`, `error` or `none`.
    pub fn from_status(level: &str) -> Self {
        match level {
            "error" => Level::Error,
            "warning" => Level::Warning,
            "info" => Level::Info,
            _ => Level::Debug,
        }
    }
}

/// A line of rosbridge's log, taken apart. rosbridge writes what a client caused as
/// `[Client <client>] [id: <id>] <text>`, the id being the one the client gave the
/// request; lines about rosbridge itself have neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogLine<'a> {
    /// rosbridge's id for the client: a UUID on ROS 2, a count from 1 on ROS 1.
    pub client: Option<&'a str>,
    /// The id the client gave the request this line is about.
    pub id: Option<&'a str>,
    /// The rest: on a refusal, the op, a colon or space, and why.
    pub text: &'a str,
}

/// Takes a line of rosbridge's log apart.
pub fn log_line(line: &str) -> LogLine<'_> {
    let mut rest = line;
    let mut take = |prefix: &str| -> Option<&str> {
        let after = rest.strip_prefix(prefix)?;
        let (value, after) = after.split_once("] ")?;
        rest = after;
        Some(value)
    };
    let client = take("[Client ");
    let id = take("[id: ");
    LogLine {
        client,
        id,
        text: rest,
    }
}

/// What a request was for, as told by the id this client gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    /// A subscription, by its id. The same id ends it.
    Subscription(SubscriptionId),
    /// Advertising, publishing on or unadvertising a topic, by the publication's id.
    Publication(PublicationId),
    /// A service call, by a number of its own.
    Call(u32),
    /// The subscription that watches rosbridge's log on `/rosout`.
    Log,
    /// The subscription that takes the time from `/clock`.
    Clock,
}

/// The ids this client gives its requests: `disrupt-<a number for this connection>-<kind
/// letter><number>`. rosbridge repeats a request's id in the log line that says it was
/// refused, and every client of a rosbridge sees every line, so the number for the
/// connection keeps one client's ids from being mistaken for another's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ids {
    prefix: String,
}

impl Ids {
    /// Ids for a connection known by `connection`.
    pub fn new(connection: u64) -> Self {
        Self {
            prefix: format!("disrupt-{connection:016x}-"),
        }
    }

    /// The id of a request of this kind.
    pub fn make(&self, kind: RequestKind) -> String {
        let prefix = &self.prefix;
        match kind {
            RequestKind::Subscription(n) => format!("{prefix}s{n}"),
            RequestKind::Publication(n) => format!("{prefix}p{n}"),
            RequestKind::Call(n) => format!("{prefix}c{n}"),
            RequestKind::Log => format!("{prefix}log"),
            RequestKind::Clock => format!("{prefix}clock"),
        }
    }

    /// What an id was for, if this client made it.
    pub fn parse(&self, id: &str) -> Option<RequestKind> {
        let rest = id.strip_prefix(&self.prefix)?;
        match rest {
            "log" => return Some(RequestKind::Log),
            "clock" => return Some(RequestKind::Clock),
            _ => {}
        }
        let (kind, number) = rest.split_at_checked(1)?;
        let number: u32 = number.parse().ok()?;
        match kind {
            "s" => Some(RequestKind::Subscription(number)),
            "p" => Some(RequestKind::Publication(number)),
            "c" => Some(RequestKind::Call(number)),
            _ => None,
        }
    }
}

/// QoS for the ROS 2 subscription rosbridge makes for a client. rosbridge on ROS 1 ignores
/// it.
///
/// Left out, rosbridge 2.7 keeps 10 messages, best effort, and turns to transient local and
/// reliable when every publisher of the topic is transient local, so latched topics still
/// arrive. Whatever is given here starts from ROS 2's system default (reliable, volatile,
/// 10 deep) instead, and a reliable subscription receives nothing from a best-effort
/// publisher. rosbridge makes one ROS subscription per topic for all its clients, with the
/// QoS of whichever subscribed first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Qos {
    /// How many messages ROS keeps for rosbridge before dropping the oldest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// `reliable`, `best_effort` or `system_default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reliability: Option<String>,
    /// `volatile`, `transient_local` or `system_default`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub durability: Option<String>,
}

/// How rosbridge should send a subscription's messages. The defaults are rosbridge's own:
/// every message as soon as it arrives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscribeOptions {
    /// Messages rosbridge may hold for this topic while its sending falls behind; past
    /// that it drops the oldest. 0, rosbridge's default, holds none of its own and hands
    /// each message straight to the connection's queue.
    pub queue_length: u32,
    /// The least time between messages, in milliseconds; rosbridge drops what comes
    /// sooner, unless `queue_length` holds it. 0 drops nothing.
    pub throttle_rate_ms: u32,
    /// The ROS 2 subscription's QoS, or rosbridge's guess when left out.
    pub qos: Option<Qos>,
}

#[derive(Serialize)]
struct CallService<'a> {
    op: &'static str,
    id: &'a str,
    service: &'a str,
    args: &'a Json,
    #[serde(skip_serializing_if = "Option::is_none")]
    fragment_size: Option<usize>,
}

#[derive(Serialize)]
struct Subscribe<'a> {
    op: &'static str,
    id: &'a str,
    topic: &'a str,
    #[serde(rename = "type")]
    type_name: &'a str,
    compression: &'static str,
    #[serde(skip_serializing_if = "is_zero")]
    queue_length: u32,
    #[serde(skip_serializing_if = "is_zero")]
    throttle_rate: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    qos: Option<&'a Qos>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Serialize)]
struct Topic<'a> {
    op: &'static str,
    id: &'a str,
    topic: &'a str,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    type_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    msg: Option<&'a Json>,
}

fn json(value: &impl Serialize) -> String {
    // Serializing these structs cannot fail: every key is a string and every value is
    // already JSON or plain text.
    serde_json::to_string(value).unwrap_or_default()
}

/// Asks rosbridge to call a service with arguments as JSON. A `fragment_size` asks
/// rosbridge to split whatever it sends this connection from then on into fragments of at
/// most that many characters: any request may carry it, and it lasts.
pub fn call_service(id: &str, service: &str, args: &Json, fragment_size: Option<usize>) -> String {
    json(&CallService {
        op: "call_service",
        id,
        service,
        args,
        fragment_size,
    })
}

/// Subscribes to a topic of a known type, its messages to come as their own ROS bytes.
pub fn subscribe(id: &str, topic: &str, type_name: &str, options: &SubscribeOptions) -> String {
    json(&Subscribe {
        op: "subscribe",
        id,
        topic,
        type_name,
        compression: "cbor-raw",
        queue_length: options.queue_length,
        throttle_rate: options.throttle_rate_ms,
        qos: options.qos.as_ref(),
    })
}

/// Ends the subscription with this id. rosbridge keeps the topic for the client's other
/// subscriptions to it.
pub fn unsubscribe(id: &str, topic: &str) -> String {
    json(&Topic {
        op: "unsubscribe",
        id,
        topic,
        type_name: None,
        msg: None,
    })
}

/// Says this client will publish on a topic, with messages of a type.
pub fn advertise(id: &str, topic: &str, type_name: &str) -> String {
    json(&Topic {
        op: "advertise",
        id,
        topic,
        type_name: Some(type_name),
        msg: None,
    })
}

/// Stops publishing on a topic.
pub fn unadvertise(id: &str, topic: &str) -> String {
    json(&Topic {
        op: "unadvertise",
        id,
        topic,
        type_name: None,
        msg: None,
    })
}

/// Publishes a message, as JSON: rosbridge takes nothing else from a client.
pub fn publish(id: &str, topic: &str, message: &Json) -> String {
    json(&Topic {
        op: "publish",
        id,
        topic,
        type_name: None,
        msg: Some(message),
    })
}

/// Something rosbridge sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    /// A message on a topic, as the bytes ROS serialized (`cbor-raw`).
    Raw {
        /// The topic.
        topic: String,
        /// rosbridge's clock when it sent the message on, in nanoseconds.
        log_time: u64,
        /// The message.
        data: Bytes,
    },
    /// A message on a topic that rosbridge turned into JSON. This client never asks for
    /// that, so it means rosbridge sent the topic in a form other than the one asked for.
    Json {
        /// The topic.
        topic: String,
    },
    /// A service's answer.
    ServiceResponse {
        /// The id of the call it answers.
        id: Option<String>,
        /// The service.
        service: String,
        /// Whether the call worked.
        result: bool,
        /// The answer as JSON when it did; why not, as text, when it did not.
        values: Json,
    },
    /// A message for the client, which the protocol defines but neither rosbridge 2.7 nor
    /// 0.11 sends.
    Status {
        /// The id of the request it is about.
        id: Option<String>,
        /// `info`, `warning`, `error` or `none`.
        level: String,
        /// What it says.
        msg: String,
    },
    /// An op this client does not take, such as a request to answer a service a client
    /// advertised. Skipped, so a newer rosbridge does not break an older client.
    Unknown {
        /// The op.
        op: String,
    },
}

/// Why something rosbridge sent could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// A text message was not a JSON object with an `op`.
    #[error("a message from rosbridge is not JSON with an `op`: {0}")]
    NotJson(String),
    /// A message lacked something its op needs.
    #[error("`{op}` from rosbridge has no `{field}`")]
    Missing {
        /// The op.
        op: String,
        /// What was missing.
        field: &'static str,
    },
    /// A binary message could not be read as CBOR.
    #[error("a binary message from rosbridge is not the CBOR expected: {0}")]
    Cbor(#[from] CborError),
    /// A binary message was text that was not UTF-8.
    #[error("a binary message from rosbridge starts as JSON but is not UTF-8")]
    NotUtf8,
    /// A fragment did not fit with the others of its message.
    #[error("fragment {num} of message `{id}`: {reason}")]
    Fragment {
        /// The message's id.
        id: String,
        /// The fragment's number, from 0.
        num: u64,
        /// What was wrong.
        reason: String,
    },
    /// A listing of topics lacked one of its lists, or held something other than text.
    #[error("the listing of topics has no list of text called `{0}`")]
    Listing(&'static str),
    /// A listing's lists were not the same length.
    #[error(
        "the listing of topics has {topics} topics but {types} types and {definitions} definitions"
    )]
    ListingLengths {
        /// How many topics.
        topics: usize,
        /// How many types.
        types: usize,
        /// How many definitions.
        definitions: usize,
    },
}

/// A message rosbridge split into fragments, as far as it has arrived. The parts are kept
/// by number rather than in a list made to the announced length, so a total that lies
/// costs nothing.
#[derive(Debug)]
struct Partial {
    total: u64,
    parts: BTreeMap<u64, String>,
    bytes: usize,
}

/// Reads what rosbridge sends on one connection, putting fragmented messages back
/// together.
#[derive(Debug)]
pub struct Decoder {
    partial: HashMap<String, Partial>,
    /// Ids of half-received messages, oldest first, so the oldest is dropped when too many
    /// are open.
    order: VecDeque<String>,
    max_message_bytes: usize,
}

impl Decoder {
    /// A decoder for a new connection, which takes messages up to `max_message_bytes` when
    /// put back together.
    pub fn new(max_message_bytes: usize) -> Self {
        Self {
            partial: HashMap::new(),
            order: VecDeque::new(),
            max_message_bytes,
        }
    }

    /// Reads a text message. A fragment gives nothing until its message is complete.
    pub fn read_text(&mut self, text: &str) -> Result<Option<ServerMessage>, ProtocolError> {
        let value: Json = serde_json::from_str(text)
            .map_err(|error| ProtocolError::NotJson(error.to_string()))?;
        if value.get("op").and_then(Json::as_str) == Some("fragment") {
            let Some(whole) = self.fragment(&value)? else {
                return Ok(None);
            };
            let value: Json = serde_json::from_str(&whole)
                .map_err(|error| ProtocolError::NotJson(error.to_string()))?;
            if value.get("op").and_then(Json::as_str) == Some("fragment") {
                return Err(ProtocolError::NotJson(
                    "a fragmented message was itself a fragment".into(),
                ));
            }
            return read_json(value).map(Some);
        }
        read_json(value).map(Some)
    }

    /// Reads a binary message: CBOR, or JSON that rosbridge sent in a binary frame, as it
    /// does for fragments of a message whose subscription asked for CBOR.
    pub fn read_binary(&mut self, frame: Bytes) -> Result<Option<ServerMessage>, ProtocolError> {
        if frame.first() == Some(&b'{') {
            let text = std::str::from_utf8(&frame).map_err(|_| ProtocolError::NotUtf8)?;
            return self.read_text(text);
        }
        read_cbor(&frame).map(Some)
    }

    /// Takes one fragment, and gives the whole message's text once every fragment of it has
    /// come.
    fn fragment(&mut self, value: &Json) -> Result<Option<String>, ProtocolError> {
        let field = |field: &'static str| ProtocolError::Missing {
            op: "fragment".into(),
            field,
        };
        let id = match value.get("id").ok_or(field("id"))? {
            Json::String(id) => id.clone(),
            other => other.to_string(),
        };
        let num = value
            .get("num")
            .and_then(Json::as_u64)
            .ok_or(field("num"))?;
        // rosbridge 0.11 on Python 3 (ROS 1 Noetic) works the total out as
        // `(len - 1) / size + 1` with true division, so 36 fragments come announced as 36.71:
        // the count is the whole part.
        let total = value
            .get("total")
            .and_then(|total| {
                total.as_u64().or_else(|| {
                    total
                        .as_f64()
                        .filter(|total| total.is_finite() && *total >= 1.0)
                        .map(|total| total.floor() as u64)
                })
            })
            .ok_or(field("total"))?;
        let data = value
            .get("data")
            .and_then(Json::as_str)
            .ok_or(field("data"))?;
        let wrong = |reason: String| ProtocolError::Fragment {
            id: id.clone(),
            num,
            reason,
        };
        // A total can only be believed as far as the bytes it would take: every fragment
        // carries at least one character.
        if total == 0 || total > self.max_message_bytes as u64 {
            return Err(wrong(format!("a message cannot be in {total} fragments")));
        }
        if num >= total {
            return Err(wrong(format!("the message has only {total} fragments")));
        }
        if !self.partial.contains_key(&id) {
            if self.order.len() >= MOST_PARTIAL_MESSAGES
                && let Some(oldest) = self.order.pop_front()
            {
                self.partial.remove(&oldest);
            }
            self.order.push_back(id.clone());
            self.partial.insert(
                id.clone(),
                Partial {
                    total,
                    parts: BTreeMap::new(),
                    bytes: 0,
                },
            );
        }
        let Some(partial) = self.partial.get_mut(&id) else {
            return Ok(None);
        };
        if partial.total != total {
            let earlier = partial.total;
            self.forget(&id);
            return Err(wrong(format!(
                "it says there are {total} fragments, an earlier one said {earlier}"
            )));
        }
        if partial.parts.contains_key(&num) {
            return Err(wrong("it came twice".into()));
        }
        partial.bytes += data.len();
        if partial.bytes > self.max_message_bytes {
            let max = self.max_message_bytes;
            self.forget(&id);
            return Err(wrong(format!("the message is longer than {max} bytes")));
        }
        partial.parts.insert(num, data.to_string());
        if (partial.parts.len() as u64) < partial.total {
            return Ok(None);
        }
        let whole = partial.parts.values().map(String::as_str).collect();
        self.forget(&id);
        Ok(Some(whole))
    }

    fn forget(&mut self, id: &str) {
        self.partial.remove(id);
        self.order.retain(|open| open != id);
    }

    /// How many fragmented messages are half-received.
    pub fn partial_messages(&self) -> usize {
        self.partial.len()
    }
}

fn read_json(value: Json) -> Result<ServerMessage, ProtocolError> {
    let Some(op) = value.get("op").and_then(Json::as_str) else {
        return Err(ProtocolError::NotJson("it has no `op`".into()));
    };
    let missing = |field| ProtocolError::Missing {
        op: op.to_string(),
        field,
    };
    let text = |field: &'static str| -> Result<String, ProtocolError> {
        value
            .get(field)
            .and_then(Json::as_str)
            .map(str::to_string)
            .ok_or(missing(field))
    };
    let id = || match value.get("id") {
        Some(Json::String(id)) => Some(id.clone()),
        Some(Json::Null) | None => None,
        Some(other) => Some(other.to_string()),
    };
    Ok(match op {
        "publish" => ServerMessage::Json {
            topic: text("topic")?,
        },
        "service_response" => ServerMessage::ServiceResponse {
            id: id(),
            service: text("service")?,
            // rosbridge on ROS 1 leaves `result` out of answers from before it was added.
            result: value.get("result").and_then(Json::as_bool).unwrap_or(true),
            values: value.get("values").cloned().unwrap_or(Json::Null),
        },
        "status" => ServerMessage::Status {
            id: id(),
            level: text("level").unwrap_or_default(),
            msg: text("msg")?,
        },
        other => ServerMessage::Unknown {
            op: other.to_string(),
        },
    })
}

/// Reads `{op, topic, msg: {secs, nsecs, bytes}}`, the CBOR rosbridge sends for a
/// `cbor-raw` subscription. Keys may come in any order; others are skipped.
fn read_cbor(frame: &Bytes) -> Result<ServerMessage, ProtocolError> {
    let mut reader = Reader::new(frame);
    let (mut op, mut topic, mut raw) = (None, None, None);
    each_pair(&mut reader, |reader, key| {
        match key {
            "op" => op = Some(reader.text()?.to_string()),
            "topic" => topic = Some(reader.text()?.to_string()),
            "msg" => raw = read_raw(reader)?,
            _ => reader.skip()?,
        }
        Ok(())
    })?;
    let op = op.ok_or(ProtocolError::Missing {
        op: "?".into(),
        field: "op",
    })?;
    if op != "publish" {
        return Ok(ServerMessage::Unknown { op });
    }
    let missing = |field| ProtocolError::Missing {
        op: "publish".into(),
        field,
    };
    let topic = topic.ok_or(missing("topic"))?;
    let (log_time, data) = raw.ok_or(missing("msg.bytes"))?;
    Ok(ServerMessage::Raw {
        topic,
        log_time,
        data,
    })
}

/// Reads `{secs, nsecs, bytes}`. Without `bytes` it is a message rosbridge turned into CBOR
/// values (`compression: "cbor"`), which this client never asks for: `None`.
fn read_raw(reader: &mut Reader<'_>) -> Result<Option<(u64, Bytes)>, CborError> {
    let (mut secs, mut nsecs, mut bytes) = (0, 0, None);
    each_pair(reader, |reader, key| {
        match key {
            "secs" => secs = reader.unsigned()?,
            "nsecs" => nsecs = reader.unsigned()?,
            "bytes" => bytes = Some(reader.bytes()?),
            _ => reader.skip()?,
        }
        Ok(())
    })?;
    let log_time = secs.saturating_mul(1_000_000_000).saturating_add(nsecs);
    Ok(bytes.map(|bytes| (log_time, bytes)))
}

/// Calls `each` with every key of the map that follows, leaving it to read the value.
fn each_pair<'a>(
    reader: &mut Reader<'a>,
    mut each: impl FnMut(&mut Reader<'a>, &str) -> Result<(), CborError>,
) -> Result<(), CborError> {
    let len = reader.map()?;
    let mut read = 0;
    loop {
        match len {
            Some(len) if read == len => return Ok(()),
            None if reader.at_break()? => return Ok(()),
            _ => {}
        }
        read += 1;
        let key = reader.text()?;
        each(reader, key)?;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use ciborium_ll::Header;
    use serde_json::json;

    use super::*;
    use crate::cbor::tests::Writer;

    fn raw_publish(topic: &str, secs: u64, nsecs: u64, bytes: &[u8]) -> Bytes {
        Writer::default()
            .map(3)
            .text("op")
            .text("publish")
            .text("topic")
            .text(topic)
            .text("msg")
            .map(3)
            .text("secs")
            .unsigned(secs)
            .text("nsecs")
            .unsigned(nsecs)
            .text("bytes")
            .bytes(bytes)
            .frame()
    }

    fn decoder() -> Decoder {
        Decoder::new(1 << 20)
    }

    #[test]
    fn cbor_raw_publish_should_give_the_ros_bytes_and_rosbridges_time() {
        let frame = raw_publish("/fixture/greeting", 12, 34, b"\x00\x01\x00\x00ros");

        let message = decoder().read_binary(frame.clone()).unwrap();

        let Some(ServerMessage::Raw {
            topic,
            log_time,
            data,
        }) = message
        else {
            panic!("{message:?}");
        };
        assert_eq!(topic, "/fixture/greeting");
        assert_eq!(log_time, 12_000_000_034);
        assert_eq!(&data[..], b"\x00\x01\x00\x00ros");
        // The bytes are the frame's own memory.
        assert_eq!(data.as_ptr(), frame[frame.len() - 7..].as_ptr());
    }

    #[test]
    fn cbor_raw_publish_should_be_read_with_keys_in_any_order_and_unknown_keys_skipped() {
        let frame = Writer::default()
            .header(Header::Map(None))
            .text("msg")
            .map(2)
            .text("bytes")
            .bytes(b"b")
            .text("extra")
            .unsigned(9)
            .text("later")
            .header(Header::Array(Some(1)))
            .unsigned(1)
            .text("topic")
            .text("/t")
            .text("op")
            .text("publish")
            .header(Header::Break)
            .frame();

        let message = decoder().read_binary(frame).unwrap();

        assert!(
            matches!(message, Some(ServerMessage::Raw { ref topic, log_time: 0, ref data }) if topic == "/t" && &data[..] == b"b"),
            "{message:?}"
        );
    }

    #[test]
    fn cbor_publish_without_bytes_should_be_refused() {
        // `compression: "cbor"` sends the message's values instead of its bytes.
        let frame = Writer::default()
            .map(3)
            .text("op")
            .text("publish")
            .text("topic")
            .text("/t")
            .text("msg")
            .map(1)
            .text("data")
            .text("hello")
            .frame();

        let error = decoder().read_binary(frame).unwrap_err();

        assert_eq!(
            error,
            ProtocolError::Missing {
                op: "publish".into(),
                field: "msg.bytes"
            }
        );
    }

    #[test]
    fn cbor_publish_without_a_topic_should_be_refused() {
        let frame = Writer::default().map(1).text("op").text("publish").frame();

        let error = decoder().read_binary(frame).unwrap_err();

        assert_eq!(
            error,
            ProtocolError::Missing {
                op: "publish".into(),
                field: "topic"
            }
        );
    }

    #[test]
    fn cbor_without_an_op_should_be_refused() {
        let frame = Writer::default().map(1).text("topic").text("/t").frame();

        let error = decoder().read_binary(frame).unwrap_err();

        assert_eq!(
            error,
            ProtocolError::Missing {
                op: "?".into(),
                field: "op"
            }
        );
    }

    #[test]
    fn cbor_with_another_op_should_be_skipped() {
        let frame = Writer::default().map(1).text("op").text("png").frame();

        let message = decoder().read_binary(frame).unwrap();

        assert_eq!(message, Some(ServerMessage::Unknown { op: "png".into() }));
    }

    #[test]
    fn cbor_that_is_not_a_map_should_be_refused() {
        let frame = Writer::default().unsigned(1).frame();

        assert!(matches!(
            decoder().read_binary(frame),
            Err(ProtocolError::Cbor(CborError::Unexpected {
                wanted: "a map",
                ..
            }))
        ));
    }

    #[test]
    fn json_in_a_binary_frame_should_be_read_as_text() {
        let frame = Bytes::from_static(br#"{"op":"publish","topic":"/t","msg":{}}"#);

        let message = decoder().read_binary(frame).unwrap();

        assert_eq!(message, Some(ServerMessage::Json { topic: "/t".into() }));
    }

    #[test]
    fn json_in_a_binary_frame_should_be_refused_when_not_utf8() {
        let frame = Bytes::from_static(b"{\xff}");

        assert_eq!(decoder().read_binary(frame), Err(ProtocolError::NotUtf8));
    }

    #[test]
    fn service_response_should_carry_its_id_result_and_values() {
        let text =
            r#"{"op":"service_response","service":"/s","values":{"a":1},"result":true,"id":"c1"}"#;

        let message = decoder().read_text(text).unwrap();

        assert_eq!(
            message,
            Some(ServerMessage::ServiceResponse {
                id: Some("c1".into()),
                service: "/s".into(),
                result: true,
                values: json!({"a": 1}),
            })
        );
    }

    #[test]
    fn service_response_without_a_result_should_count_as_answered() {
        let text = r#"{"op":"service_response","service":"/s","values":{},"id":7}"#;

        let message = decoder().read_text(text).unwrap();

        assert!(
            matches!(message, Some(ServerMessage::ServiceResponse { result: true, id: Some(ref id), .. }) if id == "7"),
            "{message:?}"
        );
    }

    #[test]
    fn service_response_without_a_service_should_be_refused() {
        let text = r#"{"op":"service_response","values":{},"result":true}"#;

        assert_eq!(
            decoder().read_text(text),
            Err(ProtocolError::Missing {
                op: "service_response".into(),
                field: "service"
            })
        );
    }

    #[test]
    fn status_should_be_read_although_rosbridge_does_not_send_it() {
        let text = r#"{"op":"status","level":"error","msg":"no","id":null}"#;

        let message = decoder().read_text(text).unwrap();

        assert_eq!(
            message,
            Some(ServerMessage::Status {
                id: None,
                level: "error".into(),
                msg: "no".into()
            })
        );
    }

    #[test]
    fn an_unknown_op_should_be_skipped() {
        let message = decoder()
            .read_text(r#"{"op":"call_service","service":"/mine"}"#)
            .unwrap();

        assert_eq!(
            message,
            Some(ServerMessage::Unknown {
                op: "call_service".into()
            })
        );
    }

    #[test]
    fn text_that_is_not_json_should_be_refused() {
        assert!(matches!(
            decoder().read_text("not json"),
            Err(ProtocolError::NotJson(_))
        ));
    }

    #[test]
    fn json_without_an_op_should_be_refused() {
        assert!(matches!(
            decoder().read_text(r#"{"topic":"/t"}"#),
            Err(ProtocolError::NotJson(_))
        ));
    }

    fn fragments(id: &str, whole: &str, size: usize) -> Vec<String> {
        let chunks: Vec<String> = whole
            .as_bytes()
            .chunks(size)
            .map(|c| String::from_utf8(c.to_vec()).unwrap())
            .collect();
        let total = chunks.len();
        chunks
            .into_iter()
            .enumerate()
            .map(|(num, data)| {
                json!({"op": "fragment", "id": id, "data": data, "num": num, "total": total})
                    .to_string()
            })
            .collect()
    }

    const WHOLE: &str = r#"{"op":"service_response","service":"/s","values":{"long":"abcdefghijklmnopqrstuvwxyz"},"result":true,"id":"c9"}"#;

    #[test]
    fn fragments_should_give_the_message_once_all_have_come_in_any_order() {
        let mut decoder = decoder();
        let mut parts = fragments("m", WHOLE, 10);
        parts.reverse();
        let last = parts.pop().unwrap();

        for part in &parts {
            assert_eq!(decoder.read_text(part).unwrap(), None);
        }
        let message = decoder.read_text(&last).unwrap();

        assert!(
            matches!(message, Some(ServerMessage::ServiceResponse { ref values, .. }) if values["long"] == "abcdefghijklmnopqrstuvwxyz"),
            "{message:?}"
        );
        assert_eq!(decoder.partial_messages(), 0);
    }

    #[test]
    fn fragments_announcing_a_fractional_total_should_count_its_whole_part() {
        // As rosbridge 0.11 on ROS 1 sends them: 3 fragments announced as 3.6.
        let mut decoder = decoder();
        let parts: Vec<String> = fragments("m", WHOLE, 40)
            .iter()
            .map(|part| {
                let mut value: Json = serde_json::from_str(part).unwrap();
                value["total"] = json!(3.6);
                value.to_string()
            })
            .collect();
        assert_eq!(parts.len(), 3);

        assert_eq!(decoder.read_text(&parts[0]).unwrap(), None);
        assert_eq!(decoder.read_text(&parts[1]).unwrap(), None);
        let message = decoder.read_text(&parts[2]).unwrap();

        assert!(
            matches!(message, Some(ServerMessage::ServiceResponse { .. })),
            "{message:?}"
        );
    }

    #[test]
    fn fragments_as_many_and_as_long_as_allowed_should_be_taken() {
        // One character each, as many fragments as the message has bytes, and the message
        // exactly as long as allowed.
        let mut decoder = Decoder::new(WHOLE.len());
        let parts = fragments("m", WHOLE, 1);
        let (last, rest) = parts.split_last().unwrap();
        for part in rest {
            assert_eq!(decoder.read_text(part).unwrap(), None);
        }

        let message = decoder.read_text(last).unwrap();

        assert!(
            matches!(message, Some(ServerMessage::ServiceResponse { .. })),
            "{message:?}"
        );
    }

    #[test]
    fn a_message_put_back_together_should_give_up_its_place_among_the_half_received() {
        let mut decoder = decoder();
        let open = |id: &str, num: u64| {
            json!({"op": "fragment", "id": id, "data": "x", "num": num, "total": 2}).to_string()
        };
        decoder.read_text(&open("x", 0)).unwrap();
        decoder.read_text(&open("y", 0)).unwrap();
        // "y" is complete; "xx" is not JSON, so its message is refused, but it is done with.
        let _ = decoder.read_text(&open("y", 1));

        for n in 0..MOST_PARTIAL_MESSAGES {
            decoder.read_text(&open(&format!("z{n}"), 0)).unwrap();
        }

        assert_eq!(decoder.partial_messages(), MOST_PARTIAL_MESSAGES);
    }

    #[test]
    fn a_fragment_with_a_total_that_is_not_a_count_should_be_refused() {
        let part =
            json!({"op": "fragment", "id": "m", "data": "x", "num": 0, "total": 0.5}).to_string();

        assert_eq!(
            decoder().read_text(&part),
            Err(ProtocolError::Missing {
                op: "fragment".into(),
                field: "total"
            })
        );
    }

    #[test]
    fn fragments_of_two_messages_should_not_be_mixed() {
        let mut decoder = decoder();
        let other = WHOLE.replace("c9", "c8");
        let a = fragments("a", WHOLE, 40);
        let b = fragments("b", &other, 40);

        for (x, y) in a.iter().zip(&b).take(a.len() - 1) {
            assert_eq!(decoder.read_text(x).unwrap(), None);
            assert_eq!(decoder.read_text(y).unwrap(), None);
        }
        let first = decoder.read_text(a.last().unwrap()).unwrap();
        let second = decoder.read_text(b.last().unwrap()).unwrap();

        assert!(
            matches!(first, Some(ServerMessage::ServiceResponse { id: Some(ref id), .. }) if id == "c9")
        );
        assert!(
            matches!(second, Some(ServerMessage::ServiceResponse { id: Some(ref id), .. }) if id == "c8")
        );
    }

    #[test]
    fn a_fragment_that_came_twice_should_be_refused() {
        let mut decoder = decoder();
        let parts = fragments("m", WHOLE, 10);
        decoder.read_text(&parts[0]).unwrap();

        assert!(matches!(
            decoder.read_text(&parts[0]),
            Err(ProtocolError::Fragment { num: 0, .. })
        ));
    }

    #[test]
    fn a_fragment_numbered_past_its_total_should_be_refused() {
        let part =
            json!({"op": "fragment", "id": "m", "data": "x", "num": 3, "total": 3}).to_string();

        assert!(matches!(
            decoder().read_text(&part),
            Err(ProtocolError::Fragment { num: 3, .. })
        ));
    }

    #[test]
    fn a_total_of_more_fragments_than_bytes_allowed_should_be_refused() {
        let part = json!({"op": "fragment", "id": "m", "data": "x", "num": 0, "total": u64::MAX})
            .to_string();

        assert!(matches!(
            Decoder::new(100).read_text(&part),
            Err(ProtocolError::Fragment { num: 0, .. })
        ));
    }

    #[test]
    fn a_fragment_disagreeing_on_the_total_should_drop_its_message() {
        let mut decoder = decoder();
        let first =
            json!({"op": "fragment", "id": "m", "data": "x", "num": 0, "total": 3}).to_string();
        let other =
            json!({"op": "fragment", "id": "m", "data": "y", "num": 1, "total": 4}).to_string();
        decoder.read_text(&first).unwrap();

        assert!(matches!(
            decoder.read_text(&other),
            Err(ProtocolError::Fragment { num: 1, .. })
        ));
        assert_eq!(decoder.partial_messages(), 0);
    }

    #[test]
    fn fragments_longer_than_allowed_should_drop_their_message() {
        let mut decoder = Decoder::new(15);
        let parts = fragments("m", WHOLE, 10);
        decoder.read_text(&parts[0]).unwrap();

        assert!(matches!(
            decoder.read_text(&parts[1]),
            Err(ProtocolError::Fragment { num: 1, .. })
        ));
        assert_eq!(decoder.partial_messages(), 0);
    }

    #[test]
    fn a_fragment_missing_a_field_should_be_refused() {
        let part = json!({"op": "fragment", "id": "m", "num": 0, "total": 1}).to_string();

        assert_eq!(
            decoder().read_text(&part),
            Err(ProtocolError::Missing {
                op: "fragment".into(),
                field: "data"
            })
        );
    }

    #[test]
    fn fragments_that_join_into_a_fragment_should_be_refused() {
        let inner =
            json!({"op": "fragment", "id": "x", "data": "{}", "num": 0, "total": 1}).to_string();
        let part =
            json!({"op": "fragment", "id": 5, "data": inner, "num": 0, "total": 1}).to_string();

        assert!(matches!(
            decoder().read_text(&part),
            Err(ProtocolError::NotJson(_))
        ));
    }

    #[test]
    fn fragments_that_join_into_something_other_than_json_should_be_refused() {
        let part =
            json!({"op": "fragment", "id": "m", "data": "{not", "num": 0, "total": 1}).to_string();

        assert!(matches!(
            decoder().read_text(&part),
            Err(ProtocolError::NotJson(_))
        ));
    }

    #[test]
    fn too_many_half_received_messages_should_drop_the_oldest() {
        let mut decoder = decoder();
        for id in 0..=MOST_PARTIAL_MESSAGES {
            let part =
                json!({"op": "fragment", "id": id.to_string(), "data": "x", "num": 0, "total": 2})
                    .to_string();
            decoder.read_text(&part).unwrap();
        }
        assert_eq!(decoder.partial_messages(), MOST_PARTIAL_MESSAGES);

        // The oldest, "0", was dropped, so its second half starts it again.
        let rest =
            json!({"op": "fragment", "id": "0", "data": "y", "num": 1, "total": 2}).to_string();
        assert_eq!(decoder.read_text(&rest).unwrap(), None);
    }

    #[test]
    fn listing_should_pair_topics_with_types_and_definitions() {
        let values = json!({
            "topics": ["/a", "/b"],
            "types": ["std_msgs/msg/String", ""],
            "typedefs_full_text": ["string data\n", ""],
        });

        let listed = parse_listing(&values).unwrap();

        assert_eq!(
            listed,
            vec![
                Listed {
                    topic: "/a".into(),
                    type_name: "std_msgs/msg/String".into(),
                    definition: "string data\n".into()
                },
                Listed {
                    topic: "/b".into(),
                    type_name: String::new(),
                    definition: String::new()
                },
            ]
        );
    }

    #[test]
    fn listing_without_definitions_should_be_refused() {
        let values = json!({"topics": ["/a"], "types": ["t"]});

        assert_eq!(
            parse_listing(&values),
            Err(ProtocolError::Listing("typedefs_full_text"))
        );
    }

    #[test]
    fn listing_with_something_other_than_text_should_be_refused() {
        let values = json!({"topics": [1], "types": ["t"], "typedefs_full_text": [""]});

        assert_eq!(
            parse_listing(&values),
            Err(ProtocolError::Listing("topics"))
        );
    }

    #[test]
    fn listing_of_unequal_lengths_should_be_refused() {
        let values = json!({"topics": ["/a", "/b"], "types": ["t"], "typedefs_full_text": [""]});

        assert_eq!(
            parse_listing(&values),
            Err(ProtocolError::ListingLengths {
                topics: 2,
                types: 1,
                definitions: 1
            })
        );
    }

    #[test]
    fn listing_with_more_definitions_than_topics_should_be_refused() {
        let values = json!({"topics": ["/a"], "types": ["t"], "typedefs_full_text": ["", ""]});

        assert_eq!(
            parse_listing(&values),
            Err(ProtocolError::ListingLengths {
                topics: 1,
                types: 1,
                definitions: 2
            })
        );
    }

    #[test]
    fn schema_should_follow_the_ros_version() {
        let listed = Listed {
            topic: "/a".into(),
            type_name: "std_msgs/String".into(),
            definition: "string data".into(),
        };

        let schema = listed.schema(RosVersion::Ros1).unwrap();

        assert_eq!(
            (
                schema.name.as_str(),
                schema.encoding.as_str(),
                &schema.data[..]
            ),
            ("std_msgs/String", "ros1msg", &b"string data"[..])
        );
    }

    #[test]
    fn schema_should_be_refused_without_a_type() {
        let listed = Listed {
            topic: "/nope".into(),
            type_name: String::new(),
            definition: String::new(),
        };

        assert_eq!(
            listed.schema(RosVersion::Ros1),
            Err("rosapi gave no type for it".into())
        );
    }

    #[test]
    fn schema_should_be_refused_without_a_definition() {
        let listed = Listed {
            topic: "/custom".into(),
            type_name: "mine/msg/Custom".into(),
            definition: "\n".into(),
        };

        assert_eq!(
            listed.schema(RosVersion::Ros2),
            Err("rosapi gave no definition of mine/msg/Custom".into())
        );
    }

    #[test]
    fn version_should_follow_the_log_type() {
        assert_eq!(
            RosVersion::from_types(["std_msgs/msg/String", "rcl_interfaces/msg/Log"]),
            Some(RosVersion::Ros2)
        );
        assert_eq!(
            RosVersion::from_types(["rosgraph_msgs/Log"]),
            Some(RosVersion::Ros1)
        );
        assert_eq!(RosVersion::from_types(["std_msgs/String"]), None);
    }

    #[test]
    fn version_should_be_read_from_get_ros_version() {
        assert_eq!(
            RosVersion::from_get_ros_version(&json!({"version": 2, "distro": "jazzy"})),
            Some(RosVersion::Ros2)
        );
        assert_eq!(
            RosVersion::from_get_ros_version(&json!({"version": 1})),
            Some(RosVersion::Ros1)
        );
        assert_eq!(
            RosVersion::from_get_ros_version(&json!("no such service")),
            None
        );
    }

    #[test]
    fn rosout_levels_should_be_read_for_each_version() {
        let ros1: Vec<_> = [1, 2, 4, 8, 16]
            .map(|l| Level::from_rosout(l, RosVersion::Ros1))
            .to_vec();
        let ros2: Vec<_> = [10, 20, 30, 40, 50]
            .map(|l| Level::from_rosout(l, RosVersion::Ros2))
            .to_vec();
        let all = vec![
            Level::Debug,
            Level::Info,
            Level::Warning,
            Level::Error,
            Level::Fatal,
        ];

        assert_eq!(ros1, all);
        assert_eq!(ros2, all);
    }

    #[test]
    fn status_levels_should_be_read() {
        assert_eq!(
            ["error", "warning", "info", "none"].map(Level::from_status),
            [Level::Error, Level::Warning, Level::Info, Level::Debug]
        );
    }

    #[test]
    fn log_line_should_find_the_client_and_the_request() {
        let line = log_line(
            "[Client 599f34b5] [id: disrupt-1-s2] subscribe: Cannot infer topic type for topic /nope",
        );

        assert_eq!(
            line,
            LogLine {
                client: Some("599f34b5"),
                id: Some("disrupt-1-s2"),
                text: "subscribe: Cannot infer topic type for topic /nope"
            }
        );
    }

    #[test]
    fn log_line_should_have_a_client_without_a_request() {
        let line = log_line("[Client 1] Subscribed to /rosout");

        assert_eq!(
            line,
            LogLine {
                client: Some("1"),
                id: None,
                text: "Subscribed to /rosout"
            }
        );
    }

    #[test]
    fn log_line_should_have_neither_for_rosbridge_itself() {
        let line = log_line("Write queue full, dropping outgoing message");

        assert_eq!(
            line,
            LogLine {
                client: None,
                id: None,
                text: "Write queue full, dropping outgoing message"
            }
        );
    }

    #[test]
    fn ids_should_be_read_back_as_what_they_were_for() {
        let ids = Ids::new(0xabc);
        let kinds = [
            RequestKind::Subscription(3),
            RequestKind::Publication(4),
            RequestKind::Call(5),
            RequestKind::Log,
            RequestKind::Clock,
        ];

        for kind in kinds {
            assert_eq!(ids.parse(&ids.make(kind)), Some(kind));
        }
        assert_eq!(
            ids.make(RequestKind::Subscription(3)),
            "disrupt-0000000000000abc-s3"
        );
    }

    #[test]
    fn ids_of_another_connection_should_not_be_taken_for_this_ones() {
        let ours = Ids::new(1);
        let theirs = Ids::new(2);

        assert_eq!(ours.parse(&theirs.make(RequestKind::Subscription(1))), None);
        assert_eq!(ours.parse("disrupt-0000000000000001-x1"), None);
        assert_eq!(ours.parse("disrupt-0000000000000001-s"), None);
        assert_eq!(ours.parse("disrupt-0000000000000001-"), None);
    }

    #[test]
    fn subscribe_should_ask_for_cbor_raw_with_the_type_and_only_the_options_set() {
        let plain = subscribe(
            "i",
            "/t",
            "std_msgs/msg/String",
            &SubscribeOptions::default(),
        );
        let tuned = subscribe(
            "i",
            "/t",
            "std_msgs/msg/String",
            &SubscribeOptions {
                queue_length: 5,
                throttle_rate_ms: 100,
                qos: Some(Qos {
                    depth: Some(1000),
                    ..Qos::default()
                }),
            },
        );

        assert_eq!(
            serde_json::from_str::<Json>(&plain).unwrap(),
            json!({"op": "subscribe", "id": "i", "topic": "/t", "type": "std_msgs/msg/String", "compression": "cbor-raw"})
        );
        assert_eq!(
            serde_json::from_str::<Json>(&tuned).unwrap(),
            json!({"op": "subscribe", "id": "i", "topic": "/t", "type": "std_msgs/msg/String", "compression": "cbor-raw",
                   "queue_length": 5, "throttle_rate": 100, "qos": {"depth": 1000}})
        );
    }

    #[test]
    fn requests_should_be_written_as_rosbridge_reads_them() {
        let message = json!({"data": "ping"});
        let cases = [
            (
                call_service("i", "/s", &json!({"data": true}), None),
                json!({"op": "call_service", "id": "i", "service": "/s", "args": {"data": true}}),
            ),
            (
                call_service("i", "/s", &json!({}), Some(500)),
                json!({"op": "call_service", "id": "i", "service": "/s", "args": {}, "fragment_size": 500}),
            ),
            (
                unsubscribe("i", "/t"),
                json!({"op": "unsubscribe", "id": "i", "topic": "/t"}),
            ),
            (
                advertise("i", "/t", "std_msgs/String"),
                json!({"op": "advertise", "id": "i", "topic": "/t", "type": "std_msgs/String"}),
            ),
            (
                unadvertise("i", "/t"),
                json!({"op": "unadvertise", "id": "i", "topic": "/t"}),
            ),
            (
                publish("i", "/t", &message),
                json!({"op": "publish", "id": "i", "topic": "/t", "msg": {"data": "ping"}}),
            ),
        ];

        for (written, expected) in cases {
            assert_eq!(serde_json::from_str::<Json>(&written).unwrap(), expected);
        }
    }
}
