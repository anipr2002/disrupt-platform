//! The client against a stand-in for rosbridge, for what real rosbridge cannot be made to
//! do on demand: answer late or not at all, list topics that change, refuse things in its
//! log, send a `status` or a broken frame, fall silent on `/rosout`, drop the connection.
//! Messages are built by hand in the forms rosbridge 2.7 sends (`tests/ros.rs` checks the
//! same paths against the real thing where it can).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ciborium_ll::{Encoder, Header};
use disrupt_rosbridge::{
    ClientError, Event, Level, Options, ProtocolError, Request, RosVersion, connect,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const LISTING: &str = "/rosapi/topics_and_raw_types";
const VERSION: &str = "/rosapi/get_ros_version";
const WAIT: Duration = Duration::from_secs(10);
/// rosbridge's clock when the stand-in first logs, in seconds; lines stamped before it are
/// history.
const T: u64 = 1_000;

const TIME_DEF: &str = "================================================================================\n\
MSG: builtin_interfaces/Time\nint32 sec\nuint32 nanosec\n";

fn log_definition() -> String {
    format!(
        "byte WARN=30\nbuiltin_interfaces/Time stamp\nuint8 level\nstring name\nstring msg\n\
         string file\nstring function\nuint32 line\n{TIME_DEF}"
    )
}

fn clock_definition() -> String {
    format!("builtin_interfaces/Time clock\n{TIME_DEF}")
}

/// A ROS 2 robot with rosbridge's log and two plain topics.
fn robot() -> Vec<(String, String, String)> {
    vec![
        (
            "/rosout".into(),
            "rcl_interfaces/msg/Log".into(),
            log_definition(),
        ),
        (
            "/a".into(),
            "std_msgs/msg/String".into(),
            "string data\n".into(),
        ),
        (
            "/b".into(),
            "std_msgs/msg/String".into(),
            "string data\n".into(),
        ),
    ]
}

fn listing(topics: &[(String, String, String)]) -> Json {
    json!({
        "topics": topics.iter().map(|t| t.0.clone()).collect::<Vec<_>>(),
        "types": topics.iter().map(|t| t.1.clone()).collect::<Vec<_>>(),
        "typedefs_full_text": topics.iter().map(|t| t.2.clone()).collect::<Vec<_>>(),
    })
}

/// CDR as ROS 2 writes it: the header, then each value aligned to its size from after it.
struct Cdr(Vec<u8>);

impl Cdr {
    fn new() -> Self {
        Cdr(vec![0x00, 0x01, 0x00, 0x00])
    }
    fn align(&mut self, to: usize) {
        while !(self.0.len() - 4).is_multiple_of(to) {
            self.0.push(0);
        }
    }
    fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }
    fn i32(mut self, value: i32) -> Self {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    fn u32(mut self, value: u32) -> Self {
        self.align(4);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    fn string(mut self, text: &str) -> Self {
        self.align(4);
        self.0
            .extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
        self.0.extend_from_slice(text.as_bytes());
        self.0.push(0);
        self
    }
}

/// An `rcl_interfaces/msg/Log` line, stamped `sec` seconds.
fn log_line(sec: u64, level: u8, name: &str, msg: &str) -> Vec<u8> {
    Cdr::new()
        .i32(sec as i32)
        .u32(0)
        .u8(level)
        .string(name)
        .string(msg)
        .string("protocol.py")
        .string("log")
        .u32(439)
        .0
}

/// `rosgraph_msgs/Log`, ROS 1's log line, as ROS 1 writes it: packed, strings after their
/// length.
fn ros1_log_line(sec: u32, level: u8, name: &str, msg: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let string = |bytes: &mut Vec<u8>, text: &str| {
        bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
    };
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&sec.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    string(&mut bytes, "");
    bytes.push(level);
    for text in [name, msg, "protocol.py", "log"] {
        string(&mut bytes, text);
    }
    bytes.extend_from_slice(&399u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes
}

/// A ROS 1 robot with rosbridge's log.
fn ros1_robot() -> Vec<(String, String, String)> {
    vec![
        (
            "/rosout".into(),
            "rosgraph_msgs/Log".into(),
            "byte ERROR=8\nHeader header\nbyte level\nstring name\nstring msg\nstring file\n\
             string function\nuint32 line\nstring[] topics\n\
             ================================================================================\n\
             MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n"
                .into(),
        ),
        (
            "/a".into(),
            "std_msgs/String".into(),
            "string data\n".into(),
        ),
    ]
}

fn clock(sec: i32, nanosec: u32) -> Vec<u8> {
    Cdr::new().i32(sec).u32(nanosec).0
}

/// A `cbor-raw` message, as rosbridge sends it.
fn raw(topic: &str, secs: u64, data: &[u8]) -> Frame {
    let mut out = Vec::new();
    {
        let mut cbor = Encoder::from(&mut out);
        cbor.push(Header::Map(Some(3))).unwrap();
        cbor.text("op", None).unwrap();
        cbor.text("publish", None).unwrap();
        cbor.text("topic", None).unwrap();
        cbor.text(topic, None).unwrap();
        cbor.text("msg", None).unwrap();
        cbor.push(Header::Map(Some(3))).unwrap();
        cbor.text("secs", None).unwrap();
        cbor.push(Header::Positive(secs)).unwrap();
        cbor.text("nsecs", None).unwrap();
        cbor.push(Header::Positive(0)).unwrap();
        cbor.text("bytes", None).unwrap();
        cbor.bytes(data, None).unwrap();
    }
    Frame::Binary(Bytes::from(out))
}

fn response(call: &Json, result: bool, values: Json) -> Frame {
    Frame::text(
        json!({"op": "service_response", "service": call["service"], "id": call["id"],
               "result": result, "values": values})
        .to_string(),
    )
}

enum Push {
    Frame(Frame),
    /// Drops the socket without a closing handshake.
    Drop,
}

#[derive(Clone)]
struct Script {
    /// The answer to the listing, or none at all.
    listing: Option<Json>,
    /// The answer to `get_ros_version`, or that it does not exist.
    version: Option<Json>,
    /// What comes on `/rosout` once the client subscribes, each after a pause in ms: by
    /// default rosbridge's line saying it subscribed the client, as it logs.
    greeting: Vec<(u64, Frame)>,
    /// Whether to finish the WebSocket handshake.
    handshake: bool,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            listing: Some(listing(&robot())),
            version: None,
            greeting: vec![(
                0,
                raw(
                    "/rosout",
                    T,
                    &log_line(
                        T,
                        20,
                        "rosbridge_websocket",
                        "[Client fake] Subscribed to /rosout",
                    ),
                ),
            )],
            handshake: true,
        }
    }
}

/// The stand-in: everything the client sends arrives on `sent`; frames sent on `push` go to
/// the client. It answers the listing and `get_ros_version` itself.
struct Fake {
    url: String,
    sent: mpsc::UnboundedReceiver<Json>,
    push: mpsc::UnboundedSender<Push>,
    listing: Arc<Mutex<Option<Json>>>,
}

async fn fake(script: Script) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let (sent_to, sent) = mpsc::unbounded_channel();
    let (push, mut pushed) = mpsc::unbounded_channel();
    let listing = Arc::new(Mutex::new(script.listing.clone()));
    let answers = Arc::clone(&listing);
    tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        if !script.handshake {
            // Holds the connection open and says nothing.
            tokio::time::sleep(Duration::from_secs(60)).await;
            drop(tcp);
            return;
        }
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        loop {
            tokio::select! {
                frame = ws.next() => {
                    let text = match frame {
                        Some(Ok(Frame::Text(text))) => text.to_string(),
                        Some(Ok(Frame::Close(_))) => {
                            let _ = sent_to.send(json!({"op": "<closed>"}));
                            return;
                        }
                        Some(Ok(_)) => continue,
                        Some(Err(_)) | None => {
                            let _ = sent_to.send(json!({"op": "<gone>"}));
                            return;
                        }
                    };
                    let op: Json = serde_json::from_str(&text).unwrap();
                    let _ = sent_to.send(op.clone());
                    let reply = if op["op"] == "call_service" && op["service"] == LISTING {
                        answers.lock().unwrap().clone().map(|values| response(&op, true, values))
                    } else if op["op"] == "call_service" && op["service"] == VERSION {
                        Some(match &script.version {
                            Some(values) => response(&op, true, values.clone()),
                            None => response(&op, false, json!("Service /rosapi/get_ros_version does not exist")),
                        })
                    } else if op["op"] == "subscribe" && op["topic"] == "/rosout" {
                        for (pause, frame) in &script.greeting {
                            tokio::time::sleep(Duration::from_millis(*pause)).await;
                            if ws.send(frame.clone()).await.is_err() {
                                return;
                            }
                        }
                        None
                    } else {
                        None
                    };
                    if let Some(reply) = reply
                        && ws.send(reply).await.is_err()
                    {
                        return;
                    }
                }
                push = pushed.recv() => match push {
                    Some(Push::Frame(frame)) => {
                        if ws.send(frame).await.is_err() {
                            return;
                        }
                    }
                    Some(Push::Drop) | None => return,
                }
            }
        }
    });
    Fake {
        url,
        sent,
        push,
        listing,
    }
}

