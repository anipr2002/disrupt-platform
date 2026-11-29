//! A live source against a real server: Foxglove's own SDK, which foxglove_bridge builds
//! on. Each test runs its own server on a free port, with a context of its own, and an
//! engine of its own to plot into.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_live::{Bridges, Kind, Level, State, Wants};
use foxglove::websocket::{ChannelView, Client as ServerSide, ServerListener, Status};
use foxglove::{Context, PartialMetadata, RawChannel, WebSocketServer, WebSocketServerHandle};
use serde_json::Value;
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
}

struct Server {
    context: Arc<Context>,
    handle: Option<WebSocketServerHandle>,
    port: u16,
    heard: mpsc::UnboundedReceiver<Heard>,
}

async fn server_on(port: u16) -> Server {
    let context = Context::new();
    let (tell, heard) = mpsc::unbounded_channel();
    let handle = WebSocketServer::new()
        .name("bench")
        .context(&context)
        .bind("127.0.0.1", port)
        .listener(Arc::new(Listener(tell)))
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

async fn server() -> Server {
    server_on(0).await
}

impl Server {
    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn channel(&self, topic: &str, name: &str, definition: &str) -> Arc<RawChannel> {
        foxglove::ChannelBuilder::new(topic)
            .context(&self.context)
            .message_encoding("cdr")
            .schema(foxglove::Schema::new(
                name,
                "ros2msg",
                definition.as_bytes().to_vec(),
            ))
            .build_raw()
            .expect("the channel is made")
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

fn connected(bridges: &Bridges) -> Option<()> {
    (bridges.status().state == State::Connected).then_some(())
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
async fn bridge_should_connect_and_list_every_topic_with_its_schema_and_whether_it_reads() {
    let server = server().await;
    let _pose = server.pose();
    let _broken = server.channel("/broken", "pkg/Broken", "not a ( definition");
    let bridges = Bridges::new(Arc::new(Engine::new(100)));

    bridges.connect(&server.url()).expect("the address is fine");
    until("connected", || connected(&bridges)).await;
    let topics = until("both topics", || {
        let topics = bridges.topics();
        (topics.len() == 2).then_some(topics)
    })
    .await;

    let status = bridges.status();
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
    // Nothing shows a topic yet, so nothing is subscribed.
    assert!(!pose.subscribed);
    assert!(
        bridges
            .problems()
            .iter()
            .any(|p| p.kind == Kind::Unreadable && p.topic.as_deref() == Some("/broken"))
    );
}

#[tokio::test]
async fn open_topic_list_should_subscribe_every_readable_topic_and_give_its_rate() {
    let mut server = server().await;
    let _logging = logging(server.pose(), |n| pose(n as f64));
    let _broken = server.channel("/broken", "pkg/Broken", "not a ( definition");
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("both topics", || {
        (bridges.topics().len() == 2).then_some(())
    })
    .await;
    let viewer = bridges.viewer();

    viewer.want(Wants {
        all: true,
        ..Wants::default()
    });

    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));
    let rate = until("a rate", || {
        bridges
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/pose")
            .and_then(|topic| topic.rate_hz)
    })
    .await;
    // Logged every 20 ms, plus however long logging takes: under 50 a second.
    assert!((20.0..=55.0).contains(&rate), "{rate}");
    let broken = bridges
        .topics()
        .into_iter()
        .find(|topic| topic.topic == "/broken")
        .expect("listed");
    assert!(!broken.subscribed);
}

#[tokio::test]
async fn topic_should_be_unsubscribed_once_nothing_shows_it() {
    let mut server = server().await;
    let _pose = server.pose();
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/pose".into()],
        ..Wants::default()
    });
    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));

    drop(viewer);

    assert_eq!(server.heard().await, Heard::Unsubscribed("/pose".into()));
}

