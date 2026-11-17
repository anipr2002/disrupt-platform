//! Tuning a motor's control loop on a machine this app runs, with Disrupt's simulated
//! motor under a real viam-server.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Connector, Gains, MachineError, State, gains_in};
use support::eventually;

const SOON: Duration = Duration::from_secs(15);

/// The gains viam-server's auto-tune found for this motor.
const TUNED: Gains = Gains {
    p: 0.09,
    i: 0.6,
    d: 0.0,
};

/// A machine's configuration in a folder of its own, removed when dropped.
struct Machine {
    dir: PathBuf,
    path: PathBuf,
}

impl Machine {
    fn new(gains: Gains) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        drop(listener);
        let dir = std::env::temp_dir().join(format!("disrupt-tune-{port}"));
        std::fs::create_dir_all(&dir).expect("the temporary folder is writable");
        let path = dir.join("machine.json");
        let module = support::robot_module();
        let Gains { p, i, d } = gains;
        let config = format!(
            r#"{{
  "network": {{ "bind_address": "localhost:{port}" }},
  "modules": [ {{ "type": "local", "name": "disrupt", "executable_path": {module:?} }} ],
  "components": [
    {{ "name": "board1", "api": "rdk:component:board", "model": "rdk:builtin:fake" }},
    {{ "name": "enc1", "api": "rdk:component:encoder", "model": "disrupt:sim:encoder",
      "attributes": {{ "board": "board1", "pins": {{ "dir": "11", "pwm": "13" }},
        "ticks_per_rotation": 1000, "max_rpm": 120, "time_constant_ms": 80,
        "delay_ms": 5, "deadband": 0.05 }} }},
    {{ "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:gpio",
      "attributes": {{ "board": "board1", "pins": {{ "dir": "11", "pwm": "13" }},
        "encoder": "enc1", "ticks_per_rotation": 1000, "max_rpm": 120,
        "control_parameters": {{ "p": {p}, "i": {i}, "d": {d} }} }} }}
  ]
}}"#
        );
        std::fs::write(&path, config).expect("writes");
        Self { dir, path }
    }

    async fn run(&self) -> Connector {
        let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
        connector.run(&self.path).await.expect("starts viam-server");
        // viam-server answers before its module has built the motor's encoder.
        assert!(
            eventually(SOON, || {
                let status = connector.status();
                status.state == State::Connected
                    && status.resources.iter().any(|r| r.name == "motor1")
            })
            .await,
            "status is {:?}",
            connector.status()
        );
        // A step is measured from a little before it, so let the motor's position be
        // read at rest for a while first.
        tokio::time::sleep(Duration::from_millis(500)).await;
        connector
    }

    fn saved_gains(&self) -> Option<Gains> {
        let text = std::fs::read_to_string(&self.path).expect("reads");
        gains_in(&text, "motor1").expect("a configuration")
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn gains_should_be_read_from_the_configuration() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    assert_eq!(connector.gains("motor1").await, Ok(Some(TUNED)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_measure_how_a_tuned_loop_reaches_its_speed() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let run = connector
        .step("motor1", 60.0, Duration::from_secs(2))
        .await
        .expect("the step runs");

    let m = &run.measures;
    for s in &run.speeds {
        eprintln!(
            "{:>6} ms {:8.2}",
            (s.t_ns - run.from_ns) / 1_000_000,
            s.value
        );
    }
    assert!(
        m.rise_ns.is_some()
            && m.settling_ns.is_some()
            && m.steady_error.is_some_and(|e| e.abs() < 3.0),
        "{m:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_show_the_motor_at_rest_before_and_after() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let run = connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    let at_rest = |s: &&disrupt_engine::Sample| s.value.abs() < 1.0;
    let before = run
        .speeds
        .iter()
        .filter(|s| s.t_ns < run.from_ns)
        .filter(at_rest);
    let last = run.speeds.last().expect("speeds");
    assert!(
        before.count() > 0 && last.value.abs() < 1.0,
        "{:?}",
        run.speeds
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn set_gains_should_be_used_by_the_next_step() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;
    let weak = Gains {
        p: 0.001,
        i: 0.001,
        d: 0.0,
    };

    connector.set_gains("motor1", weak).await.expect("sets");
    let run = connector
        .step("motor1", 60.0, Duration::from_secs(1))
        .await
        .expect("the step runs");

    // Gains this weak never get near the speed in a second.
    assert_eq!(run.measures.rise_ns, None, "{:?}", run.measures);
    assert_eq!(machine.saved_gains(), Some(weak));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_should_end_a_step_at_once() {
    let machine = Machine::new(TUNED);
    let connector = Arc::new(machine.run().await);
    let stepping = {
        let connector = Arc::clone(&connector);
        tokio::spawn(async move {
            connector
                .step("motor1", 60.0, Duration::from_secs(10))
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;

    connector.stop_all().await.expect("stops");

    let ended = tokio::time::timeout(Duration::from_secs(2), stepping)
        .await
        .expect("the step ends at once")
        .expect("the task finishes");
    assert!(
        matches!(ended, Err(MachineError::Stopped { .. })),
        "{ended:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_should_refuse_no_speed() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let refused = connector.step("motor1", 0.0, Duration::from_secs(1)).await;

    assert!(matches!(refused, Err(MachineError::InvalidCommand { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn auto_tune_should_put_the_gains_it_found_into_the_configuration() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;

    let found = connector.auto_tune("motor1").await.expect("tunes");

    assert!(found.p > 0.0 && found.i > 0.0, "{found:?}");
    assert_eq!(machine.saved_gains(), Some(found));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_asked_for_before_a_step_begins_should_end_it() {
    let machine = Machine::new(TUNED);
    let connector = machine.run().await;
    let mark = connector.mark_stops("motor1");

    connector.stop_all().await.expect("stops");
    let ended = connector
        .step_marked(mark, "motor1", 60.0, Duration::from_secs(5))
        .await;

    assert!(
        matches!(ended, Err(MachineError::Stopped { .. })),
        "{ended:?}"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    let state = connector
        .do_command("enc1", &serde_json::json!({"state": true}))
        .await
        .expect("the simulated encoder answers");
    let rpm = state["speed_rpm"].as_f64().expect("a speed");
    assert!(rpm.abs() < 1.0, "turning at {rpm} rpm");
}
