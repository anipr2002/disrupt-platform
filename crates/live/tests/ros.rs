//! A live source against real ROS: foxglove_bridge on ROS 2 Jazzy and on ROS 1 Noetic, and
//! rosbridge on both, in the containers of `scripts/ros/`, each beside a fixture node whose
//! messages, service and parameter are known in advance (`scripts/ros/README.md`):
//! `/fixture/greeting` and `/fixture/pose` at 10 Hz, `/fixture/echo_in` repeated on
//! `/fixture/echo_out`, the service `/fixture/set_flag` and the parameter `greeting`.
//!
//! The containers are shared with other work and are not started here, since starting
//! them from this checkout's copy of `scripts/ros/` could rebuild them under someone
//! else's tests. Start them with `docker compose -f scripts/ros/compose.yaml up -d --wait`
//! (or run `cargo test -p disrupt-foxglove-ws --test ros`, which does). With
//! `DISRUPT_SKIP_ROS=1` set, these tests pass without running.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::{Engine, SignalId};
use disrupt_live::processor::Answer;
use disrupt_live::{
    BridgeChecks, Parameter, ProblemKind as Kind, Protocol, Sources, State, Viewer,
};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(30);

/// Held shared for the first seconds of each connection that asks the bridge how many
/// messages it keeps, and alone by a test measuring a rate: foxglove_bridge on Jazzy
/// sends nothing to any client for about a second while it answers. This app asks a
/// bridge once and remembers (`disrupt_live::checks`), and every connection here
/// shares [`CHECKS`], so only its priming and the test of the warning itself ask. Other
/// programs on the shared containers (another checkout's tests, the end-to-end suite of
/// a ROS bridge, a person's app) can still ask, and this cannot hold them back.
static QUIET: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// How long a connection that asked is new.
const SETTLING: Duration = Duration::from_secs(3);

/// What the bridges said about how many messages they keep, shared by every connection
/// here, so that the Jazzy bridge is asked once for the whole run ([`checks`]).
static CHECKS: tokio::sync::OnceCell<Arc<BridgeChecks>> = tokio::sync::OnceCell::const_new();

/// [`CHECKS`], with the Jazzy bridge asked the first time, while no rate is measured.
async fn checks() -> Arc<BridgeChecks> {
    CHECKS
        .get_or_init(|| async {
            let checks = Arc::new(BridgeChecks::off());
            let _asking = QUIET.write().await;
            let sources = Sources::remembering(Arc::new(Engine::new(100)), Arc::clone(&checks))
                .expect("the processors start");
            sources
                .connect(JAZZY.protocol, JAZZY.url)
                .expect("the address is fine");
            until("the Jazzy bridge asked once", || checks.recall(JAZZY.url)).await;
            sources.close();
            tokio::time::sleep(SETTLING).await;
            checks
        })
        .await
        .clone()
}

/// One of the bridges in the containers, and how its ROS names things.
#[derive(Clone, Copy)]
struct Bridge {
    protocol: Protocol,
    url: &'static str,
    /// What the fixture's greeting says.
    hello: &'static str,
    /// The fixture's pose type, as this bridge names it.
    pose_type: &'static str,
    /// The type of a string message, as this bridge names it.
    string: &'static str,
    /// The fixture node's parameter, as this bridge names it.
    parameter: &'static str,
}

const JAZZY: Bridge = Bridge {
    protocol: Protocol::Foxglove,
    url: "ws://127.0.0.1:18765",
    hello: "hello from ros 2",
    pose_type: "geometry_msgs/msg/PoseStamped",
    string: "std_msgs/msg/String",
    parameter: "/fixture.greeting",
};

const NOETIC: Bridge = Bridge {
    protocol: Protocol::Foxglove,
    url: "ws://127.0.0.1:18766",
    hello: "hello from ros 1",
    pose_type: "geometry_msgs/PoseStamped",
    string: "std_msgs/String",
    parameter: "/fixture/greeting",
};

const JAZZY_ROSBRIDGE: Bridge = Bridge {
    protocol: Protocol::Rosbridge,
    url: "ws://127.0.0.1:19090",
    hello: "hello from ros 2",
    pose_type: "geometry_msgs/msg/PoseStamped",
    string: "std_msgs/msg/String",
    parameter: "/fixture:greeting",
};

