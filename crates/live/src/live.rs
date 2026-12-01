//! A live source: a connection to foxglove_bridge or anything else that serves the
//! Foxglove WebSocket protocol (`disrupt_foxglove_ws`), or to rosbridge on ROS 1 or ROS 2
//! (`disrupt_rosbridge`), kept up on a task of its own and reached for again when it
//! drops.
//!
//! Both protocols describe a topic the same way (topic, message encoding, schema name,
//! schema encoding, definition) and hand over a message as the bytes that arrived, so
//! everything past the connection is one: the topics and their rates, subscriptions that
//! follow what panels want, the messages handed to the processors, and the problems.
//! What differs is said once, in [`Client`] and [`Events`].
//!
//! Acting on the source differs more. foxglove_bridge takes published messages and
//! service calls in the encodings its `serverInfo` lists: JSON where it takes JSON (ROS 2),
//! otherwise `ros1` or `cdr`, encoded here from JSON by [`crate::encode`] with the type's
//! definition from the topics offered. rosbridge takes JSON. Parameters are the
//! protocol's own on foxglove_bridge and rosapi's `get_param` and `set_param` on rosbridge.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use disrupt_decode::{Decoder, Definitions};
use disrupt_foxglove_ws as fws;
use disrupt_rosbridge as rb;
use serde_json::{Value as Json, json};
use tokio::sync::{Notify, mpsc};

use crate::act::{self, Called, Parameter, Published, Stopped};
use crate::checks::{BridgeChecks, Checked};
use crate::encode::{self, Wire};
use crate::graph;
use crate::problems::{Book, Kind as ProblemKind, Level, Problem};
use crate::processor::{Message, Why};
use crate::qos;
use crate::rate::Rate;
use crate::source::Feed;
use crate::sources::{Kind, LiveError, ServerSummary, State, Status, TopicInfo, lock, now_ns};
use crate::topic::{SchemaRef, Topic};

/// How long reaching a server may take before it is tried again.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The first wait before reaching for a lost server again, doubled each time it fails.
const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait before reaching for it again.
const MOST_WAIT: Duration = Duration::from_secs(5);
/// Events taken in one go before what they hold is handed on.
const MOST_AT_ONCE: usize = 512;
/// How long a service call or a parameter request may take.
const ANSWER_WAIT: Duration = Duration::from_secs(10);
/// How long a Foxglove WebSocket server is given to refuse a topic this app advertises.
/// It says nothing when it takes one, and foxglove_bridge on ROS 1 refuses within a
/// moment on loopback; foxglove_bridge 3 on ROS 2 says nothing either way.
const REFUSAL_WAIT: Duration = Duration::from_millis(200);

/// Which protocol a live source speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// The Foxglove WebSocket protocol: foxglove_bridge, programs on the Foxglove SDK.
    Foxglove,
    /// rosbridge's v2 protocol.
    Rosbridge,
}

impl Protocol {
    /// The port an address means when it names none.
    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Foxglove => 8765,
            Protocol::Rosbridge => 9090,
        }
    }

    /// The kind of source it makes.
    pub fn kind(self) -> Kind {
        match self {
            Protocol::Foxglove => Kind::Foxglove,
            Protocol::Rosbridge => Kind::Rosbridge,
        }
    }

    /// `text`, typed as an address, as this app reaches it: `ws://host:port`, with
    /// `ws://` added when it is left out and the protocol's port when none is given.
    pub fn normalise(self, text: &str) -> Result<String, LiveError> {
        normalise_url(text, self.default_port())
    }
}

/// `text`, typed as an address, as `ws://host:port`, with `ws://` added when it is left
/// out and `port` when none is given.
pub fn normalise_url(text: &str, default_port: u16) -> Result<String, LiveError> {
    let example = format!("ws://localhost:{default_port}");
    let text = text.trim();
    if text.is_empty() {
        return Err(LiveError::Address(format!(
            "Type the bridge's address, as {example}"
        )));
    }
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("ws".to_string(), text),
    };
    match scheme.as_str() {
        "ws" => {}
        "wss" => {
            return Err(LiveError::Address(
                "This app reaches bridges over ws:// only, not wss:// yet".into(),
            ));
        }
        _ => {
            return Err(LiveError::Address(format!(
                "A bridge's address starts with ws://, as {example}, not {scheme}://"
            )));
        }
    }
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], rest[at..].trim_end_matches('/')),
        None => (rest, ""),
    };
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let Some((host, after)) = after.split_once(']') else {
            return Err(LiveError::Address(format!(
                "`{authority}` is not an address"
            )));
        };
        (format!("[{host}]"), after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() || host == "[]" {
        return Err(LiveError::Address(format!(
            "`{text}` names no computer; write one, as {example}"
        )));
    }
    let port = match port {
        None => default_port,
        Some(port) => port.parse::<u16>().map_err(|_| {
            LiveError::Address(format!("`{port}` is not a port; ports go up to 65535"))
        })?,
    };
    Ok(format!("ws://{host}:{port}{path}"))
}

/// The port of an address [`normalise_url`] made.
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next()?;
    let port = match authority.rfind(']') {
        Some(end) => authority[end + 1..].strip_prefix(':')?,
        None => authority.rsplit_once(':')?.1,
    };
    port.parse().ok()
}

/// A connection, in either protocol. Cheap to clone; every clone is the same connection.
#[derive(Clone)]
enum Client {
    Foxglove(fws::Client),
    Rosbridge(rb::Client),
}

/// What a connection sends, in either protocol.
enum Events {
    Foxglove(mpsc::Receiver<fws::Event>),
    Rosbridge(mpsc::Receiver<rb::Event>),
}

/// A channel offered, as both protocols describe one.
struct Offered {
    id: u64,
    topic: Arc<Topic>,
}

/// What a connection said, in words both protocols share.
enum Heard {
    Advertised {
        channels: Vec<Offered>,
        unreadable: Vec<(String, String)>,
    },
    Unadvertised(Vec<u64>),
    Message {
        channel: u64,
        log_time: u64,
        data: Bytes,
    },
    Said {
        level: Level,
        message: String,
        id: Option<String>,
    },
    Unsaid(Vec<String>),
    HeldBack {
        from_ns: u64,
        waited: Duration,
    },
    /// The server's session started over: it forgot this client's subscriptions.
    NewSession,
    /// A change to the connection graph, for Topic Graph.
    Graph(fws::protocol::ConnectionGraphUpdate),
    Closed(Option<String>),
    Nothing,
}

fn offered(id: u64, topic: &str, encoding: &str, schema: Option<SchemaRef<'_>>) -> Offered {
    Offered {
        id,
        topic: Arc::new(Topic::new(topic, encoding, schema)),
    }
}

impl Events {
    fn heard_foxglove(event: fws::Event) -> Heard {
        match event {
            fws::Event::Advertised {
                channels,
                unreadable,
            } => Heard::Advertised {
                channels: channels
                    .iter()
                    .map(|channel| {
                        offered(
                            channel.id,
                            &channel.topic,
                            &channel.encoding,
                            channel.schema.as_ref().map(|schema| SchemaRef {
                                name: &schema.name,
                                encoding: &schema.encoding,
                                data: &schema.data,
                            }),
                        )
                    })
                    .collect(),
                unreadable: unreadable
                    .into_iter()
                    .map(|channel| (channel.topic, channel.reason))
                    .collect(),
            },
            fws::Event::Unadvertised(ids) => Heard::Unadvertised(ids),
            fws::Event::Message(message) => Heard::Message {
                channel: message.channel.id,
                log_time: message.log_time,
                data: message.data,
            },
            fws::Event::Status(status) => Heard::Said {
                level: status.level.into(),
                message: status.message,
                id: status.id,
            },
            fws::Event::StatusRemoved(ids) => Heard::Unsaid(ids),
            fws::Event::HeldBack { from_ns, waited } => Heard::HeldBack { from_ns, waited },
            fws::Event::Problem(text) => Heard::Said {
                level: Level::Warning,
                message: format!("The server sent something this app could not read: {text}"),
                id: None,
            },
            fws::Event::ServerInfo(_) => Heard::NewSession,
            fws::Event::ConnectionGraph(update) => Heard::Graph(update),
            fws::Event::Closed(why) => Heard::Closed(why),
            _ => Heard::Nothing,
        }
    }

