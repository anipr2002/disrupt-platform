//! A step of a motor's control loop through the data link, against Disrupt's simulated
//! motor under a real viam-server.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const MOTOR: &str = r#"[
    { "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" },
    { "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "ticks_per_rotation": 1000, "max_rpm": 120, "time_constant_ms": 80 } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": { "board": "board1", "pins": { "dir": "11", "pwm": "13" },
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120,
        "control_parameters": { "p": 0.09, "i": 0.6, "d": 0 } } }
]"#;

async fn send(socket: &mut Socket, request: &str) {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
}

async fn next_text(socket: &mut Socket) -> serde_json::Value {
    let reply = tokio::time::timeout(Duration::from_secs(20), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("a valid message");
    let Message::Text(text) = reply else {
        panic!("expected text, got {reply:?}");
    };
    serde_json::from_str(text.as_str()).expect("JSON")
}

/// A data link connected to a machine with a tuned motor on the simulated plant.
async fn connected(machine: &support::FakeMachine) -> Socket {
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(disrupt_machine::Connector::new(
        Arc::clone(&engine),
        Duration::from_secs(60),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector,
        agents: disrupt_datalink::Agents {
            desk: Arc::new(disrupt_agent::Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::new(disrupt_recorder::Recordings::off()),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    send(
        &mut socket,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    next_text(&mut socket).await;
    for _ in 0..300 {
        send(&mut socket, r#"{"type":"machine","id":2}"#).await;
        let status = next_text(&mut socket).await;
        let listed = status["resources"]
            .as_array()
            .is_some_and(|all| all.iter().any(|r| r["name"] == "motor1"));
        if status["state"] == "connected" && listed {
            // Readings of the motor at rest, from before the step.
            tokio::time::sleep(Duration::from_millis(500)).await;
            return socket;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the motor never appeared");
}

#[tokio::test(flavor = "multi_thread")]
async fn step_should_answer_with_the_speeds_and_how_they_measure() {
    let machine = support::FakeMachine::start_with_module(MOTOR);
    let mut socket = connected(&machine).await;

    send(
        &mut socket,
        r#"{"type":"step","id":3,"motor":"motor1","rpm":60,"seconds":1}"#,
    )
    .await;
    let step = next_text(&mut socket).await;

    assert_eq!(
        (
            step["type"].as_str(),
            step["target"].as_f64(),
            step["rise_ms"].is_number(),
            step["speeds"].as_array().is_some_and(|s| s.len() > 30)
        ),
        (Some("step"), Some(60.0), true, true),
        "{step}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_sent_right_behind_a_step_should_end_it() {
    let machine = support::FakeMachine::start_with_module(MOTOR);
    let mut socket = connected(&machine).await;

    send(
        &mut socket,
        r#"{"type":"step","id":3,"motor":"motor1","rpm":60,"seconds":10}"#,
    )
    .await;
    send(&mut socket, r#"{"type":"stop","id":4}"#).await;
    let first = next_text(&mut socket).await;
    let second = next_text(&mut socket).await;

    let step = if first["id"] == 3 { first } else { second };
    assert_eq!(
        step["message"].as_str(),
        Some("the step was stopped"),
        "{step}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sampled_step_should_say_so_and_send_no_more_speeds_than_a_chart_shows() {
    let sampler = r#"[
    { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
      "attributes": { "components": ["motor1", "enc1"], "rate_hz": 1000 } }
]"#;
    let machine = support::FakeMachine::start_with_module_and_services(sampler, MOTOR);
    let mut socket = connected(&machine).await;
    let mut found = false;
    for _ in 0..300 {
        send(&mut socket, r#"{"type":"machine","id":2}"#).await;
        if next_text(&mut socket).await["sampling"].is_object() {
            found = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(found, "the sampler was never found");
    tokio::time::sleep(Duration::from_millis(500)).await;

    send(
        &mut socket,
        r#"{"type":"step","id":3,"motor":"motor1","rpm":60,"seconds":2}"#,
    )
    .await;
    let step = next_text(&mut socket).await;

    // Read about 2,700 times over the step, from before it to after.
    let speeds = step["speeds"].as_array().map_or(0, Vec::len);
    assert_eq!(
        (step["sampled"].as_bool(), (400..=800).contains(&speeds)),
        (Some(true), true),
        "{speeds} speeds"
    );
}
