//! A live source against a real server: Foxglove's own SDK, which foxglove_bridge builds
//! on. Each test runs its own server on a free port, with a context of its own, and an
//! engine of its own to plot into. Panels are reached as the UI reaches them: by wanting
//! topics and asking processors through a [`Viewer`].

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_live::processor::Answer;
use disrupt_live::{
    Level, LiveError, Parameter, ProblemKind as Kind, Protocol, Sources, State, Viewer,
};
use foxglove::websocket::service::{Service, ServiceSchema};
use foxglove::websocket::{
    AnyClient, Capability as Offers, ChannelView, Client as ServerSide, ClientChannel,
    GetParametersResponder, ParameterHandler, ServerListener, SetParametersResponder, Status,
};
use foxglove::{Context, PartialMetadata, RawChannel, WebSocketServer, WebSocketServerHandle};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// geometry_msgs/PoseStamped as foxglove_bridge on ROS 2 describes it.
const POSE: &str = "\
std_msgs/Header header
geometry_msgs/Pose pose
================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
================================================================================
MSG: geometry_msgs/Pose
geometry_msgs/Point position
geometry_msgs/Quaternion orientation
================================================================================
MSG: geometry_msgs/Point
float64 x
float64 y
float64 z
================================================================================
MSG: geometry_msgs/Quaternion
float64 x 0
float64 y 0
float64 z 0
float64 w 1
";

/// geometry_msgs/Twist as foxglove_bridge on ROS 1 describes it.
const TWIST: &str = "\
geometry_msgs/Vector3 linear
geometry_msgs/Vector3 angular
================================================================================
MSG: geometry_msgs/Vector3
float64 x
float64 y
float64 z
";

const WAIT: Duration = Duration::from_secs(10);

/// A pose as CDR writes it: stamp 1 s 2 ns, frame `map`, position (x, 2, 3), identity
/// orientation.
fn pose(x: f64) -> Vec<u8> {
    let mut data = vec![0x00, 0x01, 0x00, 0x00];
    data.extend_from_slice(&1i32.to_le_bytes());
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&4u32.to_le_bytes());
    data.extend_from_slice(b"map\0");
    for v in [x, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data
}

/// std_msgs/String as CDR writes it.
fn text(text: &str) -> Vec<u8> {
    let mut data = vec![0x00, 0x01, 0x00, 0x00];
    data.extend_from_slice(&(text.len() as u32 + 1).to_le_bytes());
    data.extend_from_slice(text.as_bytes());
    data.push(0);
    data
}

/// What the server's listener heard.
#[derive(Debug, PartialEq)]
enum Heard {
    Subscribed(String),
    Unsubscribed(String),
    Advertised(String, String),
    Published(String, Vec<u8>),
    Unadvertised(String),
}

struct Listener(mpsc::UnboundedSender<Heard>);

impl ServerListener for Listener {
    fn on_subscribe(&self, _: ServerSide, channel: ChannelView) {
        let _ = self.0.send(Heard::Subscribed(channel.topic().to_string()));
    }
    fn on_unsubscribe(&self, _: ServerSide, channel: ChannelView) {
        let _ = self
            .0
            .send(Heard::Unsubscribed(channel.topic().to_string()));
    }
    fn on_client_advertise(&self, _: ServerSide, channel: &ClientChannel) {
        let _ = self.0.send(Heard::Advertised(
            channel.topic.clone(),
            channel.encoding.clone(),
        ));
    }
    fn on_message_data(&self, _: ServerSide, channel: &ClientChannel, payload: &[u8]) {
        let _ = self
            .0
            .send(Heard::Published(channel.topic.clone(), payload.to_vec()));
    }
    fn on_client_unadvertise(&self, _: ServerSide, channel: &ClientChannel) {
        let _ = self.0.send(Heard::Unadvertised(channel.topic.clone()));
    }
}

struct Server {
    context: Arc<Context>,
    handle: Option<WebSocketServerHandle>,
    port: u16,
    heard: mpsc::UnboundedReceiver<Heard>,
}

