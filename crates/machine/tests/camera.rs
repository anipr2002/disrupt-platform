//! Pictures from a camera on a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{Client, Connector, MachineError, State};
use support::{COMPONENTS, FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(10);
/// The first bytes of every JPEG file.
const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];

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
async fn images_should_give_a_cameras_picture_as_jpeg() {
    let machine = FakeMachine::start(COMPONENTS);
    let client = Client::dial(&machine.address, SOON).await.expect("dials");

    let images = client.images("cam1", None).await.expect("answers");

    assert_eq!(images.len(), 1);
    assert_eq!(images[0].mime, "image/jpeg");
    assert!(images[0].bytes.starts_with(&JPEG));
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_images_should_say_when_the_picture_was_taken() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    let before = now_ns();

    let snapshot = connector.images("cam1", None).await.expect("answers");

    assert!((before..=now_ns()).contains(&snapshot.t_ns));
    assert!(snapshot.images[0].bytes.starts_with(&JPEG));
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_images_should_refuse_a_component_that_is_not_a_camera() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;

    let error = connector.images("motor1", None).await.err();

    assert_eq!(
        error,
        Some(MachineError::InvalidCommand {
            reason: "motor1 is a rdk:component:motor, which has no pictures".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_images_should_refuse_a_camera_that_is_not_there() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;

    let error = connector.images("cam9", None).await.err();

    assert_eq!(
        error,
        Some(MachineError::InvalidCommand {
            reason: "cam9 is not on the machine".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connector_images_should_need_a_machine() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));

    let error = connector.images("cam1", None).await.err();

    assert_eq!(error, Some(MachineError::NotConnected));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_taken_should_be_kept_to_look_back_at() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;

    let snapshot = connector.images("cam1", None).await.expect("answers");

    let kept = connector
        .picture_at("cam1", None, snapshot.t_ns)
        .expect("kept");
    assert_eq!(
        (kept.t_ns, &kept.image, kept.sources.len()),
        (snapshot.t_ns, &snapshot.images[0], snapshot.images.len())
    );
    assert_eq!(connector.picture_at("cam1", None, snapshot.t_ns - 1), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_kept_should_be_forgotten_when_another_connection_starts() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    let snapshot = connector.images("cam1", None).await.expect("answers");

    connector.connect(&machine.address, None);

    assert_eq!(connector.picture_at("cam1", None, snapshot.t_ns), None);
}