    fn heard_rosbridge(event: rb::Event) -> Heard {
        match event {
            rb::Event::Advertised {
                channels,
                unreadable,
            } => Heard::Advertised {
                channels: channels
                    .iter()
                    .map(|channel| {
                        offered(
                            channel.id,
                            &channel.topic,
                            &channel.encoding,
                            channel.schema.as_ref().map(|schema| SchemaRef {
                                name: &schema.name,
                                encoding: &schema.encoding,
                                data: &schema.data,
                            }),
                        )
                    })
                    .collect(),
                unreadable: unreadable
                    .into_iter()
                    .map(|channel| (channel.topic, channel.reason))
                    .collect(),
            },
            rb::Event::Unadvertised(ids) => Heard::Unadvertised(ids),
            rb::Event::Message(message) => Heard::Message {
                channel: message.channel.id,
                log_time: message.log_time,
                data: message.data,
            },
            rb::Event::Refused { request, reason } => Heard::Said {
                level: Level::Warning,
                message: match request {
                    rb::Request::Subscribe(_) => {
                        format!("rosbridge refused a subscription: {reason}")
                    }
                    rb::Request::Advertise(_) => {
                        format!("rosbridge refused to publish a topic: {reason}")
                    }
                    rb::Request::Publish(_) => format!("rosbridge refused a message: {reason}"),
                    rb::Request::Other(op) => format!("rosbridge refused `{op}`: {reason}"),
                },
                id: None,
            },
            rb::Event::BridgeLog { level, text } => match level {
                rb::Level::Debug | rb::Level::Info => Heard::Nothing,
                rb::Level::Warning => Heard::Said {
                    level: Level::Warning,
                    message: format!("rosbridge: {text}"),
                    id: None,
                },
                rb::Level::Error | rb::Level::Fatal => Heard::Said {
                    level: Level::Error,
                    message: format!("rosbridge: {text}"),
                    id: None,
                },
            },
            rb::Event::Problem(text) => Heard::Said {
                level: Level::Warning,
                message: format!("rosbridge sent something this app could not read: {text}"),
                id: None,
            },
            rb::Event::HeldBack { from_ns, waited } => Heard::HeldBack { from_ns, waited },
            rb::Event::Closed(why) => Heard::Closed(why),
            _ => Heard::Nothing,
        }
    }

    async fn recv(&mut self) -> Option<Heard> {
        match self {
            Events::Foxglove(events) => events.recv().await.map(Self::heard_foxglove),
            Events::Rosbridge(events) => events.recv().await.map(Self::heard_rosbridge),
        }
    }

    fn try_recv(&mut self) -> Option<Heard> {
        match self {
            Events::Foxglove(events) => events.try_recv().ok().map(Self::heard_foxglove),
            Events::Rosbridge(events) => events.try_recv().ok().map(Self::heard_rosbridge),
        }
    }
}

async fn connect(protocol: Protocol, url: &str) -> Result<(Client, Events), String> {
    match protocol {
        Protocol::Foxglove => fws::connect(url, fws::Options::default())
            .await
            .map(|(client, events)| (Client::Foxglove(client), Events::Foxglove(events)))
            .map_err(|error| error.to_string()),
        Protocol::Rosbridge => rb::connect(url, rb::Options::default())
            .await
            .map(|(client, events)| (Client::Rosbridge(client), Events::Rosbridge(events)))
            .map_err(|error| error.to_string()),
    }
}

impl Client {
    fn summary(&self) -> ServerSummary {
        match self {
            Client::Foxglove(client) => {
                let info = client.server_info();
                ServerSummary {
                    name: info.name.clone(),
                    protocol: client.subprotocol().name(),
                    ros_distro: info.metadata.get("ROS_DISTRO").cloned(),
                    ros: info.metadata.get("ROS_DISTRO").map(|distro| {
                        if ["noetic", "melodic", "kinetic"].contains(&distro.as_str()) {
                            1
                        } else {
                            2
                        }
                    }),
                    capabilities: info.capabilities.clone(),
                }
            }
            Client::Rosbridge(client) => ServerSummary {
                name: "rosbridge".into(),
                protocol: "rosbridge v2",
                ros_distro: None,
                ros: Some(match client.ros_version() {
                    rb::RosVersion::Ros1 => 1,
                    rb::RosVersion::Ros2 => 2,
                }),
                // rosbridge publishes and calls services, and rosapi reads and sets
                // parameters.
                capabilities: vec![
                    "clientPublish".into(),
                    "services".into(),
                    "parameters".into(),
                ],
            },
        }
    }

    async fn subscribe(&self, channels: &[u64]) -> Result<Vec<u32>, String> {
        match self {
            Client::Foxglove(client) => client.subscribe(channels).await,
            Client::Rosbridge(client) => client
                .subscribe(channels)
                .await
                .map_err(|e| fws::ClientError::Closed(Some(e.to_string()))),
        }
        .map_err(|error| error.to_string())
    }

    async fn unsubscribe(&self, subscriptions: &[u32]) -> Result<(), String> {
        match self {
            Client::Foxglove(client) => client
                .unsubscribe(subscriptions)
                .await
                .map_err(|e| e.to_string()),
            Client::Rosbridge(client) => client
                .unsubscribe(subscriptions)
                .await
                .map_err(|e| e.to_string()),
        }
    }

    async fn close(&self) {
        match self {
            Client::Foxglove(client) => client.close().await,
            Client::Rosbridge(client) => client.close().await,
        }
    }
}

/// A topic this app publishes on, on the connection now.
#[derive(Clone)]
struct Publication {
    id: u32,
    published: Published,
    /// How JSON becomes the bytes sent, where the source does not take JSON.
    encode: Option<(Arc<Definitions>, Wire)>,
    /// When it was advertised, in nanoseconds since 1970: a refusal is said after.
    advertised_ns: i64,
}

/// One topic as the connection knows it.
#[derive(Debug)]
struct Entry {
    topic: Arc<Topic>,
    channel: Option<u64>,
    rate: Rate,
    messages: u64,
    duplicates: BTreeSet<u64>,
}

impl Entry {
    fn of(topic: Arc<Topic>, channel: Option<u64>) -> Self {
        Self {
            topic,
            channel,
            rate: Rate::default(),
            messages: 0,
            duplicates: BTreeSet::new(),
        }
    }
}

#[derive(Default)]
struct Inner {
    state: State,
    problem: Option<String>,
    since_ns: Option<i64>,
    server: Option<ServerSummary>,
    client: Option<Client>,
    topics: BTreeMap<Arc<str>, Entry>,
    channels: HashMap<u64, Arc<str>>,
    subscribed: HashMap<u64, u32>,
    book: Book,
    reached_before: bool,
    /// Attempts that failed since the source was opened or lost.
    attempts: u32,
    /// When the next attempt starts, nanoseconds since 1970; `None` while one is made.
    retry_ns: Option<i64>,
    /// The topics this app publishes on: what type each is, kept across reconnections,
    /// and its publication on the connection now, if made.
    publishing: BTreeMap<String, (String, Option<Publication>)>,
}