impl Fake {
    fn send(&self, frame: Frame) {
        self.push.send(Push::Frame(frame)).unwrap();
    }

    fn send_json(&self, value: Json) {
        self.send(Frame::text(value.to_string()));
    }

    fn log(&self, sec: u64, level: u8, msg: &str) {
        self.send(raw(
            "/rosout",
            sec,
            &log_line(sec, level, "rosbridge_websocket", msg),
        ));
    }

    fn set_listing(&self, topics: &[(String, String, String)]) {
        *self.listing.lock().unwrap() = Some(listing(topics));
    }

    /// The id the client gave its subscription to `topic`.
    async fn subscribed(&mut self, topic: &str) -> String {
        loop {
            let sent = self.next("subscribe").await;
            if sent["topic"] == topic {
                return sent["id"].as_str().unwrap().to_string();
            }
        }
    }

    /// The next thing the client sent with this op, skipping listings.
    async fn next(&mut self, op: &str) -> Json {
        tokio::time::timeout(WAIT, async {
            loop {
                let sent = self.sent.recv().await.expect("the stand-in runs");
                if sent["op"] == op && sent["service"] != LISTING {
                    return sent;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("`{op}` within {WAIT:?}"))
    }
}

struct Connected {
    fake: Fake,
    client: disrupt_rosbridge::Client,
    events: mpsc::Receiver<Event>,
}

async fn connected(script: Script, options: Options) -> Connected {
    let fake = fake(script).await;
    let (client, events) = connect(&fake.url, options).await.expect("connects");
    Connected {
        fake,
        client,
        events,
    }
}

async fn robot_connected() -> Connected {
    connected(Script::default(), Options::default()).await
}

impl Connected {
    /// The next event `found` takes, skipping others.
    async fn until<T>(&mut self, what: &str, mut found: impl FnMut(Event) -> Option<T>) -> T {
        tokio::time::timeout(WAIT, async {
            loop {
                let event = self.events.recv().await.expect("events go on");
                if let Some(it) = found(event) {
                    return it;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what} within {WAIT:?}"))
    }

    /// The next event that is not about the topics listed, a message's first arrival, or a
    /// rosbridge line that was not news.
    async fn next_event(&mut self) -> Event {
        self.until("an event", |event| match event {
            Event::Advertised { .. } | Event::Unadvertised(_) | Event::Receiving { .. } => None,
            other => Some(other),
        })
        .await
    }

    fn channel(&self, topic: &str) -> u64 {
        self.client
            .channels()
            .iter()
            .find(|c| c.topic == topic)
            .unwrap_or_else(|| panic!("{topic} listed"))
            .id
    }

    /// Subscribes to `topic` and gives the subscription and the id rosbridge was given.
    async fn subscribe(&mut self, topic: &str) -> (u32, String) {
        let channel = self.channel(topic);
        let subscription = self.client.subscribe(&[channel]).await.unwrap()[0];
        let id = self.fake.subscribed(topic).await;
        (subscription, id)
    }

    /// Something that produces an event of its own, to show nothing came before it.
    async fn sentinel(&mut self) {
        self.fake
            .send_json(json!({"op": "publish", "topic": "/sentinel", "msg": {}}));
        let event = self.next_event().await;
        assert!(
            matches!(&event, Event::Problem(p) if p.contains("/sentinel")),
            "expected nothing before the sentinel, got {event:?}"
        );
    }
}

#[tokio::test]
async fn connect_should_fail_when_rosapi_does_not_list_in_time() {
    let fake = fake(Script {
        listing: None,
        ..Script::default()
    })
    .await;

    let error = connect(
        &fake.url,
        Options {
            hello_timeout: Duration::from_millis(300),
            ..Options::default()
        },
    )
    .await
    .expect_err("fails");

    assert!(matches!(error, ClientError::NoAnswer(_)), "{error}");
}

#[tokio::test]
async fn connect_should_fail_when_the_handshake_never_finishes() {
    let fake = fake(Script {
        handshake: false,
        ..Script::default()
    })
    .await;

    let error = connect(
        &fake.url,
        Options {
            hello_timeout: Duration::from_millis(300),
            ..Options::default()
        },
    )
    .await
    .expect_err("fails");

    assert!(matches!(error, ClientError::NoAnswer(_)), "{error}");
}

#[tokio::test]
async fn connect_should_ask_rosapi_for_the_version_when_no_log_type_is_listed() {
    let topics = vec![(
        "/a".into(),
        "std_msgs/msg/String".into(),
        "string data".into(),
    )];
    let mut fake = fake(Script {
        listing: Some(listing(&topics)),
        version: Some(json!({"version": 2, "distro": "jazzy"})),
        ..Script::default()
    })
    .await;

    let (client, _events) = connect(&fake.url, Options::default()).await.unwrap();

    let asked = fake.next("call_service").await;
    assert_eq!(asked["service"], VERSION);
    assert_eq!(client.ros_version(), RosVersion::Ros2);
    assert_eq!(client.channels()[0].encoding, "cdr");
}

#[tokio::test]
async fn connect_should_fail_when_the_ros_version_cannot_be_told() {
    let topics = vec![("/a".into(), "std_msgs/String".into(), "string data".into())];
    let mut fake = fake(Script {
        listing: Some(listing(&topics)),
        ..Script::default()
    })
    .await;

    let error = connect(&fake.url, Options::default())
        .await
        .expect_err("fails");

    assert!(matches!(error, ClientError::NoRosVersion), "{error}");
    // The connection it opened is closed again.
    assert_eq!(fake.next("<closed>").await["op"], "<closed>");
}

#[tokio::test]
async fn connect_should_fail_when_the_listing_cannot_be_read() {
    let fake = fake(Script {
        listing: Some(json!({"topics": ["/a"]})),
        ..Script::default()
    })
    .await;

    let error = connect(&fake.url, Options::default())
        .await
        .expect_err("fails");

    assert!(
        matches!(
            error,
            ClientError::Protocol(ProtocolError::Listing("types"))
        ),
        "{error}"
    );
}

#[tokio::test]
async fn connect_should_send_the_fragment_size_with_the_first_listing() {
    let mut fake = fake(Script::default()).await;

    let (_client, _events) = connect(
        &fake.url,
        Options {
            fragment_size: Some(1_000),
            ..Options::default()
        },
    )
    .await
    .unwrap();

    let first = tokio::time::timeout(WAIT, fake.sent.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first["service"], LISTING);
    assert_eq!(first["fragment_size"], 1_000);
}

#[tokio::test]
async fn connect_should_report_the_topics_listed_and_those_it_cannot_read() {
    let mut topics = robot();
    topics.push(("/nope".into(), String::new(), String::new()));
    let mut c = connected(
        Script {
            listing: Some(listing(&topics)),
            ..Script::default()
        },
        Options::default(),
    )
    .await;

    let (channels, unreadable) = c
        .until("the topics", |event| match event {
            Event::Advertised {
                channels,
                unreadable,
            } => Some((channels, unreadable)),
            _ => None,
        })
        .await;

    let names: Vec<_> = channels.iter().map(|c| c.topic.as_str()).collect();
    assert_eq!(names, ["/rosout", "/a", "/b"]);
    assert_eq!(unreadable.len(), 1);
    assert_eq!(unreadable[0].topic, "/nope");
    assert_eq!(unreadable[0].reason, "rosapi gave no type for it");
}

#[tokio::test]
async fn refresh_should_report_topics_that_came_went_and_changed() {
    let mut c = robot_connected().await;
    let a = c.channel("/a");
    let b = c.channel("/b");
    let mut topics = robot();
    topics.retain(|t| t.0 != "/a");
    topics[1].1 = "std_msgs/msg/Int32".into();
    topics[1].2 = "int32 data\n".into();
    topics.push((
        "/c".into(),
        "std_msgs/msg/String".into(),
        "string data\n".into(),
    ));
    c.fake.set_listing(&topics);

    c.client.refresh().await.unwrap();

    let gone = c
        .until("topics gone", |event| match event {
            Event::Unadvertised(gone) => Some(gone),
            _ => None,
        })
        .await;
    let came = c
        .until("topics came", |event| match event {
            Event::Advertised { channels, .. } => Some(channels),
            _ => None,
        })
        .await;
    assert_eq!(gone, [a, b]);
    let came: Vec<_> = came
        .iter()
        .map(|c| (c.topic.as_str(), c.schema.as_ref().unwrap().name.as_str()))
        .collect();
    assert_eq!(
        came,
        [("/b", "std_msgs/msg/Int32"), ("/c", "std_msgs/msg/String")]
    );
    assert_ne!(c.channel("/b"), b);
}

#[tokio::test]
async fn refresh_should_say_nothing_when_nothing_changed() {
    let mut c = robot_connected().await;

    c.client.refresh().await.unwrap();

    c.sentinel().await;
}

#[tokio::test]
async fn refresh_should_report_a_topic_that_cannot_be_read_once() {
    let mut c = robot_connected().await;
    let mut topics = robot();
    topics.push(("/custom".into(), "mine/msg/Custom".into(), String::new()));
    c.fake.set_listing(&topics);

    c.client.refresh().await.unwrap();
    c.client.refresh().await.unwrap();

    let unreadable = c
        .until("the unreadable topic", |event| match event {
            Event::Advertised { unreadable, .. } if !unreadable.is_empty() => Some(unreadable),
            _ => None,
        })
        .await;
    assert_eq!(unreadable[0].topic, "/custom");
    c.sentinel().await;
}

#[tokio::test]
async fn refresh_should_take_a_topic_that_became_unreadable_away() {
    let mut c = robot_connected().await;
    let a = c.channel("/a");
    let mut topics = robot();
    topics[1].2 = String::new();
    c.fake.set_listing(&topics);

    c.client.refresh().await.unwrap();

    let gone = c
        .until("the topic gone", |event| match event {
            Event::Unadvertised(gone) => Some(gone),
            _ => None,
        })
        .await;
    assert_eq!(gone, [a]);
}

#[tokio::test]
async fn refresh_should_happen_by_itself() {
    let mut c = connected(
        Script::default(),
        Options {
            refresh_every: Duration::from_millis(50),
            ..Options::default()
        },
    )
    .await;
    let mut topics = robot();
    topics.push((
        "/c".into(),
        "std_msgs/msg/String".into(),
        "string data\n".into(),
    ));

    c.fake.set_listing(&topics);

    let came = c
        .until("the new topic", |event| match event {
            Event::Advertised { channels, .. } if channels.iter().any(|c| c.topic == "/c") => {
                Some(channels)
            }
            _ => None,
        })
        .await;
    assert_eq!(came.len(), 1);
}

#[tokio::test]
async fn refresh_that_fails_should_be_said_once() {
    let mut c = connected(
        Script::default(),
        Options {
            refresh_every: Duration::from_millis(50),
            ..Options::default()
        },
    )
    .await;

    *c.fake.listing.lock().unwrap() = Some(json!({"broken": true}));

    let problem = c.next_event().await;
    assert!(
        matches!(&problem, Event::Problem(p) if p.starts_with("could not list the topics again")),
        "{problem:?}"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    c.sentinel().await;
}

#[tokio::test]
async fn subscribe_should_ask_for_cbor_raw_with_the_listed_type() {
    let mut c = robot_connected().await;
    let channel = c.channel("/a");

    c.client.subscribe(&[channel]).await.unwrap();

    let sent = loop {
        let sent = c.fake.next("subscribe").await;
        if sent["topic"] == "/a" {
            break sent;
        }
    };
    assert_eq!(sent["type"], "std_msgs/msg/String");
    assert_eq!(sent["compression"], "cbor-raw");
}

#[tokio::test]
async fn subscribe_should_refuse_a_topic_not_listed() {
    let c = robot_connected().await;

    let error = c.client.subscribe(&[999]).await.expect_err("refused");

    assert!(matches!(error, ClientError::UnknownChannel(999)), "{error}");
}

#[tokio::test]
async fn messages_should_arrive_once_for_each_subscription_to_their_topic() {
    let mut c = robot_connected().await;
    let (first, _) = c.subscribe("/a").await;
    let (second, _) = c.subscribe("/a").await;

    c.fake.send(raw("/a", 5, b"ros bytes"));

    let mut got = Vec::new();
    while got.len() < 2 {
        if let Event::Message(m) = c.next_event().await {
            assert_eq!(&m.data[..], b"ros bytes");
            assert_eq!(m.log_time, 5_000_000_000);
            assert_eq!(m.channel.topic, "/a");
            got.push(m.subscription);
        }
    }
    got.sort_unstable();
    assert_eq!(got, [first, second]);
    let stats = c.client.stats();
    assert_eq!((stats.messages, stats.message_bytes), (2, 18));
    assert_eq!(stats.after_unsubscribe, 0);
}

#[tokio::test]
async fn first_message_of_a_subscription_should_be_announced_once() {
    let mut c = robot_connected().await;
    let (subscription, _) = c.subscribe("/a").await;

    c.fake.send(raw("/a", 1, b"one"));
    c.fake.send(raw("/a", 2, b"two"));

    let mut seen = Vec::new();
    while seen.len() < 3 {
        match c.events.recv().await.unwrap() {
            Event::Receiving {
                subscription: s, ..
            } => {
                assert_eq!(s, subscription);
                seen.push("receiving");
            }
            Event::Message(_) => seen.push("message"),
            _ => {}
        }
    }
    assert_eq!(seen, ["receiving", "message", "message"]);
}

#[tokio::test]
async fn unsubscribe_should_send_the_subscriptions_id_and_drop_later_messages() {
    let mut c = robot_connected().await;
    let (subscription, id) = c.subscribe("/a").await;

    c.client.unsubscribe(&[subscription]).await.unwrap();
    c.fake.send(raw("/a", 1, b"late"));

    let sent = c.fake.next("unsubscribe").await;
    assert_eq!(
        (sent["id"].as_str(), sent["topic"].as_str()),
        (Some(id.as_str()), Some("/a"))
    );
    c.sentinel().await;
    assert_eq!(c.client.stats().after_unsubscribe, 1);
}

#[tokio::test]
async fn a_topic_that_changed_type_should_carry_its_new_description_to_subscriptions() {
    let mut c = robot_connected().await;
    let (subscription, _) = c.subscribe("/a").await;
    let mut topics = robot();
    topics[1].1 = "std_msgs/msg/Int32".into();
    topics[1].2 = "int32 data\n".into();
    c.fake.set_listing(&topics);
    c.client.refresh().await.unwrap();

    c.fake.send(raw("/a", 1, b"1234"));

    let message = c
        .until("the message", |event| match event {
            Event::Message(m) if m.subscription == subscription => Some(m),
            _ => None,
        })
        .await;
    assert_eq!(
        message.channel.schema.as_ref().unwrap().name,
        "std_msgs/msg/Int32"
    );
}

#[tokio::test]
async fn a_subscription_rosbridge_refused_in_its_log_should_end() {
    let mut c = robot_connected().await;
    let (subscription, id) = c.subscribe("/a").await;

    c.fake.log(
        T + 1,
        40,
        &format!("[Client fake] [id: {id}] subscribe: Unable to import mine.msg"),
    );

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Subscribe(s), reason }
            if *s == subscription && reason == "subscribe: Unable to import mine.msg"),
        "{event:?}"
    );
    c.fake.send(raw("/a", 1, b"after"));
    c.sentinel().await;
}

#[tokio::test]
async fn an_advertisement_rosbridge_refused_should_end_the_publication() {
    let mut c = robot_connected().await;
    let publication = c.client.advertise("/out", "mine/msg/Nope").await.unwrap();
    let id = c.fake.next("advertise").await["id"].clone();

    c.fake.log(
        T + 1,
        40,
        &format!(
            "[Client fake] [id: {}] advertise: Unable to import mine.msg",
            id.as_str().unwrap()
        ),
    );

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Advertise(p), .. } if *p == publication),
        "{event:?}"
    );
    let error = c
        .client
        .publish(publication, &json!({}))
        .await
        .expect_err("gone");
    assert!(matches!(error, ClientError::UnknownPublication(p) if p == publication));
}

#[tokio::test]
async fn a_message_rosbridge_refused_should_leave_the_publication() {
    let mut c = robot_connected().await;
    let publication = c
        .client
        .advertise("/out", "std_msgs/msg/String")
        .await
        .unwrap();
    c.client
        .publish(publication, &json!({"data": 5}))
        .await
        .unwrap();
    let sent = c.fake.next("publish").await;
    assert_eq!(sent["msg"], json!({"data": 5}));
    assert_eq!(sent["topic"], "/out");

    c.fake.log(
        T + 1,
        40,
        &format!(
            "[Client fake] [id: {}] publish: requires a string",
            sent["id"].as_str().unwrap()
        ),
    );

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Publish(p), .. } if *p == publication),
        "{event:?}"
    );
    c.client
        .publish(publication, &json!({"data": "ok"}))
        .await
        .unwrap();
}

