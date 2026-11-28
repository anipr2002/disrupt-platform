//! A humanoid run through a driver like the Unitree G1's community one, which ignores
//! the speed limit, takes no move of its body, and has modes that drop the robot:
//! against Disrupt's simulated humanoid (`modules/robot/simhumanoid`) on a real
//! viam-server, with the access service so the app can read each component's model.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{
    Asking, Command, Connector, Goal, MachineError, Pacing, Pose, State, pacing,
};
use serde_json::{Value, json};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(30);

/// The body standing in the world, both arms hung from it, the mode switch and the
/// generic component, as the G1 driver's example fragment has them.
const HUMANOID: &str = r#"[
    { "name": "body", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-body",
      "frame": { "parent": "world", "translation": { "x": 0, "y": 0, "z": 793 } } },
    { "name": "left-arm", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "left" }, "frame": { "parent": "body" } },
    { "name": "right-arm", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "right" }, "frame": { "parent": "body" } },
    { "name": "mode", "api": "rdk:component:switch", "model": "disrupt:sim:humanoid-mode" },
    { "name": "g1", "api": "rdk:component:generic", "model": "disrupt:sim:humanoid" }
]"#;

/// One of the humanoid's arms on its own, in the world, so the motion service can plan
/// for it: viam-server 1.16 cannot plan with the 15-joint body in the frame system
/// (`docs/learnings.md`, 2026-11-27).
const ARM_ALONE: &str = r#"[
    { "name": "left-arm", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "left" }, "frame": { "parent": "world" } }
]"#;

const ELBOW: usize = 3;

async fn connected(machine: &FakeMachine, arm: &str) -> (Arc<Engine>, Connector) {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    assert!(
        eventually(SOON, || model(&connector, arm).is_some()).await,
        "no model was read for {arm}: {:?}",
        connector.status().resources
    );
    (engine, connector)
}

fn model(connector: &Connector, name: &str) -> Option<String> {
    connector
        .status()
        .resources
        .into_iter()
        .find(|r| r.name == name)
        .and_then(|r| r.model)
}

fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or_default()
}

/// The fastest any joint of `arm` went over 100 ms since `since_ms`, in degrees a
/// second, as the simulated arm measured it.
async fn fastest(connector: &Connector, arm: &str, since_ms: f64) -> f64 {
    let reply = connector
        .do_command(
            arm,
            &json!({"fastest": {"since_unix_ms": since_ms, "window_ms": 100}}),
        )
        .await
        .expect("the arm says how fast it went");
    reply["degs_per_sec"].as_f64().expect("a speed")
}

async fn setpoint(connector: &Connector, arm: &str) -> Vec<f64> {
    let reply = connector
        .do_command(arm, &json!({"setpoint": true}))
        .await
        .expect("the arm says its setpoint");
    reply["setpoint"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|v| v.as_f64().expect("a number"))
        .collect()
}