#[tokio::test]
async fn latest_should_decode_the_shown_topics_newest_message() {
    let server = server().await;
    let _logging = logging(server.pose(), |n| pose(n as f64));
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/pose".into()],
        ..Wants::default()
    });

    let first = bridges
        .latest("/pose", None, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");
    let message = first.message.clone().expect("a message");
    let next = bridges
        .latest("/pose", first.seq, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");

    assert_eq!(
        field(&message, &["header", "frame_id"]),
        &serde_json::json!({"t": "string", "v": "map"})
    );
    assert_eq!(
        field(&message, &["header", "stamp", "nsec"]),
        &serde_json::json!({"t": "int", "v": "2"})
    );
    assert_eq!(field(&message, &["pose", "position", "y"])["v"], 2.0);
    assert_eq!(field(&message, &["pose", "orientation", "w"])["v"], 1.0);
    assert_eq!(first.bytes, Some(pose(0.0).len()));
    assert!(next.seq > first.seq, "{:?} after {:?}", next.seq, first.seq);
    assert!(next.message.is_some());
}

#[tokio::test]
async fn latest_should_say_no_newer_message_came_in_time() {
    let server = server().await;
    let channel = server.pose();
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/pose".into()],
        ..Wants::default()
    });
    let first = {
        let logging = logging(Arc::clone(&channel), |n| pose(n as f64));
        let first = bridges
            .latest("/pose", None, Vec::new(), Duration::from_secs(1))
            .await
            .expect("answers");
        drop(logging);
        first
    };
    // Let whatever was on its way arrive.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let newest = bridges
        .latest("/pose", None, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");

    let started = tokio::time::Instant::now();
    let none = bridges
        .latest("/pose", newest.seq, Vec::new(), Duration::from_millis(300))
        .await
        .expect("answers");

    assert!(first.message.is_some());
    assert_eq!(none.message, None);
    assert_eq!(none.seq, newest.seq);
    assert!(started.elapsed() >= Duration::from_millis(250));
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
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/camera".into()],
        ..Wants::default()
    });

    let latest = bridges
        .latest("/camera", None, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");

    let message = latest.message.expect("a message");
    let data = field(&message, &["data"]);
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
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/pose".into()],
        ..Wants::default()
    });

    let latest = bridges
        .latest("/pose", None, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");

    assert_eq!(latest.message, None);
    assert!(latest.problem.is_some());
    let problem = bridges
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
    let bridges = Bridges::new(Arc::clone(&engine));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();

    let statuses = viewer.want(Wants {
        paths: vec!["/pose.pose.position.x".into()],
        ..Wants::default()
    });
    let signal = statuses[0].signal.expect("plotted");
    // Logged with known times once the subscription is in, so every one arrives.
    until("subscribed", || {
        bridges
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
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();

    let statuses = viewer.want(Wants {
        paths: vec!["/pose.header.frame_id".into(), "/nowhere.x".into()],
        ..Wants::default()
    });

    assert_eq!(statuses[0].signal, None);
    assert!(
        statuses[0]
            .problem
            .as_deref()
            .is_some_and(|why| why.contains("a plot needs a number"))
    );
    assert!(
        statuses[1]
            .problem
            .as_deref()
            .is_some_and(|why| why.contains("no topic `/nowhere`"))
    );
}

#[tokio::test]
async fn path_check_should_complete_against_the_bridges_topics() {
    let server = server().await;
    let _pose = server.pose();
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;

    let topic = bridges.check("/po");
    let fields = bridges.check("/pose.pose.position.");
    let wrong = bridges.check("/pose.header.frame_id");

    assert_eq!(topic.suggestions[0].text, "/pose");
    let names: Vec<&str> = fields.suggestions.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(names, ["x", "y", "z"]);
    assert!(wrong.problem.is_some());
}

#[tokio::test]
async fn servers_statuses_should_be_problems_until_taken_back() {
    let server = server().await;
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("connected", || connected(&bridges)).await;

    server
        .handle()
        .publish_status(Status::warning("disk nearly full").with_id("disk"));
    let problem = until("the status", || {
        bridges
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
        (!bridges.problems().iter().any(|p| p.kind == Kind::Status)).then_some(())
    })
    .await;
}

#[tokio::test]
async fn lost_connection_should_be_reached_for_again_and_said() {
    let mut server = server().await;
    let port = server.port;
    let _pose = server.pose();
    let engine = Arc::new(Engine::new(100));
    let bridges = Bridges::new(Arc::clone(&engine));
    bridges.connect(&server.url()).expect("connects");
    until("connected", || connected(&bridges)).await;
    let viewer = bridges.viewer();
    let signal = until("plotted", || {
        viewer
            .want(Wants {
                paths: vec!["/pose.pose.position.x".into()],
                ..Wants::default()
            })
            .first()?
            .signal
    })
    .await;

    if let Some(handle) = server.handle.take() {
        handle.stop().detach_all();
    }
    let lost = until("reconnecting", || {
        let status = bridges.status();
        (status.state == State::Reconnecting).then_some(status)
    })
    .await;
    let problem = bridges
        .problems()
        .into_iter()
        .find(|p| p.kind == Kind::Lost)
        .expect("the lost connection is a problem");
    // The same port again, as a bridge restarted on the robot would be.
    let again = server_on(port).await;
    let channel = again.pose();
    until("connected again", || connected(&bridges)).await;
    until("subscribed again", || {
        bridges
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
    let back = bridges
        .problems()
        .into_iter()
        .find(|p| p.kind == Kind::Lost)
        .expect("still listed");
    assert!(back.until_ns.is_some());
}

#[tokio::test]
async fn bridge_that_cannot_be_reached_should_say_why_and_keep_trying() {
    // A port nothing listens on: take one, then let it go.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        listener.local_addr().expect("has an address").port()
    };
    let bridges = Bridges::new(Arc::new(Engine::new(100)));

    bridges
        .connect(&format!("127.0.0.1:{port}"))
        .expect("the address is fine");
    let status = until("a problem", || {
        let status = bridges.status();
        status.problem.is_some().then_some(status)
    })
    .await;

    assert_eq!(status.state, State::Connecting);
    assert_eq!(
        status.url.as_deref(),
        Some(format!("ws://127.0.0.1:{port}").as_str())
    );
    let server = server_on(port).await;
    until("connected once it is there", || connected(&bridges)).await;
    drop(server);
}

#[tokio::test]
async fn disconnect_should_let_go_of_the_bridge() {
    let mut server = server().await;
    let _pose = server.pose();
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/pose".into()],
        ..Wants::default()
    });
    assert_eq!(server.heard().await, Heard::Subscribed("/pose".into()));

    bridges.disconnect();

    assert_eq!(bridges.status().state, State::Idle);
    assert!(bridges.topics().is_empty());
    assert_eq!(server.heard().await, Heard::Unsubscribed("/pose".into()));
    until("the server sees no client", || {
        (server.handle().client_count() == 0).then_some(())
    })
    .await;
}

#[tokio::test]
async fn latest_should_show_text_and_refuse_a_topic_not_offered() {
    let server = server().await;
    let greeting = server.channel("/greeting", "std_msgs/msg/String", "string data\n");
    let _logging = logging(greeting, |_| text("hello"));
    let bridges = Bridges::new(Arc::new(Engine::new(100)));
    bridges.connect(&server.url()).expect("connects");
    until("the topic", || (!bridges.topics().is_empty()).then_some(())).await;
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec!["/greeting".into()],
        ..Wants::default()
    });

    let latest = bridges
        .latest("/greeting", None, Vec::new(), Duration::from_secs(1))
        .await
        .expect("answers");
    let missing = bridges
        .latest("/nowhere", None, Vec::new(), Duration::from_secs(1))
        .await;

    assert_eq!(
        field(&latest.message.expect("a message"), &["data"]),
        &serde_json::json!({"t": "string", "v": "hello"})
    );
    assert!(missing.is_err());
}
