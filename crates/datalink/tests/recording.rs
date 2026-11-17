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
            desk,
            command: None,
            problem: None,
        },
        recordings: Arc::new(recordings),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    port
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
    let picture = send(&mut live, r#"{"type":"image","id":3,"component":"cam1"}"#).await;
    assert!(matches!(picture, Message::Binary(_)), "{picture:?}");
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
