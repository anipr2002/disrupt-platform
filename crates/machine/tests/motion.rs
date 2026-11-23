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
    Client, Command, Connector, Goal, MachineError, MoveLimit, OPERATOR, PlanHappened, Pose,
    RunState, START_TOLERANCE, State,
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

/// A UR5e on Disrupt's simulated arm (`disrupt:sim:arm`), which, as a real arm's driver
/// should, moves no faster than a run asks: at most 60 °/s, speeding up at 120 °/s².
/// viam-server's own fake and simulated arms ignore what a run asks.
const LIMITED_ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "disrupt:sim:arm",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } }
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

/// The fake UR5e at the world's origin, and a table frame, with no shape, turned a
/// quarter about z and set off from the origin, for obstacles to be placed in.
const ARM_AND_TABLE: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } },
    { "name": "table", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": -400, "y": -500, "z": 30 },
                 "orientation": { "type": "ov_degrees",
                                  "value": { "x": 0, "y": 0, "z": 1, "th": 90 } } } }
]"#;

/// The fake UR5e with a gripper on its end, 100 mm out along the end's z, and a box on
/// the world that is not on the arm.
const ARM_WITH_GRIPPER: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } },
    { "name": "gripper1", "api": "rdk:component:gripper", "model": "rdk:builtin:fake",
      "frame": { "parent": "arm1", "translation": { "x": 0, "y": 0, "z": 100 } } },
    { "name": "post", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": 0, "y": 900, "z": 0 } } }
]"#;

/// Where the table frame of [`ARM_AND_TABLE`] is in the world, and how it is turned: a
/// quarter about z, so its x is the world's y and its y the world's -x.
const TABLE: [f64; 3] = [-400.0, -500.0, 30.0];

/// A world state store of Disrupt's module (`disrupt:sim:obstacles`) called `name`,
/// holding `obstacles`, a JSON list; with `silent`, it never answers.
fn store(name: &str, obstacles: &str, silent: bool) -> String {
    format!(
        r#"{{ "name": "{name}", "api": "rdk:service:world_state_store", "model": "disrupt:sim:obstacles",
              "attributes": {{ "obstacles": {obstacles}, "silent": {silent} }} }}"#
    )
}

/// Waits until the connector lists the world state store `name` among the machine's
/// resources.
async fn store_listed(connector: &Connector, name: &str) -> bool {
    eventually(Duration::from_secs(30), || {
        connector
            .status()
            .resources
            .iter()
            .any(|r| r.name == name && r.api == "rdk:service:world_state_store")
    })
    .await
}