#[tokio::test]
async fn another_refusal_about_a_publication_should_name_its_op() {
    let mut c = robot_connected().await;
    let publication = c
        .client
        .advertise("/out", "std_msgs/msg/String")
        .await
        .unwrap();
    let id = c.fake.next("advertise").await["id"]
        .as_str()
        .unwrap()
        .to_string();
    c.client.unadvertise(publication).await.unwrap();
    assert_eq!(c.fake.next("unadvertise").await["id"], id.as_str());

    c.fake.log(
        T + 1,
        40,
        &format!("[Client fake] [id: {id}] unadvertise: not advertised"),
    );

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Other(op), .. } if op == "unadvertise"),
        "{event:?}"
    );
}

#[tokio::test]
async fn publications_should_be_refused_once_unadvertised() {
    let c = robot_connected().await;
    let publication = c
        .client
        .advertise("/out", "std_msgs/msg/String")
        .await
        .unwrap();
    c.client.unadvertise(publication).await.unwrap();

    let publish = c.client.publish(publication, &json!({})).await;
    let again = c.client.unadvertise(publication).await;

    assert!(matches!(publish, Err(ClientError::UnknownPublication(_))));
    assert!(matches!(again, Err(ClientError::UnknownPublication(_))));
}

#[tokio::test]
async fn a_refused_call_should_fail_with_rosbridges_reason_and_not_be_reported_twice() {
    let mut c = robot_connected().await;
    let client = c.client.clone();
    let call = tokio::spawn(async move { client.call_service("/s", &json!({"data": "x"})).await });
    let sent = c.fake.next("call_service").await;

    c.fake.log(
        T + 1,
        40,
        &format!(
            "[Client fake] [id: {}] call_service FieldTypeMismatch",
            sent["id"].as_str().unwrap()
        ),
    );
    c.fake
        .send(response(&sent, false, json!("requires a boolean")));

    let error = call.await.unwrap().expect_err("refused");
    assert!(
        matches!(&error, ClientError::ServiceFailed(why) if why == "requires a boolean"),
        "{error}"
    );
    c.sentinel().await;
}

