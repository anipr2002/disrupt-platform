//! The connector reaching a real viam-server over a link that goes quiet and comes
//! back, as Wi-Fi does between a robot and the computer beside it (see
//! `support/link.rs`, and `docs/robot-setup.md` for the same rehearsed with a Linux
//! robot computer).

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

#[path = "support/mod.rs"]
mod support;

#[path = "support/link.rs"]
mod link;

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{Client, Command, Connector, MachineError, State};
use link::Link;
use support::{FakeMachine, eventually};

const MOTOR: &str = r#"[
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" }
]"#;

/// The same, with viam-server's fake camera, whose point cloud is about 12 MB.
const WITH_CAMERA: &str = r#"[
    { "name": "sensor1", "api": "rdk:component:sensor", "model": "rdk:builtin:fake" },
    { "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake" },
    { "name": "cam1", "api": "rdk:component:camera", "model": "rdk:builtin:fake" }
]"#;

/// 20 Mbit/s, a Wi-Fi link's worth.
const WIFI_BYTES_PER_SECOND: u64 = 2_500_000;

/// How soon a machine out of reach must be said to be lost: viam-server's heartbeat
/// window is 2 s, and a call is given up after 2 s.
const LOST_WITHIN: Duration = Duration::from_secs(6);
/// How soon a machine back in reach must be read again.
const BACK_WITHIN: Duration = Duration::from_secs(10);
/// How long the first connection may take, with several viam-servers starting at once.
const FIRST_WITHIN: Duration = Duration::from_secs(30);

struct Rig {
    machine: FakeMachine,
    link: Link,
    engine: Arc<Engine>,
    connector: Connector,
}

/// A machine with a motor and a sensor, connected through a link, with the sensor read.
async fn connected() -> Rig {
    connected_to(FakeMachine::start(MOTOR)).await
}

/// `machine`, connected through a link, with its sensor read.
async fn connected_to(machine: FakeMachine) -> Rig {
    let link = Link::to(machine.port()).await;
    let engine = Arc::new(Engine::new(1));
    let connector = Connector::new(Arc::clone(&engine), Duration::from_secs(60));
    connector.connect(&link.address, None);
    let rig = Rig {
        machine,
        link,
        engine,
        connector,
    };
    assert!(
        eventually(FIRST_WITHIN, || rig.connector.status().state
            == State::Connected
            && rig.readings() > 0)
        .await,
        "status: {:?}",
        rig.connector.status()
    );
    rig
}

impl Rig {
    /// How many readings of the sensor the engine holds.
    fn readings(&self) -> u64 {
        let Some(meta) = self
            .engine
            .catalog()
            .into_iter()
            .find(|s| s.source == self.link.address && s.name == "sensor1/a")
        else {
            return 0;
        };
        self.engine
            .read(&[meta.id], 0, i64::MAX)
            .expect("a known signal")
            .remove(0)
            .summary
            .map_or(0, |s| s.count)
    }

    /// Waits for the connector to be in `state`, for up to `limit`.
    async fn wait_for(&self, state: State, limit: Duration) {
        assert!(
            eventually(limit, || self.connector.status().state == state).await,
            "expected {state:?} within {limit:?}, status is {:?}",
            self.connector.status()
        );
    }

