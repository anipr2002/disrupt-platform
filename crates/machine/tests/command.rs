//! Commands sent through the connector to a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{Client, Command, Connector, MachineError, Outcome, State};
use support::{FakeMachine, MOVERS, eventually};

const SOON: Duration = Duration::from_secs(10);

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

async fn watcher(machine: &FakeMachine) -> Client {
    Client::dial(&machine.address, Duration::from_secs(5))
        .await
        .expect("dials")
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_run_a_motor_at_the_power_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;

    let outcome = connector
        .command("motor1", &Command::MotorPower { power: 0.25 })
        .await;

    assert_eq!(outcome, Ok(Outcome::Done));
    assert!(
        eventually(SOON, || newest(&engine, &machine, "motor1/power")
            == Some(0.25))
        .await,
        "power read back as {:?}",
        newest(&engine, &machine, "motor1/power")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_stop_a_running_motor() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;
    connector
        .command("motor1", &Command::MotorPower { power: 0.5 })
        .await
        .expect("runs the motor");
    assert!(watcher.motor_is_moving("motor1").await.expect("asks"));

    connector
        .command("motor1", &Command::Stop)
        .await
        .expect("stops the motor");

    assert!(!watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_finish_a_go_for_once_the_motor_has_turned() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;

    connector
        .command(
            "motor1",
            &Command::MotorGoFor {
                rpm: 600.0,
                revolutions: 2.0,
            },
        )
        .await
        .expect("turns the motor");

    assert!(
        eventually(SOON, || newest(&engine, &machine, "motor1/position")
            .is_some_and(|p| (p - 2.0).abs() < 0.01))
        .await,
        "position read back as {:?}",
        newest(&engine, &machine, "motor1/position")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_turn_a_servo_to_the_angle_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;

    connector
        .command("servo1", &Command::ServoMove { angle: 42 })
        .await
        .expect("moves the servo");

    assert!(
        eventually(SOON, || newest(&engine, &machine, "servo1/position")
            == Some(42.0))
        .await,
        "position read back as {:?}",
        newest(&engine, &machine, "servo1/position")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_move_an_arm_to_the_joint_positions_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;
    assert!(
        eventually(SOON, || newest(&engine, &machine, "arm1/joint0").is_some()).await,
        "the arm's joints are read"
    );
    let joints = engine
        .catalog()
        .into_iter()
        .filter(|s| s.source == machine.address && s.name.starts_with("arm1/joint"))
        .count();
    let positions: Vec<f64> = (0..joints).map(|i| 10.0 + i as f64).collect();

    connector
        .command(
            "arm1",
            &Command::ArmJoints {
                positions: positions.clone(),
            },
        )
        .await
        .expect("moves the arm");

    assert!(
        eventually(SOON, || newest(&engine, &machine, "arm1/joint0")
            .is_some_and(|p| (p - 10.0).abs() < 0.01))
        .await,
        "joint0 read back as {:?}",
        newest(&engine, &machine, "arm1/joint0")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_drive_a_base() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    for command in [
        Command::BaseVelocity {
            linear: 100.0,
            angular: 10.0,
        },
        Command::BasePower {
            linear: 0.3,
            angular: 0.0,
        },
        Command::BaseStraight {
            distance: 100,
            speed: 100.0,
        },
        Command::BaseSpin {
            angle: 90.0,
            speed: 45.0,
        },
        Command::Stop,
    ] {
        let outcome = connector.command("base1", &command).await;

        assert_eq!(outcome, Ok(Outcome::Done), "{command:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_say_whether_a_gripper_is_holding_something() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("gripper1", &Command::GripperGrab).await;

    assert!(
        matches!(outcome, Ok(Outcome::Grabbed { .. })),
        "outcome {outcome:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_open_a_gripper() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("gripper1", &Command::GripperOpen).await;

    assert_eq!(outcome, Ok(Outcome::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_refuse_a_component_that_is_not_on_the_machine() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("motor9", &Command::Stop).await;

    assert_eq!(
        outcome,
        Err(MachineError::InvalidCommand {
            reason: "motor9 is not on the machine".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_refuse_a_command_meant_for_another_kind() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("sensor1", &Command::GripperOpen).await;

    assert!(
        matches!(outcome, Err(MachineError::InvalidCommand { .. })),
        "outcome {outcome:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_refuse_when_not_connected() {
    let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(1));

    let outcome = connector.command("motor1", &Command::Stop).await;

    assert_eq!(outcome, Err(MachineError::NotConnected));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_give_up_when_the_machine_is_dropped_mid_move() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let connector = Arc::new(connector);
    // At 1 rpm, 100 revolutions take well over an hour.
    let long = {
        let connector = Arc::clone(&connector);
        tokio::spawn(async move {
            connector
                .command(
                    "motor1",
                    &Command::MotorGoFor {
                        rpm: 1.0,
                        revolutions: 100.0,
                    },
                )
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!long.is_finished(), "GoFor should still be running");

    connector.disconnect();

    let outcome = tokio::time::timeout(SOON, long)
        .await
        .expect("gives up at once")
        .expect("the task ran");
    assert_eq!(
        outcome,
        Err(MachineError::Lost {
            method: "GoFor".to_owned()
        })
    );
}

/// Commands travel in the connector's session, so a motor started by one stops when
/// the app goes away, which is the safety net the plan relies on.
#[tokio::test(flavor = "multi_thread")]
async fn a_motor_started_by_a_command_should_stop_once_the_connector_is_gone() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;
    connector
        .command("motor1", &Command::MotorPower { power: 0.5 })
        .await
        .expect("runs the motor");

    drop(connector);
    let gone = Instant::now();
    let mut stopped = false;
    while gone.elapsed() < Duration::from_secs(15) {
        if !watcher.motor_is_moving("motor1").await.expect("asks") {
            stopped = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    assert!(stopped, "the motor was still running");
}