async fn server_with(
    port: u16,
    configure: impl FnOnce(WebSocketServer) -> WebSocketServer,
) -> Server {
    let context = Context::new();
    let (tell, heard) = mpsc::unbounded_channel();
    let handle = configure(
        WebSocketServer::new()
            .name("bench")
            .context(&context)
            .bind("127.0.0.1", port)
            .listener(Arc::new(Listener(tell))),
    )
    .start()
    .await
    .expect("the server starts");
    let port = handle.port();
    Server {
        context,
        handle: Some(handle),
        port,
        heard,
    }
}

async fn server_on(port: u16) -> Server {
    server_with(port, |s| s).await
}

async fn server() -> Server {
    server_on(0).await
}

impl Server {
    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn channel_in(&self, topic: &str, encoding: &str, schema: foxglove::Schema) -> Arc<RawChannel> {
        foxglove::ChannelBuilder::new(topic)
            .context(&self.context)
            .message_encoding(encoding)
            .schema(schema)
            .build_raw()
            .expect("the channel is made")
    }

    fn channel(&self, topic: &str, name: &str, definition: &str) -> Arc<RawChannel> {
        self.channel_in(
            topic,
            "cdr",
            foxglove::Schema::new(name, "ros2msg", definition.as_bytes().to_vec()),
        )
    }

    fn pose(&self) -> Arc<RawChannel> {
        self.channel("/pose", "geometry_msgs/msg/PoseStamped", POSE)
    }

    async fn heard(&mut self) -> Heard {
        tokio::time::timeout(WAIT, self.heard.recv())
            .await
            .expect("the server hears something in time")
            .expect("the listener is still there")
    }

    fn handle(&self) -> &WebSocketServerHandle {
        self.handle.as_ref().expect("the server runs")
    }
}

/// Logs on `channel` every 20 ms until dropped, `message(n)` for the nth.
struct Logging(tokio::task::JoinHandle<()>);

impl Drop for Logging {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn logging(channel: Arc<RawChannel>, message: impl Fn(u64) -> Vec<u8> + Send + 'static) -> Logging {
    Logging(tokio::spawn(async move {
        let mut n = 0;
        loop {
            channel.log(&message(n));
            n += 1;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }))
}

/// Waits until `found` gives something, asking every 20 ms.
async fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(it) = found() {
                return it;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} within {WAIT:?}"))
}

fn sources() -> Sources {
    Sources::new(Arc::new(Engine::new(100))).expect("the processors start")
}

fn connected(sources: &Sources) -> Option<()> {
    (sources.status().state == State::Connected).then_some(())
}

/// Connects to `server` and waits for it to offer a topic.
async fn connect(sources: &Sources, server: &Server) {
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("the address is fine");
    until("a topic", || (!sources.topics().is_empty()).then_some(())).await;
}

/// Asks `processor` for panel `panel`, expecting JSON.
async fn ask(viewer: &Viewer, panel: &str, processor: &str, body: Value) -> Value {
    match viewer.ask(panel, processor, body).await.expect("answers") {
        (_, Answer::Json(json)) => json,
        (_, Answer::Binary(bytes)) => panic!("{} bytes, not JSON", bytes.len()),
    }
}

/// A field of a summarised message, by field names.
fn field<'a>(message: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(message, |node, name| {
        node["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|f| f[0] == *name))
            .map(|f| &f[1])
            .unwrap_or_else(|| panic!("no field {name} in {node}"))
    })
}

#[tokio::test]
async fn source_should_connect_and_list_every_topic_with_its_schema_and_whether_it_reads() {
    let server = server().await;
    let _pose = server.pose();
    let _broken = server.channel("/broken", "pkg/Broken", "not a ( definition");
    let sources = sources();

    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("the address is fine");
    until("connected", || connected(&sources)).await;
    let topics = until("both topics", || {
        let topics = sources.topics();
        (topics.len() == 2).then_some(topics)
    })
    .await;

    let status = sources.status();
    assert_eq!(status.kind, Some(disrupt_live::Kind::Foxglove));
    let summary = status.server.expect("the server said who it is");
    assert_eq!(summary.name, "bench");
    assert!(
        summary.protocol.starts_with("foxglove.sdk"),
        "{}",
        summary.protocol
    );
    assert_eq!(status.topics, 2);
    let broken = &topics[0];
    assert_eq!(broken.topic, "/broken");
    assert!(broken.problem.is_some());
    let pose = &topics[1];
    assert_eq!(
        (
            pose.topic.as_str(),
            pose.schema.as_str(),
            pose.encoding.as_str(),
            pose.schema_encoding.as_str()
        ),
        ("/pose", "geometry_msgs/msg/PoseStamped", "cdr", "ros2msg")
    );
    assert_eq!(pose.problem, None);
    // Nothing shows a topic yet, so nothing is subscribed and no rate is known.
    assert!(!pose.subscribed);
    assert_eq!(pose.rate_hz, None);
    assert!(
        sources
            .problems()
            .iter()
            .any(|p| p.kind == Kind::Unreadable && p.topic.as_deref() == Some("/broken"))
    );
}

