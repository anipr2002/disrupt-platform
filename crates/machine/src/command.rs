//! What this app can tell each kind of component to do, and how each is sent.

use crate::MachineError;
use crate::client::Client;
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::component::{arm, base, gripper, motor, servo};

/// Kinds of component that can move, and so can be told to stop.
const MOVES: [&str; 5] = ["arm", "base", "gripper", "motor", "servo"];

/// Something to tell one component to do.
///
/// Units follow viam-server's API: revolutions and revolutions per minute for motors,
/// degrees for servos and turning, millimetres for distance.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Stop the component, whatever kind of mover it is.
    Stop,
    /// Run a motor at a share of full power, from -1 (full backwards) to 1, until told
    /// otherwise.
    MotorPower {
        /// From -1 to 1.
        power: f64,
    },
    /// Turn a motor by `revolutions` at `rpm`. A negative value of either turns it
    /// backwards. Finishes once the motor has turned that far.
    MotorGoFor {
        /// Revolutions per minute.
        rpm: f64,
        /// How far to turn.
        revolutions: f64,
    },
    /// Turn a motor to `position` revolutions from its zero, at `rpm`. Finishes once it
    /// is there.
    MotorGoTo {
        /// Revolutions per minute, a magnitude: the motor turns whichever way it must.
        rpm: f64,
        /// Revolutions from the motor's zero.
        position: f64,
    },
    /// Run a motor at `rpm` until told otherwise.
    MotorRpm {
        /// Revolutions per minute; negative runs backwards.
        rpm: f64,
    },
    /// Turn a servo to `angle` degrees.
    ServoMove {
        /// Degrees.
        angle: u32,
    },
    /// Drive a base at `linear` millimetres a second forwards and `angular` degrees a
    /// second anticlockwise, until told otherwise.
    BaseVelocity {
        /// Millimetres a second; negative drives backwards.
        linear: f64,
        /// Degrees a second; positive turns left.
        angular: f64,
    },
    /// Drive a base at a share of full power, each from -1 to 1, until told otherwise.
    BasePower {
        /// Forwards, from -1 to 1.
        linear: f64,
        /// Turning left, from -1 to 1.
        angular: f64,
    },
    /// Drive a base `distance` millimetres straight ahead, or back if negative, at
    /// `speed` millimetres a second. Finishes once it has gone that far.
    BaseStraight {
        /// Millimetres.
        distance: i64,
        /// Millimetres a second.
        speed: f64,
    },
    /// Turn a base on the spot by `angle` degrees, left if positive, at `speed` degrees
    /// a second. Finishes once it has turned that far.
    BaseSpin {
        /// Degrees.
        angle: f64,
        /// Degrees a second.
        speed: f64,
    },
    /// Open a gripper.
    GripperOpen,
    /// Close a gripper on whatever is between its fingers.
    GripperGrab,
    /// Move an arm's joints to `positions`, from its base outwards: degrees for joints
    /// that turn, millimetres for joints that slide. Finishes once the arm is there.
    ArmJoints {
        /// One per joint.
        positions: Vec<f64>,
    },
}

/// What a component said once it had done what it was told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Done, with nothing to report.
    Done,
    /// A gripper closed, and says whether it is holding something.
    Grabbed {
        /// Whether something is between its fingers.
        holding: bool,
    },
}