/// Whether `point` lies inside a box centred on `centre` with half sizes `half`, all
/// along the world's axes.
fn inside(point: &Pose, centre: [f64; 3], half: [f64; 3]) -> bool {
    (point.x - centre[0]).abs() < half[0]
        && (point.y - centre[1]).abs() < half[1]
        && (point.z - centre[2]).abs() < half[2]
}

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
    // With a module to start, viam-server answers before it has built every part.
    assert!(
        eventually(Duration::from_secs(30), || connector
            .frame_system()
            .is_some_and(|(_, system)| system
                .frames
                .iter()
                .any(|f| f.name == "arm1")))
        .await,
        "arm1 never had a frame: {:?}",
        connector.frame_system()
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
        part: None,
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
async fn a_plan_for_a_gripper_should_put_the_gripper_at_the_goal() {
    let machine = FakeMachine::start(ARM_WITH_GRIPPER);
    let (engine, connector) = connected(&machine).await;
    let end_now = end_at(&connector, &engine, &machine, &BENT).await;
    // The gripper is 100 mm along the end's z, which is the direction the pose gives.
    let out = |p: &Pose, by: f64| [p.x + p.o_x * by, p.y + p.o_y * by, p.z + p.o_z * by];
    let [x, y, z] = out(&end_now, 100.0);
    let mut goal = moved_by(Pose { x, y, z, ..end_now }, 150.0, 150.0, -100.0);
    goal.part = Some("gripper1".to_owned());

    let plan = connector.plan("arm1", &goal).await.expect("plans");
    let reached = end_at(
        &connector,
        &engine,
        &machine,
        plan.steps.last().expect("a last step"),
    )
    .await;

    let gripper = out(&reached, 100.0);
    let off = ((gripper[0] - goal.pose.x).powi(2)
        + (gripper[1] - goal.pose.y).powi(2)
        + (gripper[2] - goal.pose.z).powi(2))
    .sqrt();
    assert!(
        off < 1.0,
        "the last step puts the gripper {off} mm from the goal"
    );
    assert_eq!(plan.goal.part.as_deref(), Some("gripper1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_refuse_a_part_that_is_not_on_the_arm() {
    let machine = FakeMachine::start(ARM_WITH_GRIPPER);
    let (engine, connector) = connected(&machine).await;
    let mut goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        50.0,
        0.0,
    );
    goal.part = Some("post".to_owned());

    let error = connector.plan("arm1", &goal).await.expect_err("refuses");

    assert!(
        error.to_string().contains("post is not mounted on arm1"),
        "{error}"
    );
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
        part: None,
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
        part: None,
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

/// A slab across the straight way from where the end starts at [`BENT`] to 300 mm
/// below, held by a world state store in the turned table frame of [`ARM_AND_TABLE`],
/// with its shape set off from its place. Placed wrongly by any of the three (the
/// table's place, its turn, the shape's offset) it misses the arm's way altogether. It
/// keeps clear of the arm where it starts, the wrist being above it and the forearm
/// running near y = 0 beside it: an obstacle the arm touches where it starts is ignored
/// for the parts touching it, so the plan would prove less.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_should_go_around_an_obstacle_a_world_state_store_holds_in_a_parts_frame() {
    let mut machine = FakeMachine::start_with_module_and_services("[]", ARM_AND_TABLE);
    let (engine, connector) = connected(&machine).await;
    let start = end_at(&connector, &engine, &machine, &BENT).await;
    let goal = moved_by(start, 0.0, 0.0, -300.0);
    // The slab in the world: 300 mm along x, 160 along y, 40 along z, a third of the
    // way down, where neither the wrist at the start nor at the goal reaches it.
    let wall = [start.x, start.y - 20.0, start.z - 100.0];
    let half = [150.0, 80.0, 20.0];
    // Straight there, the end goes through where the wall will be.
    let straight = connector.plan("arm1", &goal).await.expect("plans");
    assert_eq!(straight.steps.len(), 2, "{:?}", straight.steps);
    let a_third: Vec<f64> = straight.steps[0]
        .iter()
        .zip(&straight.steps[1])
        .map(|(a, b)| a + (b - a) / 3.0)
        .collect();
    let through = end_at(&connector, &engine, &machine, &a_third).await;
    assert!(
        inside(&through, wall, half),
        "the straight way passes {through:?}"
    );

    // In the table's frame, turned a quarter about z: the world's (x, y) is the
    // table's (y, -x) from the table's place, and its sizes swap the same way. The shape sits 400 mm along the
    // obstacle's -y from its place, which is the world's +x.
    let (dx, dy, dz) = (wall[0] - TABLE[0], wall[1] - TABLE[1], wall[2] - TABLE[2]);
    let placed = (dy, -dx + 400.0, dz);
    let obstacles = format!(
        r#"[ {{ "name": "wall", "parent": "table",
                "translation": {{ "x": {}, "y": {}, "z": {} }},
                "geometry": {{ "type": "box", "x": 160, "y": 300, "z": 40,
                              "translation": {{ "x": 0, "y": -400, "z": 0 }} }} }} ]"#,
        placed.0, placed.1, placed.2
    );
    machine.configure_services(
        &format!("[ {} ]", store("seen", &obstacles, false)),
        ARM_AND_TABLE,
    );
    assert!(
        store_listed(&connector, "seen").await,
        "the store never arrived"
    );
    put(&connector, &engine, &machine, &BENT).await;

    let plan = connector
        .plan("arm1", &goal)
        .await
        .expect("plans around it");

    assert!(plan.touching.is_empty(), "touches {:?}", plan.touching);
    assert!(plan.steps.len() > 2, "{} steps", plan.steps.len());
    assert!(
        plan.path_mm > straight.path_mm,
        "{} mm, against {} mm straight",
        plan.path_mm,
        straight.path_mm
    );
    let mut on_the_way = Vec::new();
    for pair in plan.steps.windows(2) {
        on_the_way.push(pair[0].clone());
        on_the_way.push(
            pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(a, b)| (a + b) / 2.0)
                .collect(),
        );
    }
    for joints in &on_the_way {
        let end = end_at(&connector, &engine, &machine, joints).await;
        assert!(!inside(&end, wall, half), "the end passes {end:?}");
    }
}