#[tokio::test]
async fn topic_a_panel_wants_should_be_subscribed_and_give_its_rate_and_no_other() {
    let mut server = server().await;
    let _logging = logging(server.pose(), |n| pose(n as f64));
    let greeting = server.channel("/greeting", "std_msgs/msg/String", "string data\n");
    let _greeting = logging(greeting, |_| text("hello"));
    let sources = sources();
    connect(&sources, &server).await;
    until("both topics", || {
        (sources.topics().len() == 2).then_some(())
    })
    .await;
    let viewer = sources.viewer();

    viewer.want("raw-1", vec!["/pose".into()]);

    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));
    let rate = until("a rate", || {
        sources
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/pose")
            .and_then(|topic| topic.rate_hz)
    })
    .await;
    // Logged every 20 ms, plus however long logging takes: under 50 a second.
    assert!((20.0..=55.0).contains(&rate), "{rate}");
    let greeting = sources
        .topics()
        .into_iter()
        .find(|topic| topic.topic == "/greeting")
        .expect("listed");
    assert!(!greeting.subscribed);
    assert_eq!(greeting.rate_hz, None);
}

#[tokio::test]
async fn topic_should_be_unsubscribed_once_nothing_shows_it() {
    let mut server = server().await;
    let _pose = server.pose();
    let sources = sources();
    connect(&sources, &server).await;
    let first = sources.viewer();
    let second = sources.viewer();
    first.want("raw-1", vec!["/pose".into()]);
    second.want("raw-1", vec!["/pose".into()]);
    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));

    // A panel that wants nothing, and a renderer that goes, take their wants with them.
    first.want("raw-1", Vec::new());
    drop(second);

    assert_eq!(server.heard().await, Heard::Unsubscribed("/pose".into()));
}

#[tokio::test]
async fn raw_messages_should_decode_the_wanted_topics_newest_message() {
    let server = server().await;
    let _logging = logging(server.pose(), |n| pose(n as f64));
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/pose".into()]);

    let first = ask(&viewer, "raw-1", "raw_messages", json!({"topic": "/pose"})).await;
    let message = first["message"].clone();
    let next = ask(
        &viewer,
        "raw-1",
        "raw_messages",
        json!({"topic": "/pose", "after": first["seq"]}),
    )
    .await;

    assert_eq!(
        field(&message, &["header", "frame_id"]),
        &json!({"t": "string", "v": "map"})
    );
    assert_eq!(
        field(&message, &["header", "stamp", "nsec"]),
        &json!({"t": "int", "v": "2"})
    );
    assert_eq!(field(&message, &["pose", "position", "y"])["v"], 2.0);
    assert_eq!(field(&message, &["pose", "orientation", "w"])["v"], 1.0);
    assert_eq!(first["bytes"], pose(0.0).len());
    let seq = |answer: &Value| -> u64 {
        answer["seq"]
            .as_str()
            .and_then(|seq| seq.parse().ok())
            .expect("a seq")
    };
    assert!(seq(&next) > seq(&first), "{next} after {first}");
    assert!(next["message"].is_object());
}

