//! What an agent may tell a component to do, as it writes it, and how the operator
//! reads it when asked.

use disrupt_machine::{Command, Pose};
use schemars::JsonSchema;
use serde::Deserialize;

/// Something to tell one component to do, named by `do`. Units are viam-server's.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Move {
    /// Stop the component. Works for any motor, servo, base, gripper, arm or gantry,
    /// and is never asked about.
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
    /// Move the end of an arm to a pose. Finishes once it is there. The arm plans the
    /// joints itself and refuses a pose it cannot reach.
    ArmPose {
        /// Millimetres from the arm's base.
        x: f64,
        /// Millimetres from the arm's base.
        y: f64,
        /// Millimetres from the arm's base.
        z: f64,
        /// The direction the end points, which need not be of unit length but cannot
        /// be all zeros.
        o_x: f64,
        /// The direction the end points.
        o_y: f64,
        /// The direction the end points.
        o_z: f64,
        /// Degrees of turn about that direction.
        theta: f64,
    },
    /// Move a gantry's axes. Finishes once it is there.
    GantryMove {
        /// Millimetres, one per axis, in the order the gantry's `axis0`, `axis1`, …
        /// signals are numbered.
        positions: Vec<f64>,
        /// Millimetres a second, one per axis, each above 0.
        speeds: Vec<f64>,
    },
    /// Send a gantry to its home position, where it finds its zero.
    GantryHome,
    /// Set a switch to one of its positions.
    SwitchSet {
        /// Counted from 0.
        position: u32,
    },
    /// Push a button.
    ButtonPush,
    /// Set a board's pin high or low.
    BoardGpio {
        /// The pin, as the board names it, such as `11`.
        pin: String,
        /// High or low.
        high: bool,
    },
    /// Drive a board's pin with a share of each cycle high.
    BoardPwm {
        /// The pin, as the board names it.
        pin: String,
        /// From 0 to 1.
        duty: f64,
    },
    /// Set how many times a second a board's pin cycles when driven with PWM.
    BoardPwmFrequency {
        /// The pin, as the board names it.
        pin: String,
        /// Cycles a second, above 0.
        hz: u64,
    },
    /// Write a value to a board's analog output, named as the board's configuration
    /// names it.
    BoardAnalogWrite {
        /// The analog output, such as `out1`.
        pin: String,
        /// What the board's converter takes; its range depends on the board.
        value: i32,
    },
    /// Make an input controller report an event as if one of its controls had been
    /// used. Whatever listens to the controller acts on it.
    InputEvent {
        /// The button or axis, such as `ButtonSouth` or `AbsoluteX`.
        control: String,
        /// `ButtonPress`, `ButtonRelease` or `PositionChangeAbs`, as Viam names events.
        event: String,
        /// 0 or 1 for a button, -1 to 1 for an axis.
        value: f64,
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
            Move::ArmPose {
                x,
                y,
                z,
                o_x,
                o_y,
                o_z,
                theta,
            } => Self::ArmPose {
                pose: Pose {
                    x,
                    y,
                    z,
                    o_x,
                    o_y,
                    o_z,
                    theta,
                },
            },
            Move::GantryMove { positions, speeds } => Self::GantryMove { positions, speeds },
            Move::GantryHome => Self::GantryHome,
            Move::SwitchSet { position } => Self::SwitchSet { position },
            Move::ButtonPush => Self::ButtonPush,
            Move::BoardGpio { pin, high } => Self::BoardGpio { pin, high },
            Move::BoardPwm { pin, duty } => Self::BoardPwm { pin, duty },
            Move::BoardPwmFrequency { pin, hz } => Self::BoardPwmFrequency { pin, hz },
            Move::BoardAnalogWrite { pin, value } => Self::BoardAnalogWrite { pin, value },
            Move::InputEvent {
                control,
                event,
                value,
            } => Self::InputEvent {
                control,
                event,
                value,
            },
        }
    }
}

