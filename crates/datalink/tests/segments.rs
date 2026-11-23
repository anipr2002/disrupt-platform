//! What a vision service finds in 3D, through the data link: asked for live the way the
//! Scene asks, looked back at, recorded, and played back at the moment asked, against a
//! real viam-server running Disrupt's simulated segmenter.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use disrupt_agent::Desk;
use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use disrupt_machine::{Connector, State, VISION};
use disrupt_recorder::{Machine, Recordings};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SOON: Duration = Duration::from_secs(30);

const COMPONENTS: &str = r#"[
    { "name": "cam", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "attributes": { "width": 320, "height": 240 } }
]"#;

/// The segmenter, with a crate and a cup whose centre is `cup_z` millimetres along z.
fn services(cup_z: f64) -> String {
    format!(
        r#"[
        {{ "name": "segmenter", "api": "rdk:service:vision", "model": "disrupt:sim:segments",
           "attributes": {{ "camera_name": "cam", "objects": [
             {{ "label": "crate", "translation": {{ "x": 100, "y": -50, "z": 600 }},
                "box": {{ "x": 200, "y": 100, "z": 40 }}, "spacing": 20 }},
             {{ "label": "cup", "translation": {{ "x": -150, "y": 0, "z": {cup_z} }},
                "box": {{ "x": 80, "y": 80, "z": 100 }} }} ] }} }}
    ]"#
    )
}

/// A data link recording into a folder of its own.
struct Rig {
    _folder: tempfile::TempDir,
    connector: Arc<Connector>,
    recordings: Arc<Recordings>,
    port: u16,
}

