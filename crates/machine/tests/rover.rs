//! A rover seen moving: Disrupt's simulated base (`disrupt:sim:base`) driven through a
//! real viam-server, its simulated odometry and GPS (`disrupt:sim:odometry`) read into
//! where it has driven, and the base's frame placed by them.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

#[path = "support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use disrupt_machine::{Command, Connector, How, State};
use support::{FakeMachine, eventually};

const SOON: Duration = Duration::from_secs(20);

/// A rover with a frame, and wheeled odometry on it.
const ROVER: &str = r#"[
    { "name": "rover", "api": "rdk:component:base", "model": "disrupt:sim:base",
      "frame": { "parent": "world" } },
    { "name": "odometry", "api": "rdk:component:movement_sensor", "model": "disrupt:sim:odometry",
      "attributes": { "base": "rover" }, "depends_on": ["rover"] }
]"#;

/// The same rover with a GPS mounted on it as well, starting facing east.
const ROVER_WITH_GPS: &str = r#"[
    { "name": "rover", "api": "rdk:component:base", "model": "disrupt:sim:base",
      "frame": { "parent": "world" } },
    { "name": "odometry", "api": "rdk:component:movement_sensor", "model": "disrupt:sim:odometry",
      "attributes": { "base": "rover" }, "depends_on": ["rover"] },
    { "name": "gps", "api": "rdk:component:movement_sensor", "model": "disrupt:sim:odometry",
      "attributes": { "base": "rover", "gps": { "lat": 40.0, "lng": -74.0, "heading_deg": 90 } },
      "depends_on": ["rover"], "frame": { "parent": "rover" } }
]"#;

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

/// The newest value of the signal called `name`, if it has one.
fn newest(engine: &Engine, name: &str) -> Option<f64> {
    let meta = engine.catalog().into_iter().find(|s| s.name == name)?;
    let t = engine.latest_of(meta.id)?;
    engine
        .samples_between(meta.id, t, t, 1)
        .ok()?
        .first()
        .map(|s| s.value)
}

/// What the base itself says of where it is: x and y in millimetres.
async fn true_place(connector: &Connector) -> (f64, f64) {
    let reply = connector
        .do_command("rover", &serde_json::json!({ "pose": true }))
        .await
        .expect("the simulated base answers");
    (
        reply["x_mm"].as_f64().expect("x"),
        reply["y_mm"].as_f64().expect("y"),
    )
}

async fn drive_forwards(connector: &Connector, for_ms: u64) {
    connector
        .command(
            "rover",
            &Command::BaseVelocity {
                linear: 400.0,
                angular: 0.0,
            },
        )
        .await
        .expect("drives");
    tokio::time::sleep(Duration::from_millis(for_ms)).await;
    connector
        .command("rover", &Command::Stop)
        .await
        .expect("stops");
}

