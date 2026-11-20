//! Planning an arm's move with viam-server's motion service, showing the plan, and
//! running exactly that plan, against a real viam-server with a UR5e arm.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{
    Command, Connector, Goal, MachineError, OPERATOR, PlanHappened, Pose, RunState,
    START_TOLERANCE, State,
};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);

/// A UR5e with viam-server's fake driver, which reaches any joints asked at once, at the
/// world's origin.
const FAKE_ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } },
    { "name": "loose", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" } }
]"#;

/// A UR5e with viam-server's simulated driver, which turns its joints at half a radian
/// a second, as a controller would, and stops when told.
const SLOW_ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:simulated",
      "attributes": { "arm-model": "ur5e", "speed": 0.5, "simulate-time": true },
      "frame": { "parent": "world" } }
]"#;

/// The fake UR5e with a crate around its end where it starts, at zero, and a shelf well
/// out of its way. The end is at (-817.2, -232.9, 62.8) at zero.
const ARM_IN_A_CRATE: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } },
    { "name": "crate", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": -817, "y": -233, "z": 63 },
                 "geometry": { "type": "box", "x": 150, "y": 150, "z": 150 } } },
    { "name": "shelf", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": 0, "y": 700, "z": 900 },
                 "geometry": { "type": "box", "x": 200, "y": 200, "z": 20 } } }
]"#;

/// Where the arms start each test, in degrees: bent, away from the arm's singularities.
const BENT: [f64; 6] = [0.0, -68.75, 80.21, -103.13, -89.95, 0.0];

async fn connected(machine: &FakeMachine) -> (Arc<Engine>, Connector) {
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    (engine, connector)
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

fn joints_read(engine: &Engine, machine: &FakeMachine) -> Option<Vec<f64>> {
    (0..6)
        .map(|i| newest(engine, machine, &format!("arm1/joint{i}")))
        .collect()
}

fn near(a: &[f64], b: &[f64], within: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= within)
}

/// Puts the arm at `joints` and waits until the app reads it there.
async fn put(connector: &Connector, engine: &Engine, machine: &FakeMachine, joints: &[f64]) {
    connector
        .command(
            "arm1",
            &Command::ArmJoints {
                positions: joints.to_vec(),
            },
        )
        .await
        .expect("moves the arm");
    assert!(
        eventually(SOON, || joints_read(engine, machine)
            .is_some_and(|read| near(&read, joints, 1e-6)))
        .await,
        "the arm is read at {:?}",
        joints_read(engine, machine)
    );
}

/// Where the arm's end is now, in its own base's frame, as the app reads it.
fn end(engine: &Engine, machine: &FakeMachine) -> Pose {
    let read =
        |name: &str| newest(engine, machine, &format!("arm1/end/{name}")).expect("the end is read");
    Pose {
        x: read("x"),
        y: read("y"),
        z: read("z"),
        o_x: read("o_x"),
        o_y: read("o_y"),
        o_z: read("o_z"),
        theta: read("theta"),
    }
}

/// A goal the end moved by (`dx`, `dy`, `dz`) from where it is now, facing the same way.
fn moved_by(from: Pose, dx: f64, dy: f64, dz: f64) -> Goal {
    Goal {
        frame: None,
        pose: Pose {
            x: from.x + dx,
            y: from.y + dy,
            z: from.z + dz,
            ..from
        },
    }
}