/// The fake UR5e of [`FAKE_ARM`] and an obstacle as the Scene's build mode adds one:
/// viam-server's own `obstacle` model, a box of `size` centred at `at` in the world.
fn arm_and_obstacle(at: [f64; 3], size: [f64; 3]) -> String {
    format!(
        r#"[
    {{ "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": {{ "arm-model": "ur5e" }}, "frame": {{ "parent": "world" }} }},
    {{ "name": "slab", "api": "rdk:component:generic", "model": "rdk:builtin:obstacle",
      "attributes": {{ "geometries": [ {{ "type": "box", "x": {}, "y": {}, "z": {} }} ] }},
      "frame": {{ "parent": "world", "translation": {{ "x": {}, "y": {}, "z": {} }},
                 "orientation": {{ "type": "ov_degrees", "value": {{ "x": 0, "y": 0, "z": 1, "th": 0 }} }} }} }}
]"#,
        size[0], size[1], size[2], at[0], at[1], at[2]
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_should_go_around_an_obstacle_added_to_the_configuration() {
    let machine = FakeMachine::start(
        r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } }
]"#,
    );
    let (engine, connector) = connected(&machine).await;
    let start = end_at(&connector, &engine, &machine, &BENT).await;
    let goal = moved_by(start, 0.0, 0.0, -300.0);
    // The arm's base is at the world's origin, so its frame and the world's agree.
    let slab = [start.x, start.y - 20.0, start.z - 100.0];
    let half = [150.0, 80.0, 20.0];
    let straight = connector.plan("arm1", &goal).await.expect("plans");
    assert_eq!(straight.steps.len(), 2, "{:?}", straight.steps);

    machine.configure(&arm_and_obstacle(slab, [300.0, 160.0, 40.0]));
    assert!(
        eventually(Duration::from_secs(30), || connector
            .frame_system()
            .is_some_and(|(_, system)| system
                .frames
                .iter()
                .any(|f| f.name == "slab")))
        .await,
        "the obstacle never reached the frame system"
    );
    put(&connector, &engine, &machine, &BENT).await;

    let plan = connector
        .plan("arm1", &goal)
        .await
        .expect("plans around it");

    assert!(plan.touching.is_empty(), "touches {:?}", plan.touching);
    assert!(plan.steps.len() > 2, "{} steps", plan.steps.len());
    for pair in plan.steps.windows(2) {
        for joints in [
            pair[0].clone(),
            pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(a, b)| (a + b) / 2.0)
                .collect::<Vec<f64>>(),
        ] {
            let end = end_at(&connector, &engine, &machine, &joints).await;
            assert!(!inside(&end, slab, half), "the end passes {end:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_refuse_and_name_a_world_state_store_that_does_not_answer() {
    let services = format!(
        "[ {}, {} ]",
        store("seen", "[]", false),
        store("hung", "[]", true)
    );
    let machine = FakeMachine::start_with_module_and_services(&services, FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    assert!(
        store_listed(&connector, "hung").await,
        "the store never arrived"
    );
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );
    let asked = Instant::now();

    let refused = connector.plan("arm1", &goal).await;

    assert!(
        matches!(&refused, Err(MachineError::ObstaclesUnknown { store, .. }) if store == "hung"),
        "{refused:?}"
    );
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "took {:?}",
        asked.elapsed()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_refuse_and_name_a_world_state_store_viam_server_says_has_failed() {
    // A mesh is not a shape the store can hold, so viam-server fails to build it.
    let broken = store(
        "broken",
        r#"[ { "name": "scan", "geometry": { "type": "mesh" } } ]"#,
        false,
    );
    let machine = FakeMachine::start_with_module_and_services(&format!("[ {broken} ]"), FAKE_ARM);
    let (engine, connector) = connected(&machine).await;
    assert!(
        eventually(Duration::from_secs(30), || {
            connector.status().health.is_some_and(|health| {
                health
                    .parts
                    .iter()
                    .any(|p| p.name.name == "broken" && p.error.is_some())
            })
        })
        .await,
        "viam-server never said the store failed: {:?}",
        connector.status().health
    );
    let goal = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        0.0,
        200.0,
        0.0,
    );

    let refused = connector.plan("arm1", &goal).await;

    assert!(
        matches!(&refused, Err(MachineError::ObstaclesUnknown { store, reason }) if store == "broken" && reason.contains("mesh")),
        "{refused:?}"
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
                part: None,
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

    let _ = connector.run_plan_by("Codex", plan.plan, None).await;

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
                part: None,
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
    const RUNS: usize = 20;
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
        part: None,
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
    // A step of a drag, as an instant preview would plan it at each move of the pointer.
    let nudge = moved_by(
        end_at(&connector, &engine, &machine, &BENT).await,
        20.0,
        0.0,
        0.0,
    );
    let goals = [
        ("a 20 mm nudge", nudge),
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
            // Two frames at 60 Hz: what an instant preview would have to answer within.
            let in_two_frames = times.iter().filter(|t| **t <= 33.4).count();
            println!(
                "{name}: min {least:.0} ms, median {:.0} ms, max {most:.0} ms, {in_two_frames} of {} within two frames, steps {steps:?}, load {load}",
                times[times.len() / 2],
                times.len(),
            );
        }
    }
}

/// What the module's arm says its last move was asked to go at, and went at.
async fn last_move(machine: &FakeMachine) -> serde_json::Value {
    let client = Client::dial(&machine.address, SOON)
        .await
        .expect("a client of its own");
    let answer = client
        .do_command(
            "rdk:component:arm",
            "arm1",
            &serde_json::json!({ "last_move": true }),
        )
        .await
        .expect("the module's arm answers");
    answer["last_move"].clone()
}

/// Whether `value`, a number in the module's answer, is `expected`. viam-server turns
/// the degrees sent into radians for the driver, which turns them back.
fn about(value: &serde_json::Value, expected: f64) -> bool {
    value.as_f64().is_some_and(|v| (v - expected).abs() < 1e-9)
}

/// How long the module's arm takes along `steps`, in seconds, going straight between
/// them at `limit`, from rest to rest at each: its joint that goes furthest speeds up
/// to the limit and slows down again.
fn seconds_along(steps: &[Vec<f64>], limit: MoveLimit) -> f64 {
    let (v, a) = (limit.speed_deg_s, limit.accel_deg_s2);
    steps
        .windows(2)
        .map(|pair| {
            let d = pair[0]
                .iter()
                .zip(&pair[1])
                .map(|(from, to)| (to - from).abs())
                .fold(0.0, f64::max);
            if d >= v * v / a {
                d / v + v / a
            } else {
                2.0 * (d / a).sqrt()
            }
        })
        .sum()
}

/// A plan of arm1 from `BENT` to `BENT` with its base turned by `degrees`.
async fn turn_plan(
    connector: &Connector,
    engine: &Engine,
    machine: &FakeMachine,
    degrees: f64,
) -> std::sync::Arc<disrupt_machine::Plan> {
    let mut far = BENT;
    far[0] += degrees;
    let goal_pose = end_at(connector, engine, machine, &far).await;
    put(connector, engine, machine, &BENT).await;
    connector
        .plan(
            "arm1",
            &Goal {
                frame: None,
                part: None,
                pose: goal_pose,
            },
        )
        .await
        .expect("plans")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_should_send_the_arm_the_machines_speed_limit() {
    let machine = FakeMachine::start_with_module(LIMITED_ARM);
    let (engine, connector) = connected(&machine).await;
    let plan = turn_plan(&connector, &engine, &machine, 5.0).await;

    connector.run_plan(plan.plan).await.expect("runs");

    let last = last_move(&machine).await;
    assert!(about(&last["asked_speed_degs_per_sec"], 10.0), "{last}");
    assert!(
        about(&last["asked_acceleration_degs_per_sec2"], 20.0),
        "{last}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_should_go_no_faster_than_the_machines_limit_when_asked_for_faster() {
    let machine = FakeMachine::start_with_module(LIMITED_ARM);
    let (engine, connector) = connected(&machine).await;
    let plan = turn_plan(&connector, &engine, &machine, 5.0).await;
    connector.set_move_limit(15.0).expect("a limit in range");

    connector
        .run_plan_by("Codex", plan.plan, Some(90.0))
        .await
        .expect("runs");

    let last = last_move(&machine).await;
    assert!(about(&last["asked_speed_degs_per_sec"], 15.0), "{last}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_should_go_slower_when_asked_for_slower() {
    let machine = FakeMachine::start_with_module(LIMITED_ARM);
    let (engine, connector) = connected(&machine).await;
    let plan = turn_plan(&connector, &engine, &machine, 2.0).await;

    connector
        .run_plan_by("Codex", plan.plan, Some(4.0))
        .await
        .expect("runs");

    let last = last_move(&machine).await;
    assert!(about(&last["asked_speed_degs_per_sec"], 4.0), "{last}");
    assert!(
        about(&last["asked_acceleration_degs_per_sec2"], 8.0),
        "{last}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limited_run_should_take_as_long_as_its_limit_says() {
    let machine = FakeMachine::start_with_module(LIMITED_ARM);
    let (engine, connector) = connected(&machine).await;
    let plan = turn_plan(&connector, &engine, &machine, 40.0).await;
    let limit = connector.set_move_limit(20.0).expect("a limit in range");
    let expected = seconds_along(&plan.steps, limit);
    // At the arm's own 60 °/s the same run would take a third as long, or less.
    let unlimited = seconds_along(&plan.steps, MoveLimit::new(60.0).expect("in range"));
    assert!(
        expected > 2.0 * unlimited,
        "{expected} s against {unlimited} s"
    );

    let started = Instant::now();
    connector.run_plan(plan.plan).await.expect("runs");
    let took = started.elapsed().as_secs_f64();

    // Calls over loopback and the arm's 1 ms look at its clock add a little.
    assert!(
        took >= expected - 0.02 && took <= expected + 0.4,
        "took {took:.3} s; the limit says {expected:.3} s"
    );
    let last = last_move(&machine).await;
    assert!(
        (last["seconds"].as_f64().expect("seconds") - expected).abs() < 0.01,
        "{last} against {expected}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn move_limit_should_start_at_ten_degrees_a_second_and_keep_what_is_set() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (_engine, connector) = connected(&machine).await;
    assert_eq!(connector.move_limit(), Ok(MoveLimit::default()));

    connector.set_move_limit(30.0).expect("a limit in range");

    assert_eq!(connector.move_limit().map(|l| l.speed_deg_s), Ok(30.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn set_move_limit_should_refuse_a_speed_out_of_range_and_keep_the_limit() {
    let machine = FakeMachine::start(FAKE_ARM);
    let (_engine, connector) = connected(&machine).await;

    assert!(connector.set_move_limit(500.0).is_err());

    assert_eq!(connector.move_limit(), Ok(MoveLimit::default()));
}

#[test]
fn move_limit_should_need_a_machine() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));

    assert_eq!(connector.move_limit(), Err(MachineError::NotConnected));
    assert_eq!(
        connector.set_move_limit(20.0),
        Err(MachineError::NotConnected)
    );
}

/// The time from asking for a stop to the arm saying it is no longer moving, over
/// loopback, against viam-server's simulated arm and Disrupt's. Run by hand:
/// `cargo test -p disrupt-machine --test motion -- --ignored --nocapture stop_times`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a test"]
async fn stop_times() {
    const RUNS: usize = 10;
    for (name, components, module) in [
        ("rdk:builtin:simulated", SLOW_ARM, false),
        ("disrupt:sim:arm", LIMITED_ARM, true),
    ] {
        let machine = if module {
            FakeMachine::start_with_module(components)
        } else {
            FakeMachine::start(components)
        };
        let (engine, connector) = connected(&machine).await;
        let connector = Arc::new(connector);
        connector.set_move_limit(30.0).expect("a limit in range");
        let watcher = Client::dial(&machine.address, SOON)
            .await
            .expect("a client of its own");
        let (mut said, mut ended, mut still) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..RUNS {
            let plan = turn_plan(&connector, &engine, &machine, 120.0).await;
            let running = tokio::spawn(connector.run_plan(plan.plan));
            // Until it is under way.
            let mut moving = false;
            for _ in 0..500 {
                if watcher.arm_is_moving("arm1").await.unwrap_or(false) {
                    moving = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            assert!(moving, "{name} never moved");
            tokio::time::sleep(Duration::from_millis(300)).await;

            let asked = Instant::now();
            let stopping = {
                let connector = Arc::clone(&connector);
                tokio::spawn(async move {
                    connector.stop_all().await.expect("stops");
                    asked.elapsed()
                })
            };
            while watcher.arm_is_moving("arm1").await.unwrap_or(true) {}
            still.push(asked.elapsed().as_secs_f64() * 1e3);
            let _ = running.await;
            ended.push(asked.elapsed().as_secs_f64() * 1e3);
            said.push(stopping.await.expect("the stop ends").as_secs_f64() * 1e3);
        }
        for list in [&mut said, &mut still, &mut ended] {
            list.sort_by(f64::total_cmp);
        }
        let median = |list: &[f64]| list[list.len() / 2];
        let most = |list: &[f64]| list[list.len() - 1];
        println!(
            "{name}, {RUNS} stops: the arm no longer moving after {:.1} ms (median), {:.1} ms (most); \
             StopAll answered after {:.1} ms, {:.1} ms; the run ended after {:.1} ms, {:.1} ms",
            median(&still),
            most(&still),
            median(&said),
            most(&said),
            median(&ended),
            most(&ended),
        );
    }
}