#[tokio::test]
async fn a_failed_call_without_text_should_say_what_came() {
    let mut c = robot_connected().await;
    let client = c.client.clone();
    let call = tokio::spawn(async move { client.call_service("/s", &json!({})).await });
    let sent = c.fake.next("call_service").await;

    c.fake.send(response(&sent, false, json!({"code": 3})));

    let error = call.await.unwrap().expect_err("refused");
    assert!(
        matches!(&error, ClientError::ServiceFailed(why) if why == r#"{"code":3}"#),
        "{error}"
    );
}

#[tokio::test]
async fn an_answer_in_fragments_should_be_put_back_together_even_in_binary_frames() {
    let mut c = robot_connected().await;
    let client = c.client.clone();
    let call = tokio::spawn(async move { client.call_service("/s", &json!({})).await });
    let sent = c.fake.next("call_service").await;
    let whole = json!({"op": "service_response", "service": "/s", "id": sent["id"], "result": true,
                       "values": {"answer": "x".repeat(100)}})
    .to_string();
    let parts: Vec<&str> = whole
        .as_bytes()
        .chunks(30)
        .map(|chunk| std::str::from_utf8(chunk).unwrap())
        .collect();

    for (num, data) in parts.iter().enumerate() {
        let fragment = json!({"op": "fragment", "id": sent["id"], "data": data, "num": num, "total": parts.len()})
            .to_string();
        c.fake.send(Frame::Binary(Bytes::from(fragment)));
    }

    let answer = call.await.unwrap().unwrap();
    assert_eq!(answer["answer"].as_str().unwrap().len(), 100);
}

#[tokio::test]
async fn rosbridges_warnings_about_itself_should_be_reported_but_not_its_history() {
    let mut c = robot_connected().await;

    // From before this client joined, kept by ROS 2 for late subscribers.
    c.fake
        .log(T - 5, 40, "Exception calling subscribe callback: before");
    // Not a warning.
    c.fake.log(T + 1, 20, "Client connected. 2 clients total.");
    // Another client's trouble.
    c.fake
        .log(T + 1, 40, "[Client other] [id: theirs] subscribe: no");
    c.fake
        .log(T + 1, 40, "[Client other] Unable to serialize message");
    // Another node.
    c.fake.send(raw(
        "/rosout",
        T + 1,
        &log_line(T + 1, 40, "fixture", "rosbridge is here"),
    ));
    c.fake
        .log(T + 1, 30, "Write queue full, dropping outgoing message");

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::BridgeLog { level: Level::Warning, text } if text == "Write queue full, dropping outgoing message"),
        "{event:?}"
    );
    assert!(c.client.stats().log_lines >= 7);
}