/// Where the end is with the arm's joints at `joints`, found by putting it there.
async fn end_at(
    connector: &Connector,
    engine: &Engine,
    machine: &FakeMachine,
    joints: &[f64],
) -> Pose {
    put(connector, engine, machine, joints).await;
    // The end's signals are read with the joints, but not in the same instant.
    tokio::time::sleep(Duration::from_millis(100)).await;
    end(engine, machine)
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_give_the_arms_steps_without_moving_it() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    put(&connector, &engine, &machine, &BENT).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        150.0,
        150.0,
        -100.0,
    );

    let plan = connector.plan("arm1", &goal).await.expect("plans");

    assert!(plan.steps.len() >= 2, "{} steps", plan.steps.len());
    assert!(
        near(&plan.steps[0], &BENT, 1e-6),
        "starts at {:?}",
        plan.steps[0]
    );
    assert_eq!(plan.units, ["deg"; 6]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        near(&joints_read(&engine, &machine).expect("read"), &BENT, 1e-9),
        "the arm moved while planning"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_should_end_with_the_arms_end_at_the_goal() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let start = end_at(&connector, &engine, &machine, &BENT).await;
    let goal = moved_by(start, 150.0, 150.0, -100.0);
    let plan = connector.plan("arm1", &goal).await.expect("plans");
    let last = plan.steps.last().expect("a last step").clone();

    let reached = end_at(&connector, &engine, &machine, &last).await;

    let off = ((reached.x - goal.pose.x).powi(2)
        + (reached.y - goal.pose.y).powi(2)
        + (reached.z - goal.pose.z).powi(2))
    .sqrt();
    assert!(
        off < 1.0,
        "the last step puts the end {off} mm from the goal"
    );
    // Straight from start to goal is 234.5 mm; the end cannot go less far.
    assert!(plan.path_mm >= 234.0, "the end goes {} mm", plan.path_mm);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_leave_the_arm_at_the_plans_last_step() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let plan = connector.plan("arm1", &goal).await.expect("plans");

    connector.run_plan(plan.plan).await.expect("runs");

    let last = plan.steps.last().expect("a last step");
    assert!(
        eventually(SOON, || joints_read(&engine, &machine)
            .is_some_and(|read| near(&read, last, 1e-9)))
        .await,
        "the arm is at {:?}, not {last:?}",
        joints_read(&engine, &machine)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_refuse_when_the_arm_has_moved_and_say_by_how_much() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let plan = connector.plan("arm1", &goal).await.expect("plans");
    let mut nudged = BENT;
    nudged[2] += 5.0;
    put(&connector, &engine, &machine, &nudged).await;

    let refused = connector.run_plan(plan.plan).await;

    assert_eq!(
        refused,
        Err(MachineError::MovedSincePlanned {
            component: "arm1".to_owned(),
            joint: 2,
            off: "5.00".to_owned(),
            unit: "deg".to_owned(),
        })
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        near(
            &joints_read(&engine, &machine).expect("read"),
            &nudged,
            1e-9
        ),
        "the arm moved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_run_an_arm_moved_less_than_the_tolerance() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let plan = connector.plan("arm1", &goal).await.expect("plans");
    let mut nudged = BENT;
    nudged[0] += START_TOLERANCE / 2.0;
    put(&connector, &engine, &machine, &nudged).await;

    assert_eq!(connector.run_plan(plan.plan).await, Ok(()));
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_refuse_a_plan_it_does_not_keep() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (_engine, connector) = connected(&machine).await;

    assert_eq!(
        connector.run_plan(4_242).await,
        Err(MachineError::NoSuchPlan { plan: 4_242 })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_say_an_arm_with_no_frame_cannot_be_planned_for() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (_engine, connector) = connected(&machine).await;
    let goal = Goal {
        frame: None,
        pose: Pose {
            x: 300.0,
            y: 0.0,
            z: 300.0,
            o_x: 0.0,
            o_y: 0.0,
            o_z: -1.0,
            theta: 0.0,
        },
    };

    let refused = connector.plan("loose", &goal).await;

    assert!(
        matches!(&refused, Err(MachineError::InvalidCommand { reason }) if reason.contains("no frame")),
        "{refused:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_should_name_what_the_arm_touches_where_it_starts() {
    let machine = FakeMachine::start(ARM_IN_A_CRATE);
    let (engine, connector) = connected(&machine).await;
    let goal = Goal {
        frame: None,
        pose: end_at(&connector, &engine, &machine, &BENT).await,
    };
    put(&connector, &engine, &machine, &[0.0; 6]).await;

    let plan = connector.plan("arm1", &goal).await.expect("plans");

    let touched: Vec<&str> = plan.touching.iter().map(|t| t.obstacle.as_str()).collect();
    assert_eq!(touched, ["crate"], "{:?}", plan.touching);
    assert!(
        plan.touching[0].parts.iter().any(|p| p == "ee_link"),
        "{:?}",
        plan.touching[0].parts
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_end_a_running_plan() {
    let machine = FakeMachine::start(SLOW_ARM);
    let (engine, connector) = connected(&machine).await;
    let start = end_at(&connector, &engine, &machine, &BENT).await;
    let mut far = BENT;
    far[0] += 120.0;
    let goal_pose = end_at(&connector, &engine, &machine, &far).await;
    put(&connector, &engine, &machine, &BENT).await;
    let plan = connector
        .plan(
            "arm1",
            &Goal {
                frame: None,
                pose: goal_pose,
            },
        )
        .await
        .expect("plans");
    assert!(start.x != goal_pose.x, "the goal is somewhere else");

    let running = tokio::spawn(connector.run_plan(plan.plan));
    tokio::time::sleep(Duration::from_millis(600)).await;
    let asked = Instant::now();
    connector.stop_all().await.expect("stops");
    let ended = tokio::time::timeout(Duration::from_secs(8), running)
        .await
        .expect("the run ends once stopped")
        .expect("the task finishes");
    let took = asked.elapsed();

    assert_eq!(
        ended,
        Err(MachineError::Stopped {
            method: "MoveThroughJointPositions".to_owned()
        })
    );
    // Readings arrive a little after the arm is where they say.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let stopped_at = joints_read(&engine, &machine).expect("read");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let later = joints_read(&engine, &machine).expect("read");
    assert!(
        near(&stopped_at, &later, 1e-6),
        "still moving: {stopped_at:?} then {later:?}"
    );
    let last = plan.steps.last().expect("a last step");
    assert!(
        !near(&later, last, 1.0),
        "the arm reached the goal: {later:?}"
    );
    println!(
        "the run ended {} ms after Stop was asked for",
        took.as_millis()
    );
}

/// What became of the plans, in short: `made <plan> by <who>`, or
/// `<state> <plan> by <who>`.
fn events_of(connector: &Connector) -> Vec<String> {
    connector
        .plan_events(0)
        .into_iter()
        .map(|event| match event.what {
            PlanHappened::Made(plan) => format!("made {} by {}", plan.plan, plan.by),
            PlanHappened::Run(run) => format!("{:?} {} by {}", run.state, run.plan, run.by),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_events_should_say_who_made_a_plan_and_who_ran_it_to_its_end() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let plan = connector
        .plan_by("Claude Code", "arm1", &goal)
        .await
        .expect("plans");

    connector.run_plan(plan.plan).await.expect("runs");

    let n = plan.plan;
    assert_eq!(
        events_of(&connector),
        [
            format!("made {n} by Claude Code"),
            format!("Started {n} by {OPERATOR}"),
            format!("Ran {n} by {OPERATOR}"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_events_should_say_a_run_the_start_check_refused_never_started() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let plan = connector.plan("arm1", &goal).await.expect("plans");
    let mut nudged = BENT;
    nudged[2] += 5.0;
    put(&connector, &engine, &machine, &nudged).await;

    let _ = connector.run_plan_by("Codex", plan.plan).await;

    let last = connector.plan_events(0).pop().expect("an event");
    let PlanHappened::Run(run) = last.what else {
        panic!("a run was expected");
    };
    assert_eq!(
        (run.state, run.by.as_str(), run.reason.as_deref()),
        (
            RunState::Refused,
            "Codex",
            Some(
                "arm1 has moved since the plan was made: its joint 2 is 5.00 deg from where the plan starts"
            )
        )
    );
    assert_eq!(
        events_of(&connector).len(),
        2,
        "{:?}",
        events_of(&connector)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_events_should_say_a_run_ended_by_a_stop_was_stopped() {
    let machine = FakeMachine::start(SLOW_ARM);
    let (engine, connector) = connected(&machine).await;
    let mut far = BENT;
    far[0] += 120.0;
    let goal_pose = end_at(&connector, &engine, &machine, &far).await;
    put(&connector, &engine, &machine, &BENT).await;
    let plan = connector
        .plan(
            "arm1",
            &Goal {
                frame: None,
                pose: goal_pose,
            },
        )
        .await
        .expect("plans");
    let running = tokio::spawn(connector.run_plan(plan.plan));
    tokio::time::sleep(Duration::from_millis(600)).await;

    connector.stop_all().await.expect("stops");
    let _ = tokio::time::timeout(Duration::from_secs(8), running).await;

    let n = plan.plan;
    assert_eq!(
        events_of(&connector)[1..],
        [
            format!("Started {n} by {OPERATOR}"),
            format!("Stopped {n} by {OPERATOR}"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_events_should_forget_the_plans_of_the_machine_connected_before() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    connector.plan("arm1", &goal).await.expect("plans");

    connector.connect(&machine.address, None);

    assert!(connector.plan_events(0).is_empty());
}

/// Planning times on this computer. Run by hand:
/// `cargo test -p disrupt-machine --test motion -- --ignored --nocapture planning_times`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a test"]
async fn planning_times() {
    const RUNS: usize = 10;
    let machine = FakeMachine::start(ARM_IN_A_CRATE);
    let (engine, connector) = connected(&machine).await;
    let near_goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        150.0,
        150.0,
        -100.0,
    );
    let mut far = BENT;
    far[0] += 68.75;
    far[1] += 17.19;
    far[2] -= 17.19;
    far[3] += 11.46;
    let far_goal = Goal {
        frame: None,
        pose: end_at(&connector, &engine, &machine, &far).await,
    };
    let start = end_at(&connector, &engine, &machine, &BENT).await;
    let past_wall = moved_by(start, 0.0, 300.0, 0.0);
    // A wall across the straight way there, put in the configuration once the start is known.
    let wall = format!(
        r#"{{ "name": "wall", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
              "frame": {{ "parent": "world", "translation": {{ "x": {}, "y": {}, "z": {} }},
                          "geometry": {{ "type": "box", "x": 300, "y": 40, "z": 300 }} }} }}"#,
        start.x,
        start.y + 150.0,
        start.z
    );
    let mut components: Vec<serde_json::Value> =
        serde_json::from_str(ARM_IN_A_CRATE).expect("the components are JSON");
    components.push(serde_json::from_str(&wall).expect("the wall is JSON"));
    let goals = [
        ("near", near_goal),
        ("far", far_goal),
        ("around a wall", past_wall),
    ];
    for (name, goal) in goals {
        if name == "around a wall" {
            machine.configure(&serde_json::Value::Array(components.clone()).to_string());
            assert!(
                eventually(Duration::from_secs(30), || connector
                    .frame_system()
                    .is_some_and(|(_, system)| system
                        .frames
                        .iter()
                        .any(|f| f.name == "wall")))
                .await,
                "the wall never arrived"
            );
        }
        let mut times = Vec::new();
        let mut steps = Vec::new();
        for _ in 0..RUNS {
            put(&connector, &engine, &machine, &BENT).await;
            match connector.plan("arm1", &goal).await {
                Ok(plan) => {
                    times.push(plan.planned_ms);
                    steps.push(plan.steps.len());
                }
                Err(error) => println!("{name}: {error}"),
            }
        }
        times.sort_by(f64::total_cmp);
        let load = std::process::Command::new("sysctl")
            .args(["-n", "vm.loadavg"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default();
        if let (Some(least), Some(most)) = (times.first(), times.last()) {
            println!(
                "{name}: min {least:.0} ms, median {:.0} ms, max {most:.0} ms, steps {steps:?}, load {load}",
                times[times.len() / 2],
            );
        }
    }
}
