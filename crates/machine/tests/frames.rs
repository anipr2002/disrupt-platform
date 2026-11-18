//! A machine's frame system, read from a real viam-server with fake components.

mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Client, Connector, ResourceName, Shape, State};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);

/// An arm with a kinematic model on a table, a gripper on the arm's end, a camera on a
/// stand and a ball on the table.
const SCENE: &str = r#"[
    { "name": "table", "api": "rdk:component:generic", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": 400, "y": 0, "z": -20 },
                 "geometry": { "type": "box", "x": 800, "y": 600, "z": 40, "label": "table top" } } },
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" },
      "frame": { "parent": "table", "translation": { "x": -300, "y": 100, "z": 20 } } },
    { "name": "gripper1", "api": "rdk:component:gripper", "model": "rdk:builtin:fake",
      "frame": { "parent": "arm1", "translation": { "x": 0, "y": 0, "z": 50 },
                 "geometry": { "type": "capsule", "r": 20, "l": 100 } } },
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "frame": { "parent": "world", "translation": { "x": 500, "y": -300, "z": 800 },
                 "orientation": { "type": "ov_degrees", "value": { "x": 0, "y": 0, "z": -1, "th": 0 } } } },
    { "name": "ball", "api": "rdk:component:sensor", "model": "rdk:builtin:fake",
      "frame": { "parent": "table", "translation": { "x": 100, "y": 100, "z": 70 },
                 "geometry": { "type": "sphere", "r": 50 } } }
]"#;

fn arm_resources() -> Vec<ResourceName> {
    vec![ResourceName {
        api: "rdk:component:arm".to_owned(),
        name: "arm1".to_owned(),
    }]
}

