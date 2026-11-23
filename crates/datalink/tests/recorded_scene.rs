//! A plan and what a program drew, recorded while a real machine is connected, then
//! played back on a connection of its own, the way the Scene asks for them.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use disrupt_agent::Desk;
use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use disrupt_machine::{Connector, Goal, Pose, State};
use disrupt_recorder::{Machine, Recordings};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SOON: Duration = Duration::from_secs(10);

/// A UR5e with viam-server's fake driver, at the world's origin.
const ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } }
]"#;

/// Where the arm starts, in degrees: bent, away from its singularities.
const BENT: [f64; 6] = [0.0, -68.75, 80.21, -103.13, -89.95, 0.0];

/// A data link recording into a folder of its own, with programs drawing on a port of
/// its own.
struct Rig {
    _folder: tempfile::TempDir,
    engine: Arc<Engine>,
    connector: Arc<Connector>,
    drawings: Arc<Drawings>,
    recordings: Arc<Recordings>,
    port: u16,
    draw_port: u16,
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
    let drawings = Arc::new(Drawings::default());
    recordings.watch_drawings(&drawings);
    let listeners = disrupt_draw::listen(0).await.expect("a free port");
    let draw_port = disrupt_draw::port_of(&listeners).expect("a port");
    tokio::spawn(disrupt_draw::serve(Arc::clone(&drawings), listeners));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine: Arc::clone(&engine),
        connector: Arc::clone(&connector),
        agents: disrupt_datalink::Agents {
            desk: Arc::new(Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::clone(&recordings),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::clone(&drawings),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    Rig {
        _folder: folder,
        engine,
        connector,
        drawings,
        recordings,
        port,
        draw_port,
    }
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

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .try_into()
        .expect("fits")
}

/// The moment between two things done one after the other.
async fn moment() -> i64 {
    tokio::time::sleep(Duration::from_millis(10)).await;
    let t = now_ns();
    tokio::time::sleep(Duration::from_millis(10)).await;
    t
}

fn varint(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

fn field(field: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![(field << 3) | 2];
    out.extend(varint(bytes.len()));
    out.extend(bytes);
    out
}

/// `AddEntityRequest` of a drawing called `name`, with id `[id; 16]`, of `count`
/// points along x, a millimetre apart.
fn dots(name: &str, id: u8, count: usize) -> Vec<u8> {
    let positions: Vec<u8> = (0..count)
        .flat_map(|i| [i as f32, 0.0, 0.0])
        .flat_map(f32::to_le_bytes)
        .collect();
    let mut drawing = field(1, name.as_bytes());
    drawing.extend(field(3, &field(5, &field(1, &positions))));
    drawing.extend(field(4, &[id; 16]));
    field(2, &drawing)
}

/// Sends a draw call as Viam's client does, and checks it was taken.
async fn draw(port: u16, method: &str, message: &[u8]) {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connects");
    let head = format!(
        "POST /draw.v1.DrawService/{method} HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        message.len()
    );
    stream.write_all(head.as_bytes()).await.expect("writes");
    stream.write_all(message).await.expect("writes");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.expect("reads");
    assert!(
        String::from_utf8_lossy(&answer).starts_with("HTTP/1.1 200"),
        "{method} was taken"
    );
}

/// The newest value of `arm1/<name>` the engine holds.
fn newest(engine: &Engine, name: &str) -> Option<f64> {
    let meta = engine
        .catalog()
        .into_iter()
        .find(|s| s.name == format!("arm1/{name}"))?;
    engine
        .read(&[meta.id], 0, i64::MAX)
        .ok()?
        .remove(0)
        .at_end
        .map(|s| s.value)
}

/// Connects to `machine`, bends the arm, and gives a goal 100 mm along x from its end.
async fn connect_and_aim(rig: &Rig, machine: &support::FakeMachine) -> Goal {
    rig.connector.connect(&machine.address, None);
    assert!(
        support::eventually(SOON, || rig.connector.status().state == State::Connected).await,
        "connects"
    );
    rig.connector
        .command(
            "arm1",
            &disrupt_machine::Command::ArmJoints {
                positions: BENT.to_vec(),
            },
        )
        .await
        .expect("bends the arm");
    assert!(
        support::eventually(SOON, || newest(&rig.engine, "joint1")
            .is_some_and(|j| (j - BENT[1]).abs() < 1e-6))
        .await,
        "the arm is read where it was put"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let read = |name: &str| newest(&rig.engine, &format!("end/{name}")).expect("the end is read");
    Goal {
        frame: None,
        part: None,
        pose: Pose {
            x: read("x") + 100.0,
            y: read("y"),
            z: read("z"),
            o_x: read("o_x"),
            o_y: read("o_y"),
            o_z: read("o_z"),
            theta: read("theta"),
        },
    }
}

/// Disconnects, once the recorder has read the newest plan events, and gives the file
/// of the recording made.
async fn finish(rig: &Rig) -> String {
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
    file
}

async fn played(rig: &Rig, file: &str) -> Socket {
    open(
        rig.port,
        &format!(
            "&recording={}",
            file.replace('%', "%25").replace(' ', "%20")
        ),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_give_what_was_drawn_at_each_moment_asked() {
    let rig = rig().await;
    let machine = support::FakeMachine::start(ARM);
    connect_and_aim(&rig, &machine).await;
    draw(rig.draw_port, "AddEntity", &dots("near", 1, 3)).await;
    let one = moment().await;
    draw(rig.draw_port, "AddEntity", &dots("far", 2, 5)).await;
    let two = moment().await;
    rig.drawings.clear();
    let file = finish(&rig).await;
    let mut playback = played(&rig, &file).await;

    let ask = |at: i64| format!(r#"{{"type":"drawings","id":1,"at_ns":"{at}"}}"#);
    let (first, second) = (
        exchange(&mut playback, &ask(one)).await,
        exchange(&mut playback, &ask(two)).await,
    );
    let names = |reply: &Value| -> Vec<String> {
        reply["entities"]
            .as_array()
            .expect("entities")
            .iter()
            .map(|e| e["name"].as_str().expect("a name").to_owned())
            .collect()
    };

    assert_eq!(
        (names(&first), names(&second)),
        (
            vec!["near".to_owned()],
            vec!["near".to_owned(), "far".to_owned()]
        )
    );
    let end = exchange(&mut playback, r#"{"type":"drawings","id":2}"#).await;
    assert_eq!(end["count"], 0, "{end}");
    assert!(end["cleared_ns"].as_str().is_some(), "{end}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_send_nothing_when_the_drawings_are_the_same_at_the_moment_asked() {
    let rig = rig().await;
    let machine = support::FakeMachine::start(ARM);
    connect_and_aim(&rig, &machine).await;
    draw(rig.draw_port, "AddEntity", &dots("near", 1, 3)).await;
    let one = moment().await;
    let later = moment().await;
    let file = finish(&rig).await;
    let mut playback = played(&rig, &file).await;
    let first = exchange(
        &mut playback,
        &format!(r#"{{"type":"drawings","id":1,"at_ns":"{one}"}}"#),
    )
    .await;

    let again = exchange(
        &mut playback,
        &format!(
            r#"{{"type":"drawings","id":2,"at_ns":"{later}","since":{}}}"#,
            first["revision"]
        ),
    )
    .await;

    assert_eq!(
        (again["entities"].is_null(), again["count"].as_u64()),
        (true, Some(1)),
        "{again}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_give_a_drawn_things_points_as_they_were_then() {
    let rig = rig().await;
    let machine = support::FakeMachine::start(ARM);
    connect_and_aim(&rig, &machine).await;
    draw(rig.draw_port, "AddEntity", &dots("dots", 1, 3)).await;
    let three = moment().await;
    draw(rig.draw_port, "AddEntity", &dots("dots", 1, 6)).await;
    let file = finish(&rig).await;
    let mut playback = played(&rig, &file).await;

    let reply = send(
        &mut playback,
        &format!(
            r#"{{"type":"drawn_points","id":9,"uuid":"{}","points":1000,"at_ns":"{three}"}}"#,
            "01".repeat(16)
        ),
    )
    .await;

    let Message::Binary(bytes) = reply else {
        panic!("expected a cloud, got {reply:?}");
    };
    // The request's id after the magic number; how many points are sent after the time.
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    assert_eq!((u32_at(4), u32_at(16)), (9, 3));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recording_should_give_the_plans_made_with_who_asked_and_how_each_run_went() {
    let rig = rig().await;
    let machine = support::FakeMachine::start(ARM);
    let goal = connect_and_aim(&rig, &machine).await;
    let plan = rig.connector.plan("arm1", &goal).await.expect("plans");
    rig.connector.run_plan(plan.plan).await.expect("runs");
    let file = finish(&rig).await;
    let mut playback = played(&rig, &file).await;

    let reply = exchange(&mut playback, r#"{"type":"recorded_plans","id":4}"#).await;

    let recorded = &reply["plans"][0];
    let runs: Vec<(&str, &str)> = recorded["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .map(|r| {
            (
                r["state"].as_str().expect("a state"),
                r["by"].as_str().expect("who"),
            )
        })
        .collect();
    assert_eq!(
        (
            recorded["plan"]["plan"].as_u64(),
            recorded["plan"]["by"].as_str(),
            runs
        ),
        (
            Some(plan.plan),
            Some("operator"),
            vec![("started", "operator"), ("ran", "operator")]
        ),
        "{reply}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recorded_plan_should_be_shown_and_never_run() {
    let rig = rig().await;
    let machine = support::FakeMachine::start(ARM);
    let goal = connect_and_aim(&rig, &machine).await;
    let plan = rig.connector.plan("arm1", &goal).await.expect("plans");
    let file = finish(&rig).await;
    let mut playback = played(&rig, &file).await;

    let shown = exchange(
        &mut playback,
        &format!(r#"{{"type":"planned","id":5,"plan":{}}}"#, plan.plan),
    )
    .await;
    let run = exchange(
        &mut playback,
        &format!(r#"{{"type":"run_plan","id":6,"plan":{}}}"#, plan.plan),
    )
    .await;

    assert_eq!(
        (
            shown["plan"]["steps"].as_array().map(Vec::len),
            run["type"].as_str()
        ),
        (Some(plan.steps.len()), Some("error"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_connection_should_have_no_recorded_plans() {
    let rig = rig().await;
    let mut live = open(rig.port, "").await;

    let reply = exchange(&mut live, r#"{"type":"recorded_plans","id":4}"#).await;

    assert_eq!(reply["plans"], serde_json::json!([]));
}