impl Command {
    /// The method viam-server calls this, which is also how a person reading Viam's
    /// documentation knows it.
    pub fn method(&self) -> &'static str {
        match self {
            Self::Stop => "Stop",
            Self::MotorPower { .. } | Self::BasePower { .. } => "SetPower",
            Self::MotorGoFor { .. } => "GoFor",
            Self::MotorGoTo { .. } => "GoTo",
            Self::MotorRpm { .. } => "SetRPM",
            Self::ServoMove { .. } => "Move",
            Self::BaseVelocity { .. } => "SetVelocity",
            Self::BaseStraight { .. } => "MoveStraight",
            Self::BaseSpin { .. } => "Spin",
            Self::GripperOpen => "Open",
            Self::GripperGrab => "Grab",
            Self::ArmJoints { .. } => "MoveToJointPositions",
        }
    }

    /// The kind of component this is for, or `None` for any that can move.
    fn kind(&self) -> Option<&'static str> {
        Some(match self {
            Self::Stop => return None,
            Self::MotorPower { .. }
            | Self::MotorGoFor { .. }
            | Self::MotorGoTo { .. }
            | Self::MotorRpm { .. } => "motor",
            Self::ServoMove { .. } => "servo",
            Self::BaseVelocity { .. }
            | Self::BasePower { .. }
            | Self::BaseStraight { .. }
            | Self::BaseSpin { .. } => "base",
            Self::GripperOpen | Self::GripperGrab => "gripper",
            Self::ArmJoints { .. } => "arm",
        })
    }

    /// The numbers it carries, which must all be finite.
    fn numbers(&self) -> Vec<f64> {
        match self {
            Self::Stop | Self::GripperOpen | Self::GripperGrab | Self::ServoMove { .. } => {
                Vec::new()
            }
            Self::MotorPower { power } => vec![*power],
            Self::MotorGoFor { rpm, revolutions } => vec![*rpm, *revolutions],
            Self::MotorGoTo { rpm, position } => vec![*rpm, *position],
            Self::MotorRpm { rpm } => vec![*rpm],
            Self::BaseVelocity { linear, angular } | Self::BasePower { linear, angular } => {
                vec![*linear, *angular]
            }
            Self::BaseStraight { speed, .. } => vec![*speed],
            Self::BaseSpin { angle, speed } => vec![*angle, *speed],
            Self::ArmJoints { positions } => positions.clone(),
        }
    }

    /// Says why this cannot be sent to the component `name` of kind `api`
    /// (`rdk:component:motor`), if it cannot. viam-server checks the rest.
    pub fn check(&self, name: &str, api: &str) -> Result<(), MachineError> {
        let refuse = |reason: String| Err(MachineError::InvalidCommand { reason });
        let kind = kind_of(api);
        match self.kind() {
            None if !MOVES.contains(&kind) => {
                return refuse(format!("{name} is a {kind}, which cannot move"));
            }
            Some(wanted) if wanted != kind => {
                return refuse(format!(
                    "{} is for a {wanted}, and {name} is a {kind}",
                    self.method()
                ));
            }
            _ => {}
        }
        if self.numbers().iter().any(|n| !n.is_finite()) {
            return refuse(format!("{} needs numbers", self.method()));
        }
        match self {
            Self::MotorPower { power } if !(-1.0..=1.0).contains(power) => {
                refuse("power goes from -1 to 1".to_owned())
            }
            Self::BasePower { linear, angular }
                if !(-1.0..=1.0).contains(linear) || !(-1.0..=1.0).contains(angular) =>
            {
                refuse("power goes from -1 to 1".to_owned())
            }
            Self::ArmJoints { positions } if positions.is_empty() => {
                refuse("an arm needs a position for each joint".to_owned())
            }
            _ => Ok(()),
        }
    }
}

/// The last part of a resource's kind: `rdk:component:motor` → `motor`.
fn kind_of(api: &str) -> &str {
    api.rsplit(':').next().unwrap_or(api)
}