#[tokio::test]
async fn lines_rosbridge_writes_about_this_client_should_be_reported_once_its_id_is_known() {
    let mut c = robot_connected().await;
    let (_, id) = c.subscribe("/a").await;
    c.fake
        .log(T + 1, 40, "[Client me] Unable to serialize message 'b...'");
    c.fake
        .log(T + 1, 40, &format!("[Client me] [id: {id}] subscribe: no"));
    c.until("the refusal", |event| {
        matches!(event, Event::Refused { .. }).then_some(())
    })
    .await;

    c.fake
        .log(T + 2, 40, "[Client me] Unable to serialize message 'b...'");

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::BridgeLog { level: Level::Error, text } if text.starts_with("Unable to serialize")),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_line_of_the_log_that_cannot_be_read_should_be_a_problem() {
    let mut c = robot_connected().await;

    c.fake.send(raw("/rosout", T + 1, b"\x00\x01\x00\x00short"));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Problem(p) if p.contains("log on /rosout")),
        "{event:?}"
    );
    assert_eq!(c.client.stats().unreadable, 1);
}

#[tokio::test]
async fn silence_on_rosout_should_be_said_once() {
    let started = std::time::Instant::now();
    let mut c = connected(
        Script {
            greeting: Vec::new(),
            ..Script::default()
        },
        Options {
            refresh_every: Duration::from_millis(100),
            ..Options::default()
        },
    )
    .await;

    let event = c.next_event().await;

    assert!(
        matches!(&event, Event::Problem(p) if p.starts_with("nothing has come on /rosout")),
        "{event:?}"
    );
    // Not before five seconds of silence since subscribing, which connecting began.
    assert!(
        started.elapsed() >= Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    c.sentinel().await;
}

#[tokio::test]
async fn the_log_should_be_live_only_once_rosbridge_is_heard_on_it() {
    let c = connected(
        Script {
            greeting: Vec::new(),
            ..Script::default()
        },
        Options::default(),
    )
    .await;
    assert!(c.client.watching_log());
    assert!(!c.client.log_live());

    c.fake.log(T, 20, "[Client fake] Subscribed to /rosout");

    tokio::time::timeout(WAIT, async {
        while !c.client.log_live() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("live once rosbridge's line came");
}

#[tokio::test]
async fn a_refused_watch_on_the_log_should_be_a_problem() {
    let mut c = robot_connected().await;
    let id = c.fake.subscribed("/rosout").await;
    assert!(c.client.watching_log());

    c.fake
        .send_json(json!({"op": "status", "level": "error", "id": id, "msg": "no /rosout here"}));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Problem(p) if p.contains("no /rosout here")),
        "{event:?}"
    );
    assert!(!c.client.watching_log());
}

#[tokio::test]
async fn a_log_whose_definition_cannot_be_read_should_be_a_problem() {
    let mut topics = robot();
    topics[0].2 = "string[ name\n".into();
    let mut c = connected(
        Script {
            listing: Some(listing(&topics)),
            ..Script::default()
        },
        Options::default(),
    )
    .await;

    let event = c.next_event().await;

    assert!(
        matches!(&event, Event::Problem(p) if p.starts_with("rosbridge's log on /rosout cannot be read")),
        "{event:?}"
    );
    assert!(!c.client.watching_log());
}

#[tokio::test]
async fn the_log_should_not_be_watched_when_not_asked() {
    let mut c = connected(
        Script::default(),
        Options {
            watch_log: false,
            ..Options::default()
        },
    )
    .await;
    let channel = c.channel("/a");
    c.client.subscribe(&[channel]).await.unwrap();

    let sent = c.fake.next("subscribe").await;

    assert_eq!(sent["topic"], "/a");
    assert!(!c.client.watching_log());
}

fn with_clock(definition: String) -> Script {
    let mut topics = robot();
    topics.push((
        "/clock".into(),
        "rosgraph_msgs/msg/Clock".into(),
        definition,
    ));
    Script {
        listing: Some(listing(&topics)),
        ..Script::default()
    }
}

#[tokio::test]
async fn time_should_come_from_the_clock_topic() {
    let mut c = connected(with_clock(clock_definition()), Options::default()).await;
    c.fake.subscribed("/clock").await;

    c.fake.send(raw("/clock", 1, &clock(42, 7)));

    let event = c.next_event().await;
    assert!(matches!(event, Event::Time(42_000_000_007)), "{event:?}");
    assert_eq!(c.client.time(), Some(42_000_000_007));
}

#[tokio::test]
async fn a_clock_that_cannot_be_read_should_be_a_problem() {
    let mut c = connected(with_clock(clock_definition()), Options::default()).await;
    c.fake.subscribed("/clock").await;

    c.fake.send(raw("/clock", 1, b"\x00\x01\x00\x00"));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Problem(p) if p.contains("/clock")),
        "{event:?}"
    );
    assert_eq!(c.client.time(), None);
    assert_eq!(c.client.stats().unreadable, 1);
}

