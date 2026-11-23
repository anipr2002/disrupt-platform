//! Calibrating a camera through the data link, as the Scene does, against a real
//! viam-server running Disrupt's board camera (`disrupt:sim:boardcamera`), which draws a
//! checkerboard through a lens and from a place that the tests know and the camera's
//! configuration does not say.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::Duration;

use disrupt_agent::Desk;
use disrupt_calibration::{Distortion, Intrinsics};
use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use disrupt_machine::{Connector, State};
use disrupt_recorder::{Machine, Recordings};
use futures_util::{SinkExt, StreamExt};
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SOON: Duration = Duration::from_secs(30);

/// The lens the camera truly has.
const LENS: Intrinsics = Intrinsics {
    width_px: 640,
    height_px: 480,
    fx: 604.0,
    fy: 601.5,
    ppx: 324.2,
    ppy: 236.9,
};
const BENT: Distortion = Distortion {
    rk1: -0.18,
    rk2: 0.05,
    rk3: 0.0,
    tp1: 0.0009,
    tp2: -0.0006,
};

/// Board poses in the camera's frame, tilted every way, its face toward the camera.
fn waving() -> Vec<Value> {
    let tilts = [
        (0.0, 0.0, 180.0, 0.0, 0.0, 620.0),
        (0.35, 0.0, 175.0, -40.0, 20.0, 600.0),
        (-0.35, 0.05, 185.0, 40.0, -20.0, 610.0),
        (0.0, 0.4, 170.0, 30.0, 30.0, 590.0),
        (0.05, -0.4, 190.0, -30.0, -30.0, 600.0),
        (0.3, 0.3, 200.0, 0.0, 0.0, 640.0),
        (-0.3, -0.3, 160.0, 0.0, 0.0, 630.0),
        (0.2, -0.25, 215.0, -20.0, 10.0, 580.0),
        (-0.25, 0.2, 145.0, 20.0, -10.0, 590.0),
        (0.45, 0.1, 180.0, -50.0, 0.0, 640.0),
        (-0.1, -0.45, 180.0, 50.0, 0.0, 640.0),
    ];
    tilts
        .iter()
        .map(|&(ox, oy, theta, dx, dy, z)| {
            json!({
                "translation": { "x": -100.0 + dx, "y": 62.5 + dy, "z": z },
                "orientation": { "o_x": ox, "o_y": oy, "o_z": -1.0, "theta": theta },
            })
        })
        .collect()
}

/// Where the camera truly is: 600 mm above the world's origin, looking straight down.
/// From further, the board is small in the picture, and one picture of it trades how
/// far the camera is turned against how far it is moved: at 900 mm, 0.36° for 5 mm.
const ABOVE: f64 = 600.0;
/// Where the board rests in the world: face up, its middle under the camera.
const REST: [f64; 3] = [-100.0, -62.5, 0.0];

fn components() -> String {
    json!([{
        "name": "board_cam",
        "api": "rdk:component:camera",
        "model": "disrupt:sim:boardcamera",
        "attributes": {
            "width_px": LENS.width_px, "height_px": LENS.height_px,
            "lens": { "fx": LENS.fx, "fy": LENS.fy, "ppx": LENS.ppx, "ppy": LENS.ppy,
                      "rk1": BENT.rk1, "rk2": BENT.rk2, "rk3": BENT.rk3, "tp1": BENT.tp1, "tp2": BENT.tp2 },
            "place": { "translation": { "x": 0, "y": 0, "z": ABOVE },
                       "orientation": { "o_x": 0, "o_y": 0, "o_z": -1, "theta": 0 } },
            "board": { "columns": 9, "rows": 6, "square_mm": 25 },
            "waving": waving(),
            "period_ms": 250,
            "rest": { "translation": { "x": REST[0], "y": REST[1], "z": REST[2] } },
            // What it reports: a guess, as a camera never calibrated has.
            "intrinsic_parameters": { "width_px": 640, "height_px": 480,
                                      "fx": 500, "fy": 500, "ppx": 320, "ppy": 240 },
        },
    }])
    .to_string()
}

const BOARD: &str = r#"{"columns":9,"rows":6,"square_mm":25}"#;

/// Where the camera truly is in the world: viam's orientation vector (0, 0, −1) turns
/// by half a turn about y, so the camera's x is the world's −x and its z points down.
fn camera_in_world() -> Isometry3<f64> {
    Isometry3::from_parts(
        Translation3::new(0.0, 0.0, ABOVE),
        UnitQuaternion::from_axis_angle(&Vector3::y_axis(), std::f64::consts::PI),
    )
}

