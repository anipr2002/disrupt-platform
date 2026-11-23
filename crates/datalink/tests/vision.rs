//! A camera shown through a vision service, over the data link as a renderer sees it:
//! live, kept for a paused view, and played back from the recording. The machine is a
//! real viam-server whose colour detector looks at a fixed picture of a red square.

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
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn components() -> String {
    let shapes = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../machine/tests/fixtures/shapes.png"
    );
    format!(
        r#"[{{ "name": "shapes", "api": "rdk:component:camera", "model": "rdk:builtin:image_file",
             "attributes": {{ "color_image_file_path": {shapes:?} }} }},
           {{ "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" }}]"#
    )
}

const SERVICES: &str = r##"[
    { "name": "red-finder", "api": "rdk:service:vision", "model": "rdk:builtin:color_detector",
      "attributes": { "detect_color": "#dc1e1e", "hue_tolerance_pct": 0.05,
                      "segment_size_px": 100, "label": "red square", "camera_name": "shapes" } }
]"##;

/// What the detector finds in the fixture.
fn red_square() -> Value {
    json!({
        "service": "red-finder",
        "detections": [{
            "label": "red square", "confidence": 1.0,
            "pixels": [80, 120, 239, 279],
            "fractions": [0.125, 0.25, 0.3734375, 0.58125]
        }],
        "classifications": [],
        "problem": null
    })
}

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
        drawings: Arc::default(),
        dashboards: Arc::default(),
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

async fn send(socket: &mut Socket, request: &str) -> Message {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
    tokio::time::timeout(Duration::from_secs(20), socket.next())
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

/// Asks `request` until `done` holds for the reply, for up to twenty seconds.
async fn until(socket: &mut Socket, request: &str, done: impl Fn(&Value) -> bool) -> Value {
    let mut reply = Value::Null;
    for _ in 0..400 {
        reply = exchange(socket, request).await;
        if done(&reply) {
            return reply;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never came true; last reply {reply}");
}

/// When a picture message says it was taken, and its JSON header.
fn picture(reply: &Message) -> (i64, Value) {
    let Message::Binary(bytes) = reply else {
        panic!("expected a picture, got {reply:?}");
    };
    assert_eq!(&bytes[0..4], b"DPC1");
    let t_ns = i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes"));
    let length = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes")) as usize;
    let header = serde_json::from_slice(&bytes[20..20 + length]).expect("a JSON header");
    (t_ns, header)
}

/// Connected through a recording data link, with the detector built: it does not wait
/// for its camera, so viam-server may build it only on its next try.
async fn connected(machine: &support::FakeMachine, folder: &std::path::Path) -> (u16, Socket) {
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
            && r["resources"]
                .as_array()
                .is_some_and(|all| all.iter().any(|r| r["name"] == "red-finder"))
    })
    .await;
    (port, live)
}

#[tokio::test(flavor = "multi_thread")]
async fn vision_should_list_the_services_for_a_camera() {
    let machine = support::FakeMachine::start_with_services(SERVICES, &components());
    let folder = tempfile::tempdir().expect("temporary folder");
    let (_, mut live) = connected(&machine, folder.path()).await;

    let shapes = exchange(&mut live, r#"{"type":"vision","id":3,"camera":"shapes"}"#).await;
    let other = exchange(&mut live, r#"{"type":"vision","id":4,"camera":"cam1"}"#).await;

    assert_eq!(
        shapes["services"],
        json!([{ "name": "red-finder", "detections": true, "classifications": false, "segments": false }])
    );
    assert_eq!(other["services"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_through_a_vision_service_should_carry_what_it_found() {
    let machine = support::FakeMachine::start_with_services(SERVICES, &components());
    let folder = tempfile::tempdir().expect("temporary folder");
    let (_, mut live) = connected(&machine, folder.path()).await;

    let reply = send(
        &mut live,
        r#"{"type":"image","id":3,"component":"shapes","vision":"red-finder"}"#,
    )
    .await;

    let (_, header) = picture(&reply);
    assert_eq!(header["vision"], red_square());
    assert_eq!(header["source"], "color");
    assert_eq!(header["mime"], "image/jpeg");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_image_without_a_vision_service_should_carry_nothing_found() {
    let machine = support::FakeMachine::start_with_services(SERVICES, &components());
    let folder = tempfile::tempdir().expect("temporary folder");
    let (_, mut live) = connected(&machine, folder.path()).await;

    let reply = send(&mut live, r#"{"type":"image","id":3,"component":"shapes"}"#).await;

    assert_eq!(picture(&reply).1.get("vision"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_kept_from_a_moment_past_should_carry_what_was_found_in_it() {
    let machine = support::FakeMachine::start_with_services(SERVICES, &components());
    let folder = tempfile::tempdir().expect("temporary folder");
    let (_, mut live) = connected(&machine, folder.path()).await;
    let looked = send(
        &mut live,
        r#"{"type":"image","id":3,"component":"shapes","vision":"red-finder"}"#,
    )
    .await;
    let (t_ns, _) = picture(&looked);

    let kept = send(
        &mut live,
        &format!(r#"{{"type":"image","id":4,"component":"shapes","at_ns":"{t_ns}"}}"#),
    )
    .await;

    let (kept_ns, header) = picture(&kept);
    assert_eq!((kept_ns, &header["vision"]), (t_ns, &red_square()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_play_back_each_picture_with_what_was_found_in_it() {
    let machine = support::FakeMachine::start_with_services(SERVICES, &components());
    let folder = tempfile::tempdir().expect("temporary folder");
    let (port, mut live) = connected(&machine, folder.path()).await;
    // The recorder starts its file on its first tick after the machine connects, and a
    // picture taken before then is in no file. When viam-server builds the detector at
    // once, the pictures would be taken before that.
    let recording = until(&mut live, r#"{"type":"recording","id":5}"#, |r| {
        !r["auto"].is_null()
    })
    .await;
    let looked = send(
        &mut live,
        r#"{"type":"image","id":3,"component":"shapes","vision":"red-finder"}"#,
    )
    .await;
    let (t_ns, _) = picture(&looked);
    let plain = send(&mut live, r#"{"type":"image","id":4,"component":"shapes"}"#).await;
    let (plain_ns, _) = picture(&plain);
    let file = recording["auto"]["file"]
        .as_str()
        .expect("a recording is going")
        .to_owned();
    exchange(&mut live, r#"{"type":"disconnect","id":6}"#).await;
    until(&mut live, r#"{"type":"recording","id":7}"#, |r| {
        r["auto"].is_null()
    })
    .await;
    let mut played = open(port, &format!("&recording={}", file.replace(' ', "%20"))).await;

    let first = send(
        &mut played,
        &format!(r#"{{"type":"image","id":8,"component":"shapes","at_ns":"{t_ns}"}}"#),
    )
    .await;
    let second = send(
        &mut played,
        &format!(r#"{{"type":"image","id":9,"component":"shapes","at_ns":"{plain_ns}"}}"#),
    )
    .await;
    let services = exchange(
        &mut played,
        r#"{"type":"vision","id":10,"camera":"shapes"}"#,
    )
    .await;

    assert_eq!(picture(&first).0, t_ns);
    assert_eq!(picture(&first).1["vision"], red_square());
    assert_eq!(picture(&second).0, plain_ns);
    assert_eq!(picture(&second).1.get("vision"), None);
    assert_eq!(services["services"], json!([]));
}