#[tokio::test]
async fn a_clock_whose_definition_cannot_be_read_should_be_a_problem() {
    let mut c = connected(
        with_clock("builtin_interfaces/Time[ clock\n".into()),
        Options::default(),
    )
    .await;

    let event = c.next_event().await;

    assert!(
        matches!(&event, Event::Problem(p) if p.starts_with("the time on /clock cannot be read")),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_refused_clock_should_be_a_problem() {
    let mut c = connected(with_clock(clock_definition()), Options::default()).await;
    let id = c.fake.subscribed("/clock").await;

    c.fake
        .send_json(json!({"op": "status", "level": "error", "id": id, "msg": "no clock"}));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Problem(p) if p.contains("no clock")),
        "{event:?}"
    );
}

#[tokio::test]
async fn the_clock_should_not_be_taken_when_not_asked() {
    let mut c = connected(
        with_clock(clock_definition()),
        Options {
            clock_topic: None,
            ..Options::default()
        },
    )
    .await;

    c.fake.send(raw("/clock", 1, &clock(42, 7)));

    c.sentinel().await;
    assert_eq!(c.client.stats().after_unsubscribe, 1);
}

#[tokio::test]
async fn a_status_naming_a_request_should_be_its_refusal() {
    let mut c = robot_connected().await;
    let (subscription, id) = c.subscribe("/a").await;

    c.fake
        .send_json(json!({"op": "status", "level": "error", "id": id, "msg": "no"}));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Subscribe(s), reason } if *s == subscription && reason == "no"),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_status_naming_nothing_of_ours_should_be_passed_on() {
    let mut c = robot_connected().await;

    c.fake
        .send_json(json!({"op": "status", "level": "warning", "msg": "careful"}));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::BridgeLog { level: Level::Warning, text } if text == "careful"),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_message_sent_as_json_should_be_a_problem() {
    let mut c = robot_connected().await;

    c.fake
        .send_json(json!({"op": "publish", "topic": "/a", "msg": {"data": "hi"}}));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Problem(p) if p.contains("/a came as JSON")),
        "{event:?}"
    );
    assert_eq!(c.client.stats().unreadable, 1);
}

