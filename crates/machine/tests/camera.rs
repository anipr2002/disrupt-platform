//! Pictures from a camera on a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

#[path = "support/link.rs"]
mod link;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{
    Client, Connector, KEPT_PER_SECOND, LIVE_PATIENCE, MachineError, SHOWN_PER_SECOND, State,
};
use link::Link;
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
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_kept_should_be_forgotten_when_another_connection_starts() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    let snapshot = connector.images("cam1", None).await.expect("answers");

    connector.connect(&machine.address, None);

    assert_eq!(connector.picture_at("cam1", None, snapshot.t_ns), None);
}

/// How many answers `camera` gave that were kept from `t0_ns` to `t1_ns`.
fn kept_between(connector: &Connector, camera: &str, t0_ns: i64, t1_ns: i64) -> usize {
    connector
        .pictures_after(0)
        .iter()
        .filter(|t| t.camera == camera && (t0_ns..t1_ns).contains(&t.t_ns))
        .count()
}

/// A machine on this computer has no link to fill, so its cameras are recorded whether
/// shown or not.
#[tokio::test(flavor = "multi_thread")]
async fn every_camera_of_a_machine_on_this_computer_should_be_taken_while_connected() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    // Room for the first picture, which waits on the camera starting up.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let from = now_ns();

    tokio::time::sleep(Duration::from_secs(2)).await;

    let kept = kept_between(&connector, "cam1", from, now_ns());
    // Ten a second for two seconds, give or take a busy computer.
    let expected = (2.0 * KEPT_PER_SECOND) as usize;
    assert!(
        (expected * 6 / 10..=expected + 2).contains(&kept),
        "kept {kept} in 2 s"
    );
    assert!(connector.picture_at("cam1", None, now_ns()).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_shown_should_be_taken_faster() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    let mut after = connector
        .next_picture("cam1", None, None, None)
        .await
        .expect("a first picture")
        .t_ns;
    let from = now_ns();
    let mut shown = 0;

    while now_ns() - from < 2_000_000_000 {
        after = connector
            .next_picture("cam1", None, Some(after), None)
            .await
            .expect("the next picture")
            .t_ns;
        shown += 1;
    }

    let kept = kept_between(&connector, "cam1", from, now_ns());
    // Faster than a camera nobody shows, by half again at least, and never faster
    // than allowed.
    assert!(
        f64::from(u32::try_from(kept).expect("fits")) >= 1.5 * 2.0 * KEPT_PER_SECOND,
        "kept {kept} in 2 s while shown"
    );
    assert!(
        f64::from(u32::try_from(kept).expect("fits")) <= 2.0 * SHOWN_PER_SECOND + 2.0,
        "kept {kept} in 2 s while shown"
    );
    assert!(shown >= kept.saturating_sub(2), "shown {shown} of {kept}");
}

#[tokio::test(flavor = "multi_thread")]
async fn next_picture_should_give_only_a_picture_newer_than_the_one_given() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    let first = connector
        .next_picture("cam1", None, None, None)
        .await
        .expect("a picture");

    let next = connector
        .next_picture("cam1", None, Some(first.t_ns), None)
        .await
        .expect("a newer picture");

    assert!(next.t_ns > first.t_ns);
    assert!(next.image.bytes.starts_with(&JPEG));
}