#[tokio::test(flavor = "multi_thread")]
async fn driving_the_rover_should_move_where_its_odometry_says_it_is() {
    let machine = FakeMachine::start_with_module(ROVER);
    let (engine, connector) = connected(&machine).await;
    assert!(eventually(SOON, || newest(&engine, "odometry/pose/y").is_some()).await);

    drive_forwards(&connector, 600).await;

    let (x, y) = true_place(&connector).await;
    assert!(y > 150.0, "the base drove only to {y} mm");
    assert!(
        eventually(SOON, || {
            newest(&engine, "odometry/pose/y").is_some_and(|read| (read - y).abs() < 1e-6)
                && newest(&engine, "odometry/pose/x").is_some_and(|read| (read - x).abs() < 1e-6)
        })
        .await,
        "read {:?}, {:?}; the base is at {x}, {y}",
        newest(&engine, "odometry/pose/x"),
        newest(&engine, "odometry/pose/y")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_the_rover_should_turn_its_heading_in_degrees() {
    let machine = FakeMachine::start_with_module(ROVER);
    let (engine, connector) = connected(&machine).await;
    assert!(eventually(SOON, || newest(&engine, "odometry/pose/theta").is_some()).await);

    connector
        .command(
            "rover",
            &Command::BaseSpin {
                angle: 30.0,
                speed: 120.0,
            },
        )
        .await
        .expect("spins");

    assert!(
        eventually(SOON, || {
            newest(&engine, "odometry/pose/theta").is_some_and(|theta| (theta - 30.0).abs() < 1e-6)
        })
        .await,
        "heading {:?}",
        newest(&engine, "odometry/pose/theta")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_only_base_should_be_placed_by_the_only_source() {
    let machine = FakeMachine::start_with_module(ROVER);
    let (_engine, connector) = connected(&machine).await;

    assert!(
        eventually(SOON, || {
            connector.frame_system().is_some_and(|(_, system)| {
                system
                    .frames
                    .iter()
                    .any(|f| f.placed_by.as_deref() == Some("odometry"))
            })
        })
        .await,
        "frames {:?}",
        connector.frame_system()
    );
    let seen = connector.status().frames.expect("frames read");
    assert_eq!(seen.bases[0].how, How::Only);
    assert_eq!(seen.sources, ["odometry"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gps_mounted_on_the_base_should_place_it_before_odometry() {
    let machine = FakeMachine::start_with_module(ROVER_WITH_GPS);
    let (_engine, connector) = connected(&machine).await;

    assert!(
        eventually(SOON, || {
            connector.status().frames.is_some_and(|seen| {
                seen.bases
                    .first()
                    .is_some_and(|b| b.source.as_deref() == Some("gps") && b.how == How::Mounted)
            })
        })
        .await,
        "frames {:?}",
        connector.status().frames
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gps_should_say_metres_east_of_its_first_fix_and_its_compass() {
    let machine = FakeMachine::start_with_module(ROVER_WITH_GPS);
    let (engine, connector) = connected(&machine).await;
    assert!(eventually(SOON, || newest(&engine, "gps/pose/x").is_some()).await);

    // Facing east, forwards is east, which is x.
    drive_forwards(&connector, 600).await;

    let (_, driven) = true_place(&connector).await;
    assert!(
        eventually(SOON, || {
            newest(&engine, "gps/pose/x").is_some_and(|east| (east - driven).abs() < 1.0)
                && newest(&engine, "gps/pose/y").is_some_and(|north| north.abs() < 1.0)
        })
        .await,
        "read {:?}, {:?}; the base drove {driven} mm",
        newest(&engine, "gps/pose/x"),
        newest(&engine, "gps/pose/y")
    );
    // Clockwise from north is negative about z.
    assert_eq!(newest(&engine, "gps/pose/theta"), Some(-90.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_should_place_the_base_and_handing_it_back_should_undo_it() {
    let machine = FakeMachine::start_with_module(ROVER_WITH_GPS);
    let (_engine, connector) = connected(&machine).await;
    let placed_by = |connector: &Connector| {
        connector
            .status()
            .frames
            .and_then(|seen| seen.bases.first().cloned())
            .map(|b| (b.source, b.how))
    };
    assert!(
        eventually(SOON, || placed_by(&connector)
            .is_some_and(|(s, _)| s.is_some()))
        .await
    );

    connector.place_base("rover", Some(Some("odometry".to_owned())));
    assert!(
        eventually(Duration::from_secs(2), || {
            placed_by(&connector) == Some((Some("odometry".to_owned()), How::Chosen))
        })
        .await,
        "{:?}",
        placed_by(&connector)
    );
    connector.place_base("rover", Some(None));
    assert!(
        eventually(Duration::from_secs(2), || placed_by(&connector)
            == Some((None, How::Chosen)))
        .await
    );

    connector.place_base("rover", None);

    assert!(
        eventually(Duration::from_secs(2), || {
            placed_by(&connector) == Some((Some("gps".to_owned()), How::Mounted))
        })
        .await,
        "{:?}",
        placed_by(&connector)
    );
}
