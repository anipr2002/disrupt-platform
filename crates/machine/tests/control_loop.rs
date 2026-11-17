//! viam-server's own control loop running against Disrupt's simulated motor
//! (`modules/robot`, model `disrupt:sim:encoder`), through a real viam-server.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

#[path = "support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Command, Connector, State};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);

/// A fake board, an encoded `gpio` motor on it with the gains given, and the
/// simulated motor under it: 120 rpm on full power, settling in about 80 ms, 1,000
/// ticks a turn. All zero gains ask viam-server to tune the loop itself.
fn controlled(p: f64, i: f64, d: f64) -> String {
    format!(
        r#"[
    {{ "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" }},
    {{ "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": {{ "board": "board1", "pins": {{ "dir": "11", "pwm": "13" }},
        "ticks_per_rotation": 1000, "max_rpm": 120, "time_constant_ms": 80,
        "delay_ms": 5, "deadband": 0.05 }},
      "depends_on": ["board1"] }},
    {{ "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": {{ "board": "board1", "pins": {{ "dir": "11", "pwm": "13" }},
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120,
        "control_parameters": {{ "p": {p}, "i": {i}, "d": {d} }} }},
      "depends_on": ["board1", "enc1"] }}
]"#
    )
}

async fn connected(machine: &FakeMachine) -> (Arc<Engine>, Connector) {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    // viam-server answers before its modules have built their parts.
    let listed = |name: &str| {
        let status = connector.status();
        status.state == State::Connected && status.resources.iter().any(|r| r.name == name)
    };
    assert!(
        eventually(SOON, || listed("motor1") && listed("enc1")).await,
        "status is {:?}",
        connector.status()
    );
    (engine, connector)
}

/// The newest value of the signal `name`.
fn newest(engine: &Engine, name: &str) -> Option<f64> {
    let meta = engine.catalog().into_iter().find(|s| s.name == name)?;
    engine
        .read(&[meta.id], 0, i64::MAX)
        .ok()?
        .remove(0)
        .at_end
        .map(|s| s.value)
}

/// Gains viam-server's auto-tune found for this simulated motor.
const TUNED: (f64, f64, f64) = (0.09, 0.6, 0.0);

async fn tuned_machine() -> (FakeMachine, Arc<Engine>, Connector) {
    let (p, i, d) = TUNED;
    let machine = FakeMachine::start_with_module(&controlled(p, i, d));
    let (engine, connector) = connected(&machine).await;
    (machine, engine, connector)
}

/// The simulated motor's true speed, in revolutions a minute.
async fn speed(connector: &Connector) -> f64 {
    connector
        .do_command("enc1", &serde_json::json!({"state": true}))
        .await
        .expect("the simulated encoder answers")["speed_rpm"]
        .as_f64()
        .expect("a speed")
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_tune_should_find_gains_for_the_simulated_motor() {
    let machine = FakeMachine::start_with_module(&controlled(0.0, 0.0, 0.0));
    let (_engine, connector) = connected(&machine).await;

    let mut gains = String::new();
    for _ in 0..60 {
        let answer = connector
            .do_command("motor1", &serde_json::json!({"get_tuned_pid": true}))
            .await
            .expect("the motor answers");
        gains = answer["get_tuned_pid"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if !gains.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let found: serde_json::Value = serde_json::from_str(&gains).expect("gains as JSON");
    assert!(
        found["p"].as_f64().is_some_and(|p| p > 0.0)
            && found["i"].as_f64().is_some_and(|i| i > 0.0),
        "{gains}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tuned_loop_should_hold_the_speed_asked_for() {
    let (_machine, _engine, connector) = tuned_machine().await;

    connector
        .command("motor1", &Command::MotorRpm { rpm: 60.0 })
        .await
        .expect("the motor takes a speed");
    tokio::time::sleep(Duration::from_secs(3)).await;

    let rpm = speed(&connector).await;
    assert!((rpm - 60.0).abs() < 6.0, "turning at {rpm} rpm");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tuned_loop_should_end_a_move_where_it_was_told() {
    let (_machine, engine, connector) = tuned_machine().await;

    let moved = tokio::time::timeout(
        Duration::from_secs(20),
        connector.command(
            "motor1",
            &Command::MotorGoFor {
                rpm: 60.0,
                revolutions: 2.0,
            },
        ),
    )
    .await
    .expect("the move ends in time");
    moved.expect("the move succeeds");

    assert!(
        eventually(SOON, || newest(&engine, "motor1/position")
            .is_some_and(|at| (at - 2.0).abs() < 0.05))
        .await,
        "ended at {:?}",
        newest(&engine, "motor1/position")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_bring_the_simulated_motor_to_rest() {
    let (_machine, _engine, connector) = tuned_machine().await;
    connector
        .command("motor1", &Command::MotorRpm { rpm: 60.0 })
        .await
        .expect("the motor takes a speed");
    tokio::time::sleep(Duration::from_secs(1)).await;

    connector.stop_all().await.expect("stops");
    tokio::time::sleep(Duration::from_secs(1)).await;

    let rpm = speed(&connector).await;
    assert!(rpm.abs() < 0.5, "still turning at {rpm} rpm");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_simulated_encoder_should_be_read_like_any_encoder() {
    let (_machine, engine, connector) = tuned_machine().await;

    connector
        .command("motor1", &Command::MotorRpm { rpm: 60.0 })
        .await
        .expect("the motor takes a speed");

    assert!(
        eventually(SOON, || newest(&engine, "enc1/position")
            .is_some_and(|ticks| ticks > 500.0))
        .await,
        "enc1/position is {:?}",
        newest(&engine, "enc1/position")
    );
}