struct Shared {
    protocol: Protocol,
    url: String,
    feed: Feed,
    /// What each bridge said about how many messages it keeps, so it is asked once.
    checks: Arc<BridgeChecks>,
    inner: Mutex<Inner>,
    /// Set when what is wanted or offered changed, so subscriptions are looked at again.
    dirty: AtomicBool,
    wake: Notify,
    /// Arrival times for rates are counted from here, on a clock that never steps.
    epoch: Instant,
}

/// A live source being connected to, and the task that keeps it connected. Cheap to
/// clone; every clone is the same source.
#[derive(Clone)]
pub(crate) struct Live {
    shared: Arc<Shared>,
    task: Arc<AbortOnDrop>,
}

/// Ends a task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Live {
    /// Starts connecting to `url`; must be called within a tokio runtime.
    pub(crate) fn start(
        protocol: Protocol,
        url: String,
        feed: Feed,
        checks: Arc<BridgeChecks>,
    ) -> Self {
        let shared = Arc::new(Shared {
            protocol,
            url,
            feed,
            checks,
            inner: Mutex::new(Inner {
                state: State::Connecting,
                since_ns: Some(now_ns()),
                ..Inner::default()
            }),
            dirty: AtomicBool::new(true),
            wake: Notify::new(),
            epoch: Instant::now(),
        });
        let task = tokio::spawn(run(Arc::clone(&shared)));
        Self {
            shared,
            task: Arc::new(AbortOnDrop(task)),
        }
    }

    pub(crate) fn protocol(&self) -> Protocol {
        self.shared.protocol
    }

    pub(crate) fn url(&self) -> &str {
        &self.shared.url
    }

    /// Closes the connection politely, so the server lets go of its subscriptions and
    /// what this app published, and ends the task.
    pub(crate) fn close(self) {
        let client = lock(&self.shared.inner).client.take();
        if let (Some(client), Ok(runtime)) = (client, tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move { client.close().await });
        }
        self.task.0.abort();
    }

    pub(crate) fn wanted_changed(&self) {
        self.shared.wake();
    }

    pub(crate) fn status(&self, epoch: u64) -> Status {
        let inner = lock(&self.shared.inner);
        Status {
            kind: Some(self.shared.protocol.kind()),
            state: inner.state,
            name: Some(self.shared.url.clone()),
            url: Some(self.shared.url.clone()),
            paths: Vec::new(),
            problem: inner.problem.clone(),
            server: inner.server.clone(),
            since_ns: inner.since_ns,
            topics: inner.topics.len(),
            problems: 0,
            epoch,
            playback: None,
            compared: Vec::new(),
            attempts: inner.attempts,
            retry_ns: inner.retry_ns,
        }
    }

    pub(crate) fn topics(&self) -> Vec<TopicInfo> {
        let now = self.shared.mono_ns();
        let inner = lock(&self.shared.inner);
        inner
            .topics
            .values()
            .map(|entry| {
                let subscribed = entry
                    .channel
                    .is_some_and(|channel| inner.subscribed.contains_key(&channel));
                TopicInfo {
                    topic: entry.topic.name.to_string(),
                    schema: entry.topic.schema.clone(),
                    encoding: entry.topic.encoding.clone(),
                    schema_encoding: entry.topic.schema_encoding.clone(),
                    problem: entry.topic.decoder.as_ref().err().cloned(),
                    subscribed,
                    rate_hz: if subscribed {
                        entry.rate.per_second(now)
                    } else {
                        None
                    },
                    messages: entry.messages,
                }
            })
            .collect()
    }

    pub(crate) fn problems(&self) -> Vec<Problem> {
        let inner = lock(&self.shared.inner);
        let mut out = inner.book.problems();
        for entry in inner.topics.values() {
            if let Err(why) = &entry.topic.decoder {
                out.push(Problem {
                    level: Level::Warning,
                    kind: ProblemKind::Unreadable,
                    topic: Some(entry.topic.name.to_string()),
                    message: format!("`{}` cannot be read: {why}", entry.topic.name),
                    count: None,
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
            if !entry.duplicates.is_empty() {
                out.push(Problem {
                    level: Level::Warning,
                    kind: ProblemKind::Duplicate,
                    topic: Some(entry.topic.name.to_string()),
                    message: format!(
                        "`{}` is offered on {} channels; only the first is read",
                        entry.topic.name,
                        entry.duplicates.len() + 1
                    ),
                    count: None,
                    from_ns: None,
                    until_ns: None,
                    action: None,
                });
            }
        }
        out
    }

    /// Asks the bridge again how many messages it keeps per topic, and remembers it.
    pub(crate) async fn check_bridge(&self) -> Result<(), LiveError> {
        match self.client()? {
            Client::Foxglove(client) => self.shared.check_bridge(&client, true).await,
            Client::Rosbridge(_) => Err(LiveError::NotOffered(
                "Only a ROS 2 foxglove_bridge says how many messages it keeps".into(),
            )),
        }
    }

    fn client(&self) -> Result<Client, LiveError> {
        lock(&self.shared.inner)
            .client
            .clone()
            .ok_or_else(|| LiveError::Source("The source is not connected now".into()))
    }

    /// The definitions of the type `schema` names, from the topics offered or from the
    /// definitions they hold.
    fn definitions_of(&self, schema: &str) -> Option<Definitions> {
        let inner = lock(&self.shared.inner);
        let wanted = encode::normalised(schema);
        let exact = inner
            .topics
            .values()
            .find(|entry| encode::normalised(&entry.topic.schema) == wanted)
            .and_then(|entry| entry.topic.decoder.as_ref().ok())
            .map(|decoder| decoder.definitions().clone());
        exact.or_else(|| {
            inner.topics.values().find_map(|entry| {
                let decoder = entry.topic.decoder.as_ref().ok()?;
                encode::rooted(decoder.definitions(), schema)
            })
        })
    }

    /// The type of the topic `topic` as offered, if it is.
    fn schema_of(&self, topic: &str) -> Option<(String, String)> {
        let inner = lock(&self.shared.inner);
        inner
            .topics
            .get(topic)
            .filter(|entry| !entry.topic.schema.is_empty())
            .map(|entry| (entry.topic.schema.clone(), entry.topic.encoding.clone()))
    }

    pub(crate) async fn advertise(
        &self,
        topic: &str,
        schema: &str,
    ) -> Result<Published, LiveError> {
        if topic.trim().is_empty() || !topic.starts_with('/') {
            return Err(LiveError::Source(format!(
                "`{topic}` is not a topic; a topic starts with /"
            )));
        }
        if schema.trim().is_empty() {
            return Err(LiveError::Source(format!(
                "Say what type of message `{topic}` carries, as geometry_msgs/msg/Twist"
            )));
        }
        {
            let mut inner = lock(&self.shared.inner);
            if let Some((kept, Some(publication))) = inner.publishing.get(topic)
                && encode::normalised(kept) == encode::normalised(schema)
            {
                return Ok(publication.published.clone());
            }
            inner
                .publishing
                .insert(topic.to_string(), (schema.to_string(), None));
        }
        let publication = self.advertise_now(topic, schema).await;
        let mut inner = lock(&self.shared.inner);
        match publication {
            Ok(publication) => {
                let published = publication.published.clone();
                inner
                    .publishing
                    .insert(topic.to_string(), (schema.to_string(), Some(publication)));
                Ok(published)
            }
            Err(error) => {
                inner.publishing.remove(topic);
                Err(error)
            }
        }
    }

    async fn advertise_now(&self, topic: &str, schema: &str) -> Result<Publication, LiveError> {
        let client = self.client()?;
        match client {
            Client::Rosbridge(client) => {
                let id = client
                    .advertise(topic, schema)
                    .await
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                Ok(Publication {
                    id,
                    published: Published {
                        topic: topic.to_string(),
                        schema: schema.to_string(),
                        encoding: "json".into(),
                    },
                    encode: None,
                    advertised_ns: now_ns(),
                })
            }
            Client::Foxglove(client) => {
                let info = client.server_info();
                if !info.has(fws::Capability::ClientPublish) {
                    return Err(LiveError::NotOffered(
                        "This server does not take published messages (it does not offer `clientPublish`)".into(),
                    ));
                }
                let takes = |encoding: &str| info.supported_encodings.iter().any(|e| e == encoding);
                let definitions = self.definitions_of(schema);
                let ros1 = self
                    .schema_of(topic)
                    .map(|(_, encoding)| encoding == "ros1")
                    .unwrap_or(takes("ros1") && !takes("cdr"));
                let (encoding, wire) = if takes("json") && !ros1 {
                    ("json", None)
                } else if takes("ros1") {
                    ("ros1", Some(Wire::Ros1))
                } else if takes("cdr") {
                    ("cdr", Some(Wire::Cdr))
                } else {
                    return Err(LiveError::NotOffered(format!(
                        "This server takes messages only as {}, which this app cannot write",
                        info.supported_encodings.join(", ")
                    )));
                };
                let encode = match wire {
                    None => None,
                    Some(wire) => {
                        let definitions = definitions.clone().ok_or_else(|| {
                            LiveError::Source(format!(
                                "This app does not know the definition of `{schema}`: no topic the server offers uses it, and the server takes messages only as {encoding}"
                            ))
                        })?;
                        Some((Arc::new(definitions), wire))
                    }
                };
                let schema_encoding = match encoding {
                    "ros1" => "ros1msg",
                    _ => "ros2msg",
                };
                let text = definitions
                    .as_ref()
                    .map(|definitions| definition_text(definitions, encoding == "ros1"))
                    .unwrap_or_default();
                let advertised_ns = now_ns();
                let id = client
                    .advertise(
                        topic,
                        encoding,
                        Some(fws::Schema {
                            name: schema.to_string(),
                            encoding: schema_encoding.to_string(),
                            data: Bytes::from(text),
                        }),
                    )
                    .await
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                // A server that cannot publish the type says so in a status, if at all,
                // and drops every message after: the refusal is the panel's to show.
                tokio::time::sleep(REFUSAL_WAIT).await;
                if let Some(why) = self.refusal(topic, id, advertised_ns) {
                    return Err(LiveError::Source(why));
                }
                Ok(Publication {
                    id,
                    published: Published {
                        topic: topic.to_string(),
                        schema: schema.to_string(),
                        encoding: encoding.to_string(),
                    },
                    encode,
                    advertised_ns,
                })
            }
        }
    }

    pub(crate) async fn publish(
        &self,
        topic: &str,
        schema: Option<&str>,
        message: &Json,
    ) -> Result<Published, LiveError> {
        let publication = {
            let inner = lock(&self.shared.inner);
            inner
                .publishing
                .get(topic)
                .and_then(|(_, publication)| publication.clone())
        };
        let publication = match publication {
            Some(publication)
                if schema.is_none_or(|schema| {
                    encode::normalised(schema) == encode::normalised(&publication.published.schema)
                }) =>
            {
                publication
            }
            _ => {
                let schema = match schema {
                    Some(schema) => schema.to_string(),
                    None => {
                        let kept = lock(&self.shared.inner)
                            .publishing
                            .get(topic)
                            .map(|(schema, _)| schema.clone());
                        kept.or_else(|| self.schema_of(topic).map(|(schema, _)| schema))
                            .ok_or_else(|| {
                                LiveError::Source(format!(
                                    "Say what type of message `{topic}` carries; the source does not offer it"
                                ))
                            })?
                    }
                };
                self.advertise(topic, &schema).await?;
                lock(&self.shared.inner)
                    .publishing
                    .get(topic)
                    .and_then(|(_, publication)| publication.clone())
                    .ok_or_else(|| {
                        LiveError::Source(format!("`{topic}` could not be advertised"))
                    })?
            }
        };
        let client = self.client()?;
        match client {
            Client::Rosbridge(client) => client
                .publish(publication.id, message)
                .await
                .map_err(|e| LiveError::Source(e.to_string()))?,
            Client::Foxglove(client) => {
                // Refused after the wait: forgotten, so the next message advertises again.
                if let Some(why) = self.refusal(topic, publication.id, publication.advertised_ns) {
                    lock(&self.shared.inner).publishing.remove(topic);
                    return Err(LiveError::Source(why));
                }
                let bytes =
                    match &publication.encode {
                        Some((definitions, wire)) => encode::encode(definitions, *wire, message)
                            .map_err(LiveError::Source)?,
                        None => serde_json::to_vec(message)
                            .map_err(|e| LiveError::Source(e.to_string()))?,
                    };
                client
                    .publish(publication.id, &bytes)
                    .await
                    .map_err(|e| LiveError::Source(e.to_string()))?;
            }
        }
        Ok(publication.published)
    }

    /// Why the server refused to publish on `topic`, advertised as channel `id` at
    /// `since_ns`: an error it said since that names the topic or the channel.
    fn refusal(&self, topic: &str, id: u32, since_ns: i64) -> Option<String> {
        let inner = lock(&self.shared.inner);
        inner
            .book
            .errors_since(since_ns)
            .find(|message| names_publication(message, topic, id))
            .map(|message| format!("The server refused to publish on `{topic}`: {message}"))
    }

    pub(crate) async fn unadvertise(&self, topic: &str) -> Result<(), LiveError> {
        let removed = lock(&self.shared.inner).publishing.remove(topic);
        let Some((_, publication)) = removed else {
            return Err(LiveError::Source(format!(
                "This app does not publish on `{topic}`"
            )));
        };
        let Some(publication) = publication else {
            return Ok(());
        };
        match self.client()? {
            Client::Rosbridge(client) => client
                .unadvertise(publication.id)
                .await
                .map_err(|e| LiveError::Source(e.to_string())),
            Client::Foxglove(client) => client
                .unadvertise(publication.id)
                .await
                .map_err(|e| LiveError::Source(e.to_string())),
        }
    }

    pub(crate) async fn services(&self) -> Result<Vec<(String, String)>, LiveError> {
        match self.client()? {
            Client::Foxglove(client) => Ok(client
                .services()
                .iter()
                .map(|service| (service.name.clone(), service.service_type.clone()))
                .collect()),
            Client::Rosbridge(client) => {
                let names = tokio::time::timeout(
                    ANSWER_WAIT,
                    client.call_service("/rosapi/services", &json!({})),
                )
                .await
                .map_err(|_| LiveError::Source("rosapi did not list the services in time".into()))?
                .map_err(|e| LiveError::Source(e.to_string()))?;
                let names: Vec<String> = names["services"]
                    .as_array()
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(|name| name.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(names
                    .into_iter()
                    .map(|name| (name, String::new()))
                    .collect())
            }
        }
    }

    pub(crate) async fn call(&self, service: &str, request: &Json) -> Result<Called, LiveError> {
        let client = self.client()?;
        let answered = match client {
            Client::Rosbridge(client) => {
                tokio::time::timeout(ANSWER_WAIT, client.call_service(service, request))
                    .await
                    .map_err(|_| {
                        LiveError::Source(format!(
                            "`{service}` did not answer within {} s",
                            ANSWER_WAIT.as_secs()
                        ))
                    })?
                    .map_err(|e| LiveError::Source(e.to_string()))?
            }
            Client::Foxglove(client) => {
                let info = client.server_info();
                if !info.has(fws::Capability::Services) {
                    return Err(LiveError::NotOffered(
                        "This server does not answer service calls (it does not offer `services`)"
                            .into(),
                    ));
                }
                let found = client
                    .services()
                    .into_iter()
                    .find(|s| s.name == service)
                    .ok_or_else(|| {
                        LiveError::Source(format!("The server offers no service `{service}`"))
                    })?;
                let takes = |encoding: &str| info.supported_encodings.iter().any(|e| e == encoding);
                let request_schema = found.request.as_ref();
                // The request in the service's own encoding where this app can write it:
                // foxglove_bridge on ROS 2 answers only CDR, on ROS 1 only ROS 1's.
                // An older server describes a service by its definition alone, in its own
                // encoding's schema language.
                let own_language = if takes("ros1") {
                    "ros1msg"
                } else if takes("cdr") {
                    "ros2msg"
                } else {
                    ""
                };
                let language = |given: &str| -> String {
                    if given.is_empty() {
                        own_language
                    } else {
                        given
                    }
                    .to_string()
                };
                let schema_encoding = request_schema.map(|r| language(&r.schema.encoding));
                let schema_encoding = schema_encoding.as_deref();
                let given = request_schema.and_then(|r| r.encoding.as_deref());
                let wanted =
                    |encoding: &str| given.is_none_or(|given| given == encoding) && takes(encoding);
                let written = |ros1: bool, wire: Wire| -> Result<Vec<u8>, LiveError> {
                    let schema = request_schema.map(|r| &r.schema).ok_or_else(|| {
                        LiveError::Source(format!(
                            "The server did not describe what `{service}` takes"
                        ))
                    })?;
                    let definitions = Definitions::parse(
                        &schema.name,
                        std::str::from_utf8(&schema.data).unwrap_or_default(),
                        ros1,
                    )
                    .map_err(|e| {
                        LiveError::Source(format!("`{service}`'s request cannot be read: {e}"))
                    })?;
                    encode::encode(&definitions, wire, request).map_err(LiveError::Source)
                };
                let (encoding, bytes) = if schema_encoding == Some("ros1msg") && wanted("ros1") {
                    ("ros1", written(true, Wire::Ros1)?)
                } else if schema_encoding == Some("ros2msg") && wanted("cdr") {
                    ("cdr", written(false, Wire::Cdr)?)
                } else if takes("json") {
                    (
                        "json",
                        serde_json::to_vec(request)
                            .map_err(|e| LiveError::Source(e.to_string()))?,
                    )
                } else {
                    return Err(LiveError::Source(format!(
                        "This app cannot write a request to `{service}`: the server takes {} and describes the request {}",
                        info.supported_encodings.join(", "),
                        schema_encoding.map_or("not at all".to_string(), |e| format!("in {e}"))
                    )));
                };
                let answer = tokio::time::timeout(
                    ANSWER_WAIT,
                    client.call_service(found.id, encoding, &bytes),
                )
                .await
                .map_err(|_| {
                    LiveError::Source(format!(
                        "`{service}` did not answer within {} s",
                        ANSWER_WAIT.as_secs()
                    ))
                })?
                .map_err(|e| LiveError::Source(e.to_string()))?;
                if answer.encoding == "json" {
                    serde_json::from_slice(&answer.payload)
                        .map_err(|e| LiveError::Source(format!("the answer is not JSON: {e}")))?
                } else {
                    let response = found.response.as_ref().ok_or_else(|| {
                        LiveError::Source(format!(
                            "The server did not describe what `{service}` answers"
                        ))
                    })?;
                    let decoder = Decoder::new(
                        &answer.encoding,
                        &response.schema.name,
                        &language(&response.schema.encoding),
                        &response.schema.data,
                    )
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                    decoder
                        .decode(&answer.payload)
                        .map_err(|e| {
                            LiveError::Source(format!("the answer would not decode: {e}"))
                        })?
                        .to_json()
                }
            }
        };
        Ok(Called { response: answered })
    }

    pub(crate) async fn parameters(&self, names: &[String]) -> Result<Vec<Parameter>, LiveError> {
        match self.client()? {
            Client::Foxglove(client) => {
                if !client.server_info().has(fws::Capability::Parameters) {
                    return Err(LiveError::NotOffered(
                        "This server does not offer its parameters (it does not offer `parameters`)".into(),
                    ));
                }
                let got = tokio::time::timeout(ANSWER_WAIT, client.get_parameters(names))
                    .await
                    .map_err(|_| {
                        LiveError::Source("The server did not give its parameters in time".into())
                    })?
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                Ok(got
                    .iter()
                    .map(|parameter| Parameter {
                        name: parameter.name.clone(),
                        value: parameter.value.as_ref().map(act::json_of),
                    })
                    .collect())
            }
            Client::Rosbridge(client) => {
                let ros2 = client.ros_version() == rb::RosVersion::Ros2;
                let names = if names.is_empty() {
                    let listed = tokio::time::timeout(
                        ANSWER_WAIT,
                        client.call_service("/rosapi/get_param_names", &json!({})),
                    )
                    .await
                    .map_err(|_| {
                        LiveError::Source("rosapi did not list the parameters in time".into())
                    })?
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                    listed["names"]
                        .as_array()
                        .map(|names| {
                            names
                                .iter()
                                .filter_map(|name| name.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    names.to_vec()
                };
                let mut out = Vec::with_capacity(names.len());
                for name in names {
                    let args = if ros2 {
                        json!({"name": name, "default_value": ""})
                    } else {
                        json!({"name": name, "default": ""})
                    };
                    let got = tokio::time::timeout(
                        ANSWER_WAIT,
                        client.call_service("/rosapi/get_param", &args),
                    )
                    .await
                    .map_err(|_| {
                        LiveError::Source(format!("rosapi did not give `{name}` in time"))
                    })?
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                    if got["successful"] == Json::Bool(false) {
                        return Err(LiveError::Source(format!(
                            "rosapi would not give `{name}`: {}",
                            got["reason"].as_str().unwrap_or("no reason given")
                        )));
                    }
                    let text = got["value"].as_str().unwrap_or_default();
                    let value = if text.is_empty() {
                        None
                    } else {
                        Some(serde_json::from_str(text).unwrap_or(Json::String(text.to_string())))
                    };
                    out.push(Parameter { name, value });
                }
                Ok(out)
            }
        }
    }

    pub(crate) async fn set_parameters(
        &self,
        parameters: &[Parameter],
    ) -> Result<Vec<Parameter>, LiveError> {
        match self.client()? {
            Client::Foxglove(client) => {
                if !client.server_info().has(fws::Capability::Parameters) {
                    return Err(LiveError::NotOffered(
                        "This server does not offer its parameters (it does not offer `parameters`)".into(),
                    ));
                }
                let asked = parameters
                    .iter()
                    .map(|parameter| {
                        Ok(fws::Parameter {
                            name: parameter.name.clone(),
                            value: match &parameter.value {
                                None => None,
                                Some(value) => act::value_of(value).map_err(|why| {
                                    LiveError::Source(format!("`{}`: {why}", parameter.name))
                                })?,
                            },
                        })
                    })
                    .collect::<Result<Vec<_>, LiveError>>()?;
                let set = tokio::time::timeout(ANSWER_WAIT, client.set_parameters(&asked))
                    .await
                    .map_err(|_| LiveError::Source("The server did not answer in time".into()))?
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                let set: Vec<Parameter> = set
                    .iter()
                    .map(|parameter| Parameter {
                        name: parameter.name.clone(),
                        value: parameter.value.as_ref().map(act::json_of),
                    })
                    .collect();
                // A server that would not set a parameter answers with its old value.
                for (asked, now) in parameters.iter().zip(&set) {
                    if asked.value.is_some() && asked.value != now.value {
                        return Err(LiveError::Source(format!(
                            "The server did not set `{}`: it is still {}",
                            asked.name,
                            now.value
                                .as_ref()
                                .map_or("unset".to_string(), Json::to_string)
                        )));
                    }
                }
                Ok(set)
            }
            Client::Rosbridge(client) => {
                let ros2 = client.ros_version() == rb::RosVersion::Ros2;
                for parameter in parameters {
                    let value = rosapi_value(parameter.value.as_ref(), ros2);
                    let set = tokio::time::timeout(
                        ANSWER_WAIT,
                        client.call_service(
                            "/rosapi/set_param",
                            &json!({"name": parameter.name, "value": value}),
                        ),
                    )
                    .await
                    .map_err(|_| {
                        LiveError::Source(format!(
                            "rosapi did not set `{}` in time",
                            parameter.name
                        ))
                    })?
                    .map_err(|e| LiveError::Source(e.to_string()))?;
                    if set["successful"] == Json::Bool(false) {
                        return Err(LiveError::Source(format!(
                            "rosapi would not set `{}`: {}",
                            parameter.name,
                            set["reason"].as_str().unwrap_or("no reason given")
                        )));
                    }
                }
                let names: Vec<String> = parameters.iter().map(|p| p.name.clone()).collect();
                self.parameters(&names).await
            }
        }
    }

    pub(crate) async fn stop(&self) -> Stopped {
        let publishing: Vec<(String, String, Option<Publication>)> = {
            let mut inner = lock(&self.shared.inner);
            std::mem::take(&mut inner.publishing)
                .into_iter()
                .map(|(topic, (schema, publication))| (topic, schema, publication))
                .collect()
        };
        let mut stopped = Stopped::default();
        let Ok(client) = self.client() else {
            for (topic, _, _) in publishing {
                stopped.failed.push((
                    topic,
                    "the source is not connected now, so nothing could be sent".into(),
                ));
            }
            return stopped;
        };
        // Zero velocities first, all at once, then let every topic go.
        for (topic, schema, publication) in &publishing {
            let Some(publication) = publication else {
                continue;
            };
            if !act::is_velocity(schema) {
                continue;
            }
            let zeroed = match &client {
                Client::Rosbridge(client) => client
                    .publish(publication.id, &json!({}))
                    .await
                    .map_err(|e| e.to_string()),
                Client::Foxglove(client) => {
                    let bytes = match &publication.encode {
                        Some((definitions, wire)) => encode::encode(definitions, *wire, &json!({})),
                        None => Ok(b"{}".to_vec()),
                    };
                    match bytes {
                        Ok(bytes) => client
                            .publish(publication.id, &bytes)
                            .await
                            .map_err(|e| e.to_string()),
                        Err(why) => Err(why),
                    }
                }
            };
            match zeroed {
                Ok(()) => stopped.zeroed.push(topic.clone()),
                Err(why) => stopped
                    .failed
                    .push((topic.clone(), format!("no zero velocity was sent: {why}"))),
            }
        }
        for (topic, _, publication) in publishing {
            let Some(publication) = publication else {
                stopped.unadvertised.push(topic);
                continue;
            };
            let let_go = match &client {
                Client::Rosbridge(client) => client
                    .unadvertise(publication.id)
                    .await
                    .map_err(|e| e.to_string()),
                Client::Foxglove(client) => client
                    .unadvertise(publication.id)
                    .await
                    .map_err(|e| e.to_string()),
            };
            match let_go {
                Ok(()) => stopped.unadvertised.push(topic),
                Err(why) => stopped.failed.push((topic, why)),
            }
        }
        stopped
    }
}

/// A parameter's value as rosapi's `set_param` takes it: JSON in a string. rosapi on
/// ROS 2 then reads what the JSON holds as YAML to find the parameter's type, so text
/// such as `a: b` would be read as a mapping; it is quoted for YAML first, so text stays
/// text.
fn rosapi_value(value: Option<&Json>, ros2: bool) -> String {
    match value {
        None => "null".to_string(),
        Some(Json::String(text)) if ros2 => {
            Json::String(format!("'{}'", text.replace('\'', "''"))).to_string()
        }
        Some(value) => value.to_string(),
    }
}

/// Whether a server's `message` is about this app's publication on `topic`, advertised as
/// channel `id`: it names the topic whole, or the channel (`channel 7`, `id: 7`), as
/// foxglove_bridge's refusals do.
fn names_publication(message: &str, topic: &str, id: u32) -> bool {
    let name_ends = |c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '/');
    let lower = message.to_ascii_lowercase();
    occurs_whole(message, topic, name_ends)
        || [format!("channel {id}"), format!("id: {id}")]
            .iter()
            .any(|found| occurs_whole(&lower, found, |c| !c.is_ascii_digit()))
}

/// Whether `found` occurs in `text` followed by its end or by a character `ends` accepts.
fn occurs_whole(text: &str, found: &str, ends: impl Fn(char) -> bool) -> bool {
    text.match_indices(found)
        .any(|(at, _)| text[at + found.len()..].chars().next().is_none_or(&ends))
}

/// A definition written back as text with its dependencies, as bridges take it: every
/// type named `pkg/Type`, as ROS 1 writes it and as rosbag2 and foxglove_bridge write a
/// ROS 2 definition. foxglove_bridge 3 on ROS 2 refuses `pkg/msg/Type` there ("Missing
/// ROSType in library") and drops every message after. Both ROS versions are written the
/// same way.
fn definition_text(definitions: &Definitions, _ros1: bool) -> String {
    use disrupt_decode::{FieldType, Primitive, Repeat};
    let primitive = |p: Primitive| match p {
        Primitive::Bool => "bool",
        Primitive::Int8 => "int8",
        Primitive::UInt8 => "uint8",
        Primitive::Int16 => "int16",
        Primitive::UInt16 => "uint16",
        Primitive::Int32 => "int32",
        Primitive::UInt32 => "uint32",
        Primitive::Int64 => "int64",
        Primitive::UInt64 => "uint64",
        Primitive::Float32 => "float32",
        Primitive::Float64 => "float64",
        Primitive::String => "string",
        Primitive::WString => "wstring",
        Primitive::Time => "time",
        Primitive::Duration => "duration",
    };
    let full = |name: &str| encode::normalised(name);
    let mut out = String::new();
    for (i, ty) in definitions.types.iter().enumerate() {
        if i > 0 {
            out.push_str(&"=".repeat(80));
            out.push_str(&format!("\nMSG: {}\n", full(&ty.name)));
        }
        for constant in &ty.constants {
            out.push_str(&format!(
                "{} {}={}\n",
                constant.ty, constant.name, constant.value
            ));
        }
        for field in &ty.fields {
            let base = match field.ty {
                FieldType::Primitive(p) => primitive(p).to_string(),
                FieldType::Message(index) => full(&definitions.types[index].name),
            };
            let repeat = match field.repeat {
                Repeat::Once => String::new(),
                Repeat::Fixed(n) => format!("[{n}]"),
                Repeat::Sequence => "[]".into(),
            };
            out.push_str(&format!("{base}{repeat} {}\n", field.name));
        }
    }
    out
}

/// Follows the connection graph on `client` once a panel asks for it, for as long as the
/// connection lasts (`crate::graph`).
async fn follow_graph(feed: Feed, client: Client) {
    match client {
        Client::Foxglove(client) => {
            feed.graph_asked().await;
            if !client.server_info().has(fws::Capability::ConnectionGraph) {
                feed.no_graph(
                    "This server does not give its connection graph (it does not offer `connectionGraph`)"
                        .into(),
                );
                return;
            }
            // The changes come with the rest of what the server sends (`Heard::Graph`).
            if let Err(error) = client.subscribe_connection_graph().await {
                feed.no_graph(format!(
                    "The server would not give its connection graph: {error}"
                ));
            }
        }
        Client::Rosbridge(client) => loop {
            feed.graph_asked().await;
            while feed.graph_wanted() {
                match graph::from_rosapi(&client).await {
                    Ok(found) => feed.set_graph(found),
                    Err(why) => feed.no_graph(why),
                }
                tokio::time::sleep(graph::ROSAPI_EVERY).await;
            }
        },
    }
}

async fn run(shared: Arc<Shared>) {
    let mut wait = FIRST_WAIT;
    loop {
        {
            let mut inner = lock(&shared.inner);
            inner.state = if inner.reached_before {
                State::Reconnecting
            } else {
                State::Connecting
            };
            inner.retry_ns = None;
        }
        let reached = tokio::time::timeout(CONNECT_TIMEOUT, connect(shared.protocol, &shared.url))
            .await
            .unwrap_or_else(|_| {
                Err(format!(
                    "could not connect: no answer within {} s",
                    CONNECT_TIMEOUT.as_secs()
                ))
            });
        match reached {
            Ok((client, events)) => {
                wait = FIRST_WAIT;
                shared.connected(&client);
                let why = shared.serve(&client, events).await;
                shared.lost(why);
            }
            Err(error) => shared.failed(error),
        }
        let wait_ns = i64::try_from(wait.as_nanos()).unwrap_or(i64::MAX);
        let retry_ns = now_ns().saturating_add(wait_ns);
        lock(&shared.inner).retry_ns = Some(retry_ns);
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(MOST_WAIT);
    }
}

impl Shared {
    fn wake(&self) {
        self.dirty.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    fn mono_ns(&self) -> i64 {
        i64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(i64::MAX)
    }

    fn connected(&self, client: &Client) {
        let now = now_ns();
        let mut inner = lock(&self.inner);
        let again = inner.reached_before;
        inner.reached_before = true;
        inner.state = State::Connected;
        inner.problem = None;
        inner.attempts = 0;
        inner.retry_ns = None;
        inner.since_ns = Some(now);
        inner.server = Some(client.summary());
        inner.client = Some(client.clone());
        inner.book.back(now);
        // What the last connection offered is offered again, under new ids; what this app
        // published there is published again when next asked.
        inner.topics.clear();
        inner.channels.clear();
        inner.subscribed.clear();
        for (_, publication) in inner.publishing.values_mut() {
            *publication = None;
        }
        drop(inner);
        self.feed.set_topics(Vec::new());
        self.feed.graph_connected();
        self.feed.set_assets(match client {
            Client::Foxglove(client) if client.server_info().has(fws::Capability::Assets) => {
                Some(client.clone())
            }
            _ => None,
        });
        if again {
            self.feed.restart(Why::Reconnected, None);
        }
        self.wake();
    }

    /// Reaching the server failed; the stretch without it, if it was lost, goes on.
    fn failed(&self, why: String) {
        let mut inner = lock(&self.inner);
        inner.problem = Some(why);
        inner.attempts = inner.attempts.saturating_add(1);
    }

    fn lost(&self, why: String) {
        let now = now_ns();
        let mut inner = lock(&self.inner);
        inner.state = State::Reconnecting;
        inner.since_ns = Some(now);
        inner.attempts = 0;
        inner.client = None;
        inner.book.lost(now, why.clone());
        inner.problem = Some(why);
        for entry in inner.topics.values_mut() {
            entry.rate.clear();
        }
    }

    async fn serve(self: &Arc<Self>, client: &Client, mut events: Events) -> String {
        let _checking = match client {
            Client::Foxglove(fox) => {
                let shared = Arc::clone(self);
                let fox = fox.clone();
                Some(AbortOnDrop(tokio::spawn(async move {
                    // What it could not do is in the problems already.
                    let _ = shared.check_bridge(&fox, false).await;
                })))
            }
            Client::Rosbridge(_) => None,
        };
        let _graph = AbortOnDrop(tokio::spawn(follow_graph(
            self.feed.clone(),
            client.clone(),
        )));
        let mut batch: Vec<Message> = Vec::new();
        loop {
            if self.dirty.swap(false, Ordering::AcqRel) {
                self.resubscribe(client).await;
            }
            tokio::select! {
                heard = events.recv() => {
                    let Some(heard) = heard else {
                        return "the connection ended".into();
                    };
                    let mut next = Some(heard);
                    let mut taken = 0;
                    while let Some(heard) = next.take() {
                        if let Heard::Closed(why) = heard {
                            self.feed.deliver(&batch);
                            return why.unwrap_or_else(|| "the connection ended".into());
                        }
                        self.take(heard, &mut batch);
                        taken += 1;
                        if taken < MOST_AT_ONCE {
                            next = events.try_recv();
                        }
                    }
                    self.feed.deliver(&batch);
                    batch.clear();
                }
                () = self.wake.notified() => {}
            }
        }
    }

    /// Says how many messages a ROS 2 foxglove_bridge keeps per topic. Asking stops
    /// the bridge sending to everyone for about a second, so a bridge is asked once and
    /// what it said is remembered by address and bridge nodes: shown at once on a later
    /// connection, and asked again only when `again` (the person asked).
    async fn check_bridge(&self, client: &fws::Client, again: bool) -> Result<(), LiveError> {
        let remembered = self.checks.recall(&self.url);
        if let Some(said) = &remembered {
            lock(&self.inner)
                .book
                .bridge_said(said.warning.clone(), said.checked_ns);
        }
        let services = qos::bridge_services(client).await;
        if services.is_empty() {
            // Not a ROS 2 foxglove_bridge, or no longer one: what it said is no longer so.
            lock(&self.inner).book.bridge_unknown();
            if remembered.is_some() {
                self.keep(None).await;
            }
            return Err(LiveError::NotOffered(
                "This server offers no foxglove_bridge `get_parameters` service to ask".into(),
            ));
        }
        let nodes = qos::nodes(&services);
        if !again && remembered.as_ref().is_some_and(|said| said.nodes == nodes) {
            return Ok(());
        }
        match qos::ask(client, &services, port_of(&self.url)).await {
            Ok(warning) => {
                let checked_ns = now_ns();
                lock(&self.inner)
                    .book
                    .bridge_said(warning.clone(), checked_ns);
                self.keep(Some(Checked {
                    url: self.url.clone(),
                    nodes,
                    warning,
                    checked_ns,
                }))
                .await;
                Ok(())
            }
            Err(why) => {
                // What was said before still stands when asking again fails.
                if !again || remembered.is_none() {
                    lock(&self.inner).book.bridge_unchecked(why.clone());
                }
                Err(LiveError::Source(format!(
                    "Could not ask the bridge: {why}"
                )))
            }
        }
    }

    /// Keeps what the bridge said, or forgets it for `None`, off the async threads.
    async fn keep(&self, checked: Option<Checked>) {
        let checks = Arc::clone(&self.checks);
        let url = self.url.clone();
        let kept = tokio::task::spawn_blocking(move || match checked {
            Some(checked) => checks.remember(checked),
            None => checks.forget(&url),
        })
        .await;
        match kept {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "what the bridge said is not kept"),
            Err(error) => tracing::warn!(%error, "what the bridge said is not kept"),
        }
    }

    fn take(&self, heard: Heard, batch: &mut Vec<Message>) {
        match heard {
            Heard::Message {
                channel,
                log_time,
                data,
            } => {
                let arrived = self.mono_ns();
                let mut inner = lock(&self.inner);
                let Some(name) = inner.channels.get(&channel).cloned() else {
                    return;
                };
                let Some(entry) = inner.topics.get_mut(&name) else {
                    return;
                };
                if entry.channel != Some(channel) {
                    return;
                }
                entry.messages += 1;
                entry.rate.push(arrived);
                batch.push(Message {
                    topic: Arc::clone(&entry.topic),
                    log_time,
                    received_ns: now_ns(),
                    data,
                });
            }
            Heard::Advertised {
                channels,
                unreadable,
            } => {
                let mut inner = lock(&self.inner);
                for offered in channels {
                    advertise(&mut inner, offered);
                }
                for (topic, reason) in unreadable {
                    inner
                        .topics
                        .entry(Arc::from(topic.as_str()))
                        .or_insert_with(|| {
                            Entry::of(Arc::new(Topic::unreadable(&topic, reason)), None)
                        });
                }
                let topics: Vec<Arc<Topic>> = inner
                    .topics
                    .values()
                    .map(|entry| Arc::clone(&entry.topic))
                    .collect();
                drop(inner);
                self.feed.set_topics(topics);
                self.wake();
            }
            Heard::Unadvertised(ids) => {
                let mut inner = lock(&self.inner);
                for id in ids {
                    inner.subscribed.remove(&id);
                    if let Some(name) = inner.channels.remove(&id) {
                        let gone = inner
                            .topics
                            .get(&name)
                            .is_some_and(|entry| entry.channel == Some(id));
                        if gone {
                            inner.topics.remove(&name);
                        }
                    }
                    for entry in inner.topics.values_mut() {
                        entry.duplicates.remove(&id);
                    }
                }
                let topics: Vec<Arc<Topic>> = inner
                    .topics
                    .values()
                    .map(|entry| Arc::clone(&entry.topic))
                    .collect();
                drop(inner);
                self.feed.set_topics(topics);
                self.wake();
            }
            Heard::Said { level, message, id } => {
                lock(&self.inner).book.said(level, message, id, now_ns());
            }
            Heard::Unsaid(ids) => lock(&self.inner).book.remove_statuses(&ids),
            Heard::HeldBack { from_ns, waited } => lock(&self.inner)
                .book
                .held_back(i64::try_from(from_ns).unwrap_or(i64::MAX), waited),
            Heard::NewSession => {
                // The server forgot our subscriptions, and will advertise its channels again.
                lock(&self.inner).subscribed.clear();
                self.wake();
            }
            Heard::Graph(update) => self.feed.apply_graph(&update),
            Heard::Closed(_) | Heard::Nothing => {}
        }
    }

    /// Subscribes to what panels want and nothing else.
    async fn resubscribe(&self, client: &Client) {
        let wanted = self.feed.wanted();
        let (subscribe, unsubscribe) = {
            let mut inner = lock(&self.inner);
            let desired: BTreeSet<u64> = inner
                .topics
                .values()
                .filter(|entry| entry.topic.readable() && wanted.contains(&*entry.topic.name))
                .filter_map(|entry| entry.channel)
                .collect();
            let subscribe: Vec<u64> = desired
                .iter()
                .filter(|id| !inner.subscribed.contains_key(id))
                .copied()
                .collect();
            let gone: Vec<u64> = inner
                .subscribed
                .keys()
                .filter(|id| !desired.contains(id))
                .copied()
                .collect();
            let mut unsubscribe = Vec::with_capacity(gone.len());
            for id in gone {
                if let Some(subscription) = inner.subscribed.remove(&id) {
                    unsubscribe.push(subscription);
                }
                if let Some(name) = inner.channels.get(&id).cloned()
                    && let Some(entry) = inner.topics.get_mut(&name)
                {
                    entry.rate.clear();
                }
            }
            (subscribe, unsubscribe)
        };
        if !unsubscribe.is_empty()
            && let Err(error) = client.unsubscribe(&unsubscribe).await
        {
            tracing::debug!(%error, "could not unsubscribe");
        }
        if !subscribe.is_empty() {
            let since = self.mono_ns();
            match client.subscribe(&subscribe).await {
                Ok(subscriptions) => {
                    let mut inner = lock(&self.inner);
                    for (channel, subscription) in subscribe.into_iter().zip(subscriptions) {
                        inner.subscribed.insert(channel, subscription);
                        if let Some(name) = inner.channels.get(&channel).cloned()
                            && let Some(entry) = inner.topics.get_mut(&name)
                        {
                            entry.rate.subscribed(since);
                        }
                    }
                }
                Err(error) => tracing::debug!(%error, "could not subscribe"),
            }
        }
    }
}

/// Takes in one channel the server offers.
fn advertise(inner: &mut Inner, offered: Offered) {
    let name = Arc::clone(&offered.topic.name);
    if let Some(existing) = inner.topics.get_mut(&name)
        && let Some(first) = existing.channel
        && first != offered.id
        && inner.channels.contains_key(&first)
    {
        existing.duplicates.insert(offered.id);
        return;
    }
    let mut entry = Entry::of(offered.topic, Some(offered.id));
    // The same channel described again keeps what it has received.
    if let Some(before) = inner.topics.remove(&name)
        && before.channel == Some(offered.id)
    {
        entry.rate = before.rate;
        entry.messages = before.messages;
    }
    inner.channels.insert(offered.id, Arc::clone(&name));
    inner.topics.insert(name, entry);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_url_should_add_the_scheme_and_the_protocols_port() {
        assert_eq!(
            Protocol::Foxglove.normalise("localhost").as_deref(),
            Ok("ws://localhost:8765")
        );
        assert_eq!(
            Protocol::Rosbridge.normalise("localhost").as_deref(),
            Ok("ws://localhost:9090")
        );
        assert_eq!(
            Protocol::Foxglove
                .normalise(" robot.local:9000 ")
                .as_deref(),
            Ok("ws://robot.local:9000")
        );
        assert_eq!(
            Protocol::Foxglove
                .normalise("WS://10.0.0.2:8765/")
                .as_deref(),
            Ok("ws://10.0.0.2:8765")
        );
    }

    #[test]
    fn normalise_url_should_keep_a_path_and_an_ipv6_address() {
        assert_eq!(
            normalise_url("ws://[::1]/bridge", 8765).as_deref(),
            Ok("ws://[::1]:8765/bridge")
        );
        assert_eq!(
            normalise_url("[::1]:9", 8765).as_deref(),
            Ok("ws://[::1]:9")
        );
    }

    #[test]
    fn normalise_url_should_refuse_what_it_cannot_reach_saying_why() {
        let refused = |text: &str| match normalise_url(text, 9090) {
            Err(LiveError::Address(why)) => why,
            other => panic!("{text}: {other:?}"),
        };

        assert!(refused("").contains("as ws://localhost:9090"));
        assert!(refused("wss://robot:8765").contains("not wss://"));
        assert!(refused("http://robot:8765").contains("not http://"));
        assert!(refused("ws://robot:99999").contains("not a port"));
        assert!(refused("ws://:8765").contains("names no computer"));
        assert!(refused("ws://[::1").contains("not an address"));
    }

    #[test]
    fn port_of_should_read_the_port_of_an_address() {
        assert_eq!(port_of("ws://localhost:18765"), Some(18765));
        assert_eq!(port_of("ws://[::1]:9/x"), Some(9));
        assert_eq!(port_of("ws://localhost"), None);
    }

    #[test]
    fn rosapi_value_should_quote_text_for_ros2s_yaml_and_leave_the_rest_json() {
        assert_eq!(rosapi_value(Some(&json!("a: b")), true), r#""'a: b'""#);
        assert_eq!(rosapi_value(Some(&json!("it's")), true), r#""'it''s'""#);
        assert_eq!(rosapi_value(Some(&json!("a: b")), false), r#""a: b""#);
        assert_eq!(rosapi_value(Some(&json!(2.5)), true), "2.5");
        assert_eq!(rosapi_value(Some(&json!([1, 2])), true), "[1,2]");
        assert_eq!(rosapi_value(None, true), "null");
    }

    #[test]
    fn definition_text_should_read_back_as_the_same_definitions() {
        let text = "geometry_msgs/Vector3 linear\ngeometry_msgs/Vector3 angular\n================================================================================\nMSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n";
        for ros1 in [true, false] {
            let definitions =
                Definitions::parse("geometry_msgs/Twist", text, ros1).expect("parses");

            let written = definition_text(&definitions, ros1);
            let again =
                Definitions::parse("geometry_msgs/Twist", &written, ros1).expect("parses again");

            assert_eq!(again, definitions, "{written}");
        }
    }
}
