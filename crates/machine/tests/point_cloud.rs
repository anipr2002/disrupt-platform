//! Point clouds from a camera on a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_engine::cloud::{KEEP_EVERY_NS, KEPT_POINTS};
use disrupt_machine::{Client, Connector, MachineError, State, decode_pcd};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);

/// The fake camera at its own size, 1280 × 720, whose cloud is 14.7 MB; a small one;
/// and a motor, which has no cloud.
const CAMERAS: &str = r#"[
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" },
    { "name": "small", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "attributes": { "width": 64, "height": 48 } },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" }
]"#;

async fn connected(machine: &FakeMachine) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    connector
}

fn now_ns() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("after 1970")
            .as_nanos(),
    )
    .expect("fits")
}

#[tokio::test(flavor = "multi_thread")]
async fn point_cloud_should_give_a_cloud_larger_than_four_mebibytes_whole() {
    let machine = FakeMachine::start(CAMERAS);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let bytes = client.point_cloud("cam1").await.expect("answers");
    let points = decode_pcd(&bytes).expect("reads");

    assert_eq!(points.positions.len(), 1280 * 720);
    assert!(points.colours.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_point_clouds_should_say_the_fake_camera_does() {
    let machine = FakeMachine::start(CAMERAS);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    assert_eq!(client.gives_point_clouds("small").await, Ok(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_cloud_should_say_when_it_was_taken() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;
    let before = now_ns();

    let taken = connector.cloud("small").await.expect("answers");

    assert!(
        (before..=now_ns()).contains(&taken.t_ns),
        "taken at {}",
        taken.t_ns
    );
    assert_eq!(taken.cloud.len(), 64 * 48);
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_cloud_should_refuse_a_component_that_is_not_a_camera() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;

    let error = connector.cloud("motor1").await.err();

    assert_eq!(
        error,
        Some(MachineError::InvalidCommand {
            reason: "motor1 is a rdk:component:motor, which has no point cloud".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_cloud_should_need_a_machine() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));

    let error = connector.cloud("cam1").await.err();

    assert_eq!(error, Some(MachineError::NotConnected));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cloud_taken_should_be_kept_thinned_to_look_back_at() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;

    let taken = connector.cloud("cam1").await.expect("answers");

    let kept = taken.kept.expect("the first cloud is kept");
    let (t_ns, looked_up) = connector.cloud_at("cam1", taken.t_ns).expect("kept");
    assert_eq!((t_ns, Arc::ptr_eq(&kept, &looked_up)), (taken.t_ns, true));
    assert!(kept.len() <= KEPT_POINTS && kept.len() > KEPT_POINTS / 2);
    assert!(connector.cloud_at("cam1", taken.t_ns - 1).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cloud_taken_soon_after_one_kept_should_not_be_kept() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;
    let first = connector.cloud("small").await.expect("answers");

    let second = connector.cloud("small").await.expect("answers");

    assert!(first.kept.is_some());
    assert_eq!(
        second.kept.is_some(),
        second.t_ns - first.t_ns >= KEEP_EVERY_NS
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn clouds_kept_should_be_forgotten_when_another_connection_starts() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;
    let taken = connector.cloud("small").await.expect("answers");

    connector.connect(&machine.address, None);

    assert!(connector.cloud_at("small", taken.t_ns).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn cloud_cameras_should_name_the_cameras_that_give_clouds() {
    let machine = FakeMachine::start(CAMERAS);
    let connector = connected(&machine).await;

    let cameras = connector.cloud_cameras().await;

    assert_eq!(cameras, ["cam1", "small"]);
}