#[tokio::test]
async fn raw_messages_should_say_no_newer_message_came_in_time() {
    let server = server().await;
    let channel = server.pose();
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/pose".into()]);
    let first = {
        let logging = logging(Arc::clone(&channel), |n| pose(n as f64));
        let first = ask(&viewer, "raw-1", "raw_messages", json!({"topic": "/pose"})).await;
        drop(logging);
        first
    };
    // Let whatever was on its way arrive.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let newest = ask(&viewer, "raw-1", "raw_messages", json!({"topic": "/pose"})).await;

    let started = tokio::time::Instant::now();
    let none = ask(
        &viewer,
        "raw-1",
        "raw_messages",
        json!({"topic": "/pose", "after": newest["seq"]}),
    )
    .await;

    assert!(first["message"].is_object());
    assert_eq!(none["message"], Value::Null);
    assert_eq!(none["seq"], newest["seq"]);
    assert!(started.elapsed() >= Duration::from_millis(900));
}

#[tokio::test]
async fn picture_should_reach_the_screen_as_its_length_and_first_bytes() {
    let server = server().await;
    let picture = server.channel("/camera", "sensor_msgs/msg/Pixels", "uint8[] data\n");
    let size = 6_220_800usize;
    let mut bytes = vec![0x00, 0x01, 0x00, 0x00];
    bytes.extend_from_slice(&(size as u32).to_le_bytes());
    bytes.extend((0..size).map(|i| (i % 251) as u8));
    let _logging = logging(picture, move |_| bytes.clone());
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/camera".into()]);

    let latest = ask(
        &viewer,
        "raw-1",
        "raw_messages",
        json!({"topic": "/camera"}),
    )
    .await;

    let message = &latest["message"];
    let data = field(message, &["data"]);
    assert_eq!(data["len"], size);
    assert_eq!(
        data["items"].as_array().map(Vec::len),
        Some(disrupt_live::summary::FIRST_BYTES)
    );
    assert!(
        message.to_string().len() < 2_000,
        "{} bytes",
        message.to_string().len()
    );
}

#[tokio::test]
async fn message_that_does_not_decode_should_be_counted_in_problems() {
    let server = server().await;
    let _logging = logging(server.pose(), |_| vec![0x00, 0x01, 0x00, 0x00, 1, 2]);
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/pose".into()]);

    let latest = ask(&viewer, "raw-1", "raw_messages", json!({"topic": "/pose"})).await;

    assert_eq!(latest["message"], Value::Null);
    assert!(latest["problem"].is_string());
    let problem = sources
        .problems()
        .into_iter()
        .find(|p| p.kind == Kind::Decoding)
        .expect("a decoding problem");
    assert_eq!(
        (problem.level, problem.topic.as_deref(), problem.count),
        (Level::Error, Some("/pose"), Some(1))
    );
}

