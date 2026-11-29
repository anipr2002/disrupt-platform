//! A live source against real ROS: foxglove_bridge on ROS 2 Jazzy and on ROS 1 Noetic, in
//! the containers of `scripts/ros/`, each beside a fixture node whose messages are known
//! in advance (`scripts/ros/README.md`): `/fixture/greeting` and `/fixture/pose` at 10 Hz.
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

use disrupt_engine::Engine;
use disrupt_live::{Bridges, Kind, State, Wants};
use serde_json::{Value, json};

const JAZZY: &str = "ws://127.0.0.1:18765";
const NOETIC: &str = "ws://127.0.0.1:18766";
const WAIT: Duration = Duration::from_secs(30);

/// Whether to run: false only when skipping was asked for. Panics, saying how to start
/// them, when the containers are not up.
fn ros(url: &str) -> bool {
    if std::env::var_os("DISRUPT_SKIP_ROS").is_some() {
        eprintln!("skipping the tests against ROS: DISRUPT_SKIP_ROS is set");
        return false;
    }
    let address = url.trim_start_matches("ws://");
    if std::net::TcpStream::connect(address).is_err() {
        panic!(
            "nothing answers at {url}. Start the ROS containers with `docker compose -f \
             scripts/ros/compose.yaml up -d --wait`, or set DISRUPT_SKIP_ROS=1 to skip these tests"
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

/// Connects, and waits until both fixture topics are listed; says how long that took.
async fn connected(url: &str, engine: Arc<Engine>) -> (Bridges, Duration) {
    let bridges = Bridges::new(engine);
    let started = Instant::now();
    bridges.connect(url).expect("the address is fine");
    until("the fixture's topics", || {
        let topics = bridges.topics();
        let has = |name: &str| topics.iter().any(|topic| topic.topic == name);
        (has("/fixture/pose") && has("/fixture/greeting")).then_some(())
    })
    .await;
    (bridges, started.elapsed())
}

async fn latest(bridges: &Bridges, topic: &str) -> Value {
    let viewer = bridges.viewer();
    viewer.want(Wants {
        topics: vec![topic.into()],
        ..Wants::default()
    });
    let mut after = None;
    tokio::time::timeout(WAIT, async {
        loop {
            let latest = bridges
                .latest(topic, after, Vec::new(), Duration::from_secs(1))
                .await
                .expect("answers");
            if let Some(message) = latest.message {
                return message;
            }
            after = latest.seq;
        }
    })
    .await
    .expect("a message arrives")
}

/// Plots `path` and waits for `count` samples; gives their values.
async fn plotted(bridges: &Bridges, engine: &Engine, path: &str, count: u64) -> Vec<f64> {
    let viewer = bridges.viewer();
    let statuses = viewer.want(Wants {
        paths: vec![path.into()],
        ..Wants::default()
    });
    let signal = statuses[0]
        .signal
        .unwrap_or_else(|| panic!("{path} is not plotted: {:?}", statuses[0].problem));
    until("samples", || {
        (engine.appended(signal).ok()? >= count).then_some(())
    })
    .await;
    engine
        .samples_between(signal, i64::MIN, i64::MAX, 1000)
        .expect("the signal is there")
        .into_iter()
        .map(|sample| sample.value)
        .collect()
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

#[tokio::test]
async fn ros2_bridge_should_list_every_topic_with_its_schema_within_a_second() {
    if !ros(JAZZY) {
        return;
    }
    let (bridges, took) = connected(JAZZY, Arc::new(Engine::new(100))).await;

    let topics = bridges.topics();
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
    assert_eq!(bridges.status().state, State::Connected);
    assert_eq!(
        bridges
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
async fn ros2_latest_pose_should_decode_to_the_fixture_nodes_contents() {
    if !ros(JAZZY) {
        return;
    }
    let (bridges, _) = connected(JAZZY, Arc::new(Engine::new(100))).await;

    let pose = latest(&bridges, "/fixture/pose").await;
    let greeting = latest(&bridges, "/fixture/greeting").await;

    pose_should_be_the_fixtures(&pose);
    assert_eq!(
        field(&greeting, &["data"]),
        &json!({"t": "string", "v": "hello from ros 2"})
    );
}

#[tokio::test]
async fn ros2_plotted_path_should_reach_the_engine_at_the_topics_rate() {
    if !ros(JAZZY) {
        return;
    }
    let engine = Arc::new(Engine::new(100));
    let (bridges, _) = connected(JAZZY, Arc::clone(&engine)).await;

    let started = Instant::now();
    let values = plotted(&bridges, &engine, "/fixture/pose.pose.position.x", 5).await;

    assert!(values.len() >= 5);
    assert!(values.iter().all(|&x| x == 1.0), "{values:?}");
    // Five at 10 Hz take about half a second, however late the first.
    assert!(started.elapsed() < Duration::from_secs(5));
    let rate = until("a rate while plotted", || {
        bridges
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/fixture/pose")
            .and_then(|topic| topic.rate_hz)
    })
    .await;
    assert!((5.0..=15.0).contains(&rate), "{rate}");
}

#[tokio::test]
async fn ros2_rosout_history_replayed_on_subscribing_should_not_count_toward_its_rate() {
    if !ros(JAZZY) {
        return;
    }
    let (bridges, _) = connected(JAZZY, Arc::new(Engine::new(100))).await;
    let viewer = bridges.viewer();

    viewer.want(Wants {
        all: true,
        ..Wants::default()
    });
    // `/rosout` keeps a thousand messages for late subscribers, sent at once.
    until("/rosout's history", || {
        bridges
            .topics()
            .into_iter()
            .find(|topic| topic.topic == "/rosout" && topic.messages > 0)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let rosout = bridges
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
    let (bridges, _) = connected(JAZZY, Arc::new(Engine::new(100))).await;

    let warning = until("the bridge's depth read", || {
        bridges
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
async fn ros1_bridge_should_list_decode_and_plot_the_fixtures_pose() {
    if !ros(NOETIC) {
        return;
    }
    let engine = Arc::new(Engine::new(100));
    let (bridges, took) = connected(NOETIC, Arc::clone(&engine)).await;

    let pose_topic = bridges
        .topics()
        .into_iter()
        .find(|topic| topic.topic == "/fixture/pose")
        .expect("listed");
    let pose = latest(&bridges, "/fixture/pose").await;
    let greeting = latest(&bridges, "/fixture/greeting").await;
    let values = plotted(&bridges, &engine, "/fixture/pose.pose.position.z", 3).await;

    assert_eq!(
        (
            pose_topic.schema.as_str(),
            pose_topic.encoding.as_str(),
            pose_topic.schema_encoding.as_str()
        ),
        ("geometry_msgs/PoseStamped", "ros1", "ros1msg")
    );
    assert!(took < Duration::from_secs(1), "topics took {took:?}");
    pose_should_be_the_fixtures(&pose);
    assert_eq!(
        field(&greeting, &["data"]),
        &json!({"t": "string", "v": "hello from ros 1"})
    );
    assert!(values.iter().all(|&z| z == 3.0), "{values:?}");
    // A ROS 1 bridge's queue is fixed in its code: nothing to say about it.
    assert!(
        !bridges
            .problems()
            .iter()
            .any(|problem| problem.kind == Kind::KeepsOne)
    );
}
