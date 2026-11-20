//! A machine with Disrupt's simulated motor under a real viam-server, for the tests of
//! tuning, and the motor's true speed to check a measured step against.

#![allow(dead_code, reason = "each test file uses a different part of this")]
#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_engine::step::Speed;
use disrupt_machine::{Connector, Gains, State, gains_in};

use crate::support::{self, eventually};

pub const SOON: Duration = Duration::from_secs(15);

/// The gains viam-server's auto-tune found for this motor.
pub const TUNED: Gains = Gains {
    p: 0.09,
    i: 0.6,
    d: 0.0,
};

/// A machine's configuration in a folder of its own, removed when dropped.
pub struct Machine {
    dir: PathBuf,
    path: PathBuf,
}

impl Machine {
    pub fn new(gains: Gains) -> Self {
        Self::with(gains, "")
    }

    /// With Disrupt's sampler reading the motor and its encoder 1,000 times a second.
    pub fn sampled(gains: Gains) -> Self {
        Self::with(
            gains,
            r#",
  "services": [
    { "name": "sampler", "api": "rdk:service:generic", "model": "disrupt:robot:sampler",
      "attributes": { "components": ["motor1", "enc1"], "rate_hz": 1000 } }
  ]"#,
        )
    }

    /// `services`, when not empty, is a comma and the `services` entry.
    pub fn with(gains: Gains, services: &str) -> Self {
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
  ]{services}
}}"#
        );
        std::fs::write(&path, config).expect("writes");
        Self { dir, path }
    }

    pub async fn run(&self) -> Connector {
        self.run_on(Arc::new(Engine::new(1))).await
    }

    pub async fn run_on(&self, engine: Arc<Engine>) -> Connector {
        let connector = Connector::new(engine, Duration::from_secs(60));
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

    pub fn saved_gains(&self) -> Option<Gains> {
        let text = std::fs::read_to_string(&self.path).expect("reads");
        gains_in(&text, "motor1").expect("a configuration")
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Waits until the machine's sampler is found reading `motor1`, and a little longer, so
/// a step is measured from a little before it.
pub async fn until_sampled(connector: &Connector) {
    assert!(
        eventually(SOON, || connector.is_sampled("motor1")).await,
        "status is {:?}",
        connector.status()
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// The motor's position, in revolutions, as `engine` holds it, from `t0_ns` to `t1_ns`.
pub fn positions(engine: &Engine, t0_ns: i64, t1_ns: i64) -> Vec<disrupt_engine::Sample> {
    let id = engine
        .catalog()
        .into_iter()
        .find(|s| s.name == "motor1/position")
        .expect("read")
        .id;
    engine
        .samples_between(id, t0_ns, t1_ns, 1_000_000)
        .expect("known")
}

/// The simulated motor's true speed over the last ten seconds, from its encoder.
pub async fn true_speeds(connector: &Connector) -> Vec<Speed> {
    history(connector, "speed_rpm")
        .await
        .into_iter()
        .map(|(t_ns, value)| Speed { t_ns, value })
        .collect()
}

/// How far the simulated motor had truly turned, in revolutions, at each step of its
/// simulation over the last ten seconds, timed as each step took effect.
pub async fn true_positions(connector: &Connector) -> Vec<disrupt_engine::Sample> {
    history(connector, "revolutions")
        .await
        .into_iter()
        .map(|(t_ns, value)| disrupt_engine::Sample { t_ns, value })
        .collect()
}

/// One series of the simulated encoder's history, by its name, with each step's time.
async fn history(connector: &Connector, series: &str) -> Vec<(i64, f64)> {
    let answer = connector
        .do_command("enc1", &serde_json::json!({ "history": true }))
        .await
        .expect("the simulated encoder answers");
    let t0: i64 = answer["t0_ns"]
        .as_str()
        .and_then(|t| t.parse().ok())
        .expect("a first time");
    let dt = answer["dt_ns"].as_array().expect("times");
    let values = answer[series].as_array().expect("a series");
    dt.iter()
        .zip(values)
        .map(|(dt, value)| {
            #[expect(clippy::cast_possible_truncation, reason = "whole nanoseconds")]
            let t_ns = t0 + dt.as_f64().expect("a time") as i64;
            (t_ns, value.as_f64().expect("a number"))
        })
        .collect()
}
