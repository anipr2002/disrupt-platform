//! Stop against a real viam-server with fake components: what it ends, and how long it
//! takes.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{Client, Command, Connector, MachineError, State};
use serde_json::{Value, json};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);
const MOTION: &str = "rdk:service:motion";

/// An arm with a kinematic model and a frame, so the motion service can move it, a
/// gripper on it, and a motor and a base beside it.
const ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" },
      "frame": { "parent": "world" } },
    { "name": "gripper1", "api": "rdk:component:gripper", "model": "rdk:builtin:fake",
      "frame": { "parent": "arm1", "translation": { "x": 0, "y": 0, "z": 100 } } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" },
    { "name": "base1", "api": "rdk:component:base", "model": "rdk:builtin:fake" }
]"#;

async fn connected(machine: &FakeMachine) -> Connector {
    connected_with(machine, Arc::new(Engine::new(1))).await
}

async fn connected_with(machine: &FakeMachine, engine: Arc<Engine>) -> Connector {
    let connector = Connector::new(engine, Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status: {:?}",
        connector.status()
    );
    connector
}

/// The newest value of the signal `name` read from `machine`.
fn newest(engine: &Engine, machine: &FakeMachine, name: &str) -> Option<f64> {
    let meta = engine
        .catalog()
        .into_iter()
        .find(|s| s.source == machine.address && s.name == name)?;
    engine
        .read(&[meta.id], 0, i64::MAX)
        .ok()?
        .remove(0)
        .at_end
        .map(|s| s.value)
}

/// Where `arm1`'s end is, read from `engine`, as protobuf JSON of a pose in the world
/// frame, moved `dx` millimetres along x. The arm's frame is the world's.
fn end_pose(engine: &Engine, machine: &FakeMachine, dx: f64) -> Value {
    let read = |part: &str| newest(engine, machine, &format!("arm1/end/{part}")).expect("read");
    json!({
        "referenceFrame": "world",
        "pose": {
            "x": read("x") + dx, "y": read("y"), "z": read("z"),
            "oX": read("o_x"), "oY": read("o_y"), "oZ": read("o_z"), "theta": read("theta"),
        }
    })
}

/// Sends `pose` to the motion service's running teleop, as another program would.
async fn teleop_move(other: &Client, pose: &Value) -> Result<Value, MachineError> {
    other
        .do_command(
            MOTION,
            "builtin",
            &json!({ "teleop_move": pose.to_string(), "component_name": "arm1" }),
        )
        .await
}

/// viam-server's `StopAll` stops a teleop move but leaves teleop ready to take the
/// next pose (`docs/learnings.md`, 2026-11-18). Stop must end it too.
#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_end_the_motion_services_teleop() {
    let machine = FakeMachine::start(ARM);
    let engine = Arc::new(Engine::new(1));
    let connector = connected_with(&machine, Arc::clone(&engine)).await;
    let read_x = || newest(&engine, &machine, "arm1/end/x");
    assert!(
        eventually(SOON, || newest(&engine, &machine, "arm1/end/theta")
            .is_some())
        .await,
        "the arm's end is read"
    );
    // Bent first: with every joint at zero the fake arm is stretched straight out,
    // where a step in any direction has no solution.
    let straight = read_x();
    connector
        .command(
            "arm1",
            &Command::ArmJoints {
                positions: vec![30.0; 6],
            },
        )
        .await
        .expect("bends the arm");
    assert!(
        eventually(SOON, || read_x() != straight).await,
        "the bent arm is read"
    );
    let other = Client::dial(&machine.address, SOON).await.expect("dials");
    let start = json!({
        "name": "builtin",
        "componentName": "arm1",
        "destination": end_pose(&engine, &machine, 0.0),
    });
    other
        .do_command(
            MOTION,
            "builtin",
            &json!({ "teleop_start": start.to_string() }),
        )
        .await
        .expect("starts teleop");
    let before = read_x().expect("read above");
    teleop_move(&other, &end_pose(&engine, &machine, -30.0))
        .await
        .expect("takes a pose");
    assert!(
        eventually(SOON, || read_x().is_some_and(|x| (x - before).abs() > 10.0)).await,
        "teleop moved the arm: end/x went from {before} to {:?}",
        read_x()
    );

    let stopped = connector.stop_all().await.expect("stops");

    let refused = teleop_move(&other, &end_pose(&engine, &machine, 30.0)).await;
    assert!(
        refused
            .as_ref()
            .is_err_and(|e| e.to_string().contains("teleop pipeline is not running")),
        "a pose after Stop got {refused:?}"
    );
    assert_eq!(
        stopped
            .teleop
            .iter()
            .map(|t| (t.service.as_str(), t.problem.as_deref()))
            .collect::<Vec<_>>(),
        [("builtin", None)]
    );
}

/// The load average over the last minute, as `sysctl` gives it on macOS and
/// `/proc/loadavg` on Linux, for reading beside a timing.
fn load() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .or_else(|| {
            std::process::Command::new("sysctl")
                .args(["-n", "vm.loadavg"])
                .output()
                .ok()
                .and_then(|out| String::from_utf8(out.stdout).ok())
        })
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// How long Stop takes, from asking to its answer, over many presses: viam-server's
/// `StopAll` alone, which is all Stop was before it ended teleop too, and the
/// connector's whole stop, taken in turn so both see the same load. Not a check: run
/// it by hand to measure, with `--ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, run by hand"]
async fn stop_all_timing() {
    let machine = FakeMachine::start(ARM);
    let connector = connected(&machine).await;
    let plain = Client::dial(&machine.address, SOON).await.expect("dials");
    let runs: usize = std::env::var("STOP_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(100);
    // The first calls set up what later ones reuse.
    plain.stop_all().await.expect("stops");
    connector.stop_all().await.expect("stops");
    let before = load();

    let mut alone: Vec<f64> = Vec::with_capacity(runs);
    let mut whole: Vec<f64> = Vec::with_capacity(runs);
    for _ in 0..runs {
        let asked = Instant::now();
        plain.stop_all().await.expect("stops");
        alone.push(asked.elapsed().as_secs_f64() * 1e3);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let asked = Instant::now();
        connector.stop_all().await.expect("stops");
        whole.push(asked.elapsed().as_secs_f64() * 1e3);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let after = load();
    for (what, times) in [
        ("StopAll alone", &mut alone),
        ("StopAll, then teleop_stop", &mut whole),
    ] {
        times.sort_by(f64::total_cmp);
        let at = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize];
        println!(
            "{what} over {runs} presses: min {:.2} ms, median {:.2} ms, 90th {:.2} ms, max {:.2} ms",
            at(0.0),
            at(0.5),
            at(0.9),
            at(1.0),
        );
    }
    println!("load before {before}, after {after}");
}
