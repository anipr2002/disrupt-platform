//! Commands sent through the connector to a real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use disrupt_machine::{Client, Command, Connector, MachineError, Outcome, Pose, State};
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
async fn command_should_move_the_end_of_an_arm_to_the_pose_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;
    let read = |part: &str| newest(&engine, &machine, &format!("arm1/end/{part}"));
    assert!(
        eventually(SOON, || read("theta").is_some()).await,
        "the arm's end is read"
    );
    // Bent first: with every joint at zero the fake arm is stretched straight out,
    // where a step in any direction has no solution.
    let joints = engine
        .catalog()
        .into_iter()
        .filter(|s| s.source == machine.address && s.name.starts_with("arm1/joint"))
        .count();
    // Taken before the bend: once the command returns, the end may already have been
    // read where the bend left it.
    let straight = read("x");
    connector
        .command(
            "arm1",
            &Command::ArmJoints {
                positions: vec![30.0; joints],
            },
        )
        .await
        .expect("bends the arm");
    assert!(
        eventually(SOON, || read("x") != straight).await,
        "the bent arm's end is read"
    );
    // A small step from where the end is now, so the fake arm can reach it.
    let here = |part: &str| read(part).expect("read above");
    let target_x = here("x") - 20.0;
    let pose = Pose {
        x: target_x,
        y: here("y"),
        z: here("z"),
        o_x: here("o_x"),
        o_y: here("o_y"),
        o_z: here("o_z"),
        theta: here("theta"),
    };

    connector
        .command("arm1", &Command::ArmPose { pose })
        .await
        .expect("moves the arm");

    assert!(
        eventually(SOON, || read("x")
            .is_some_and(|x| (x - target_x).abs() < 0.5))
        .await,
        "end/x read back as {:?}, wanted {target_x}",
        read("x")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_move_a_gantry_to_the_positions_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;
    assert!(
        eventually(SOON, || newest(&engine, &machine, "gantry1/axis0")
            .is_some())
        .await,
        "the gantry's axes are read"
    );
    let axes = engine
        .catalog()
        .into_iter()
        .filter(|s| s.source == machine.address && s.name.starts_with("gantry1/axis"))
        .count();
    let positions: Vec<f64> = (0..axes).map(|i| 3.0 + i as f64).collect();

    connector
        .command(
            "gantry1",
            &Command::GantryMove {
                positions,
                speeds: vec![100.0; axes],
            },
        )
        .await
        .expect("moves the gantry");

    assert!(
        eventually(SOON, || newest(&engine, &machine, "gantry1/axis0")
            .is_some_and(|p| (p - 3.0).abs() < 0.01))
        .await,
        "axis0 read back as {:?}",
        newest(&engine, &machine, "gantry1/axis0")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_home_a_gantry() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("gantry1", &Command::GantryHome).await;

    assert_eq!(outcome, Ok(Outcome::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_stop_a_gantry() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;

    connector
        .command("gantry1", &Command::Stop)
        .await
        .expect("stops the gantry");

    assert!(!watcher.gantry_is_moving("gantry1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_set_a_switch_to_the_position_given() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;

    connector
        .command("switch1", &Command::SwitchSet { position: 2 })
        .await
        .expect("sets the switch");

    assert!(
        eventually(SOON, || newest(&engine, &machine, "switch1/position")
            == Some(2.0))
        .await,
        "position read back as {:?}",
        newest(&engine, &machine, "switch1/position")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_push_a_button() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector.command("button1", &Command::ButtonPush).await;

    assert_eq!(outcome, Ok(Outcome::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_set_a_board_pin_high() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;

    connector
        .command(
            "board1",
            &Command::BoardGpio {
                pin: "11".to_owned(),
                high: true,
            },
        )
        .await
        .expect("sets the pin");

    assert!(watcher.board_gpio("board1", "11").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_drive_a_board_pin_with_the_duty_cycle_and_frequency_given() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;
    let pin = || "12".to_owned();

    connector
        .command(
            "board1",
            &Command::BoardPwmFrequency {
                pin: pin(),
                hz: 800,
            },
        )
        .await
        .expect("sets the frequency");
    connector
        .command(
            "board1",
            &Command::BoardPwm {
                pin: pin(),
                duty: 0.3,
            },
        )
        .await
        .expect("sets the duty cycle");

    assert_eq!(watcher.board_pwm_frequency("board1", "12").await, Ok(800));
    assert_eq!(watcher.board_pwm("board1", "12").await, Ok(0.3));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_write_to_a_boards_analog_output() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = connector
        .command(
            "board1",
            &Command::BoardAnalogWrite {
                pin: "out1".to_owned(),
                value: 512,
            },
        )
        .await;

    assert_eq!(outcome, Ok(Outcome::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_carry_json_to_a_component_and_back() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let reply = connector
        .do_command("generic1", &serde_json::json!({ "ping": 1 }))
        .await;

    assert!(
        reply.as_ref().is_ok_and(serde_json::Value::is_object),
        "{reply:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_refuse_a_component_that_is_not_on_the_machine() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let reply = connector
        .do_command("nothing", &serde_json::json!({}))
        .await;

    assert_eq!(
        reply,
        Err(MachineError::InvalidCommand {
            reason: "nothing is not on the machine".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_switch_set_should_finish_even_when_everything_is_stopped() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let set = connector.command("switch1", &Command::SwitchSet { position: 1 });
    connector.stop_all().await.expect("stops everything");

    assert_eq!(set.await, Ok(Outcome::Done));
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

/// At 1 rpm, 100 revolutions take well over an hour.
fn long_turn() -> Command {
    Command::MotorGoFor {
        rpm: 1.0,
        revolutions: 100.0,
    }
}

/// Runs `command` on `motor1` and, `delay` after it is on its way, `stop`. Gives the
/// command's outcome, which must come soon.
async fn overtaken<T, F: Future<Output = Result<T, MachineError>>>(
    connector: &Connector,
    command: &Command,
    delay: Duration,
    stop: F,
) -> Result<Outcome, MachineError> {
    let mut running = std::pin::pin!(connector.command("motor1", command));
    // Exactly one poll: it sends the request, so the stop below is sent after it.
    let first = std::future::poll_fn(|cx| Poll::Ready(running.as_mut().poll(cx))).await;
    let stop = async {
        tokio::time::sleep(delay).await;
        stop.await
    };
    let (outcome, stopped) = match first {
        Poll::Ready(outcome) => (outcome, stop.await),
        Poll::Pending => {
            let (outcome, stopped) = tokio::join!(tokio::time::timeout(SOON, running), stop);
            (
                outcome.expect("the command ends soon after the stop"),
                stopped,
            )
        }
    };
    stopped.expect("the stop is accepted");
    outcome
}

/// Close enough behind a move that the stop can reach the machine first.
const RACES: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_millis(1),
    Duration::from_millis(2),
    Duration::from_millis(5),
    Duration::from_millis(10),
];

#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_end_a_move_sent_just_before_it() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;

    for delay in RACES {
        let outcome = overtaken(&connector, &long_turn(), delay, connector.stop_all()).await;

        assert_eq!(
            outcome,
            Err(MachineError::Stopped {
                method: "GoFor".to_owned()
            }),
            "stopped {delay:?} after the move"
        );
        assert!(
            !watcher.motor_is_moving("motor1").await.expect("asks"),
            "still moving after a stop {delay:?} behind the move"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_component_should_end_a_move_sent_to_it_just_before() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;

    for delay in RACES {
        let stop = async {
            connector
                .command("motor1", &Command::Stop)
                .await
                .map(|_| ())
        };
        let outcome = overtaken(&connector, &long_turn(), delay, stop).await;

        assert_eq!(
            outcome,
            Err(MachineError::Stopped {
                method: "GoFor".to_owned()
            }),
            "stopped {delay:?} after the move"
        );
        assert!(
            !watcher.motor_is_moving("motor1").await.expect("asks"),
            "still moving after a stop {delay:?} behind the move"
        );
    }
}

/// Power is set at once and nothing waits on it, so a stop that overtakes it would
/// leave the motor running for good.
#[tokio::test(flavor = "multi_thread")]
async fn stop_all_should_leave_no_power_set_just_before_it() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    let watcher = watcher(&machine).await;
    let power = Command::MotorPower { power: 0.5 };

    for delay in RACES {
        // Whether the power was set before the stop or not, it must not be set after.
        let _ = overtaken(&connector, &power, delay, connector.stop_all()).await;
        tokio::time::sleep(Duration::from_millis(200)).await;

        assert!(
            !watcher.motor_is_moving("motor1").await.expect("asks"),
            "still moving after a stop {delay:?} behind setting power"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_sent_after_a_stop_should_run() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;
    connector.stop_all().await.expect("stops");

    let outcome = connector
        .command(
            "motor1",
            &Command::MotorGoFor {
                rpm: 600.0,
                revolutions: 1.0,
            },
        )
        .await;

    assert_eq!(outcome, Ok(Outcome::Done));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_should_say_it_was_stopped_when_stopped_part_way() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let outcome = overtaken(
        &connector,
        &long_turn(),
        Duration::from_millis(300),
        connector.stop_all(),
    )
    .await;

    assert_eq!(
        outcome,
        Err(MachineError::Stopped {
            method: "GoFor".to_owned()
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn command_should_make_an_input_controller_report_an_event() {
    let machine = FakeMachine::start(MOVERS);
    let (engine, connector) = connected(&machine).await;

    let outcome = connector
        .command(
            "pad1",
            &Command::InputEvent {
                control: "AbsoluteY".to_owned(),
                event: "PositionChangeAbs".to_owned(),
                value: -0.25,
            },
        )
        .await;

    assert_eq!(outcome, Ok(Outcome::Done));
    assert!(
        eventually(SOON, || newest(&engine, &machine, "pad1/AbsoluteY")
            == Some(-0.25))
        .await
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_input_event_should_finish_even_when_everything_is_stopped() {
    let machine = FakeMachine::start(MOVERS);
    let (_engine, connector) = connected(&machine).await;

    let event = connector.command(
        "pad1",
        &Command::InputEvent {
            control: "ButtonSouth".to_owned(),
            event: "ButtonPress".to_owned(),
            value: 1.0,
        },
    );
    connector.stop_all().await.expect("stops");

    assert_eq!(event.await, Ok(Outcome::Done));
}