#[tokio::test]
async fn plotted_path_should_read_each_message_into_an_engine_signal() {
    let server = server().await;
    let channel = server.pose();
    let engine = Arc::new(Engine::new(100));
    let sources = Sources::new(Arc::clone(&engine)).expect("starts");
    connect(&sources, &server).await;
    let viewer = sources.viewer();

    viewer.want("plot-1", vec!["/pose".into()]);
    let answer = ask(
        &viewer,
        "plot-1",
        "plot",
        json!({"paths": ["/pose.pose.position.x"]}),
    )
    .await;
    let signal = disrupt_engine::SignalId(
        u32::try_from(answer["plots"][0]["signal"].as_u64().expect("plotted")).expect("fits"),
    );
    // Logged with known times once the subscription is in, so every one arrives.
    until("subscribed", || {
        sources
            .topics()
            .iter()
            .any(|topic| topic.subscribed)
            .then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for n in 1..=5u64 {
        channel.log_with_meta(
            &pose(n as f64 * 1.5),
            PartialMetadata::with_log_time(n * 1_000),
        );
    }
    until("five samples", || {
        (engine.appended(signal).ok()? == 5).then_some(())
    })
    .await;

    let samples: Vec<(i64, f64)> = engine
        .samples_between(signal, 0, 10_000, 100)
        .expect("the signal is there")
        .into_iter()
        .map(|sample| (sample.t_ns, sample.value))
        .collect();
    assert_eq!(
        samples,
        [
            (1_000, 1.5),
            (2_000, 3.0),
            (3_000, 4.5),
            (4_000, 6.0),
            (5_000, 7.5)
        ]
    );
    let meta = engine
        .catalog()
        .into_iter()
        .find(|meta| meta.id == signal)
        .expect("listed");
    assert_eq!(
        (meta.name.as_str(), meta.source.as_str()),
        ("/pose.pose.position.x", server.url().as_str())
    );
}

#[tokio::test]
async fn path_that_cannot_be_plotted_should_say_why() {
    let server = server().await;
    let _pose = server.pose();
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();

    let answer = ask(
        &viewer,
        "plot-1",
        "plot",
        json!({"paths": ["/pose.header.frame_id", "/nowhere.x"]}),
    )
    .await;

    let plots = &answer["plots"];
    assert_eq!(plots[0]["signal"], Value::Null);
    assert!(
        plots[0]["problem"]
            .as_str()
            .is_some_and(|why| why.contains("a plot needs a number")),
        "{answer}"
    );
    assert!(
        plots[1]["problem"]
            .as_str()
            .is_some_and(|why| why.contains("no topic `/nowhere`")),
        "{answer}"
    );
}

#[tokio::test]
async fn path_check_should_complete_against_the_sources_topics() {
    let server = server().await;
    let _pose = server.pose();
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();

    let topic = ask(&viewer, "plot-1", "plot", json!({"check": "/po"})).await;
    let fields = ask(
        &viewer,
        "plot-1",
        "plot",
        json!({"check": "/pose.pose.position."}),
    )
    .await;
    let wrong = ask(
        &viewer,
        "plot-1",
        "plot",
        json!({"check": "/pose.header.frame_id"}),
    )
    .await;

    assert_eq!(topic["suggestions"][0]["text"], "/pose");
    let names: Vec<&str> = fields["suggestions"]
        .as_array()
        .expect("suggestions")
        .iter()
        .filter_map(|s| s["text"].as_str())
        .collect();
    assert_eq!(names, ["x", "y", "z"]);
    assert!(wrong["problem"].is_object());
}

#[tokio::test]
async fn unknown_processor_should_be_refused_naming_it() {
    let sources = sources();
    let viewer = sources.viewer();

    let refused = viewer.ask("p", "teapot", json!({})).await;

    assert!(
        matches!(&refused, Err(LiveError::UnknownProcessor(name)) if name == "teapot"),
        "{:?}",
        refused.err()
    );
}

#[tokio::test]
async fn servers_statuses_should_be_problems_until_taken_back() {
    let server = server().await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("connected", || connected(&sources)).await;

    server
        .handle()
        .publish_status(Status::warning("disk nearly full").with_id("disk"));
    let problem = until("the status", || {
        sources
            .problems()
            .into_iter()
            .find(|p| p.kind == Kind::Status)
    })
    .await;
    server.handle().remove_status(vec!["disk".into()]);

    assert_eq!(
        (problem.level, problem.message.as_str()),
        (Level::Warning, "disk nearly full")
    );
    until("taken back", || {
        (!sources.problems().iter().any(|p| p.kind == Kind::Status)).then_some(())
    })
    .await;
}

#[tokio::test]
async fn lost_connection_should_be_reached_for_again_and_said() {
    let mut server = server().await;
    let port = server.port;
    let _pose = server.pose();
    let engine = Arc::new(Engine::new(100));
    let sources = Sources::new(Arc::clone(&engine)).expect("starts");
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    let epoch = sources.status().epoch;
    viewer.want("plot-1", vec!["/pose".into()]);
    let answer = ask(
        &viewer,
        "plot-1",
        "plot",
        json!({"paths": ["/pose.pose.position.x"]}),
    )
    .await;
    let signal = disrupt_engine::SignalId(
        u32::try_from(answer["plots"][0]["signal"].as_u64().expect("plotted")).expect("fits"),
    );

    if let Some(handle) = server.handle.take() {
        handle.stop().detach_all();
    }
    let lost = until("reconnecting", || {
        let status = sources.status();
        (status.state == State::Reconnecting).then_some(status)
    })
    .await;
    let problem = sources
        .problems()
        .into_iter()
        .find(|p| p.kind == Kind::Lost)
        .expect("the lost connection is a problem");
    // The same port again, as a bridge restarted on the robot would be.
    let again = server_on(port).await;
    let channel = again.pose();
    until("connected again", || connected(&sources)).await;
    until("subscribed again", || {
        sources
            .topics()
            .iter()
            .any(|topic| topic.subscribed)
            .then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos() as u64;
    channel.log_with_meta(&pose(9.0), PartialMetadata::with_log_time(now));

    assert!(lost.problem.is_some());
    assert_eq!(problem.level, Level::Error);
    assert!(problem.until_ns.is_none());
    until("the same signal goes on", || {
        (engine.appended(signal).ok()? >= 1).then_some(())
    })
    .await;
    let back = sources
        .problems()
        .into_iter()
        .find(|p| p.kind == Kind::Lost)
        .expect("still listed");
    assert!(back.until_ns.is_some());
    // Connecting again restarted the processors.
    assert!(sources.status().epoch > epoch);
}

#[tokio::test]
async fn source_that_cannot_be_reached_should_say_why_and_keep_trying() {
    // A port nothing listens on: take one, then let it go.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        listener.local_addr().expect("has an address").port()
    };
    let sources = sources();

    sources
        .connect(Protocol::Foxglove, &format!("127.0.0.1:{port}"))
        .expect("the address is fine");
    let status = until("a problem", || {
        let status = sources.status();
        status.problem.is_some().then_some(status)
    })
    .await;

    assert_eq!(status.state, State::Connecting);
    assert_eq!(
        status.url.as_deref(),
        Some(format!("ws://127.0.0.1:{port}").as_str())
    );
    let server = server_on(port).await;
    until("connected once it is there", || connected(&sources)).await;
    drop(server);
}

#[tokio::test]
async fn close_should_let_go_of_the_source() {
    let mut server = server().await;
    let _pose = server.pose();
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/pose".into()]);
    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));

    sources.close();

    assert_eq!(sources.status().state, State::Idle);
    assert!(sources.topics().is_empty());
    assert_eq!(server.heard().await, Heard::Unsubscribed("/pose".into()));
    until("the server sees no client", || {
        (server.handle().client_count() == 0).then_some(())
    })
    .await;
}

#[tokio::test]
async fn raw_messages_should_show_text_and_refuse_a_topic_not_offered() {
    let server = server().await;
    let greeting = server.channel("/greeting", "std_msgs/msg/String", "string data\n");
    let _logging = logging(greeting, |_| text("hello"));
    let sources = sources();
    connect(&sources, &server).await;
    let viewer = sources.viewer();
    viewer.want("raw-1", vec!["/greeting".into()]);

    let latest = ask(
        &viewer,
        "raw-1",
        "raw_messages",
        json!({"topic": "/greeting"}),
    )
    .await;
    let missing = viewer
        .ask("raw-1", "raw_messages", json!({"topic": "/nowhere"}))
        .await;

    assert_eq!(
        field(&latest["message"], &["data"]),
        &json!({"t": "string", "v": "hello"})
    );
    assert!(
        matches!(&missing, Err(LiveError::Refused(why)) if why.contains("no topic `/nowhere`")),
        "{:?}",
        missing.err()
    );
}

// ── Acting on the source ──────────────────────────────────────────────────────────

#[tokio::test]
async fn publish_should_send_json_where_the_server_takes_it() {
    let mut server = server_with(0, |s| {
        s.capabilities([Offers::ClientPublish])
            .supported_encodings(["json"])
    })
    .await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("connected", || connected(&sources)).await;

    let published = sources
        .publish(
            "/cmd_vel",
            Some("geometry_msgs/msg/Twist"),
            &json!({"linear": {"x": 0.5}}),
        )
        .await
        .expect("published");

    assert_eq!(
        server.heard().await,
        Heard::Advertised("/cmd_vel".into(), "json".into())
    );
    assert_eq!(
        server.heard().await,
        Heard::Published("/cmd_vel".into(), br#"{"linear":{"x":0.5}}"#.to_vec())
    );
    assert_eq!(published.encoding, "json");
}

#[tokio::test]
async fn publish_should_encode_ros1_from_the_definition_the_server_offers() {
    // As foxglove_bridge on ROS 1: it takes only ROS 1's own encoding.
    let mut server = server_with(0, |s| {
        s.capabilities([Offers::ClientPublish])
            .supported_encodings(["ros1"])
    })
    .await;
    let _odom = server.channel_in(
        "/turtle/cmd_vel",
        "ros1",
        foxglove::Schema::new("geometry_msgs/Twist", "ros1msg", TWIST.as_bytes().to_vec()),
    );
    let sources = sources();
    connect(&sources, &server).await;

    sources
        .publish(
            "/cmd_vel",
            Some("geometry_msgs/Twist"),
            &json!({"linear": {"x": 0.5}, "angular": {"z": -1.0}}),
        )
        .await
        .expect("published");

    assert_eq!(
        server.heard().await,
        Heard::Advertised("/cmd_vel".into(), "ros1".into())
    );
    let mut expected = Vec::new();
    for v in [0.5f64, 0.0, 0.0, 0.0, 0.0, -1.0] {
        expected.extend_from_slice(&v.to_le_bytes());
    }
    assert_eq!(
        server.heard().await,
        Heard::Published("/cmd_vel".into(), expected)
    );
}

#[tokio::test]
async fn publish_should_be_refused_with_the_reason_when_the_server_takes_no_messages() {
    let server = server().await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("connected", || connected(&sources)).await;

    let refused = sources
        .publish("/cmd_vel", Some("geometry_msgs/msg/Twist"), &json!({}))
        .await;

    assert!(
        matches!(&refused, Err(LiveError::NotOffered(why)) if why.contains("clientPublish")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn stop_should_zero_velocities_and_unadvertise_everything_this_app_published() {
    let mut server = server_with(0, |s| {
        s.capabilities([Offers::ClientPublish])
            .supported_encodings(["json"])
    })
    .await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("connected", || connected(&sources)).await;
    sources
        .publish(
            "/cmd_vel",
            Some("geometry_msgs/msg/Twist"),
            &json!({"linear": {"x": 0.5}}),
        )
        .await
        .expect("published");
    sources
        .advertise("/chatter", "std_msgs/msg/String")
        .await
        .expect("advertised");
    let mut heard = Vec::new();
    for _ in 0..3 {
        heard.push(server.heard().await);
    }

    let stopped = sources.stop().await;

    assert_eq!(stopped.zeroed, ["/cmd_vel"]);
    let mut unadvertised = stopped.unadvertised.clone();
    unadvertised.sort();
    assert_eq!(unadvertised, ["/chatter", "/cmd_vel"]);
    assert!(stopped.failed.is_empty(), "{:?}", stopped.failed);
    assert_eq!(
        server.heard().await,
        Heard::Published("/cmd_vel".into(), b"{}".to_vec())
    );
    let mut gone = vec![server.heard().await, server.heard().await];
    gone.sort_by_key(|heard| format!("{heard:?}"));
    assert_eq!(
        gone,
        [
            Heard::Unadvertised("/chatter".into()),
            Heard::Unadvertised("/cmd_vel".into())
        ]
    );
    // Nothing is left to stop.
    assert_eq!(sources.stop().await, disrupt_live::Stopped::default());
}

fn echo_service() -> Service {
    Service::builder("/echo", ServiceSchema::new("std_srvs/Echo")).handler_fn(|request| {
        if request.payload() == br#""fail""# {
            Err("the arm is not homed".to_string())
        } else {
            Ok(br#"{"echoed":true}"#.to_vec())
        }
    })
}

#[tokio::test]
async fn call_should_give_the_services_answer_or_its_reason() {
    let server = server_with(0, |s| {
        s.capabilities([Offers::Services])
            .supported_encodings(["json"])
            .services([echo_service()])
    })
    .await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("the service", || {
        (sources.status().state == State::Connected).then_some(())
    })
    .await;
    let services = tokio::time::timeout(WAIT, async {
        loop {
            if let Ok(listed) = sources.services().await
                && !listed.is_empty()
            {
                return listed;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the service is listed in time");

    let called = sources
        .call("/echo", &json!({"x": 1}))
        .await
        .expect("answers");
    let refused = sources.call("/echo", &json!("fail")).await;
    let missing = sources.call("/nowhere", &json!({})).await;

    assert_eq!(
        services,
        [("/echo".to_string(), "std_srvs/Echo".to_string())]
    );
    assert_eq!(called.response, json!({"echoed": true}));
    assert!(
        matches!(&refused, Err(LiveError::Source(why)) if why.contains("the arm is not homed")),
        "{refused:?}"
    );
    assert!(
        matches!(&missing, Err(LiveError::Source(why)) if why.contains("no service `/nowhere`")),
        "{missing:?}"
    );
}

/// Parameters kept in memory, as a ROS node keeps its own; a parameter named
/// `/locked` keeps its value whatever it is set to, as a node refusing a change does.
#[derive(Default)]
struct Kept(Mutex<Vec<foxglove::websocket::Parameter>>);

impl ParameterHandler for Kept {
    fn get(
        &self,
        _: AnyClient,
        names: Vec<String>,
        _: Option<String>,
        responder: GetParametersResponder,
    ) {
        let kept = self.0.lock().expect("not poisoned");
        responder.respond(
            kept.iter()
                .filter(|p| names.is_empty() || names.contains(&p.name))
                .cloned()
                .collect(),
        );
    }

    fn set(
        &self,
        _: AnyClient,
        parameters: Vec<foxglove::websocket::Parameter>,
        _: Option<String>,
        responder: SetParametersResponder,
    ) {
        let mut kept = self.0.lock().expect("not poisoned");
        let mut answer = Vec::new();
        for parameter in parameters {
            if parameter.name == "/locked" {
                answer.extend(kept.iter().filter(|p| p.name == "/locked").cloned());
                continue;
            }
            kept.retain(|p| p.name != parameter.name);
            kept.push(parameter.clone());
            answer.push(parameter);
        }
        responder.respond(answer);
    }
}

#[tokio::test]
async fn parameters_should_be_set_and_read_back_and_a_refusal_said() {
    let kept = Arc::new(Kept::default());
    kept.0
        .lock()
        .expect("not poisoned")
        .push(foxglove::websocket::Parameter {
            name: "/locked".into(),
            value: Some(foxglove::websocket::ParameterValue::Integer(1)),
            r#type: None,
        });
    let server = server_with(0, |s| {
        s.capabilities([Offers::Parameters]).parameter_handler(kept)
    })
    .await;
    let sources = sources();
    sources
        .connect(Protocol::Foxglove, &server.url())
        .expect("connects");
    until("connected", || connected(&sources)).await;

    let set = sources
        .set_parameters(&[
            Parameter {
                name: "/camera/exposure".into(),
                value: Some(json!(2.5)),
            },
            Parameter {
                name: "/camera/name".into(),
                value: Some(json!("left")),
            },
        ])
        .await
        .expect("sets");
    let read = sources
        .parameters(&["/camera/exposure".into()])
        .await
        .expect("reads");
    let refused = sources
        .set_parameters(&[Parameter {
            name: "/locked".into(),
            value: Some(json!(7)),
        }])
        .await;

    assert_eq!(set.len(), 2);
    assert_eq!(
        read,
        [Parameter {
            name: "/camera/exposure".into(),
            value: Some(json!(2.5)),
        }]
    );
    assert!(
        matches!(&refused, Err(LiveError::Source(why)) if why.contains("did not set `/locked`") && why.contains("still 1")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn acting_with_no_source_should_be_refused_saying_so() {
    let sources = sources();

    let refused = sources.publish("/cmd_vel", None, &json!({})).await;

    assert!(
        matches!(refused, Err(LiveError::NotConnected)),
        "{refused:?}"
    );
}

#[tokio::test]
async fn source_that_cannot_be_reached_should_count_its_attempts_and_say_when_it_tries_next() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        listener.local_addr().expect("has an address").port()
    };
    let sources = sources();
    let asked_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos() as i64;

    sources
        .connect(Protocol::Foxglove, &format!("127.0.0.1:{port}"))
        .expect("the address is fine");
    let once = until("a failed attempt", || {
        let status = sources.status();
        (status.attempts >= 1 && status.retry_ns.is_some()).then_some(status)
    })
    .await;
    until("another", || {
        let status = sources.status();
        (status.attempts >= 2).then_some(status)
    })
    .await;
    let server = server_on(port).await;
    let reached = until("connected", || {
        let status = sources.status();
        (status.state == State::Connected).then_some(status)
    })
    .await;

    assert!(
        once.retry_ns.is_some_and(|at| at > asked_ns),
        "{:?}",
        once.retry_ns
    );
    assert_eq!((reached.attempts, reached.retry_ns), (0, None));
    drop(server);
}
