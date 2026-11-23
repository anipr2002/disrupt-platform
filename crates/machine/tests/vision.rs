//! What viam-server's own vision services find in a camera's pictures, on a real
//! viam-server: a colour detector looking at a fixed picture of a red square and a
//! blue bar (`fixtures/shapes.png`), and the fake service, which always finds the same.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use disrupt_machine::{
    Classification, Connector, Detection, MachineError, Seen, State, VISION, VisionService,
};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(20);
/// The first bytes of every JPEG file.
const JPEG: [u8; 3] = [0xff, 0xd8, 0xff];

/// A camera serving the fixture picture, and a camera the fake service is for: it
/// always looks at a camera called `fake_camera`.
fn components() -> String {
    let shapes = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/shapes.png");
    format!(
        r#"[
        {{ "name": "shapes", "api": "rdk:component:camera", "model": "rdk:builtin:image_file",
           "attributes": {{ "color_image_file_path": {shapes:?} }} }},
        {{ "name": "fake_camera", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
           "attributes": {{ "width": 320, "height": 240 }} }},
        {{ "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" }}
    ]"#
    )
}

/// A detector for the fixture's red square, which is `#dc1e1e`, and the fake.
const SERVICES: &str = r##"[
    { "name": "red-finder", "api": "rdk:service:vision", "model": "rdk:builtin:color_detector",
      "attributes": { "detect_color": "#dc1e1e", "hue_tolerance_pct": 0.05,
                      "segment_size_px": 100, "label": "red square", "camera_name": "shapes" } },
    { "name": "fake", "api": "rdk:service:vision", "model": "rdk:builtin:fake" }
]"##;

/// Connected, with both services built. The colour detector does not wait for its
/// camera, so viam-server may build it only on its next try, five seconds later.
async fn connected(machine: &FakeMachine) -> Connector {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));
    connector.connect(&machine.address, None);
    let ready = || {
        let status = connector.status();
        let services = status.resources.iter().filter(|r| r.api == VISION).count();
        status.state == State::Connected && services == 2
    };
    assert!(
        eventually(SOON, ready).await,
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
async fn vision_services_should_say_what_each_does_and_which_camera_it_is_for() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;

    let services = connector.vision_services().await.expect("answers");

    assert_eq!(
        services,
        [
            VisionService {
                name: "fake".to_owned(),
                detections: true,
                classifications: true,
                segments: false,
                camera: Some("fake_camera".to_owned()),
            },
            VisionService {
                name: "red-finder".to_owned(),
                detections: true,
                classifications: false,
                segments: false,
                camera: Some("shapes".to_owned()),
            },
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_give_the_picture_with_a_box_around_what_was_found_in_it() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;
    let before = now_ns();

    let look = connector.look("shapes", "red-finder").await.expect("looks");

    assert!((before..=now_ns()).contains(&look.snapshot.t_ns));
    assert_eq!(look.snapshot.images.len(), 1);
    assert!(look.snapshot.images[0].bytes.starts_with(&JPEG));
    assert_eq!(
        look.seen,
        Seen {
            service: "red-finder".to_owned(),
            // The square covers pixels 80 to 239 across and 120 to 279 down of 640 × 480.
            detections: vec![Detection {
                label: "red square".to_owned(),
                confidence: 1.0,
                pixels: Some([80, 120, 239, 279]),
                fractions: Some([80.0 / 640.0, 120.0 / 480.0, 239.0 / 640.0, 279.0 / 480.0]),
            }],
            classifications: Vec::new(),
            problem: None,
        }
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_give_the_labels_a_service_gives_the_whole_picture() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;

    let look = connector.look("fake_camera", "fake").await.expect("looks");

    assert_eq!(
        look.seen.classifications,
        [Classification {
            label: "a_classification".to_owned(),
            confidence: 0.85,
        }]
    );
    // The fake puts its box around the middle half of a 320 × 240 picture.
    assert_eq!(
        look.seen.detections,
        [Detection {
            label: "a_detection".to_owned(),
            confidence: 0.92,
            pixels: Some([80, 60, 240, 180]),
            fractions: Some([0.25, 0.25, 0.75, 0.75]),
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_name_the_sensor_that_took_the_picture() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;

    let look = connector.look("shapes", "red-finder").await.expect("looks");

    // The service does not say; the camera's own answer does, and its first is taken.
    assert_eq!(look.snapshot.images[0].source, "color");
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_keep_the_picture_with_what_was_found_in_it() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;
    let look = connector.look("shapes", "red-finder").await.expect("looks");

    // At the look's own time: the camera's loop keeps pictures of its own ten times a
    // second, and those taken while the service was looking are newer than the look,
    // which is timed when it was asked for.
    let kept = connector
        .picture_at("shapes", None, look.snapshot.t_ns)
        .expect("kept");

    assert_eq!(kept.t_ns, look.snapshot.t_ns);
    assert_eq!(kept.image, look.snapshot.images[0]);
    assert_eq!(kept.seen, Some(look.seen));
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_refuse_what_is_not_a_vision_service() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;

    let not_vision = connector.look("shapes", "sensor1").await.err();
    let missing = connector.look("shapes", "nobody").await.err();
    let not_camera = connector.look("sensor1", "fake").await.err();

    assert_eq!(
        not_vision,
        Some(MachineError::InvalidCommand {
            reason: "sensor1 is a rdk:component:sensor, not a vision service".to_owned()
        })
    );
    assert_eq!(
        missing,
        Some(MachineError::InvalidCommand {
            reason: "nobody is not on the machine".to_owned()
        })
    );
    assert_eq!(
        not_camera,
        Some(MachineError::InvalidCommand {
            reason: "sensor1 is a rdk:component:sensor, which has no pictures".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn look_should_say_nothing_is_connected() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));

    let look = connector.look("shapes", "red-finder").await.err();

    assert_eq!(look, Some(MachineError::NotConnected));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_shown_through_a_service_should_come_with_what_it_found() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;
    let plain = connector
        .next_picture("shapes", None, None, None)
        .await
        .expect("a picture");

    let picture = connector
        .next_picture("shapes", None, Some(plain.t_ns), Some("red-finder"))
        .await
        .expect("a picture through the service");

    let seen = picture.seen.expect("what the service found");
    assert_eq!(seen.service, "red-finder");
    assert_eq!(
        seen.detections
            .iter()
            .map(|d| d.label.as_str())
            .collect::<Vec<_>>(),
        ["red square"]
    );
    assert_eq!(plain.seen, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn next_picture_should_refuse_a_service_that_is_not_there() {
    let machine = FakeMachine::start_with_services(SERVICES, &components());
    let connector = connected(&machine).await;

    let error = connector
        .next_picture("shapes", None, None, Some("nobody"))
        .await
        .err();

    assert_eq!(
        error,
        Some(MachineError::InvalidCommand {
            reason: "nobody is not on the machine".to_owned()
        })
    );
}