struct Rig {
    _folder: tempfile::TempDir,
    connector: Arc<Connector>,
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
        recordings,
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::new(Drawings::default()),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    Rig {
        _folder: folder,
        connector,
        port,
    }
}

async fn connected(rig: &Rig, machine: &support::FakeMachine) {
    rig.connector.connect(&machine.address, None);
    let ready = || {
        let status = rig.connector.status();
        status.state == State::Connected
            && status
                .resources
                .iter()
                .any(|r| r.api == "rdk:component:camera")
    };
    assert!(support::eventually(SOON, ready).await, "connects");
}

async fn open(port: u16) -> Socket {
    let (socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    socket
}

async fn ask(socket: &mut Socket, request: Value) -> Value {
    socket
        .send(Message::Text(request.to_string().into()))
        .await
        .expect("request sends");
    let reply = tokio::time::timeout(SOON, socket.next())
        .await
        .expect("a reply in time")
        .expect("a message")
        .expect("no error");
    match reply {
        Message::Text(text) => serde_json::from_str(&text).expect("JSON"),
        other => panic!("expected text, got {other:?}"),
    }
}

/// The board as the next picture shows it, after the picture at `after`.
async fn board(socket: &mut Socket, after: Option<&str>) -> Value {
    let mut request = json!({
        "type": "board", "id": 1, "camera": "board_cam",
        "board": serde_json::from_str::<Value>(BOARD).expect("JSON"),
    });
    if let Some(after) = after {
        request["after_ns"] = json!(after);
    }
    ask(socket, request).await
}

fn corners(reply: &Value) -> Vec<[f64; 2]> {
    serde_json::from_value(reply["corners"].clone()).expect("corners")
}

#[tokio::test]
async fn board_should_find_the_corners_where_the_true_lens_puts_them() {
    let machine = support::FakeMachine::start_with_module(&components());
    let rig = rig().await;
    connected(&rig, &machine).await;
    let mut socket = open(rig.port).await;
    let put = ask(
        &mut socket,
        json!({"type":"do_command","id":2,"component":"board_cam","command":{"put_down":true}}),
    )
    .await;
    assert_eq!(put["result"]["board"], "rest", "{put}");

    // A picture taken after it was put down.
    let mut reply = board(&mut socket, None).await;
    for _ in 0..3 {
        let after = reply["t_ns"].as_str().map(str::to_owned);
        reply = board(&mut socket, after.as_deref()).await;
    }

    assert_eq!(reply["type"], "board", "{reply}");
    assert_eq!(
        (reply["width_px"].as_u64(), reply["height_px"].as_u64()),
        (Some(640), Some(480))
    );
    let found = corners(&reply);
    let board_in_camera =
        camera_in_world().inverse() * Isometry3::translation(REST[0], REST[1], REST[2]);
    let truth: Vec<[f64; 2]> = disrupt_calibration::Board::new(9, 6, 25.0)
        .expect("a board")
        .points()
        .iter()
        .map(|p| {
            let q = LENS
                .project(&BENT, &(board_in_camera * p))
                .expect("in front");
            [q.x, q.y]
        })
        .collect();
    let worst = found
        .iter()
        .zip(&truth)
        .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt())
        .fold(0.0, f64::max);
    let n = found.len() as f64;
    let mean = found.iter().zip(&truth).fold([0.0, 0.0], |m, (a, b)| {
        [m[0] + (a[0] - b[0]) / n, m[1] + (a[1] - b[1]) / n]
    });
    // No shift between how Go draws a picture and Rust reads one beyond a tenth of a
    // pixel (runs gave 0.07 to 0.08), and each corner within a quarter of a pixel
    // through the camera's JPEG.
    assert!(
        mean[0].hypot(mean[1]) < 0.1,
        "the corners were {mean:?} px off on average"
    );
    assert!(
        worst < 0.25,
        "a corner came {worst} px from where the lens puts it"
    );
    assert!(reply["found_ms"].as_f64().is_some());
}

