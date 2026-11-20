//! What a vision service finds in 3D, on a real viam-server: Disrupt's simulated
//! segmenter (`disrupt:sim:segments`), which holds the objects its configuration gives
//! it, beside viam-server's fake service, which cannot segment.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{
    Connector, MachineError, SEGMENTS_PER_SECOND, Shape, State, VISION, segments_of,
};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(30);

const COMPONENTS: &str = r#"[
    { "name": "cam", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "attributes": { "width": 320, "height": 240 } },
    { "name": "other", "api": "rdk:component:camera", "model": "rdk:builtin:fake",
      "attributes": { "width": 320, "height": 240 } }
]"#;

/// A crate turned a quarter about z and a cup, both in front of `cam`, and the fake
/// service, which has detections but no segments.
const SERVICES: &str = r##"[
    { "name": "segmenter", "api": "rdk:service:vision", "model": "disrupt:sim:segments",
      "attributes": { "camera_name": "cam", "objects": [
        { "label": "crate", "translation": { "x": 100, "y": -50, "z": 600 },
          "orientation": { "o_x": 0, "o_y": 0, "o_z": 1, "theta": 90 },
          "box": { "x": 200, "y": 100, "z": 40 }, "spacing": 20, "color": "#c2410c" },
        { "label": "cup", "translation": { "x": -150, "y": 0, "z": 500 },
          "box": { "x": 80, "y": 80, "z": 100 } } ] } },
    { "name": "fake", "api": "rdk:service:vision", "model": "rdk:builtin:fake" }
]"##;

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

fn machine() -> FakeMachine {
    FakeMachine::start_with_module_and_services(SERVICES, COMPONENTS)
}

