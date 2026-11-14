//! What an agent may tell a component to do, as it writes it, and how the operator
//! reads it when asked.

use disrupt_machine::Command;
use schemars::JsonSchema;
use serde::Deserialize;

/// Something to tell one component to do, named by `do`. Units are viam-server's.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Move {
    /// Stop the component. Works for any motor, servo, base, gripper or arm, and is
    /// never asked about.
    Stop,
    /// Run a motor at a share of full power until told otherwise.
    MotorPower {
        /// From -1 (full power backwards) to 1 (full power forwards).
        power: f64,
    },
    /// Turn a motor by a number of revolutions at a speed. Finishes once it has turned
    /// that far. A negative value of either turns it backwards.
    MotorGoFor {
        /// Revolutions per minute.
        rpm: f64,
        /// How far to turn, in revolutions.
        revolutions: f64,
    },
    /// Turn a motor to a position at a speed. Finishes once it is there. Needs a motor
    /// with an encoder.
    MotorGoTo {
        /// Revolutions per minute, a magnitude.
        rpm: f64,
        /// Revolutions from the motor's zero.
        position: f64,
    },
    /// Run a motor at a speed until told otherwise.
    MotorRpm {
        /// Revolutions per minute; negative runs backwards.
        rpm: f64,
    },
    /// Turn a servo to an angle.
    ServoMove {
        /// Whole degrees.
        angle: u32,
    },
    /// Drive a base at a velocity until told otherwise.
    BaseVelocity {
        /// Millimetres a second forwards; negative drives backwards.
        linear: f64,
        /// Degrees a second; positive turns left.
        angular: f64,
    },
    /// Drive a base at a share of full power until told otherwise.
    BasePower {
        /// From -1 to 1, forwards.
        linear: f64,
        /// From -1 to 1; positive turns left.
        angular: f64,
    },
    /// Drive a base straight for a distance. Finishes once it has gone that far.
    BaseStraight {
        /// Whole millimetres; negative drives backwards.
        distance: i64,
        /// Millimetres a second.
        speed: f64,
    },
    /// Spin a base on the spot. Finishes once it has turned that far.
    BaseSpin {
        /// Degrees; positive turns left.
        angle: f64,
        /// Degrees a second.
        speed: f64,
    },
    /// Open a gripper.
    GripperOpen,
    /// Close a gripper until it holds something or is shut. Says whether it holds
    /// something.
    GripperGrab,
    /// Move an arm's joints to positions, all at once.
    ArmJoints {
        /// One position per joint, from the base outwards, in the unit the arm reports
        /// its joints in (degrees for a rotating joint, millimetres for a sliding one).
        positions: Vec<f64>,
    },
}

impl From<Move> for Command {
    fn from(order: Move) -> Self {
        match order {
            Move::Stop => Self::Stop,
            Move::MotorPower { power } => Self::MotorPower { power },
            Move::MotorGoFor { rpm, revolutions } => Self::MotorGoFor { rpm, revolutions },
            Move::MotorGoTo { rpm, position } => Self::MotorGoTo { rpm, position },
            Move::MotorRpm { rpm } => Self::MotorRpm { rpm },
            Move::ServoMove { angle } => Self::ServoMove { angle },
            Move::BaseVelocity { linear, angular } => Self::BaseVelocity { linear, angular },
            Move::BasePower { linear, angular } => Self::BasePower { linear, angular },
            Move::BaseStraight { distance, speed } => Self::BaseStraight { distance, speed },
            Move::BaseSpin { angle, speed } => Self::BaseSpin { angle, speed },
            Move::GripperOpen => Self::GripperOpen,
            Move::GripperGrab => Self::GripperGrab,
            Move::ArmJoints { positions } => Self::ArmJoints { positions },
        }
    }
}