/// Numbers as a list a person reads: `10, -20.25`.
fn list(values: &[f64]) -> String {
    values
        .iter()
        .map(|v| num(*v))
        .collect::<Vec<_>>()
        .join(", ")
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

/// A pose as a person reads it: `300, -20, 150 mm, pointing 0, 0, 1, turned 45°`.
pub(crate) fn pose_words(pose: &Pose) -> String {
    format!(
        "{} mm, pointing {}, turned {}°",
        list(&[pose.x, pose.y, pose.z]),
        list(&[pose.o_x, pose.o_y, pose.o_z]),
        num(pose.theta)
    )
}

/// A number of millimetres as a person reads it, to a tenth.
pub(crate) fn millimetres(value: f64) -> String {
    let text = format!("{value:.1}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} mm")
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
        Move::ArmJoints { positions } => {
            format!("Move {component}'s joints to {}", list(positions))
        }
        Move::ArmPose {
            x,
            y,
            z,
            o_x,
            o_y,
            o_z,
            theta,
        } => format!(
            "Move {component}'s end to {}",
            pose_words(&Pose {
                x: *x,
                y: *y,
                z: *z,
                o_x: *o_x,
                o_y: *o_y,
                o_z: *o_z,
                theta: *theta
            })
        ),
        Move::GantryMove { positions, speeds } => format!(
            "Move {component} to {} mm at {} mm/s",
            list(positions),
            list(speeds)
        ),
        Move::GantryHome => format!("Home {component}"),
        Move::SwitchSet { position } => format!("Set {component} to position {position}"),
        Move::ButtonPush => format!("Push {component}"),
        Move::BoardGpio { pin, high } => format!(
            "Set {component}'s pin {pin} {}",
            if *high { "high" } else { "low" }
        ),
        Move::BoardPwm { pin, duty } => {
            format!("Drive {component}'s pin {pin} at {} duty", percent(*duty))
        }
        Move::BoardPwmFrequency { pin, hz } => {
            format!("Set {component}'s pin {pin} to cycle at {hz} Hz")
        }
        Move::BoardAnalogWrite { pin, value } => {
            format!("Write {value} to {component}'s analog output {pin}")
        }
        Move::InputEvent {
            control,
            event,
            value,
        } => format!(
            "Make {component} report {event} on {control}, value {}",
            num(*value)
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
    fn a_new_kind_of_move_should_become_the_same_command() {
        assert_eq!(
            Command::from(read(r#"{"do":"board_gpio","pin":"11","high":true}"#)),
            Command::BoardGpio {
                pin: "11".to_owned(),
                high: true
            }
        );
    }

    #[test]
    fn an_arm_pose_should_become_a_pose() {
        let order =
            read(r#"{"do":"arm_pose","x":1,"y":2,"z":3,"o_x":0,"o_y":0,"o_z":1,"theta":45}"#);

        assert_eq!(
            Command::from(order),
            Command::ArmPose {
                pose: Pose {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                    o_x: 0.0,
                    o_y: 0.0,
                    o_z: 1.0,
                    theta: 45.0
                }
            }
        );
    }

    #[test]
    fn words_should_say_an_arm_pose_with_its_units() {
        let order =
            read(r#"{"do":"arm_pose","x":300,"y":-20,"z":150,"o_x":0,"o_y":0,"o_z":1,"theta":45}"#);

        assert_eq!(
            words("arm1", &order),
            "Move arm1's end to 300, -20, 150 mm, pointing 0, 0, 1, turned 45°"
        );
    }

    #[test]
    fn words_should_say_a_gantry_move() {
        let order = read(r#"{"do":"gantry_move","positions":[10,20.5],"speeds":[50,50]}"#);

        assert_eq!(
            words("gantry1", &order),
            "Move gantry1 to 10, 20.5 mm at 50, 50 mm/s"
        );
    }

    #[test]
    fn words_should_say_a_pin_set_low() {
        assert_eq!(
            words(
                "board1",
                &Move::BoardGpio {
                    pin: "11".to_owned(),
                    high: false
                }
            ),
            "Set board1's pin 11 low"
        );
    }

    #[test]
    fn words_should_say_a_duty_cycle_as_a_percentage() {
        assert_eq!(
            words(
                "board1",
                &Move::BoardPwm {
                    pin: "12".to_owned(),
                    duty: 0.25
                }
            ),
            "Drive board1's pin 12 at 25 % duty"
        );
    }

    #[test]
    fn words_should_say_an_input_event() {
        assert_eq!(
            words(
                "pad1",
                &Move::InputEvent {
                    control: "ButtonSouth".to_owned(),
                    event: "ButtonPress".to_owned(),
                    value: 1.0
                }
            ),
            "Make pad1 report ButtonPress on ButtonSouth, value 1"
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