#[tokio::test(flavor = "multi_thread")]
async fn segmenters_should_list_the_camera_a_segmenting_service_is_for() {
    let machine = machine();
    let connector = connected(&machine).await;

    let segmenters = connector.segmenters().await.expect("lists them");

    assert_eq!(
        segmenters,
        [("cam".to_owned(), vec!["segmenter".to_owned()])]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_give_each_objects_points_box_and_label_in_the_cameras_frame() {
    let machine = machine();
    let connector = connected(&machine).await;

    let taken = connector
        .segments("cam", "segmenter")
        .await
        .expect("segments");

    let objects = &taken.segments.objects;
    assert_eq!(
        objects
            .iter()
            .map(|o| (o.label.as_str(), o.frame.as_str()))
            .collect::<Vec<_>>(),
        [("crate", "cam"), ("cup", "cam")]
    );
    let crate_ = &objects[0];
    let [geometry] = crate_.geometries.as_slice() else {
        panic!("one shape, got {:?}", crate_.geometries);
    };
    assert_eq!(
        geometry.shape,
        Shape::Box {
            x: 200.0,
            y: 100.0,
            z: 40.0
        }
    );
    assert!(
        (geometry.center.x - 100.0).abs() < 1e-6
            && (geometry.center.y + 50.0).abs() < 1e-6
            && (geometry.center.z - 600.0).abs() < 1e-6,
        "centred at {:?}",
        geometry.center
    );
    // Turned a quarter about z, the box's 200 mm runs along y: in metres, its points
    // reach from 0.0 to 0.2 along x and from -0.15 to 0.05 along y.
    let points = crate_.cloud.points();
    let reach = |axis: usize| {
        points
            .positions
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                (lo.min(p[axis]), hi.max(p[axis]))
            })
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    let ((x0, x1), (y0, y1)) = (reach(0), reach(1));
    assert!(
        near(x0, 0.05) && near(x1, 0.15) && near(y0, -0.15) && near(y1, 0.05),
        "points reach x {x0}..{x1}, y {y0}..{y1}"
    );
    assert_eq!(
        points.colours.as_ref().and_then(|c| c.first().copied()),
        Some([0xc2, 0x41, 0x0c])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_keep_a_thinned_copy_to_look_back_at() {
    let machine = machine();
    let connector = connected(&machine).await;

    let taken = connector
        .segments("cam", "segmenter")
        .await
        .expect("segments");

    let kept = taken.kept.expect("the first is kept");
    let (t_ns, found) = connector
        .segments_at("cam", taken.t_ns)
        .expect("kept by then");
    assert_eq!(
        (t_ns, found.objects.len(), found.points()),
        (taken.t_ns, 2, kept.points())
    );
    assert!(connector.segments_at("cam", taken.t_ns - 1).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_keep_no_more_than_one_every_half_second() {
    let machine = machine();
    let connector = connected(&machine).await;

    let first = connector.segments("cam", "segmenter").await.expect("first");
    let second = connector
        .segments("cam", "segmenter")
        .await
        .expect("second");

    // The second comes a pace after the first, well within half a second.
    assert!(second.t_ns - first.t_ns < 500_000_000);
    assert_eq!((first.kept.is_some(), second.kept.is_some()), (true, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_be_asked_for_no_faster_than_the_pace_however_many_ask() {
    let machine = machine();
    let connector = connected(&machine).await;
    let asks = 6;

    let started = Instant::now();
    let mut asking = tokio::task::JoinSet::new();
    for _ in 0..asks {
        asking.spawn(connector.segments("cam", "segmenter"));
    }
    let mut times: Vec<i64> = asking
        .join_all()
        .await
        .into_iter()
        .map(|taken| taken.expect("segments").t_ns)
        .collect();
    times.sort_unstable();

    let gap = Duration::from_secs(1) / SEGMENTS_PER_SECOND;
    assert!(
        started.elapsed() >= gap * (asks - 1),
        "{asks} taken in {:?}",
        started.elapsed()
    );
    // Each answered at least most of a pace after the one before; the call itself
    // takes a little time either side.
    for pair in times.windows(2) {
        let apart = Duration::from_nanos(u64::try_from(pair[1] - pair[0]).expect("in order"));
        assert!(apart >= gap / 2, "two taken {apart:?} apart");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_say_when_the_service_does_not_segment() {
    let machine = machine();
    let connector = connected(&machine).await;

    let refused = connector.segments("cam", "fake").await;

    match refused {
        Err(MachineError::Call { reason, .. }) => {
            assert!(reason.contains("3D segmenter"), "{reason}");
        }
        other => panic!("expected the call to fail, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_refuse_a_name_that_is_not_a_vision_service() {
    let machine = machine();
    let connector = connected(&machine).await;

    let refused = connector.segments("cam", "other").await;

    assert_eq!(
        refused.map(|_| ()),
        Err(MachineError::InvalidCommand {
            reason: "other is a rdk:component:camera, not a vision service".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn segments_should_refuse_with_no_machine() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(60));

    let refused = connector.segments("cam", "segmenter").await;

    assert_eq!(refused.map(|_| ()), Err(MachineError::NotConnected));
}

/// What it costs to take segments: the service's call alone, as fast as it answers,
/// and the whole of [`Connector::segments`] with its reading. Prints a table; run with
/// `cargo test --release -p disrupt-machine --test segments cost_of_segments --
/// --ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a check"]
async fn cost_of_segments() {
    for (objects, spacing) in [(3, 10.0), (3, 2.0), (10, 2.0)] {
        let list: Vec<String> = (0..objects)
            .map(|i| {
                format!(
                    r#"{{ "label": "box{i}", "translation": {{ "x": {x}, "y": 0, "z": 600 }},
                         "box": {{ "x": 200, "y": 150, "z": 100 }}, "spacing": {spacing} }}"#,
                    x = i * 250
                )
            })
            .collect();
        let services = format!(
            r#"[{{ "name": "segmenter", "api": "rdk:service:vision", "model": "disrupt:sim:segments",
                   "attributes": {{ "camera_name": "cam", "objects": [{}] }} }},
                {{ "name": "fake", "api": "rdk:service:vision", "model": "rdk:builtin:fake" }}]"#,
            list.join(",")
        );
        let machine = FakeMachine::start_with_module_and_services(&services, COMPONENTS);
        let connector = connected(&machine).await;
        let client =
            disrupt_machine::Client::connect(&machine.address, None, Duration::from_secs(10))
                .await
                .expect("a client");

        let rounds = 50;
        let mut calls = Vec::new();
        let mut reads = Vec::new();
        let mut points = 0;
        for _ in 0..rounds {
            let asked = Instant::now();
            let objects = client
                .object_point_clouds("segmenter", "cam")
                .await
                .expect("segments");
            calls.push(asked.elapsed());
            let read = Instant::now();
            let segments = segments_of("segmenter", "cam", objects).expect("reads");
            reads.push(read.elapsed());
            points = segments.points();
        }
        let started = Instant::now();
        for _ in 0..20 {
            connector
                .segments("cam", "segmenter")
                .await
                .expect("segments");
        }
        let paced = 20.0 / started.elapsed().as_secs_f64();
        calls.sort_unstable();
        reads.sort_unstable();
        let at = |times: &[Duration], share: f64| {
            times[((times.len() - 1) as f64 * share) as usize].as_secs_f64() * 1e3
        };
        println!(
            "{objects} objects, {points} points: call p50 {:.1} ms, p90 {:.1} ms ({:.0} a second); read p50 {:.2} ms; through the connector {paced:.1} a second",
            at(&calls, 0.5),
            at(&calls, 0.9),
            1e3 / at(&calls, 0.5),
            at(&reads, 0.5),
        );
    }
}