#[tokio::test]
async fn a_frame_that_cannot_be_read_should_be_a_problem_and_the_connection_go_on() {
    let mut c = robot_connected().await;

    c.fake.send(Frame::text("not json"));
    c.fake.send(Frame::Binary(Bytes::from_static(&[0x01])));

    for _ in 0..2 {
        let event = c.next_event().await;
        assert!(matches!(event, Event::Problem(_)), "{event:?}");
    }
    c.sentinel().await;
    let stats = c.client.stats();
    assert_eq!(stats.unreadable, 3);
    assert!(stats.frames >= 4, "{stats:?}");
}

#[tokio::test]
async fn an_op_this_client_does_not_take_should_be_skipped() {
    let mut c = robot_connected().await;

    c.fake
        .send_json(json!({"op": "call_service", "service": "/advertised_by_a_client"}));

    c.sentinel().await;
}

#[tokio::test]
async fn a_dropped_connection_should_close_and_fail_what_waits() {
    let mut c = robot_connected().await;
    assert!(!c.client.is_closed());
    let client = c.client.clone();
    let call = tokio::spawn(async move { client.call_service("/s", &json!({})).await });
    c.fake.next("call_service").await;

    c.fake.push.send(Push::Drop).unwrap();

    let closed = c
        .until("the end", |event| match event {
            Event::Closed(why) => Some(why),
            _ => None,
        })
        .await;
    assert!(closed.is_some());
    assert!(matches!(
        call.await.unwrap(),
        Err(ClientError::Closed(Some(_)))
    ));
    assert!(c.client.is_closed());
    let channel = c.channel("/a");
    assert!(matches!(
        c.client.subscribe(&[channel]).await,
        Err(ClientError::Closed(_))
    ));
    assert!(matches!(
        c.client.unsubscribe(&[1]).await,
        Err(ClientError::Closed(_))
    ));
    assert!(matches!(
        c.client.advertise("/x", "t").await,
        Err(ClientError::Closed(_))
    ));
    assert!(matches!(
        c.client.call_service("/s", &json!({})).await,
        Err(ClientError::Closed(_))
    ));
}

#[tokio::test]
async fn rosbridge_closing_should_say_why() {
    let mut c = robot_connected().await;

    c.fake.send(Frame::Close(Some(CloseFrame {
        code: CloseCode::Away,
        reason: "shutting down".into(),
    })));

    let closed = c
        .until("the end", |event| match event {
            Event::Closed(why) => Some(why),
            _ => None,
        })
        .await;
    assert_eq!(closed.as_deref(), Some("shutting down"));
}

#[tokio::test]
async fn close_should_end_the_connection() {
    let mut c = robot_connected().await;

    c.client.close().await;

    assert_eq!(c.fake.next("<closed>").await["op"], "<closed>");
    let closed = c
        .until("the end", |event| match event {
            Event::Closed(why) => Some(why),
            _ => None,
        })
        .await;
    assert!(closed.is_some());
}

#[tokio::test]
async fn a_reader_that_falls_behind_should_be_told_when_and_for_how_long() {
    let mut c = connected(
        Script::default(),
        Options {
            event_capacity: 2,
            ..Options::default()
        },
    )
    .await;
    // Read what connecting said, so the queue starts empty.
    while c.events.try_recv().is_ok() {}
    let (subscription, _) = c.subscribe("/a").await;

    for n in 0..20u64 {
        c.fake.send(raw("/a", n, b"x"));
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    let mut messages = 0;
    let mut held = Vec::new();
    while messages < 20 {
        match c.events.recv().await.unwrap() {
            Event::Message(m) if m.subscription == subscription => messages += 1,
            Event::HeldBack { waited, from_ns } => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos() as u64;
                assert!(
                    now - from_ns < 60_000_000_000,
                    "{from_ns} is not this minute"
                );
                held.push(waited);
            }
            _ => {}
        }
    }
    assert!(
        held.iter()
            .any(|waited| *waited >= Duration::from_millis(100)),
        "{held:?}"
    );
    let stats = c.client.stats();
    assert!(
        stats.held_back >= 1 && stats.longest_hold >= Duration::from_millis(100),
        "{stats:?}"
    );
}

#[tokio::test]
async fn connect_should_fail_when_nothing_answers() {
    // A port nothing listens on.
    let error = connect("ws://127.0.0.1:9", Options::default())
        .await
        .expect_err("fails");

    assert!(matches!(error, ClientError::Connect(_)), "{error}");
}