const NOETIC_ROSBRIDGE: Bridge = Bridge {
    protocol: Protocol::Rosbridge,
    url: "ws://127.0.0.1:19091",
    hello: "hello from ros 1",
    pose_type: "geometry_msgs/PoseStamped",
    string: "std_msgs/String",
    parameter: "/fixture/greeting",
};

/// Whether to run: false only when skipping was asked for. Panics, saying how to start
/// them, when the containers are not up.
fn ros(bridge: Bridge) -> bool {
    if std::env::var_os("DISRUPT_SKIP_ROS").is_some() {
        eprintln!("skipping the tests against ROS: DISRUPT_SKIP_ROS is set");
        return false;
    }
    let address = bridge.url.trim_start_matches("ws://");
    if std::net::TcpStream::connect(address).is_err() {
        panic!(
            "nothing answers at {}. Start the ROS containers with `docker compose -f \
             scripts/ros/compose.yaml up -d --wait`, or set DISRUPT_SKIP_ROS=1 to skip these tests",
            bridge.url
        );
    }
    true
}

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

fn field<'a>(message: &'a Value, path: &[&str]) -> &'a Value {
    path.iter().fold(message, |node, name| {
        node["fields"]
            .as_array()
            .and_then(|fields| fields.iter().find(|f| f[0] == *name))
            .map(|f| &f[1])
            .unwrap_or_else(|| panic!("no field {name} in {node}"))
    })
}

/// Connects, as the app does to a bridge it has asked before, and waits until both
/// fixture topics are listed; says how long that took.
async fn connected(bridge: Bridge, engine: Arc<Engine>) -> (Sources, Duration) {
    let sources = Sources::remembering(engine, checks().await).expect("the processors start");
    listed(sources, bridge).await
}

/// Connects as the app does to a bridge it has never asked, which it then asks.
async fn connected_asking(bridge: Bridge, engine: Arc<Engine>) -> (Sources, Duration) {
    let new = QUIET.read().await;
    tokio::spawn(async move {
        tokio::time::sleep(SETTLING).await;
        drop(new);
    });
    let sources = Sources::new(engine).expect("the processors start");
    listed(sources, bridge).await
}

async fn listed(sources: Sources, bridge: Bridge) -> (Sources, Duration) {
    let started = Instant::now();
    sources
        .connect(bridge.protocol, bridge.url)
        .expect("the address is fine");
    until("the fixture's topics", || {
        let topics = sources.topics();
        let has = |name: &str| {
            topics
                .iter()
                .any(|topic| topic.topic == name && topic.problem.is_none())
        };
        (has("/fixture/pose") && has("/fixture/greeting")).then_some(())
    })
    .await;
    (sources, started.elapsed())
}

async fn ask(viewer: &Viewer, panel: &str, processor: &str, body: Value) -> Value {
    match viewer.ask(panel, processor, body).await.expect("answers") {
        (_, Answer::Json(json)) => json,
        (_, Answer::Binary(bytes)) => panic!("{} bytes, not JSON", bytes.len()),
    }
}