/// A number as a person would write it: no trailing zeros, at most three decimals.
fn num(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// `count` followed by `one` or `many`, as the count asks.
fn counted(value: f64, one: &str, many: &str) -> String {
    let unit = if (value.abs() - 1.0).abs() < f64::EPSILON {
        one
    } else {
        many
    };
    format!("{} {unit}", num(value))
}

/// What telling `component` to do `order` means, for the operator to allow or refuse.
pub fn words(component: &str, order: &Move) -> String {
    let percent = |share: f64| format!("{} %", num(share * 100.0));
    match order {
        Move::Stop => format!("Stop {component}"),
        Move::MotorPower { power } => format!("Run {component} at {} power", percent(*power)),
        Move::MotorGoFor { rpm, revolutions } => format!(
            "Turn {component} {} at {} rpm",
            counted(*revolutions, "revolution", "revolutions"),
            num(*rpm)
        ),
        Move::MotorGoTo { rpm, position } => format!(
            "Turn {component} to {} at {} rpm",
            counted(*position, "revolution", "revolutions"),
            num(*rpm)
        ),
        Move::MotorRpm { rpm } => format!("Run {component} at {} rpm", num(*rpm)),
        Move::ServoMove { angle } => format!("Turn {component} to {angle}°"),
        Move::BaseVelocity { linear, angular } => format!(
            "Drive {component} at {} mm/s, turning {} °/s",
            num(*linear),
            num(*angular)
        ),
        Move::BasePower { linear, angular } => format!(
            "Drive {component} at {} power, turning at {}",
            percent(*linear),
            percent(*angular)
        ),
        Move::BaseStraight { distance, speed } => format!(
            "Drive {component} {distance} mm straight at {} mm/s",
            num(*speed)
        ),
        Move::BaseSpin { angle, speed } => {
            format!("Spin {component} {}° at {} °/s", num(*angle), num(*speed))
        }
        Move::GripperOpen => format!("Open {component}"),
        Move::GripperGrab => format!("Close {component} to grab"),
        Move::ArmJoints { positions } => format!(
            "Move {component}'s joints to {}",
            positions
                .iter()
                .map(|p| num(*p))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Move {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_move_should_be_read_by_its_do() {
        assert_eq!(
            read(r#"{"do":"motor_go_for","rpm":60,"revolutions":2}"#),
            Move::MotorGoFor {
                rpm: 60.0,
                revolutions: 2.0
            }
        );
    }

    #[test]
    fn a_move_with_a_field_it_does_not_take_should_be_refused() {
        let wrong = serde_json::from_str::<Move>(r#"{"do":"motor_rpm","rpm":5,"power":1}"#);

        assert!(wrong.is_err());
    }

    #[test]
    fn a_move_should_become_the_same_command() {
        assert_eq!(
            Command::from(read(r#"{"do":"arm_joints","positions":[1,2.5]}"#)),
            Command::ArmJoints {
                positions: vec![1.0, 2.5]
            }
        );
    }

    #[test]
    fn words_should_say_a_turn_in_plain_numbers() {
        assert_eq!(
            words(
                "motor1",
                &Move::MotorGoFor {
                    rpm: 60.0,
                    revolutions: 2.0
                }
            ),
            "Turn motor1 2 revolutions at 60 rpm"
        );
    }

    #[test]
    fn words_should_say_one_revolution_in_the_singular() {
        assert_eq!(
            words(
                "motor1",
                &Move::MotorGoTo {
                    rpm: 30.0,
                    position: 1.0
                }
            ),
            "Turn motor1 to 1 revolution at 30 rpm"
        );
    }

    #[test]
    fn words_should_say_power_as_a_percentage() {
        assert_eq!(
            words("motor1", &Move::MotorPower { power: -0.355 }),
            "Run motor1 at -35.5 % power"
        );
    }

    #[test]
    fn words_should_list_an_arms_joint_positions() {
        assert_eq!(
            words(
                "arm1",
                &Move::ArmJoints {
                    positions: vec![10.0, -20.25]
                }
            ),
            "Move arm1's joints to 10, -20.25"
        );
    }

    #[test]
    fn words_should_say_a_spin() {
        assert_eq!(
            words(
                "base1",
                &Move::BaseSpin {
                    angle: 90.0,
                    speed: 45.0
                }
            ),
            "Spin base1 90° at 45 °/s"
        );
    }
}
