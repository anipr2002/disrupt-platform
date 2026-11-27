//! Recording a real machine through the data link, and playing the recording back on a
//! connection of its own, the way a renderer does.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::Duration;

use disrupt_agent::Desk;
use disrupt_engine::Engine;
use disrupt_machine::Connector;
use disrupt_recorder::{Machine, Recordings};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A data link that records into `folder`. Returns its port.
async fn start_server(folder: &std::path::Path) -> u16 {
    start_server_with_desk(folder).await.0
}

/// A data link that records into `folder`. Returns its port and the desk agents'
/// calls are kept on.
async fn start_server_with_desk(folder: &std::path::Path) -> (u16, Arc<Desk>) {
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(Connector::new(Arc::clone(&engine), Duration::from_secs(60)));
    let desk = Arc::new(Desk::default());
    let recordings = Recordings::start(
        folder,
        u64::MAX,
        Arc::clone(&engine),
        Arc::clone(&desk),
        Arc::clone(&connector) as Arc<dyn Machine>,
    )
    .expect("recording starts");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector,
        agents: disrupt_datalink::Agents {
            desk: Arc::clone(&desk),
            command: None,
            problem: None,
        },
        recordings: Arc::new(recordings),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    (port, desk)
}

async fn open(port: u16, query: &str) -> Socket {
    let (socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret{query}"))
            .await
            .expect("connects");
    socket
}

async fn next(socket: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(10), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message")
}

async fn send(socket: &mut Socket, request: &str) -> Message {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
    next(socket).await
}

async fn exchange(socket: &mut Socket, request: &str) -> serde_json::Value {
    let reply = send(socket, request).await;
    let Message::Text(text) = reply else {
        panic!("expected text, got {reply:?}");
    };
    serde_json::from_str(text.as_str()).expect("the reply is JSON")
}

/// Asks `request` until `done` holds for the reply, for up to ten seconds.
async fn until(
    socket: &mut Socket,
    request: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let mut reply = serde_json::Value::Null;
    for _ in 0..200 {
        reply = exchange(socket, request).await;
        if done(&reply) {
            return reply;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never came true; last reply {reply}");
}

/// Connects `socket`'s data link to `machine` and waits until it is connected.
async fn connect(socket: &mut Socket, machine: &support::FakeMachine) {
    exchange(
        socket,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    until(socket, r#"{"type":"machine","id":2}"#, |r| {
        r["state"] == "connected"
    })
    .await;
}

/// The name of a recording as a browser puts it in a query string.
fn encoded(file: &str) -> String {
    file.replace('%', "%25").replace(' ', "%20")
}

/// Connects to `machine` through a recording data link, looks through its camera,
/// sends a command and a stop, then disconnects. Returns the port and the recording.
async fn recorded(machine: &support::FakeMachine, folder: &std::path::Path) -> (u16, String) {
    recorded_asking(machine, folder, &[]).await
}

/// As `recorded`, sending each of `asks` too, each answered with a binary message,
/// once the machine's signals arrive.
async fn recorded_asking(
    machine: &support::FakeMachine,
    folder: &std::path::Path,
    asks: &[&str],
) -> (u16, String) {
    let port = start_server(folder).await;
    let mut live = open(port, "").await;
    exchange(
        &mut live,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    until(&mut live, r#"{"type":"machine","id":2}"#, |r| {
        r["state"] == "connected"
    })
    .await;
    until(&mut live, r#"{"type":"catalog"}"#, |r| {
        r["signals"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s["name"] == "motor1/position"))
    })
    .await;
    // What is noted before the recorder has started this machine's file is not in it.
    until(&mut live, r#"{"type":"recording","id":3}"#, |r| {
        r["auto"]["file"].is_string()
    })
    .await;
    let picture = send(&mut live, r#"{"type":"image","id":3,"component":"cam1"}"#).await;
    assert!(matches!(picture, Message::Binary(_)), "{picture:?}");
    for ask in asks {
        let answer = send(&mut live, ask).await;
        assert!(matches!(answer, Message::Binary(_)), "{answer:?}");
    }
    // Long enough for the recorder to write the samples read so far.
    tokio::time::sleep(Duration::from_millis(600)).await;
    let recording = exchange(&mut live, r#"{"type":"recording","id":4}"#).await;
    let file = recording["auto"]["file"]
        .as_str()
        .expect("a recording is going")
        .to_owned();
    exchange(&mut live, r#"{"type":"disconnect","id":5}"#).await;
    until(&mut live, r#"{"type":"recording","id":6}"#, |r| {
        r["auto"].is_null()
    })
    .await;
    (port, file)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connected_machine_should_be_listed_once_its_recording_ends() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;

    let listed = exchange(&mut live, r#"{"type":"recordings","id":7}"#).await;

    let first = &listed["files"][0];
    assert_eq!(
        (
            first["file"].as_str(),
            first["machine"].as_str(),
            first["kept"].as_bool()
        ),
        (
            Some(file.as_str()),
            Some(machine.address.as_str()),
            Some(false)
        ),
        "{listed}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_be_played_back_on_a_connection_of_its_own() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let catalog = exchange(&mut played, r#"{"type":"catalog"}"#).await;

    let signals = catalog["signals"].as_array().expect("signals");
    assert!(
        signals
            .iter()
            .any(|s| s["name"] == "motor1/position" && s["source"] == machine.address.as_str()),
        "{catalog}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_show_the_picture_the_operator_was_shown() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let reply = send(&mut played, r#"{"type":"image","id":8,"component":"cam1"}"#).await;

    let Message::Binary(bytes) = reply else {
        panic!("expected a picture, got {reply:?}");
    };
    assert_eq!(&bytes[0..4], b"DPC1");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_hold_what_a_camera_saw_though_nobody_showed_it() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;
    exchange(
        &mut live,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    until(&mut live, r#"{"type":"machine","id":2}"#, |r| {
        r["state"] == "connected"
    })
    .await;
    // No picture is asked for: the camera of a machine on this computer is taken on
    // its own.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let recording = exchange(&mut live, r#"{"type":"recording","id":4}"#).await;
    let file = recording["auto"]["file"]
        .as_str()
        .expect("a recording is going")
        .to_owned();
    exchange(&mut live, r#"{"type":"disconnect","id":5}"#).await;
    until(&mut live, r#"{"type":"recording","id":6}"#, |r| {
        r["auto"].is_null()
    })
    .await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let cameras = exchange(&mut played, r#"{"type":"cameras","id":8}"#).await;
    let reply = send(&mut played, r#"{"type":"image","id":9,"component":"cam1"}"#).await;

    assert_eq!(cameras["cameras"], serde_json::json!(["cam1"]), "{cameras}");
    let Message::Binary(bytes) = reply else {
        panic!("expected a picture, got {reply:?}");
    };
    assert_eq!(&bytes[0..4], b"DPC1");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_name_the_cameras_it_has_pictures_of() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let reply = exchange(&mut played, r#"{"type":"cameras","id":8}"#).await;

    assert_eq!(reply["cameras"], serde_json::json!(["cam1"]), "{reply}");
}

/// A motor with an encoder, so it has a position to read, and a small camera, whose
/// cloud is quick to take with many tests at once.
const SMALL_CAMERA: &str = r#"[
    { "name": "encoder1", "api": "rdk:component:encoder", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake",
      "attributes": { "encoder": "encoder1", "ticks_per_rotation": 1 },
      "depends_on": ["encoder1"] },
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "attributes": { "width": 320, "height": 240 } }
]"#;

/// Asks for cam1's cloud, as a view 1,000 points across would.
const ASK_CLOUD: &str = r#"{"type":"cloud","id":30,"component":"cam1","points":1000}"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_show_the_cloud_the_operator_was_shown() {
    let machine = support::FakeMachine::start(SMALL_CAMERA);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded_asking(&machine, folder.path(), &[ASK_CLOUD]).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let reply = send(
        &mut played,
        r#"{"type":"cloud","id":8,"component":"cam1","points":1000}"#,
    )
    .await;

    let Message::Binary(bytes) = reply else {
        panic!("expected a cloud, got {reply:?}");
    };
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    // The cloud recorded is the one kept: 50,000 points at most, of the camera's 76,800.
    assert_eq!(&bytes[0..4], b"DCL1");
    assert!(u32_at(16) <= 1_000 && u32_at(20) <= 50_000 && u32_at(20) > 25_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_name_the_cameras_it_has_clouds_of() {
    let machine = support::FakeMachine::start(SMALL_CAMERA);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded_asking(&machine, folder.path(), &[ASK_CLOUD]).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let reply = exchange(&mut played, r#"{"type":"clouds","id":8}"#).await;

    assert_eq!(reply["cameras"], serde_json::json!(["cam1"]), "{reply}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_played_back_should_refuse_to_move_anything() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    // Connected again, so a move that got through would reach a motor.
    let mut live = open(port, "").await;
    connect(&mut live, &machine).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let refused = exchange(
        &mut played,
        r#"{"type":"control","id":9,"component":"motor1","command":{"do":"motor_power","power":0.5}}"#,
    )
    .await;

    assert_eq!(
        (refused["id"].as_u64(), refused["message"].as_str()),
        (
            Some(9),
            Some("this connection plays back a recording, which cannot be changed")
        ),
        "{refused}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_should_still_be_answered_while_playing_back() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    connect(&mut live, &machine).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    // Reaches the machine connected now, not the one in the recording.
    let stopped = exchange(&mut played, r#"{"type":"stop","id":10}"#).await;

    assert_eq!(stopped["type"], "stopped", "{stopped}");
}

#[tokio::test(flavor = "multi_thread")]
async fn playing_back_a_recording_that_is_not_there_should_say_so_and_close() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut played = open(port, "&recording=auto/missing.mcap").await;

    let reply = next(&mut played).await;

    let Message::Text(text) = reply else {
        panic!("expected a message, got {reply:?}");
    };
    assert!(
        text.as_str()
            .contains("there is no recording called auto/missing.mcap"),
        "{text}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn record_should_start_a_recording_by_hand_of_the_machine_connected() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;
    exchange(
        &mut live,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    until(&mut live, r#"{"type":"machine","id":2}"#, |r| {
        r["state"] == "connected"
    })
    .await;

    let started = exchange(&mut live, r#"{"type":"record","id":3,"name":"arm test"}"#).await;

    assert_eq!(
        started["named"]["file"].as_str(),
        Some("kept/arm test.mcap"),
        "{started}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn record_should_refuse_with_no_machine_connected() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;

    let refused = exchange(&mut live, r#"{"type":"record","id":3,"name":"run"}"#).await;

    assert_eq!(
        refused["message"].as_str(),
        Some("there is nothing to record: connect to a machine first"),
        "{refused}"
    );
}

/// The first and last moments of the recording `file`, as the listing gives them.
async fn span_of(socket: &mut Socket, file: &str) -> (i64, i64) {
    let listed = exchange(socket, r#"{"type":"recordings","id":50}"#).await;
    let listing = listed["files"]
        .as_array()
        .and_then(|files| files.iter().find(|f| f["file"] == file))
        .unwrap_or_else(|| panic!("{file} is listed: {listed}"))
        .clone();
    let at = |key: &str| -> i64 {
        listing[key]
            .as_str()
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(|| panic!("{key} is a time: {listing}"))
    };
    (at("t0_ns"), at("t1_ns"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_marked_while_playing_back_should_be_listed_with_the_recording() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let (t0, t1) = span_of(&mut live, &file).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let marked = exchange(
        &mut played,
        &format!(
            r#"{{"type":"mark_episode","id":3,"name":"stall","t0_ns":"{t0}","t1_ns":"{t1}"}}"#
        ),
    )
    .await;

    assert_eq!(
        (marked["type"].as_str(), marked["episode"]["name"].as_str()),
        (Some("episode"), Some("stall")),
        "{marked}"
    );
    let listed = exchange(&mut live, r#"{"type":"recordings","id":4}"#).await;
    assert_eq!(
        listed["files"][0]["episodes"],
        serde_json::json!([marked["episode"]]),
        "{listed}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn episodes_should_give_those_of_the_recording_played_back_in_the_stretch_asked_for() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let (t0, t1) = span_of(&mut live, &file).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;
    let middle = t0 + (t1 - t0) / 2;
    exchange(
        &mut played,
        &format!(r#"{{"type":"mark_episode","id":3,"t0_ns":"{t0}","t1_ns":"{middle}"}}"#),
    )
    .await;

    let inside = exchange(
        &mut played,
        &format!(r#"{{"type":"episodes","id":4,"t0_ns":"{t0}","t1_ns":"{t1}"}}"#),
    )
    .await;
    let after = exchange(
        &mut played,
        &format!(
            r#"{{"type":"episodes","id":5,"t0_ns":"{}","t1_ns":"{t1}"}}"#,
            middle + 1
        ),
    )
    .await;

    assert_eq!(
        (
            inside["episodes"][0]["name"].as_str(),
            inside["episodes"][0]["t0_ns"].as_str(),
            inside["open"].is_null()
        ),
        (Some("Episode 1"), Some(t0.to_string().as_str()), true),
        "{inside}"
    );
    assert_eq!(after["episodes"], serde_json::json!([]), "{after}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_begun_live_should_be_open_until_ended_and_then_kept() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;
    connect(&mut live, &machine).await;
    until(&mut live, r#"{"type":"recording","id":3}"#, |r| {
        !r["auto"].is_null()
    })
    .await;
    let everything = r#"{"type":"episodes","id":6,"t0_ns":"0","t1_ns":"9223372036854775807"}"#;

    let begun = exchange(
        &mut live,
        r#"{"type":"begin_episode","id":4,"name":"grasp"}"#,
    )
    .await;
    let during = exchange(&mut live, everything).await;
    let ended = exchange(&mut live, r#"{"type":"end_episode","id":5}"#).await;
    let after = exchange(&mut live, everything).await;

    assert_eq!(
        (
            begun["type"].as_str(),
            begun["episode"]["name"].as_str(),
            begun["episode"]["machine"].as_str()
        ),
        (
            Some("recording"),
            Some("grasp"),
            Some(machine.address.as_str())
        ),
        "{begun}"
    );
    assert_eq!(
        (&during["episodes"], during["open"]["name"].as_str()),
        (&serde_json::json!([]), Some("grasp")),
        "{during}"
    );
    assert_eq!(
        (ended["type"].as_str(), ended["episode"]["name"].as_str()),
        (Some("episode"), Some("grasp")),
        "{ended}"
    );
    assert_eq!(
        (&after["episodes"], after["open"].is_null()),
        (&serde_json::json!([ended["episode"]]), true),
        "{after}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_should_not_be_begun_or_ended_on_a_recording_played_back() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    for request in [
        r#"{"type":"begin_episode","id":3}"#,
        r#"{"type":"end_episode","id":3}"#,
    ] {
        let refused = exchange(&mut played, request).await;
        assert_eq!(
            refused["message"].as_str(),
            Some("this connection plays back a recording, which cannot be changed"),
            "{request}: {refused}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_should_be_renamed_and_then_deleted() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let (t0, t1) = span_of(&mut live, &file).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;
    let marked = exchange(
        &mut played,
        &format!(r#"{{"type":"mark_episode","id":3,"t0_ns":"{t0}","t1_ns":"{t1}"}}"#),
    )
    .await;
    let number = marked["episode"]["episode"].as_u64().expect("a number");

    let renamed = exchange(
        &mut played,
        &format!(r#"{{"type":"rename_episode","id":4,"episode":{number},"name":"overshoot"}}"#),
    )
    .await;
    let deleted = exchange(
        &mut played,
        &format!(r#"{{"type":"delete_episode","id":5,"episode":{number}}}"#),
    )
    .await;
    let listed = exchange(&mut live, r#"{"type":"recordings","id":6}"#).await;

    assert_eq!(
        renamed["episode"]["name"].as_str(),
        Some("overshoot"),
        "{renamed}"
    );
    assert_eq!(
        deleted["type"].as_str(),
        Some("episode_deleted"),
        "{deleted}"
    );
    assert_eq!(
        listed["files"][0]["episodes"],
        serde_json::json!([]),
        "{listed}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_noted_while_playing_back_should_keep_its_note_and_say_who_marked_it() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let (t0, t1) = span_of(&mut live, &file).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;
    let marked = exchange(
        &mut played,
        &format!(r#"{{"type":"mark_episode","id":3,"t0_ns":"{t0}","t1_ns":"{t1}"}}"#),
    )
    .await;
    let number = marked["episode"]["episode"].as_u64().expect("a number");

    let noted = exchange(
        &mut played,
        &format!(
            r#"{{"type":"note_episode","id":4,"episode":{number},"note":" kd 0.05\nload 2 kg "}}"#
        ),
    )
    .await;
    let listed = exchange(&mut live, r#"{"type":"recordings","id":5}"#).await;

    assert_eq!(noted["episode"]["note"], "kd 0.05\nload 2 kg", "{noted}");
    let kept = &listed["files"][0]["episodes"][0];
    assert_eq!(
        (&kept["note"], &kept["by"]),
        (
            &serde_json::json!("kd 0.05\nload 2 kg"),
            &serde_json::json!("operator")
        ),
        "{listed}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_should_not_be_marked_with_no_machine_connected() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;

    let refused = exchange(
        &mut live,
        r#"{"type":"mark_episode","id":3,"t0_ns":"1","t1_ns":"2"}"#,
    )
    .await;
    let none = exchange(
        &mut live,
        r#"{"type":"episodes","id":4,"t0_ns":"0","t1_ns":"10"}"#,
    )
    .await;

    assert_eq!(
        refused["message"].as_str(),
        Some("an episode is marked on a machine: connect to one first"),
        "{refused}"
    );
    assert_eq!(none["episodes"], serde_json::json!([]), "{none}");
}

/// The name of the first signal the recordings hold.
async fn first_signal(socket: &mut Socket) -> String {
    let reply = exchange(socket, r#"{"type":"recorded_signals","id":20}"#).await;
    reply["signals"][0]["name"]
        .as_str()
        .unwrap_or_else(|| panic!("a signal is recorded: {reply}"))
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn find_should_give_the_stretch_of_a_recording_where_a_signal_was_below_a_value() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let (t0, t1) = span_of(&mut live, &file).await;
    let signal = first_signal(&mut live).await;

    // Nothing a fake component reports comes near this, so the whole recording is
    // one stretch.
    let found = exchange(
        &mut live,
        &format!(r#"{{"type":"find","id":21,"signal":"{signal}","side":"below","value":1e12}}"#),
    )
    .await;

    assert_eq!(
        (
            found["type"].as_str(),
            found["searched"].as_u64(),
            found["recordings"][0]["file"].as_str(),
            found["recordings"][0]["stretches"].as_array().map(Vec::len),
            found["recordings"][0]["more"].as_u64(),
        ),
        (
            Some("found"),
            Some(1),
            Some(file.as_str()),
            Some(1),
            Some(0)
        ),
        "{found}"
    );
    let stretch = &found["recordings"][0]["stretches"][0];
    let from: i64 = stretch["t0_ns"]
        .as_str()
        .expect("a time")
        .parse()
        .expect("ns");
    let to: i64 = stretch["t1_ns"]
        .as_str()
        .expect("a time")
        .parse()
        .expect("ns");
    assert!(
        t0 <= from && from < to && to <= t1,
        "{stretch} in {t0}..{t1}"
    );
    assert!(stretch["extreme"].is_number(), "{stretch}");
}

#[tokio::test(flavor = "multi_thread")]
async fn find_should_give_no_recording_when_the_signal_never_went_there() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, _file) = recorded(&machine, folder.path()).await;
    let mut live = open(port, "").await;
    let signal = first_signal(&mut live).await;

    let found = exchange(
        &mut live,
        &format!(r#"{{"type":"find","id":21,"signal":"{signal}","side":"above","value":1e12}}"#),
    )
    .await;

    assert_eq!(
        (&found["recordings"], found["searched"].as_u64()),
        (&serde_json::json!([]), Some(1)),
        "{found}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn find_should_search_the_recordings_while_one_is_played_back() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;
    let signal = first_signal(&mut played).await;

    let found = exchange(
        &mut played,
        &format!(r#"{{"type":"find","id":21,"signal":"{signal}","side":"below","value":1e12}}"#),
    )
    .await;

    assert_eq!(
        (
            found["type"].as_str(),
            found["recordings"][0]["file"].as_str()
        ),
        (Some("found"), Some(file.as_str())),
        "{found}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_alert_should_be_set_listed_as_tripped_and_deleted() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let port = start_server(folder.path()).await;
    let mut live = open(port, "").await;
    connect(&mut live, &machine).await;
    // The machine's signals are known once each component has been read once.
    let position = |catalog: &serde_json::Value| {
        catalog["signals"].as_array().and_then(|signals| {
            signals
                .iter()
                .filter_map(|signal| signal["name"].as_str())
                .find(|name| name.ends_with("/position"))
                .map(str::to_owned)
        })
    };
    let catalog = until(&mut live, r#"{"type":"catalog"}"#, |reply| {
        position(reply).is_some()
    })
    .await;
    let signal = position(&catalog).expect("a position is read");

    // Nothing a fake component reports comes near this, so the alert trips at once
    // and stays tripped.
    let set = exchange(
        &mut live,
        &format!(
            r#"{{"type":"set_alert","id":31,"signal":"{signal}","side":"below","value":1e12}}"#
        ),
    )
    .await;

    assert_eq!(
        (set["type"].as_str(), set["alert"]["signal"].as_str()),
        (Some("alert"), Some(signal.as_str())),
        "{set}"
    );
    let tripped = until(&mut live, r#"{"type":"alerts","id":32}"#, |reply| {
        reply["alerts"][0]["since_ns"].is_string()
    })
    .await;
    assert_eq!(
        tripped["alerts"][0]["alert"], set["alert"]["alert"],
        "{tripped}"
    );

    let deleted = exchange(
        &mut live,
        &format!(
            r#"{{"type":"delete_alert","id":33,"alert":{}}}"#,
            set["alert"]["alert"]
        ),
    )
    .await;
    assert_eq!(deleted["type"].as_str(), Some("alert_deleted"), "{deleted}");
    let listed = exchange(&mut live, r#"{"type":"alerts","id":34}"#).await;
    assert_eq!(listed["alerts"], serde_json::json!([]), "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_alert_should_not_be_set_on_a_recording_played_back() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, file) = recorded(&machine, folder.path()).await;
    let mut played = open(port, &format!("&recording={}", encoded(&file))).await;

    let refused = exchange(
        &mut played,
        r#"{"type":"set_alert","id":31,"signal":"a","side":"above","value":2}"#,
    )
    .await;

    assert_eq!(refused["type"].as_str(), Some("error"), "{refused}");
}

/// The window a binary frame says it covers, from its header.
fn window_of(frame: &Message) -> (i64, i64) {
    let Message::Binary(bytes) = frame else {
        panic!("expected a frame, got {frame:?}");
    };
    let at = |from: usize| {
        i64::from_le_bytes(
            bytes[from..from + 8]
                .try_into()
                .expect("the header holds the window"),
        )
    };
    (at(8), at(16))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_with_no_samples_should_be_shown_up_to_its_end() {
    // A camera alone gives no signals, so the recording holds only what the agent did.
    let machine = support::FakeMachine::start(
        r#"[{ "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" }]"#,
    );
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, desk) = start_server_with_desk(folder.path()).await;
    let mut live = open(port, "").await;
    connect(&mut live, &machine).await;
    exchange(&mut live, r#"{"type":"record","id":3,"name":"agent only"}"#).await;
    let call = desk.begin(
        "Codex",
        "signals",
        "List the signals".into(),
        serde_json::json!({}),
        None,
    );
    desk.finish(call, Ok("none".into()));
    exchange(&mut live, r#"{"type":"end_recording","id":4}"#).await;
    let (_, end_ns) = span_of(&mut live, "kept/agent only.mcap").await;
    let mut played = open(port, "&recording=kept/agent%20only.mcap").await;

    let frame = send(
        &mut played,
        r#"{"type":"frame","id":5,"signals":[],"span_ns":10000000000,"buckets":1}"#,
    )
    .await;

    let (t0_ns, t1_ns) = window_of(&frame);
    assert_eq!(t1_ns, end_ns + 1);
    let calls = exchange(
        &mut played,
        &format!(r#"{{"type":"calls","id":6,"t0_ns":"{t0_ns}","t1_ns":"{t1_ns}","limit":10}}"#),
    )
    .await;
    assert_eq!(calls["calls"][0]["words"], "List the signals", "{calls}");
}