/// Sends `command` to the component `name`, of kind `api`, and waits until it is done.
/// The caller has checked that the command fits the component.
pub(crate) async fn send(
    client: &Client,
    api: &str,
    name: &str,
    command: &Command,
) -> Result<Outcome, MachineError> {
    let name = name.to_owned();
    match command {
        Command::Stop => stop(client, kind_of(api), name).await?,
        Command::MotorPower { power } => {
            let _: motor::v1::SetPowerResponse = client
                .call(
                    "/viam.component.motor.v1.MotorService/SetPower",
                    motor::v1::SetPowerRequest {
                        name,
                        power_pct: *power,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::MotorGoFor { rpm, revolutions } => {
            let _: motor::v1::GoForResponse = client
                .call(
                    "/viam.component.motor.v1.MotorService/GoFor",
                    motor::v1::GoForRequest {
                        name,
                        rpm: *rpm,
                        revolutions: *revolutions,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::MotorGoTo { rpm, position } => {
            let _: motor::v1::GoToResponse = client
                .call(
                    "/viam.component.motor.v1.MotorService/GoTo",
                    motor::v1::GoToRequest {
                        name,
                        rpm: *rpm,
                        position_revolutions: *position,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::MotorRpm { rpm } => {
            let _: motor::v1::SetRpmResponse = client
                .call(
                    "/viam.component.motor.v1.MotorService/SetRPM",
                    motor::v1::SetRpmRequest {
                        name,
                        rpm: *rpm,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::ServoMove { angle } => {
            let _: servo::v1::MoveResponse = client
                .call(
                    "/viam.component.servo.v1.ServoService/Move",
                    servo::v1::MoveRequest {
                        name,
                        angle_deg: *angle,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BaseVelocity { linear, angular } => {
            let _: base::v1::SetVelocityResponse = client
                .call(
                    "/viam.component.base.v1.BaseService/SetVelocity",
                    base::v1::SetVelocityRequest {
                        name,
                        linear: Some(forwards(*linear)),
                        angular: Some(turning(*angular)),
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BasePower { linear, angular } => {
            let _: base::v1::SetPowerResponse = client
                .call(
                    "/viam.component.base.v1.BaseService/SetPower",
                    base::v1::SetPowerRequest {
                        name,
                        linear: Some(forwards(*linear)),
                        angular: Some(turning(*angular)),
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BaseStraight { distance, speed } => {
            let _: base::v1::MoveStraightResponse = client
                .call(
                    "/viam.component.base.v1.BaseService/MoveStraight",
                    base::v1::MoveStraightRequest {
                        name,
                        distance_mm: *distance,
                        mm_per_sec: *speed,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BaseSpin { angle, speed } => {
            let _: base::v1::SpinResponse = client
                .call(
                    "/viam.component.base.v1.BaseService/Spin",
                    base::v1::SpinRequest {
                        name,
                        angle_deg: *angle,
                        degs_per_sec: *speed,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::GripperOpen => {
            let _: gripper::v1::OpenResponse = client
                .call(
                    "/viam.component.gripper.v1.GripperService/Open",
                    gripper::v1::OpenRequest { name, extra: None },
                )
                .await?;
        }
        Command::GripperGrab => {
            let reply: gripper::v1::GrabResponse = client
                .call(
                    "/viam.component.gripper.v1.GripperService/Grab",
                    gripper::v1::GrabRequest { name, extra: None },
                )
                .await?;
            return Ok(Outcome::Grabbed {
                holding: reply.success,
            });
        }
        Command::ArmJoints { positions } => {
            let _: arm::v1::MoveToJointPositionsResponse = client
                .call(
                    "/viam.component.arm.v1.ArmService/MoveToJointPositions",
                    arm::v1::MoveToJointPositionsRequest {
                        name,
                        positions: Some(arm::v1::JointPositions {
                            values: positions.clone(),
                        }),
                        extra: None,
                    },
                )
                .await?;
        }
    }
    Ok(Outcome::Done)
}

/// Viam's bases take a vector, of which only the forward part (y) is used.
fn forwards(amount: f64) -> common::Vector3 {
    common::Vector3 {
        x: 0.0,
        y: amount,
        z: 0.0,
    }
}

/// Viam's bases take a vector, of which only the turn about the vertical (z) is used.
fn turning(amount: f64) -> common::Vector3 {
    common::Vector3 {
        x: 0.0,
        y: 0.0,
        z: amount,
    }
}

async fn stop(client: &Client, kind: &str, name: String) -> Result<(), MachineError> {
    match kind {
        "motor" => {
            let _: motor::v1::StopResponse = client
                .call(
                    "/viam.component.motor.v1.MotorService/Stop",
                    motor::v1::StopRequest { name, extra: None },
                )
                .await?;
        }
        "servo" => {
            let _: servo::v1::StopResponse = client
                .call(
                    "/viam.component.servo.v1.ServoService/Stop",
                    servo::v1::StopRequest { name, extra: None },
                )
                .await?;
        }
        "base" => {
            let _: base::v1::StopResponse = client
                .call(
                    "/viam.component.base.v1.BaseService/Stop",
                    base::v1::StopRequest { name, extra: None },
                )
                .await?;
        }
        "gripper" => {
            let _: gripper::v1::StopResponse = client
                .call(
                    "/viam.component.gripper.v1.GripperService/Stop",
                    gripper::v1::StopRequest { name, extra: None },
                )
                .await?;
        }
        "arm" => {
            let _: arm::v1::StopResponse = client
                .call(
                    "/viam.component.arm.v1.ArmService/Stop",
                    arm::v1::StopRequest { name, extra: None },
                )
                .await?;
        }
        other => {
            return Err(MachineError::InvalidCommand {
                reason: format!("{name} is a {other}, which cannot move"),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(result: Result<(), MachineError>) -> String {
        match result {
            Err(MachineError::InvalidCommand { reason }) => reason,
            other => panic!("expected an invalid command, got {other:?}"),
        }
    }

    #[test]
    fn check_should_accept_a_command_for_its_own_kind() {
        let command = Command::MotorPower { power: 0.5 };

        assert_eq!(command.check("left", "rdk:component:motor"), Ok(()));
    }

    #[test]
    fn check_should_refuse_a_command_for_another_kind() {
        let command = Command::GripperOpen;

        assert_eq!(
            reason(command.check("left", "rdk:component:motor")),
            "Open is for a gripper, and left is a motor"
        );
    }

    #[test]
    fn check_should_let_anything_that_moves_be_stopped() {
        for kind in MOVES {
            let api = format!("rdk:component:{kind}");

            assert_eq!(Command::Stop.check("it", &api), Ok(()), "{kind}");
        }
    }

    #[test]
    fn check_should_refuse_to_stop_what_cannot_move() {
        assert_eq!(
            reason(Command::Stop.check("cam", "rdk:component:camera")),
            "cam is a camera, which cannot move"
        );
    }

    #[test]
    fn check_should_refuse_power_beyond_full() {
        let command = Command::MotorPower { power: 1.5 };

        assert_eq!(
            reason(command.check("left", "rdk:component:motor")),
            "power goes from -1 to 1"
        );
    }

    #[test]
    fn check_should_refuse_base_power_beyond_full() {
        let command = Command::BasePower {
            linear: 0.2,
            angular: -1.2,
        };

        assert_eq!(
            reason(command.check("rover", "rdk:component:base")),
            "power goes from -1 to 1"
        );
    }

    #[test]
    fn check_should_refuse_a_number_that_is_not_finite() {
        let command = Command::MotorGoFor {
            rpm: f64::NAN,
            revolutions: 1.0,
        };

        assert_eq!(
            reason(command.check("left", "rdk:component:motor")),
            "GoFor needs numbers"
        );
    }

    #[test]
    fn check_should_refuse_an_arm_move_with_no_joints() {
        let command = Command::ArmJoints {
            positions: Vec::new(),
        };

        assert_eq!(
            reason(command.check("arm", "rdk:component:arm")),
            "an arm needs a position for each joint"
        );
    }

    #[test]
    fn method_should_use_viam_server_names() {
        assert_eq!(
            Command::BaseStraight {
                distance: 100,
                speed: 50.0
            }
            .method(),
            "MoveStraight"
        );
    }
}