async fn rig() -> Rig {
    let folder = tempfile::tempdir().expect("temporary folder");
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(Connector::new(Arc::clone(&engine), Duration::from_secs(60)));
    let recordings = Arc::new(
        Recordings::start(
            folder.path(),
            u64::MAX,
            Arc::clone(&engine),
            Arc::new(Desk::default()),
            Arc::clone(&connector) as Arc<dyn Machine>,
        )
        .expect("recording starts"),
    );
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector: Arc::clone(&connector),
        agents: disrupt_datalink::Agents {
            desk: Arc::new(Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::clone(&recordings),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::new(Drawings::default()),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    Rig {
        _folder: folder,
        connector,
        recordings,
        port,
    }
}

async fn connected(rig: &Rig, machine: &support::FakeMachine) {
    rig.connector.connect(&machine.address, None);
    let ready = || {
        let status = rig.connector.status();
        status.state == State::Connected && status.resources.iter().any(|r| r.api == VISION)
    };
    assert!(support::eventually(SOON, ready).await, "connects");
}

async fn open(port: u16, query: &str) -> Socket {
    let (socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret{query}"))
            .await
            .expect("connects");
    socket
}

async fn send(socket: &mut Socket, request: &str) -> Message {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
    tokio::time::timeout(SOON, socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message")
}

async fn exchange(socket: &mut Socket, request: &str) -> Value {
    let reply = send(socket, request).await;
    let Message::Text(text) = reply else {
        panic!("expected text, got {reply:?}");
    };
    serde_json::from_str(text.as_str()).expect("the reply is JSON")
}

/// A segments message, read: when they were taken, the JSON, and the points.
struct Found {
    t_ns: i64,
    header: Value,
    points: Vec<[f32; 3]>,
}

impl Found {
    fn labels(&self) -> Vec<&str> {
        self.header["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .map(|o| o["label"].as_str().expect("a label"))
            .collect()
    }

    /// Where the box of the object labelled `label` is centred, along z.
    fn z_of(&self, label: &str) -> f64 {
        self.header["objects"]
            .as_array()
            .expect("objects")
            .iter()
            .find(|o| o["label"] == label)
            .expect("the object")["geometries"][0]["center"]["z"]
            .as_f64()
            .expect("a number")
    }
}

async fn segments(socket: &mut Socket, request: &str) -> Found {
    let reply = send(socket, request).await;
    let Message::Binary(bytes) = reply else {
        panic!("expected segments, got {reply:?}");
    };
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    assert_eq!(&bytes[0..4], b"DSG1");
    let length = u32_at(16) as usize;
    let header: Value = serde_json::from_slice(&bytes[20..20 + length]).expect("JSON");
    let start = (20 + length).div_ceil(4) * 4;
    let points = bytes[start..]
        .as_chunks::<12>()
        .0
        .iter()
        .map(|p| {
            let f = |at: usize| f32::from_le_bytes(p[at..at + 4].try_into().expect("4 bytes"));
            [f(0), f(4), f(8)]
        })
        .collect();
    Found {
        t_ns: i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")),
        header,
        points,
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .try_into()
        .expect("fits")
}

const LIVE: &str =
    r#"{"type":"segments","id":2,"camera":"cam","service":"segmenter","points":100000}"#;

#[tokio::test(flavor = "multi_thread")]
async fn segmenters_should_name_the_camera_and_its_segmenting_service() {
    let rig = rig().await;
    let machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;

    let reply = exchange(&mut socket, r#"{"type":"segmenters","id":1}"#).await;

    assert_eq!(
        reply,
        serde_json::json!({ "type": "segmenters", "id": 1,
            "cameras": [{ "camera": "cam", "services": ["segmenter"] }] })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_send_each_objects_box_label_and_points_live() {
    let rig = rig().await;
    let machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;

    let found = segments(&mut socket, LIVE).await;

    assert_eq!(found.labels(), ["crate", "cup"]);
    assert_eq!(found.header["service"], "segmenter");
    assert_eq!(
        found.header["objects"][0]["geometries"][0]["shape"],
        serde_json::json!({ "kind": "box", "x": 200.0, "y": 100.0, "z": 40.0 })
    );
    let sent: u64 = found.header["objects"]
        .as_array()
        .expect("objects")
        .iter()
        .map(|o| o["points"].as_u64().expect("a count"))
        .sum();
    assert_eq!(sent as usize, found.points.len());
    // The crate's points first, in metres: all within its box, 0.6 m in front.
    let crate_points = found.header["objects"][0]["points"]
        .as_u64()
        .expect("a count") as usize;
    assert!(
        found.points[..crate_points]
            .iter()
            .all(|p| (p[2] - 0.6).abs() <= 0.02 + 1e-4),
        "a crate point is outside its box"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_send_no_more_points_than_asked_for() {
    let rig = rig().await;
    let machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;

    let found = segments(
        &mut socket,
        r#"{"type":"segments","id":2,"camera":"cam","service":"segmenter","points":100}"#,
    )
    .await;

    assert!(found.points.len() <= 100, "{} sent", found.points.len());
    assert!(found.header["objects"][0]["of"].as_u64() > Some(100));
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_be_looked_back_at_as_kept() {
    let rig = rig().await;
    let machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;
    let live = segments(&mut socket, LIVE).await;

    let back = segments(
        &mut socket,
        &format!(
            r#"{{"type":"segments","id":3,"camera":"cam","points":100000,"at_ns":"{}"}}"#,
            live.t_ns
        ),
    )
    .await;

    assert_eq!(
        (back.t_ns, back.labels()),
        (live.t_ns, vec!["crate", "cup"])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_live_should_need_a_service() {
    let rig = rig().await;
    let machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;

    let reply = exchange(
        &mut socket,
        r#"{"type":"segments","id":4,"camera":"cam","points":100}"#,
    )
    .await;

    assert_eq!(
        reply,
        serde_json::json!({ "type": "error", "id": 4,
            "message": "name the vision service to find objects with" })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_give_the_segments_found_by_the_moment_asked() {
    let rig = rig().await;
    let mut machine =
        support::FakeMachine::start_with_module_and_services(&services(500.0), COMPONENTS);
    connected(&rig, &machine).await;
    let mut socket = open(rig.port, "").await;
    let before = segments(&mut socket, LIVE).await;
    assert_eq!(before.z_of("cup"), 500.0);
    // The cup is moved: viam-server builds the service again from the new file.
    machine.configure_services(&services(300.0), COMPONENTS);
    let mut after = segments(&mut socket, LIVE).await;
    let deadline = std::time::Instant::now() + SOON;
    while after.z_of("cup") != 300.0 || after.t_ns - before.t_ns < 500_000_000 {
        assert!(std::time::Instant::now() < deadline, "the cup never moved");
        tokio::time::sleep(Duration::from_millis(100)).await;
        after = segments(&mut socket, LIVE).await;
    }
    // Asked for again until one moved is kept, half a second after the last kept.
    let between = now_ns();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let moved = segments(&mut socket, LIVE).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let file = rig
        .recordings
        .status()
        .auto
        .expect("a recording is going")
        .file;
    rig.connector.disconnect();
    assert!(
        support::eventually(SOON, || rig.recordings.status().auto.is_none()).await,
        "the recording ends"
    );
    let mut playback = open(
        rig.port,
        &format!(
            "&recording={}",
            file.replace('%', "%25").replace(' ', "%20")
        ),
    )
    .await;

    let listed = exchange(&mut playback, r#"{"type":"segmenters","id":5}"#).await;
    let ask = |at: i64| {
        format!(r#"{{"type":"segments","id":6,"camera":"cam","points":100000,"at_ns":"{at}"}}"#)
    };
    let first = segments(&mut playback, &ask(before.t_ns)).await;
    let last = segments(&mut playback, &ask(moved.t_ns)).await;

    assert_eq!(
        listed["cameras"],
        serde_json::json!([{ "camera": "cam", "services": [] }])
    );
    assert_eq!(
        (
            first.t_ns,
            first.z_of("cup"),
            first.header["service"].clone()
        ),
        (before.t_ns, 500.0, Value::from("segmenter"))
    );
    assert!(
        last.t_ns > between,
        "the newest kept is from before the cup moved"
    );
    assert_eq!(last.z_of("cup"), 300.0);
    assert!(!last.points.is_empty());
}