#[tokio::test(flavor = "multi_thread")]
async fn next_picture_should_refuse_a_component_that_is_not_a_camera() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;

    let error = connector
        .next_picture("motor1", None, None, None)
        .await
        .err();

    assert_eq!(
        error,
        Some(MachineError::InvalidCommand {
            reason: "motor1 is a rdk:component:motor, which has no pictures".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn next_picture_should_say_why_a_camera_stopped_answering() {
    let mut machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;
    connector
        .next_picture("cam1", None, None, None)
        .await
        .expect("a picture");
    let newest = now_ns() + 1_000_000_000;

    machine.kill();
    let asked = std::time::Instant::now();
    let error = connector
        .next_picture("cam1", None, Some(newest), None)
        .await
        .err();

    assert!(error.is_some(), "a picture from a machine that is gone");
    assert!(asked.elapsed() <= LIVE_PATIENCE + Duration::from_secs(1));
}

/// Disrupt's clock camera, holding each answer back 200 ms after it takes the picture.
const SLOW_CAMERA: &str = r#"[
    { "name": "clockcam", "api": "rdk:component:camera", "model": "disrupt:sim:clockcamera",
      "attributes": { "width": 96, "height": 64, "latency_ms": 200 } }
]"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_should_be_timed_when_the_camera_took_it_not_when_it_arrived() {
    let machine = FakeMachine::start_with_module(SLOW_CAMERA);
    let connector = connected(&machine).await;
    // A module's parts are added once it has started.
    assert!(
        eventually(SOON, || connector
            .status()
            .resources
            .iter()
            .any(|r| r.name == "clockcam"))
        .await
    );
    let before = now_ns();

    let snapshot = connector.images("clockcam", None).await.expect("answers");
    let arrived = now_ns();

    // Halfway between asking and hearing back would be about 100 ms before it arrived.
    assert!(
        arrived - snapshot.t_ns >= 200_000_000,
        "timed {} ms before it arrived",
        (arrived - snapshot.t_ns) / 1_000_000
    );
    assert!(snapshot.t_ns >= before);
}

/// A machine with a camera, reached across a network (through a link on this
/// computer's own address on its network), and the link, kept for as long as the
/// connector uses it.
async fn over_a_network(machine: &FakeMachine) -> (Connector, Link) {
    let link = Link::on_the_network(machine.port()).await;
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&link.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    (connector, link)
}

/// How many pictures of `camera` were kept over the next `span`.
async fn kept_over(connector: &Connector, camera: &str, span: Duration) -> usize {
    let from = now_ns();
    tokio::time::sleep(span).await;
    kept_between(connector, camera, from, now_ns())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_on_this_computer_should_have_every_camera_taken() {
    let machine = FakeMachine::start(COMPONENTS);
    let connector = connected(&machine).await;

    assert!(eventually(SOON, || connector.every_camera_taken()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_across_a_network_should_not_have_every_camera_taken() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;

    assert!(!connector.every_camera_taken());
}

/// Pictures cross the same radio as the commands, so a camera nobody shows is not taken.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_across_a_network_should_not_be_taken_while_nothing_wants_it() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;

    let kept = kept_over(&connector, "cam1", Duration::from_secs(2)).await;

    assert_eq!((kept, connector.last_picture()), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_across_a_network_should_be_taken_while_on_screen() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;
    let viewer = connector.viewer();

    viewer.on_screen(["cam1".to_owned()]);
    // Room for the first picture, which waits on the camera starting up.
    assert!(eventually(SOON, || connector.last_picture() > 0).await);
    let kept = kept_over(&connector, "cam1", Duration::from_secs(2)).await;

    let expected = (2.0 * KEPT_PER_SECOND) as usize;
    assert!(
        (expected * 6 / 10..=expected + 2).contains(&kept),
        "kept {kept} in 2 s"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_across_a_network_should_stop_being_taken_once_off_screen() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;
    let viewer = connector.viewer();
    viewer.on_screen(["cam1".to_owned()]);
    assert!(eventually(SOON, || connector.last_picture() > 0).await);

    viewer.on_screen([]);
    // A picture on its way may still arrive.
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(
        kept_over(&connector, "cam1", Duration::from_secs(1)).await,
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_across_a_network_should_stop_being_taken_once_its_viewer_has_gone() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;
    let viewer = connector.viewer();
    viewer.on_screen(["cam1".to_owned()]);
    assert!(eventually(SOON, || connector.last_picture() > 0).await);

    drop(viewer);
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(
        kept_over(&connector, "cam1", Duration::from_secs(1)).await,
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_camera_across_a_network_should_be_taken_while_a_recording_by_hand_is_on() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;

    connector.record_cameras(true);
    assert!(eventually(SOON, || connector.last_picture() > 0).await);
    let recording = kept_over(&connector, "cam1", Duration::from_secs(1)).await;
    connector.record_cameras(false);
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert!(recording >= 5, "kept {recording} in 1 s while recording");
    assert_eq!(
        kept_over(&connector, "cam1", Duration::from_secs(1)).await,
        0
    );
}

/// The renderer's first ask for a camera nothing wanted must not be answered with the
/// picture left from the last time something did, perhaps minutes old.
#[tokio::test(flavor = "multi_thread")]
async fn a_camera_across_a_network_shown_again_should_give_a_new_picture() {
    let machine = FakeMachine::start(COMPONENTS);
    let (connector, _link) = over_a_network(&machine).await;
    let viewer = connector.viewer();
    viewer.on_screen(["cam1".to_owned()]);
    assert!(eventually(SOON, || connector.last_picture() > 0).await);
    viewer.on_screen([]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let left = connector
        .picture_at("cam1", None, now_ns())
        .expect("a picture left")
        .t_ns;

    let shown = connector
        .next_picture("cam1", None, None, None)
        .await
        .expect("a picture");

    assert!(shown.t_ns > left, "given the picture left from before");
}