#[tokio::test(flavor = "multi_thread")]
async fn frame_system_should_list_every_part_with_a_frame_and_its_parent() {
    let machine = FakeMachine::start(SCENE);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let system = client.frame_system(&[]).await.expect("answers");

    let mut parents: Vec<(&str, &str)> = system
        .frames
        .iter()
        .map(|f| (f.name.as_str(), f.parent.as_str()))
        .collect();
    parents.sort_unstable();
    assert_eq!(
        parents,
        [
            ("arm1", "table"),
            ("ball", "table"),
            ("cam1", "world"),
            ("gripper1", "arm1"),
            ("table", "world"),
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn frame_system_should_give_a_frames_geometry_as_configured() {
    let machine = FakeMachine::start(SCENE);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let system = client.frame_system(&[]).await.expect("answers");

    let table = system
        .frames
        .iter()
        .find(|f| f.name == "table")
        .expect("a table");
    let geometry = table.geometry.as_ref().expect("a geometry");
    assert_eq!(geometry.label, "table top");
    assert_eq!(
        geometry.shape,
        Shape::Box {
            x: 800.0,
            y: 600.0,
            z: 40.0
        }
    );
    assert_eq!((table.offset.x, table.offset.z), (400.0, -20.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn frame_system_should_give_an_arm_its_model_and_joint_signals() {
    let machine = FakeMachine::start(SCENE);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let system = client
        .frame_system(&arm_resources())
        .await
        .expect("answers");

    let arm = system
        .frames
        .iter()
        .find(|f| f.name == "arm1")
        .expect("an arm");
    let model = arm.model.as_ref().expect("a model");
    // The UR5e has six joints and a capsule or sphere around each link.
    assert_eq!(model.joints.len(), 6);
    assert!(model.links.iter().all(|link| !link.geometries.is_empty()));
    assert_eq!(arm.inputs.len(), 6);
    assert_eq!(arm.inputs[0], "arm1/joint0");
}

#[tokio::test(flavor = "multi_thread")]
async fn frame_system_should_leave_out_the_arms_visual_meshes() {
    let machine = FakeMachine::start(SCENE);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let system = client.frame_system(&[]).await.expect("answers");

    // viam-server sends about 800 kB of compressed meshes for this arm.
    let json = serde_json::to_string(&system).expect("serialises");
    assert!(json.len() < 50_000, "{} bytes", json.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_read_the_frame_system_once_connected() {
    let machine = FakeMachine::start(SCENE);
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);

    assert!(
        eventually(SOON, || connector.status().frames.is_some()).await,
        "status is {:?}",
        connector.status()
    );

    let seen = connector.status().frames.expect("seen");
    assert_eq!(seen.frames, 5);
    let (revision, system) = connector.frame_system().expect("kept");
    assert_eq!(revision, seen.revision);
    let arm = system
        .frames
        .iter()
        .find(|f| f.name == "arm1")
        .expect("an arm");
    // The connector knows arm1 is an arm, so it names the arm's joint signals.
    assert_eq!(arm.inputs.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_read_the_frame_system_again_when_a_frame_moves() {
    let machine = FakeMachine::start(SCENE);
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(eventually(SOON, || connector.status().frames.is_some()).await);
    assert_eq!(connector.status().state, State::Connected);
    let (before, _) = connector.frame_system().expect("kept");

    machine.configure(&SCENE.replace(
        r#""x": 400, "y": 0, "z": -20"#,
        r#""x": 900, "y": 0, "z": -20"#,
    ));

    let moved = || {
        connector.frame_system().is_some_and(|(revision, system)| {
            revision > before
                && system
                    .frames
                    .iter()
                    .any(|f| f.name == "table" && f.offset.x == 900.0)
        })
    };
    assert!(
        eventually(Duration::from_secs(20), moved).await,
        "the table never moved: {:?}",
        connector.frame_system()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_forget_the_frame_system_when_disconnected() {
    let machine = FakeMachine::start(SCENE);
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(eventually(SOON, || connector.status().frames.is_some()).await);

    connector.disconnect();

    assert!(connector.frame_system().is_none());
    assert!(connector.status().frames.is_none());
}

/// The scene the UI's tests use: the end-to-end tests' scene machine.
const SCENE_MACHINE: &str = "../../apps/desktop/e2e/fixtures/scene-machine.json";
/// Its frame system as this crate gives it, which the UI's forward kinematics read.
const SCENE_FRAMES: &str = "../../apps/desktop/src/lib/scene/fixtures/scene-machine.frames.json";

/// Proves the frame system the UI's tests read is still what this crate makes of the
/// scene machine, which is the only automatic check that the two agree. After a
/// deliberate change, write it again with
/// `UPDATE_FIXTURES=1 cargo test -p disrupt-machine --test frames fixture`.
#[tokio::test(flavor = "multi_thread")]
async fn frame_system_fixture_should_match_what_the_scene_machine_gives() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let config: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(manifest.join(SCENE_MACHINE)).expect("the fixture exists"),
    )
    .expect("the fixture is JSON");
    let components = config["components"].to_string();
    let machine = FakeMachine::start(&components);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let system = client
        .frame_system(&arm_resources())
        .await
        .expect("answers");

    let path = manifest.join(SCENE_FRAMES);
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        let mut json = serde_json::to_string_pretty(&system).expect("serialises");
        json.push('\n');
        std::fs::write(&path, json).expect("writes the fixture");
    }
    let kept: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("the fixture exists"))
            .expect("the fixture is JSON");
    let made = serde_json::to_value(&system).expect("serialises");
    // viam-server's offsets carry rounding of about 1e-14 that differs from run to run.
    assert!(
        alike(&kept, &made),
        "the fixture differs from what the scene machine gives:\n{made:#}"
    );
}

/// Whether two JSON values are the same, with numbers within a nanometre.
fn alike(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-6,
            _ => false,
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| alike(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, x)| y.get(key).is_some_and(|y| alike(x, y)))
        }
        _ => a == b,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_give_the_obstacles_a_world_state_store_reports() {
    let machine = FakeMachine::start_with_services(
        r#"[ { "name": "world", "api": "rdk:service:world_state_store", "model": "rdk:builtin:fake" } ]"#,
        SCENE,
    );
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(eventually(SOON, || connector.status().state == State::Connected).await);

    let obstacles = connector.reported_obstacles().await.expect("answers");

    // viam-server's fake store holds a box, a sphere and a capsule that stay put, and
    // a box that moves.
    let mut names: Vec<&str> = obstacles.iter().map(|o| o.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "dynamic-box",
            "static-box",
            "static-capsule",
            "static-sphere"
        ]
    );
    let sphere = obstacles
        .iter()
        .find(|o| o.name == "static-sphere")
        .expect("a sphere");
    assert_eq!(sphere.service, "world");
    assert_eq!(
        sphere.geometry.as_ref().map(|g| g.shape.clone()),
        Some(Shape::Sphere { radius: 500.0 })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_should_report_no_obstacles_from_a_machine_with_no_world_state_store() {
    let machine = FakeMachine::start(SCENE);
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(eventually(SOON, || connector.status().state == State::Connected).await);

    assert_eq!(
        connector.reported_obstacles().await.expect("answers"),
        Vec::new()
    );
}