#[tokio::test]
async fn rosbridge_closing_without_a_reason_should_say_it_closed() {
    let mut c = robot_connected().await;

    c.fake.send(Frame::Close(None));

    let closed = c
        .until("the end", |event| match event {
            Event::Closed(why) => Some(why),
            _ => None,
        })
        .await;
    assert_eq!(closed.as_deref(), Some("rosbridge closed the connection"));
}

#[tokio::test]
async fn a_ping_should_be_passed_over() {
    let mut c = robot_connected().await;

    c.fake
        .send(Frame::Ping(Bytes::from_static(b"are you there")));

    c.sentinel().await;
}

#[tokio::test]
async fn an_answer_to_no_call_of_ours_should_be_passed_over() {
    let mut c = robot_connected().await;

    c.fake.send(response(
        &json!({"service": "/s", "id": "someone else's"}),
        true,
        json!({}),
    ));

    c.sentinel().await;
}

#[tokio::test]
async fn a_line_of_the_log_without_a_name_or_text_should_be_passed_over() {
    let mut topics = robot();
    topics[0].2 = "int32 x\n".into();
    let mut c = connected(
        Script {
            listing: Some(listing(&topics)),
            greeting: Vec::new(),
            ..Script::default()
        },
        Options::default(),
    )
    .await;

    c.fake.send(raw("/rosout", T, &Cdr::new().i32(1).0));

    c.sentinel().await;
    assert_eq!(c.client.stats().log_lines, 1);
}

#[tokio::test]
async fn a_refusal_naming_no_client_should_still_be_taken() {
    let mut c = robot_connected().await;
    let (subscription, id) = c.subscribe("/a").await;

    c.fake.log(T + 1, 40, &format!("[id: {id}] subscribe: no"));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Subscribe(s), .. } if *s == subscription),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_refusal_of_a_subscription_already_ended_should_still_be_reported() {
    let mut c = robot_connected().await;
    let (subscription, id) = c.subscribe("/a").await;
    c.client.unsubscribe(&[subscription]).await.unwrap();

    c.fake.log(
        T + 1,
        40,
        &format!("[Client fake] [id: {id}] unsubscribe: no"),
    );

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Subscribe(s), .. } if *s == subscription),
        "{event:?}"
    );
}

#[tokio::test]
async fn a_clock_without_a_time_in_it_should_be_passed_over() {
    let mut c = connected(with_clock("int32 x\n".into()), Options::default()).await;
    c.fake.subscribed("/clock").await;

    c.fake.send(raw("/clock", 1, &Cdr::new().i32(5).0));

    c.sentinel().await;
    assert_eq!(c.client.time(), None);
}

#[tokio::test]
async fn requests_after_close_should_fail_as_closed() {
    let c = robot_connected().await;

    c.client.close().await;

    let refused = tokio::time::timeout(WAIT, async {
        loop {
            match c.client.advertise("/x", "std_msgs/msg/String").await {
                Err(error) => return error,
                Ok(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    })
    .await
    .expect("refused once closed");
    assert!(matches!(refused, ClientError::Closed(_)), "{refused}");
}

#[tokio::test]
async fn nothing_should_follow_the_end_of_a_connection() {
    let mut c = connected(
        Script::default(),
        Options {
            refresh_every: Duration::from_millis(20),
            ..Options::default()
        },
    )
    .await;

    c.fake.push.send(Push::Drop).unwrap();
    c.until("the end", |event| {
        matches!(event, Event::Closed(_)).then_some(())
    })
    .await;

    let after = tokio::time::timeout(Duration::from_millis(300), c.events.recv()).await;
    assert!(after.is_err(), "{after:?} came after the end");
}

#[tokio::test]
async fn connect_should_go_on_once_any_line_of_the_log_comes_on_ros2() {
    // On ROS 2 the first line, whoever wrote it, shows rosbridge has joined this client to
    // /rosout.
    let started = std::time::Instant::now();
    let c = connected(
        Script {
            greeting: vec![(0, raw("/rosout", T, &log_line(T, 20, "fixture", "hello")))],
            ..Script::default()
        },
        Options::default(),
    )
    .await;

    assert!(c.client.watching_log());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn connect_should_wait_for_a_line_from_rosbridge_on_ros1() {
    // On ROS 1 rosbridge's own last line is latched and comes once the link to it is up;
    // another node's may come first.
    let started = std::time::Instant::now();
    let c = connected(
        Script {
            listing: Some(listing(&ros1_robot())),
            greeting: vec![
                (
                    0,
                    raw(
                        "/rosout",
                        T,
                        &ros1_log_line(T as u32, 2, "/fixture", "hello"),
                    ),
                ),
                (
                    1_000,
                    raw(
                        "/rosout",
                        T,
                        &ros1_log_line(
                            T as u32,
                            2,
                            "/rosbridge_websocket",
                            "[Client 1] Subscribed to /rosout",
                        ),
                    ),
                ),
            ],
            ..Script::default()
        },
        Options::default(),
    )
    .await;

    assert_eq!(c.client.ros_version(), RosVersion::Ros1);
    let took = started.elapsed();
    assert!(
        took >= Duration::from_secs(1) && took < Duration::from_secs(3),
        "{took:?}"
    );
}

#[tokio::test]
async fn a_ros1_refusal_should_be_read_from_its_log() {
    let mut c = connected(
        Script {
            listing: Some(listing(&ros1_robot())),
            greeting: vec![(
                0,
                raw(
                    "/rosout",
                    T,
                    &ros1_log_line(
                        T as u32,
                        2,
                        "/rosbridge_websocket",
                        "[Client 1] Subscribed to /rosout",
                    ),
                ),
            )],
            ..Script::default()
        },
        Options::default(),
    )
    .await;
    let (subscription, id) = c.subscribe("/a").await;

    c.fake.send(raw(
        "/rosout",
        T + 1,
        &ros1_log_line(
            T as u32 + 1,
            8,
            "/rosbridge_websocket",
            &format!("[Client 1] [id: {id}] subscribe: no"),
        ),
    ));

    let event = c.next_event().await;
    assert!(
        matches!(&event, Event::Refused { request: Request::Subscribe(s), .. } if *s == subscription),
        "{event:?}"
    );
}