fn elbow_at(degrees: f64) -> Command {
    let mut positions = vec![0.0; 7];
    positions[ELBOW] = degrees;
    Command::ArmJoints { positions }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_component_should_have_the_model_its_configuration_gives() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "left-arm").await;

    assert_eq!(
        model(&connector, "body").as_deref(),
        Some("disrupt:sim:humanoid-body")
    );
    assert_eq!(
        pacing(model(&connector, "left-arm").as_deref()),
        Pacing::Paced
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jog_should_go_no_faster_than_the_limit_when_the_driver_ignores_it() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "left-arm").await;
    let limit = connector.move_limit().expect("a limit").speed_deg_s;
    let since = now_ms();

    let started = Instant::now();
    connector
        .command("left-arm", &elbow_at(20.0))
        .await
        .expect("the jog runs");
    let took = started.elapsed().as_secs_f64();

    // 20° at 10 °/s with 20 °/s²: 0.5 s up, 0.5 s down, 1.5 s between.
    assert!((2.4..3.5).contains(&took), "took {took:.2} s");
    let speed = fastest(&connector, "left-arm", since).await;
    eprintln!("a 20° jog took {took:.3} s, fastest over 100 ms {speed:.3} °/s");
    assert!(
        speed <= limit * 1.02,
        "went {speed:.2} °/s against a limit of {limit}"
    );
    assert!(speed > limit * 0.8, "went only {speed:.2} °/s");
    assert!((setpoint(&connector, "left-arm").await[ELBOW] - 20.0).abs() < 1e-6);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jog_should_snap_at_the_drivers_speed_when_the_model_is_not_known() {
    // No access service: the app cannot read the configuration, so it cannot tell the
    // driver ignores the limit. This is what pacing saves the arm from.
    let machine = FakeMachine::start_with_module(HUMANOID);
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector
            .status()
            .resources
            .iter()
            .any(|r| r.name == "left-arm"))
        .await
    );
    let since = now_ms();

    connector
        .command("left-arm", &elbow_at(20.0))
        .await
        .expect("the jog is sent");
    tokio::time::sleep(Duration::from_millis(500)).await;

    let speed = fastest(&connector, "left-arm", since).await;
    assert!(speed > 100.0, "went only {speed:.1} °/s");
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_end_a_paced_jog_and_leave_the_arm_holding_within_a_step() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "left-arm").await;

    let jog = tokio::spawn(connector.command("left-arm", &elbow_at(60.0)));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let asked = Instant::now();
    connector
        .stop_all()
        .await
        .expect("the stop reaches the machine");
    let outcome = jog.await.expect("the jog task ends");
    let ended = asked.elapsed();

    assert!(
        matches!(outcome, Err(MachineError::Stopped { .. })),
        "{outcome:?}"
    );
    let held = setpoint(&connector, "left-arm").await[ELBOW];
    assert!((5.0..20.0).contains(&held), "the setpoint is at {held}°");
    let after = now_ms() + 400.0;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(
        setpoint(&connector, "left-arm").await[ELBOW],
        held,
        "a step went out after the stop"
    );
    let drift = fastest(&connector, "left-arm", after).await;
    assert!(
        drift < 0.05,
        "still moving at {drift} °/s 400 ms after the stop"
    );
    eprintln!(
        "the paced jog ended {:.1} ms after Stop was asked for",
        ended.as_secs_f64() * 1000.0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_should_run_paced_through_its_own_waypoints() {
    let machine = FakeMachine::start_with_access(ARM_ALONE);
    let (_engine, connector) = connected(&machine, "left-arm").await;
    assert!(eventually(SOON, || connector.frame_system().is_some()).await);
    // The palm, 40 mm higher, in the arm's own base: a short move a planner finds at
    // once, whose steps a driver would take in a tenth of a second each.
    let goal = Goal {
        frame: None,
        part: None,
        pose: Pose {
            x: 245.238,
            y: 151.654,
            z: 91.231,
            o_x: 0.0,
            o_y: 0.0,
            o_z: 1.0,
            theta: -0.011,
        },
    };
    let plan = connector.plan("left-arm", &goal).await.expect("a plan");
    let since = now_ms();

    connector.run_plan(plan.plan).await.expect("the plan runs");

    let speed = fastest(&connector, "left-arm", since).await;
    eprintln!(
        "a plan of {} steps ran at most {speed:.3} °/s over 100 ms",
        plan.steps.len()
    );
    assert!(speed <= 10.0 * 1.02, "went {speed:.2} °/s");
    let last = plan.steps.last().expect("a last step");
    let at = setpoint(&connector, "left-arm").await;
    assert!(
        at.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-6),
        "ended at {at:?}, the plan at {last:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_for_an_arm_on_the_body_should_be_worked_out_here_and_run_paced() {
    // The whole humanoid, whose 15-joint body makes viam-server's planner panic: this
    // app works the arm's joints out itself instead.
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "left-arm").await;
    assert!(eventually(SOON, || connector.frame_system().is_some()).await);
    // The palm 40 mm higher, in the arm's own base, as in the plan above.
    let goal = Goal {
        frame: None,
        part: None,
        pose: Pose {
            x: 245.238,
            y: 151.654,
            z: 91.231,
            o_x: 0.0,
            o_y: 0.0,
            o_z: 1.0,
            theta: -0.011,
        },
    };

    let plan = connector.plan("left-arm", &goal).await.expect("a plan");
    eprintln!(
        "worked out in {:.1} ms, the end moving {:.1} mm",
        plan.planned_ms, plan.path_mm
    );
    let since = now_ms();
    connector.run_plan(plan.plan).await.expect("the plan runs");

    assert!(plan.solved, "the motion service was asked");
    assert_eq!(plan.steps.len(), 2);
    let speed = fastest(&connector, "left-arm", since).await;
    assert!(speed <= 10.0 * 1.02, "went {speed:.2} °/s");
    let last = plan.steps.last().expect("a last step");
    let at = setpoint(&connector, "left-arm").await;
    assert!(
        at.iter().zip(last).all(|(a, b)| (a - b).abs() < 1e-6),
        "ended at {at:?}, the plan at {last:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_body_should_be_sent_no_move_and_not_be_planned_for() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "body").await;

    let moved = connector
        .command(
            "body",
            &Command::ArmJoints {
                positions: vec![0.0; 15],
            },
        )
        .await;
    assert_eq!(
        moved,
        Err(MachineError::ReadOnly {
            component: "body".to_owned()
        })
    );

    let goal = Goal {
        frame: None,
        part: None,
        pose: Pose {
            x: 0.0,
            y: 0.0,
            z: 44.0,
            o_x: 0.0,
            o_y: 0.0,
            o_z: 1.0,
            theta: 0.0,
        },
    };
    let planned = connector.plan("body", &goal).await;
    assert_eq!(
        planned.err(),
        Some(MachineError::ReadOnly {
            component: "body".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn damp_should_not_be_set_until_confirmed() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "mode").await;
    let damp = Command::SwitchSet { position: 1 };

    let unconfirmed = connector.command("mode", &damp).await;
    let Err(MachineError::NeedsConfirmation { says }) = unconfirmed else {
        panic!("{unconfirmed:?}");
    };
    assert!(says.contains("gantry"), "{says}");
    let warned = connector
        .drops_if("mode", Asking::Command(damp.clone()))
        .await;
    assert_eq!(warned, Some(says.as_str()));
    // Stand is safe and needs no confirming.
    connector
        .command("mode", &Command::SwitchSet { position: 3 })
        .await
        .expect("stand is set");

    connector
        .command_confirmed("mode", &damp, true)
        .await
        .expect("damp is set once confirmed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropping_do_command_should_not_reach_the_robot_until_confirmed() {
    let machine = FakeMachine::start_with_access(HUMANOID);
    let (_engine, connector) = connected(&machine, "g1").await;
    let damp = json!({"command": "set_fsm_id", "id": 1});

    let unconfirmed = connector.do_command("g1", &damp).await;
    assert!(
        matches!(unconfirmed, Err(MachineError::NeedsConfirmation { .. })),
        "{unconfirmed:?}"
    );
    let taken = connector
        .do_command("g1", &json!({"taken": true}))
        .await
        .expect("taken");
    assert_eq!(taken["taken"], json!([]));

    connector
        .do_command_confirmed("g1", &damp, true)
        .await
        .expect("sent once confirmed");
    let taken: Value = connector
        .do_command("g1", &json!({"taken": true}))
        .await
        .expect("taken");
    assert_eq!(taken["taken"][0]["id"].as_f64(), Some(1.0));
}