#[tokio::test]
async fn calibrate_should_recover_the_true_lens_and_place_from_the_cameras_pictures() {
    let machine = support::FakeMachine::start_with_module(&components());
    let rig = rig().await;
    connected(&rig, &machine).await;
    let mut socket = open(rig.port).await;

    let lens = ask(
        &mut socket,
        json!({"type":"camera_lens","id":3,"camera":"board_cam"}),
    )
    .await;
    assert_eq!(
        lens["intrinsics"]["fx"], 500.0,
        "it reports its guess: {lens}"
    );

    // A picture of each pose it is waved through, as a person takes them.
    let mut pictures: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut after: Option<String> = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while pictures.len() < waving().len() && tokio::time::Instant::now() < deadline {
        let reply = board(&mut socket, after.as_deref()).await;
        assert_eq!(reply["type"], "board", "{reply}");
        after = reply["t_ns"].as_str().map(str::to_owned);
        let t_ms = after
            .as_deref()
            .and_then(|t| t.parse::<i64>().ok())
            .unwrap_or(0)
            / 1_000_000;
        // The camera is waved by its own clock, so a picture's time says which pose.
        let pose = (t_ms / 250) % waving().len() as i64;
        if reply["corners"].is_array() && seen.insert(pose) {
            pictures.push(corners(&reply));
        }
    }
    assert!(
        pictures.len() >= 8,
        "found the board in {} poses",
        pictures.len()
    );

    let solved = ask(
        &mut socket,
        json!({"type":"calibrate","id":4,"board":serde_json::from_str::<Value>(BOARD).expect("JSON"),
               "width_px":640,"height_px":480,"pictures":pictures}),
    )
    .await;

    assert_eq!(solved["type"], "calibration", "{solved}");
    let got = |name: &str| solved["intrinsics"][name].as_f64().expect("a number");
    for (name, truth) in [
        ("fx", LENS.fx),
        ("fy", LENS.fy),
        ("ppx", LENS.ppx),
        ("ppy", LENS.ppy),
    ] {
        assert!(
            (got(name) - truth).abs() < 2.0,
            "{name} {} against {truth}",
            got(name)
        );
    }
    let rk1 = solved["distortion"]["rk1"].as_f64().expect("rk1");
    assert!(
        (rk1 - BENT.rk1).abs() < 0.02,
        "rk1 {rk1} against {}",
        BENT.rk1
    );
    let error = solved["error_px"].as_f64().expect("an error");
    assert!(error < 0.2, "the corners put back were {error} px off");

    // Put down where the person says it is, the camera is placed from it.
    ask(
        &mut socket,
        json!({"type":"do_command","id":5,"component":"board_cam","command":{"put_down":true}}),
    )
    .await;
    let mut reply = board(&mut socket, after.as_deref()).await;
    for _ in 0..2 {
        let next = reply["t_ns"].as_str().map(str::to_owned);
        reply = board(&mut socket, next.as_deref()).await;
    }
    let placed = ask(
        &mut socket,
        json!({"type":"place_camera","id":6,"board":serde_json::from_str::<Value>(BOARD).expect("JSON"),
               "intrinsics":solved["intrinsics"],"distortion":solved["distortion"],
               "sightings":[{"corners":reply["corners"],
                             "board_in_parent":{"x":REST[0],"y":REST[1],"z":REST[2],
                                                "rotation":{"w":1,"x":0,"y":0,"z":0}}}]}),
    )
    .await;

    assert_eq!(placed["type"], "camera_placed", "{placed}");
    let at = &placed["camera_in_parent"];
    let r = &at["rotation"];
    let found = Isometry3::from_parts(
        Translation3::new(
            at["x"].as_f64().expect("x"),
            at["y"].as_f64().expect("y"),
            at["z"].as_f64().expect("z"),
        ),
        UnitQuaternion::from_quaternion(nalgebra::Quaternion::new(
            r["w"].as_f64().expect("w"),
            r["x"].as_f64().expect("x"),
            r["y"].as_f64().expect("y"),
            r["z"].as_f64().expect("z"),
        )),
    );
    let truth = camera_in_world();
    let apart = (found.translation.vector - truth.translation.vector).norm();
    let turned = found.rotation.angle_to(&truth.rotation).to_degrees();
    // One picture of the board places the camera to about a third of a percent of how
    // far away it is; runs gave 2.2 mm at 600 mm.
    assert!(
        apart < 3.0,
        "the camera was put {apart} mm from where it is"
    );
    assert!(turned < 0.25, "and turned {turned}°");
    // Its axis points down at the board's middle.
    let middle = found.inverse() * Point3::new(0.0, 0.0, 0.0);
    assert!(middle.x.hypot(middle.y) < 3.0, "{middle}");
}

#[tokio::test]
async fn board_should_say_why_when_no_machine_is_connected() {
    let rig = rig().await;
    let mut socket = open(rig.port).await;
    // Nothing is connected, so there is no picture to look in.
    let reply = board(&mut socket, None).await;
    assert_eq!(reply["type"], "error", "{reply}");
}