/// The next message on `topic` that `accept` takes, as Raw Messages shows it.
async fn message_where(
    viewer: &Viewer,
    topic: &str,
    mut accept: impl FnMut(&Value) -> bool,
) -> Value {
    viewer.want(topic, vec![topic.into()]);
    let mut after = Value::Null;
    tokio::time::timeout(WAIT, async {
        loop {
            let body = if after.is_null() {
                json!({"topic": topic})
            } else {
                json!({"topic": topic, "after": after})
            };
            let latest = ask(viewer, topic, "raw_messages", body).await;
            if latest["message"].is_object() && accept(&latest["message"]) {
                return latest["message"].clone();
            }
            after = latest["seq"].clone();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no message on {topic} within {WAIT:?}"))
}

async fn latest(sources: &Sources, topic: &str) -> Value {
    let viewer = sources.viewer();
    message_where(&viewer, topic, |_| true).await
}

/// Plots `path` and waits for `count` samples; gives their values.
async fn plotted(sources: &Sources, engine: &Engine, path: &str, count: u64) -> Vec<f64> {
    let viewer = sources.viewer();
    let topic = path.split('.').next().expect("a topic");
    viewer.want("plot", vec![topic.into()]);
    let answer = ask(&viewer, "plot", "plot", json!({"paths": [path]})).await;
    let signal = answer["plots"][0]["signal"]
        .as_u64()
        .unwrap_or_else(|| panic!("{path} is not plotted: {answer}"));
    let signal = SignalId(u32::try_from(signal).expect("fits"));
    until("samples", || {
        (engine.appended(signal).ok()? >= count).then_some(())
    })
    .await;
    let values = engine
        .samples_between(signal, i64::MIN, i64::MAX, 1000)
        .expect("the signal is there")
        .into_iter()
        .map(|sample| sample.value)
        .collect();
    drop(viewer);
    values
}

fn pose_should_be_the_fixtures(pose: &Value) {
    assert_eq!(
        field(pose, &["header", "frame_id"]),
        &json!({"t": "string", "v": "map"})
    );
    assert_eq!(field(pose, &["header", "stamp", "sec"])["v"], "1");
    assert_eq!(field(pose, &["header", "stamp", "nsec"])["v"], "2");
    for (axis, value) in [("x", 1.0), ("y", 2.0), ("z", 3.0)] {
        assert_eq!(
            field(pose, &["pose", "position", axis])["v"],
            value,
            "{axis}"
        );
    }
    for (axis, value) in [("x", 0.0), ("y", 0.0), ("z", 0.0), ("w", 1.0)] {
        assert_eq!(
            field(pose, &["pose", "orientation", axis])["v"],
            value,
            "{axis}"
        );
    }
}

/// Lists the fixture's topics with their types, and decodes its pose and greeting.
async fn lists_and_decodes(bridge: Bridge) -> Duration {
    let (sources, took) = connected(bridge, Arc::new(Engine::new(100))).await;

    let topics = sources.topics();
    let pose_topic = topics
        .iter()
        .find(|topic| topic.topic == "/fixture/pose")
        .expect("listed");
    let pose = latest(&sources, "/fixture/pose").await;
    let greeting = latest(&sources, "/fixture/greeting").await;

    assert_eq!(pose_topic.schema, bridge.pose_type);
    assert_eq!(sources.status().state, State::Connected);
    pose_should_be_the_fixtures(&pose);
    assert_eq!(
        field(&greeting, &["data"]),
        &json!({"t": "string", "v": bridge.hello})
    );
    took
}

/// Plots the fixture's pose and checks its numbers and rate.
async fn plots(bridge: Bridge) {
    let engine = Arc::new(Engine::new(100));
    let (sources, _) = connected(bridge, Arc::clone(&engine)).await;

    let started = Instant::now();
    let values = plotted(&sources, &engine, "/fixture/pose.pose.position.z", 5).await;

    assert!(values.len() >= 5);
    assert!(values.iter().all(|&z| z == 3.0), "{values:?}");
    // Five at 10 Hz take about half a second, however late the first.
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// Publishes on `/fixture/echo_in` until the node's echo comes back on
/// `/fixture/echo_out`: a new publisher takes a moment to be matched, and what is
/// published before then is lost.
async fn publishes_and_hears_the_echo(bridge: Bridge) {
    let (sources, _) = connected(bridge, Arc::new(Engine::new(100))).await;
    let viewer = sources.viewer();
    viewer.want("echo", vec!["/fixture/echo_out".into()]);
    let said = format!("ping {}", std::process::id());
    let expected = format!("echo: {said}");

    let back = tokio::time::timeout(WAIT, async {
        loop {
            sources
                .publish(
                    "/fixture/echo_in",
                    Some(bridge.string),
                    &json!({"data": said}),
                )
                .await
                .expect("published");
            let heard = tokio::time::timeout(
                Duration::from_millis(1500),
                message_where(&viewer, "/fixture/echo_out", |message| {
                    field(message, &["data"])["v"] == expected.as_str()
                }),
            )
            .await;
            if let Ok(message) = heard {
                return message;
            }
        }
    })
    .await
    .expect("the node echoed what was published");

    assert_eq!(field(&back, &["data"])["v"], expected.as_str());
    let stopped = sources.stop().await;
    assert_eq!(stopped.unadvertised, ["/fixture/echo_in"]);
    assert!(stopped.failed.is_empty(), "{:?}", stopped.failed);
}

/// Calls the fixture's `set_flag` service.
async fn calls_the_service(bridge: Bridge) {
    let (sources, _) = connected(bridge, Arc::new(Engine::new(100))).await;
    // A bridge lists services a moment after its topics.
    let called = tokio::time::timeout(WAIT, async {
        loop {
            match sources
                .call("/fixture/set_flag", &json!({"data": true}))
                .await
            {
                Ok(called) => return called,
                Err(error) if error.to_string().contains("offers no service") => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .expect("the service answers");

    assert_eq!(called.response["success"], true, "{}", called.response);
    assert_eq!(called.response["message"], "flag on", "{}", called.response);
}

/// Sets the fixture node's parameter to something new and reads it back.
async fn sets_and_reads_the_parameter(bridge: Bridge) {
    let (sources, _) = connected(bridge, Arc::new(Engine::new(100))).await;
    let wanted = format!("set at {:?}", std::time::SystemTime::now());

    let before = sources
        .parameters(&[bridge.parameter.to_string()])
        .await
        .expect("reads");
    let set = sources
        .set_parameters(&[Parameter {
            name: bridge.parameter.into(),
            value: Some(json!(wanted)),
        }])
        .await
        .expect("sets");
    let read = sources
        .parameters(&[bridge.parameter.to_string()])
        .await
        .expect("reads");

    assert!(
        before[0].value.as_ref().is_some_and(Value::is_string),
        "{before:?}"
    );
    assert_eq!(set[0].value, Some(json!(wanted)));
    assert_eq!(
        read,
        [Parameter {
            name: bridge.parameter.into(),
            value: Some(json!(wanted)),
        }]
    );
}

// ── foxglove_bridge on ROS 2 ──────────────────────────────────────────────────────

#[tokio::test]
async fn ros2_bridge_should_list_every_topic_with_its_schema_within_a_second() {
    if !ros(JAZZY) {
        return;
    }
    let (sources, took) = connected(JAZZY, Arc::new(Engine::new(100))).await;

    let topics = sources.topics();
    let pose = topics
        .iter()
        .find(|topic| topic.topic == "/fixture/pose")
        .expect("listed");
    assert_eq!(
        (
            pose.schema.as_str(),
            pose.encoding.as_str(),
            pose.schema_encoding.as_str()
        ),
        ("geometry_msgs/msg/PoseStamped", "cdr", "ros2msg")
    );
    assert_eq!(pose.problem, None);
    assert_eq!(
        sources
            .status()
            .server
            .and_then(|server| server.ros_distro)
            .as_deref(),
        Some("jazzy")
    );
    assert!(took < Duration::from_secs(1), "topics took {took:?}");
    eprintln!("ROS 2: the fixture's topics listed {took:?} after connecting");
}

#[tokio::test]
async fn ros2_bridge_should_decode_the_fixture_nodes_messages() {
    if !ros(JAZZY) {
        return;
    }
    lists_and_decodes(JAZZY).await;
}

#[tokio::test]
async fn ros2_bridge_should_plot_a_path_at_the_topics_rate() {
    if !ros(JAZZY) {
        return;
    }
    let engine = Arc::new(Engine::new(100));
    let (sources, _) = connected(JAZZY, Arc::clone(&engine)).await;
    let viewer = sources.viewer();
    viewer.want("plot", vec!["/fixture/pose".into()]);
    ask(
        &viewer,
        "plot",
        "plot",
        json!({"paths": ["/fixture/pose.pose.position.x"]}),
    )
    .await;

    plots(JAZZY).await;
    // A rate counts every arrival of the last five seconds, so it is read once five
    // seconds have passed with no connection here asking the bridge (`QUIET`).
    let _quiet = QUIET.write().await;
    tokio::time::sleep(Duration::from_millis(5500)).await;
    let rate = until("a rate while plotted", || {
        sources
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/fixture/pose")
            .and_then(|topic| topic.rate_hz)
    })
    .await;
    assert!((5.0..=15.0).contains(&rate), "{rate}");
}

#[tokio::test]
async fn ros2_bridge_should_echo_a_message_published_here() {
    if !ros(JAZZY) {
        return;
    }
    publishes_and_hears_the_echo(JAZZY).await;
}

#[tokio::test]
async fn ros2_bridge_should_call_a_service() {
    if !ros(JAZZY) {
        return;
    }
    calls_the_service(JAZZY).await;
}

#[tokio::test]
async fn ros2_bridge_should_set_a_parameter_and_read_it_back() {
    if !ros(JAZZY) {
        return;
    }
    sets_and_reads_the_parameter(JAZZY).await;
}

#[tokio::test]
async fn ros2_rosout_history_replayed_on_subscribing_should_not_count_toward_its_rate() {
    if !ros(JAZZY) {
        return;
    }
    let (sources, _) = connected(JAZZY, Arc::new(Engine::new(100))).await;
    let viewer = sources.viewer();
    // With no connection here asking the bridge (`QUIET`), which would hold the history back beyond the time
    // a rate leaves out after subscribing.
    let _quiet = QUIET.write().await;

    viewer.want("log", vec!["/rosout".into()]);
    // `/rosout` keeps a thousand messages for late subscribers, sent at once.
    until("/rosout's history", || {
        sources
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/rosout" && topic.messages > 0)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let rosout = sources
        .topics()
        .into_iter()
        .find(|topic| topic.topic == "/rosout")
        .expect("listed");
    assert!(
        rosout.rate_hz.is_none_or(|rate| rate < 100.0),
        "{:?} a second from {} messages",
        rosout.rate_hz,
        rosout.messages
    );
}

#[tokio::test]
async fn ros2_bridge_keeping_one_message_per_topic_should_be_named_with_the_fix() {
    if !ros(JAZZY) {
        return;
    }
    let (sources, _) = connected_asking(JAZZY, Arc::new(Engine::new(100))).await;

    let warning = until("the bridge's depth read", || {
        sources
            .problems()
            .into_iter()
            .find(|problem| problem.kind == Kind::KeepsOne)
    })
    .await;

    assert!(
        warning.message.contains("min_qos_depth:=1000"),
        "{}",
        warning.message
    );
    // Both bridges in the container list each other's services, and their ports are
    // forwarded, so which one was reached cannot be told; the one that keeps one is named.
    assert!(
        warning.message.contains("`foxglove_bridge` keeps 1"),
        "{}",
        warning.message
    );
}

#[tokio::test]
async fn ros2_bridge_asked_before_should_be_shown_without_asking_again() {
    if !ros(JAZZY) {
        return;
    }
    let checks = checks().await;
    let before = checks.recall(JAZZY.url).expect("asked once");
    let (sources, _) = connected(JAZZY, Arc::new(Engine::new(100))).await;

    let warning = until("what it said, remembered", || {
        sources
            .problems()
            .into_iter()
            .find(|problem| problem.kind == Kind::KeepsOne)
    })
    .await;
    // The bridge's services are listed by now; asking would be under way.
    tokio::time::sleep(Duration::from_secs(1)).await;

    assert_eq!(
        checks.recall(JAZZY.url),
        Some(before.clone()),
        "asked again"
    );
    assert_eq!(
        warning.action,
        Some(disrupt_live::ProblemAction::CheckBridge {
            checked_ns: Some(before.checked_ns)
        })
    );
}

// ── foxglove_bridge on ROS 1 ──────────────────────────────────────────────────────

#[tokio::test]
async fn ros1_bridge_should_list_and_decode_the_fixtures_messages_within_a_second() {
    if !ros(NOETIC) {
        return;
    }
    let took = lists_and_decodes(NOETIC).await;
    assert!(took < Duration::from_secs(1), "topics took {took:?}");
}

#[tokio::test]
async fn ros1_bridge_should_plot_a_path_and_say_nothing_about_its_queue() {
    if !ros(NOETIC) {
        return;
    }
    plots(NOETIC).await;
    let (sources, _) = connected(NOETIC, Arc::new(Engine::new(100))).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    // A ROS 1 bridge's queue is fixed in its code: nothing to say about it.
    assert!(
        !sources
            .problems()
            .iter()
            .any(|problem| problem.kind == Kind::KeepsOne)
    );
}

#[tokio::test]
async fn ros1_bridge_should_echo_a_message_published_here() {
    if !ros(NOETIC) {
        return;
    }
    publishes_and_hears_the_echo(NOETIC).await;
}

#[tokio::test]
async fn ros1_bridge_should_call_a_service() {
    if !ros(NOETIC) {
        return;
    }
    calls_the_service(NOETIC).await;
}

#[tokio::test]
async fn ros1_bridge_should_set_a_parameter_and_read_it_back() {
    if !ros(NOETIC) {
        return;
    }
    sets_and_reads_the_parameter(NOETIC).await;
}

// ── rosbridge on ROS 2 ────────────────────────────────────────────────────────────

#[tokio::test]
async fn ros2_rosbridge_should_list_and_decode_the_fixtures_messages() {
    if !ros(JAZZY_ROSBRIDGE) {
        return;
    }
    let took = lists_and_decodes(JAZZY_ROSBRIDGE).await;
    eprintln!("rosbridge on ROS 2: the fixture's topics listed {took:?} after connecting");
}

#[tokio::test]
async fn ros2_rosbridge_should_plot_a_path() {
    if !ros(JAZZY_ROSBRIDGE) {
        return;
    }
    plots(JAZZY_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros2_rosbridge_should_echo_a_message_published_here() {
    if !ros(JAZZY_ROSBRIDGE) {
        return;
    }
    publishes_and_hears_the_echo(JAZZY_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros2_rosbridge_should_call_a_service() {
    if !ros(JAZZY_ROSBRIDGE) {
        return;
    }
    calls_the_service(JAZZY_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros2_rosbridge_should_set_a_parameter_and_read_it_back() {
    if !ros(JAZZY_ROSBRIDGE) {
        return;
    }
    sets_and_reads_the_parameter(JAZZY_ROSBRIDGE).await;
}

// ── rosbridge on ROS 1 ────────────────────────────────────────────────────────────

#[tokio::test]
async fn ros1_rosbridge_should_list_and_decode_the_fixtures_messages() {
    if !ros(NOETIC_ROSBRIDGE) {
        return;
    }
    let took = lists_and_decodes(NOETIC_ROSBRIDGE).await;
    eprintln!("rosbridge on ROS 1: the fixture's topics listed {took:?} after connecting");
}

#[tokio::test]
async fn ros1_rosbridge_should_plot_a_path() {
    if !ros(NOETIC_ROSBRIDGE) {
        return;
    }
    plots(NOETIC_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros1_rosbridge_should_echo_a_message_published_here() {
    if !ros(NOETIC_ROSBRIDGE) {
        return;
    }
    publishes_and_hears_the_echo(NOETIC_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros1_rosbridge_should_call_a_service() {
    if !ros(NOETIC_ROSBRIDGE) {
        return;
    }
    calls_the_service(NOETIC_ROSBRIDGE).await;
}

#[tokio::test]
async fn ros1_rosbridge_should_set_a_parameter_and_read_it_back() {
    if !ros(NOETIC_ROSBRIDGE) {
        return;
    }
    sets_and_reads_the_parameter(NOETIC_ROSBRIDGE).await;
}

/// Topic Graph's graph of the bridge, once it shows the fixture node publishing its
/// greeting and answering its service.
async fn graph_of(bridge: Bridge) -> Value {
    let (sources, _) = connected(bridge, Arc::new(Engine::new(100))).await;
    let viewer = sources.viewer();
    // Subscribing makes the bridge's own node change the ROS graph, which foxglove_bridge
    // must see before it sends more than the empty graph it first answers with.
    viewer.want("raw", vec!["/fixture/greeting".into()]);
    let mut last = Value::Null;
    let found = tokio::time::timeout(WAIT, async {
        loop {
            let answer = ask(&viewer, "graph", "topic_graph", json!({})).await;
            let has = |list: &str, name: &str, ends: &str| {
                answer[list].as_array().is_some_and(|items| {
                    items.iter().any(|item| {
                        item["name"] == name
                            && item[ends]
                                .as_array()
                                .is_some_and(|ids| ids.iter().any(|id| id == "/fixture"))
                    })
                })
            };
            if answer["state"] == "graph"
                && has("topics", "/fixture/greeting", "publishers")
                && has("services", "/fixture/set_flag", "providers")
            {
                return answer;
            }
            last = answer;
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    found.unwrap_or_else(|_| panic!("no graph with the fixture node within {WAIT:?}: {last}"))
}

#[tokio::test]
async fn ros2_bridge_should_give_the_connection_graph_of_its_nodes() {
    if ros(JAZZY) {
        let graph = graph_of(JAZZY).await;
        assert!(graph["revision"].as_u64().is_some_and(|r| r >= 1));
    }
}

#[tokio::test]
async fn ros1_bridge_should_give_the_connection_graph_of_its_nodes() {
    if ros(NOETIC) {
        graph_of(NOETIC).await;
    }
}

#[tokio::test]
async fn ros2_rosbridge_should_give_the_graph_rosapi_gives() {
    if ros(JAZZY_ROSBRIDGE) {
        graph_of(JAZZY_ROSBRIDGE).await;
    }
}

#[tokio::test]
async fn ros1_rosbridge_should_give_the_graph_rosapi_gives() {
    if ros(NOETIC_ROSBRIDGE) {
        graph_of(NOETIC_ROSBRIDGE).await;
    }
}