    /// Cuts the link for `outage`, then restores it, and checks the machine is read
    /// again.
    async fn drop_for(&self, outage: Duration) {
        self.link.cut();
        tokio::time::sleep(outage).await;
        self.link.restore();
        self.wait_for(State::Connected, BACK_WITHIN).await;
        let before = self.readings();
        assert!(
            eventually(BACK_WITHIN, || self.readings() > before + 10).await,
            "no new readings after the link came back: status {:?}",
            self.connector.status()
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_gone_quiet_should_count_the_machine_as_lost() {
    let rig = connected().await;

    rig.link.cut();

    rig.wait_for(State::Reconnecting, LOST_WITHIN).await;
    assert!(rig.connector.status().problem.is_some());
}

/// A lossy radio stalls a connection for a second or two now and then. A machine that
/// gives sessions longer to hear from the app must not be counted as lost sooner.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_quiet_for_less_than_the_heartbeat_window_should_keep_the_machine() {
    // Longer than a beat (1.2 s) and a call's own limit (2 s) together, shorter than
    // the window.
    const QUIET: Duration = Duration::from_millis(4500);
    let rig = connected_to(FakeMachine::start_with_heartbeat_window(MOTOR, "6s")).await;

    rig.link.cut();
    let quiet_until = Instant::now() + QUIET;
    while Instant::now() < quiet_until {
        assert_eq!(
            rig.connector.status().state,
            State::Connected,
            "lost after {:?} of a 6 s window",
            QUIET.saturating_sub(quiet_until - Instant::now())
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.link.restore();

    let before = rig.readings();
    assert!(
        eventually(BACK_WITHIN, || rig.readings() > before + 10).await,
        "no new readings after the link came back: status {:?}",
        rig.connector.status()
    );
    assert_eq!(rig.connector.status().state, State::Connected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_back_after_five_seconds_should_be_read_again() {
    let rig = connected().await;

    rig.drop_for(Duration::from_secs(5)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_back_after_thirty_seconds_should_be_read_again() {
    let rig = connected().await;

    rig.drop_for(Duration::from_secs(30)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_back_after_a_moment_should_be_read_again() {
    let rig = connected().await;

    rig.drop_for(Duration::from_millis(800)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_over_a_link_gone_quiet_should_say_the_machine_is_out_of_reach_within_seconds() {
    let rig = connected().await;
    rig.link.cut();

    let asked = Instant::now();
    let stopped = rig.connector.stop_all().await;

    assert!(
        matches!(
            &stopped,
            Err(MachineError::OutOfReach { address, session_ms: Some(_) })
                if *address == rig.link.address
        ),
        "a stop that never arrived said {stopped:?}"
    );
    assert!(
        asked.elapsed() < Duration::from_secs(3),
        "took {:?}",
        asked.elapsed()
    );
}

/// A point cloud takes seconds to cross Wi-Fi. A stop must not wait behind it.
#[tokio::test(flavor = "multi_thread")]
async fn stop_should_not_wait_behind_a_point_cloud_on_its_way() {
    let rig = connected_to(FakeMachine::start(WITH_CAMERA)).await;
    rig.link.limit(WIFI_BYTES_PER_SECOND).await;
    let cloud = tokio::spawn(rig.connector.cloud("cam1"));
    // Well into the cloud, which takes about five seconds at this rate.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        !cloud.is_finished(),
        "the cloud came too soon to stand in the way"
    );

    let asked = Instant::now();
    let stopped = rig.connector.stop_all().await;

    let took = asked.elapsed();
    assert!(stopped.is_ok(), "{stopped:?} after {took:?}");
    assert!(took < Duration::from_millis(500), "took {took:?}");
    cloud.abort();
}

/// The same for a command: a motor told to run must not wait seconds behind a cloud.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_should_not_wait_behind_a_point_cloud_on_its_way() {
    let rig = connected_to(FakeMachine::start(WITH_CAMERA)).await;
    rig.link.limit(WIFI_BYTES_PER_SECOND).await;
    let cloud = tokio::spawn(rig.connector.cloud("cam1"));
    // Well into the cloud, which takes about five seconds at this rate.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(
        !cloud.is_finished(),
        "the cloud came too soon to stand in the way"
    );

    let asked = Instant::now();
    let commanded = rig
        .connector
        .command("motor1", &Command::MotorPower { power: 0.5 })
        .await;

    let took = asked.elapsed();
    assert!(commanded.is_ok(), "{commanded:?} after {took:?}");
    assert!(took < Duration::from_millis(500), "took {took:?}");
    cloud.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_with_the_machine_lost_should_say_it_is_out_of_reach() {
    let rig = connected().await;
    rig.link.cut();
    rig.wait_for(State::Reconnecting, LOST_WITHIN).await;

    let stopped = rig.connector.stop_all().await;

    let Err(error) = stopped else {
        panic!("a stop that never arrived said {stopped:?}");
    };
    assert_eq!(
        error.to_string(),
        format!(
            "{} cannot be reached and may still be moving. viam-server stops only what this \
             app moved, 2000 ms after losing it",
            rig.link.address
        )
    );
}

/// What makes a dropped link safe: viam-server ends the session when its heartbeats
/// stop, and stops what the app set moving.
#[tokio::test(flavor = "multi_thread")]
async fn a_link_gone_quiet_should_leave_the_machine_to_stop_what_the_app_moved() {
    let rig = connected().await;
    rig.connector
        .command("motor1", &Command::MotorPower { power: 0.5 })
        .await
        .expect("runs the motor");
    let beside = Client::dial(&rig.machine.address, BACK_WITHIN)
        .await
        .expect("dials the machine directly");
    assert!(beside.motor_is_moving("motor1").await.expect("asks"));

    rig.link.cut();

    assert!(
        {
            let deadline = Instant::now() + LOST_WITHIN;
            let mut stopped = false;
            while Instant::now() < deadline && !stopped {
                stopped = !beside.motor_is_moving("motor1").await.expect("asks");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            stopped
        },
        "the motor still runs with the app out of reach"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_over_a_link_gone_quiet_should_not_hang() {
    let rig = connected().await;
    rig.link.cut();

    let asked = Instant::now();
    let outcome = tokio::time::timeout(
        Duration::from_secs(20),
        rig.connector
            .command("motor1", &Command::MotorPower { power: 0.5 }),
    )
    .await
    .expect("the command gave up by itself");

    assert!(
        matches!(
            outcome,
            Err(MachineError::Lost { .. } | MachineError::TimedOut { .. })
        ),
        "{outcome:?} after {:?}",
        asked.elapsed()
    );
}
