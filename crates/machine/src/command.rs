//! What this app can tell each kind of component to do, and how each is sent.

use crate::MachineError;
use crate::client::Client;
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::component::{
    arm, base, board, button, gantry, gripper, inputcontroller, motor, servo, switch,
};

/// Kinds of component that can move, and so can be told to stop.
///
/// A board can drive something that moves through its pins, but viam-server gives it
/// no stop; only a stop of everything on the machine reaches what it drives.
const MOVES: [&str; 6] = ["arm", "base", "gantry", "gripper", "motor", "servo"];

/// Whether a component of kind `api` (`rdk:component:motor`) can move, and so can be
/// told to stop.
pub fn can_move(api: &str) -> bool {
    MOVES.contains(&kind_of(api))
}

/// Where something is and which way it faces, as viam-server writes a pose: a
/// position in millimetres, and an orientation vector (the direction it points, `o_x`,
/// `o_y`, `o_z`) with a turn of `theta` degrees about that direction.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pose {
    /// Millimetres.
    pub x: f64,
    /// Millimetres.
    pub y: f64,
    /// Millimetres.
    pub z: f64,
    /// The direction it points, which need not be of unit length.
    pub o_x: f64,
    /// The direction it points.
    pub o_y: f64,
    /// The direction it points.
    pub o_z: f64,
    /// Degrees of turn about that direction.
    pub theta: f64,
}

impl Pose {
    fn numbers(&self) -> [f64; 7] {
        [
            self.x, self.y, self.z, self.o_x, self.o_y, self.o_z, self.theta,
        ]
    }

    fn to_wire(self) -> common::Pose {
        common::Pose {
            x: self.x,
            y: self.y,
            z: self.z,
            o_x: self.o_x,
            o_y: self.o_y,
            o_z: self.o_z,
            theta: self.theta,
        }
    }
}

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
    /// Move the end of an arm to `pose`, in the arm's own frame. viam-server works out
    /// the joints. Finishes once the arm is there.
    ArmPose {
        /// Where the end of the arm should be.
        pose: Pose,
    },
    /// Move a gantry's axes to `positions` millimetres, each at the speed in `speeds`.
    /// Finishes once it is there.
    GantryMove {
        /// Millimetres, one per axis.
        positions: Vec<f64>,
        /// Millimetres a second, one per axis.
        speeds: Vec<f64>,
    },
    /// Send a gantry to its home position, where it finds its zero.
    GantryHome,
    /// Set a switch to one of its positions, counted from 0.
    SwitchSet {
        /// Counted from 0.
        position: u32,
    },
    /// Push a button.
    ButtonPush,
    /// Set a board's pin high or low.
    BoardGpio {
        /// The pin, as the board names it.
        pin: String,
        /// High or low.
        high: bool,
    },
    /// Drive a board's pin with a share of each cycle high, from 0 to 1.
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
        /// Cycles a second.
        hz: u64,
    },
    /// Write a value to a board's analog output.
    BoardAnalogWrite {
        /// The pin, as the board names it.
        pin: String,
        /// What the board's converter takes; its range depends on the board.
        value: i32,
    },
    /// Make an input controller report an event as if one of its controls had done it,
    /// such as a button pressed or a stick moved. Whatever listens to the controller
    /// acts on it.
    InputEvent {
        /// The button or axis, as the controller names it: `ButtonSouth`, `AbsoluteX`.
        control: String,
        /// What happened, in Viam's words: `ButtonPress`, `ButtonRelease`,
        /// `PositionChangeAbs`.
        event: String,
        /// 0 or 1 for a button, -1 to 1 for an axis.
        value: f64,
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
            Self::ArmPose { .. } | Self::GantryMove { .. } => "MoveToPosition",
            Self::GantryHome => "Home",
            Self::SwitchSet { .. } => "SetPosition",
            Self::ButtonPush => "Push",
            Self::BoardGpio { .. } => "SetGPIO",
            Self::BoardPwm { .. } => "SetPWM",
            Self::BoardPwmFrequency { .. } => "SetPWMFrequency",
            Self::BoardAnalogWrite { .. } => "WriteAnalog",
            Self::InputEvent { .. } => "TriggerEvent",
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
            Self::ArmJoints { .. } | Self::ArmPose { .. } => "arm",
            Self::GantryMove { .. } | Self::GantryHome => "gantry",
            Self::SwitchSet { .. } => "switch",
            Self::ButtonPush => "button",
            Self::BoardGpio { .. }
            | Self::BoardPwm { .. }
            | Self::BoardPwmFrequency { .. }
            | Self::BoardAnalogWrite { .. } => "board",
            Self::InputEvent { .. } => "input_controller",
        })
    }

    /// The board pin it is for, if it is for one.
    fn pin(&self) -> Option<&str> {
        match self {
            Self::BoardGpio { pin, .. }
            | Self::BoardPwm { pin, .. }
            | Self::BoardPwmFrequency { pin, .. }
            | Self::BoardAnalogWrite { pin, .. } => Some(pin),
            _ => None,
        }
    }

    /// The numbers it carries, which must all be finite.
    fn numbers(&self) -> Vec<f64> {
        match self {
            Self::Stop
            | Self::GripperOpen
            | Self::GripperGrab
            | Self::ServoMove { .. }
            | Self::GantryHome
            | Self::SwitchSet { .. }
            | Self::ButtonPush
            | Self::BoardGpio { .. }
            | Self::BoardPwmFrequency { .. }
            | Self::BoardAnalogWrite { .. } => Vec::new(),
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
            Self::ArmPose { pose } => pose.numbers().to_vec(),
            Self::GantryMove { positions, speeds } => {
                positions.iter().chain(speeds).copied().collect()
            }
            Self::BoardPwm { duty, .. } => vec![*duty],
            Self::InputEvent { value, .. } => vec![*value],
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
        if self.pin().is_some_and(|pin| pin.trim().is_empty()) {
            return refuse(format!("{} needs a pin", self.method()));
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
            Self::ArmPose { pose } if pose.o_x == 0.0 && pose.o_y == 0.0 && pose.o_z == 0.0 => {
                refuse("an orientation needs a direction that is not all zeros".to_owned())
            }
            Self::GantryMove { positions, .. } if positions.is_empty() => {
                refuse("a gantry needs a position for each axis".to_owned())
            }
            Self::GantryMove { positions, speeds } if speeds.len() != positions.len() => {
                refuse(format!(
                    "a gantry needs a speed for each axis: {} positions, {} speeds",
                    positions.len(),
                    speeds.len()
                ))
            }
            Self::GantryMove { speeds, .. } if speeds.iter().any(|s| *s <= 0.0) => {
                refuse("a gantry's speeds must be above zero".to_owned())
            }
            Self::BoardPwm { duty, .. } if !(0.0..=1.0).contains(duty) => {
                refuse("a duty cycle goes from 0 to 1".to_owned())
            }
            Self::BoardPwmFrequency { hz: 0, .. } => {
                refuse("a frequency must be above zero".to_owned())
            }
            Self::InputEvent { control, .. } if control.trim().is_empty() => {
                refuse("TriggerEvent needs a control".to_owned())
            }
            Self::InputEvent { event, .. } if event.trim().is_empty() => {
                refuse("TriggerEvent needs an event".to_owned())
            }
            Self::InputEvent { value, .. } if !(-1.0..=1.0).contains(value) => {
                refuse("an input's value goes from -1 to 1".to_owned())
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
        Command::ArmPose { pose } => {
            let _: arm::v1::MoveToPositionResponse = client
                .call(
                    "/viam.component.arm.v1.ArmService/MoveToPosition",
                    arm::v1::MoveToPositionRequest {
                        name,
                        to: Some(pose.to_wire()),
                        extra: None,
                    },
                )
                .await?;
        }
        Command::GantryMove { positions, speeds } => {
            let _: gantry::v1::MoveToPositionResponse = client
                .call(
                    "/viam.component.gantry.v1.GantryService/MoveToPosition",
                    gantry::v1::MoveToPositionRequest {
                        name,
                        positions_mm: positions.clone(),
                        speeds_mm_per_sec: speeds.clone(),
                        extra: None,
                    },
                )
                .await?;
        }
        Command::GantryHome => {
            let reply: gantry::v1::HomeResponse = client
                .call(
                    "/viam.component.gantry.v1.GantryService/Home",
                    gantry::v1::HomeRequest { name, extra: None },
                )
                .await?;
            if !reply.homed {
                return Err(MachineError::Call {
                    method: "Home".to_owned(),
                    reason: "the gantry did not reach its home position".to_owned(),
                });
            }
        }
        Command::SwitchSet { position } => {
            let _: switch::v1::SetPositionResponse = client
                .call(
                    "/viam.component.switch.v1.SwitchService/SetPosition",
                    switch::v1::SetPositionRequest {
                        name,
                        position: *position,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::ButtonPush => {
            let _: button::v1::PushResponse = client
                .call(
                    "/viam.component.button.v1.ButtonService/Push",
                    button::v1::PushRequest { name, extra: None },
                )
                .await?;
        }
        Command::BoardGpio { pin, high } => {
            let _: board::v1::SetGpioResponse = client
                .call(
                    "/viam.component.board.v1.BoardService/SetGPIO",
                    board::v1::SetGpioRequest {
                        name,
                        pin: pin.clone(),
                        high: *high,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BoardPwm { pin, duty } => {
            let _: board::v1::SetPwmResponse = client
                .call(
                    "/viam.component.board.v1.BoardService/SetPWM",
                    board::v1::SetPwmRequest {
                        name,
                        pin: pin.clone(),
                        duty_cycle_pct: *duty,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BoardPwmFrequency { pin, hz } => {
            let _: board::v1::SetPwmFrequencyResponse = client
                .call(
                    "/viam.component.board.v1.BoardService/SetPWMFrequency",
                    board::v1::SetPwmFrequencyRequest {
                        name,
                        pin: pin.clone(),
                        frequency_hz: *hz,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::BoardAnalogWrite { pin, value } => {
            let _: board::v1::WriteAnalogResponse = client
                .call(
                    "/viam.component.board.v1.BoardService/WriteAnalog",
                    board::v1::WriteAnalogRequest {
                        name,
                        pin: pin.clone(),
                        value: *value,
                        extra: None,
                    },
                )
                .await?;
        }
        Command::InputEvent {
            control,
            event,
            value,
        } => {
            let _: inputcontroller::v1::TriggerEventResponse = client
                .call(
                    "/viam.component.inputcontroller.v1.InputControllerService/TriggerEvent",
                    inputcontroller::v1::TriggerEventRequest {
                        controller: name,
                        event: Some(inputcontroller::v1::Event {
                            time: Some(prost_types::Timestamp::from(std::time::SystemTime::now())),
                            event: event.clone(),
                            control: control.clone(),
                            value: *value,
                        }),
                        extra: None,
                    },
                )
                .await?;
        }
    }
    Ok(Outcome::Done)
}

/// The method name of a free-form command, which every component offers.
pub(crate) const DO_COMMAND: &str = "DoCommand";

/// The gRPC service of a built-in kind of component (`rdk:component:motor`), which is
/// where its `DoCommand` is. `None` for a kind a module defines, whose service this
/// app cannot know.
pub(crate) fn service_of(api: &str) -> Option<&'static str> {
    let (namespace, rest) = api.split_once(':')?;
    if namespace != "rdk" {
        return None;
    }
    Some(match rest {
        "component:arm" => "viam.component.arm.v1.ArmService",
        "component:audio_in" => "viam.component.audioin.v1.AudioInService",
        "component:audio_out" => "viam.component.audioout.v1.AudioOutService",
        "component:base" => "viam.component.base.v1.BaseService",
        "component:board" => "viam.component.board.v1.BoardService",
        "component:button" => "viam.component.button.v1.ButtonService",
        "component:camera" => "viam.component.camera.v1.CameraService",
        "component:encoder" => "viam.component.encoder.v1.EncoderService",
        "component:gantry" => "viam.component.gantry.v1.GantryService",
        "component:generic" => "viam.component.generic.v1.GenericService",
        "component:gripper" => "viam.component.gripper.v1.GripperService",
        "component:input_controller" => "viam.component.inputcontroller.v1.InputControllerService",
        "component:motor" => "viam.component.motor.v1.MotorService",
        "component:movement_sensor" => "viam.component.movementsensor.v1.MovementSensorService",
        "component:power_sensor" => "viam.component.powersensor.v1.PowerSensorService",
        "component:sensor" => "viam.component.sensor.v1.SensorService",
        "component:servo" => "viam.component.servo.v1.ServoService",
        "component:switch" => "viam.component.switch.v1.SwitchService",
        "service:generic" => "viam.service.generic.v1.GenericService",
        "service:motion" => "viam.service.motion.v1.MotionService",
        _ => return None,
    })
}

/// A JSON object as protobuf's loosely typed `Struct`, which is how `DoCommand`
/// carries it. Anything but an object is refused, because that is all `DoCommand`
/// takes.
pub(crate) fn to_struct(json: &serde_json::Value) -> Result<prost_types::Struct, MachineError> {
    match json {
        serde_json::Value::Object(fields) => Ok(prost_types::Struct {
            fields: fields
                .iter()
                .map(|(key, value)| (key.clone(), to_value(value)))
                .collect(),
        }),
        _ => Err(MachineError::InvalidCommand {
            reason: "DoCommand takes a JSON object".to_owned(),
        }),
    }
}

fn to_value(json: &serde_json::Value) -> prost_types::Value {
    use prost_types::value::Kind;
    let kind = match json {
        serde_json::Value::Null => Kind::NullValue(0),
        serde_json::Value::Bool(on) => Kind::BoolValue(*on),
        // Protobuf's numbers are doubles; a whole number past 2^53 loses its last digits.
        serde_json::Value::Number(number) => Kind::NumberValue(number.as_f64().unwrap_or(0.0)),
        serde_json::Value::String(text) => Kind::StringValue(text.clone()),
        serde_json::Value::Array(items) => Kind::ListValue(prost_types::ListValue {
            values: items.iter().map(to_value).collect(),
        }),
        serde_json::Value::Object(fields) => Kind::StructValue(prost_types::Struct {
            fields: fields
                .iter()
                .map(|(key, value)| (key.clone(), to_value(value)))
                .collect(),
        }),
    };
    prost_types::Value { kind: Some(kind) }
}

/// A protobuf `Struct` as a JSON object.
pub(crate) fn from_struct(object: &prost_types::Struct) -> serde_json::Value {
    serde_json::Value::Object(
        object
            .fields
            .iter()
            .map(|(key, value)| (key.clone(), from_value(value)))
            .collect(),
    )
}

fn from_value(value: &prost_types::Value) -> serde_json::Value {
    use prost_types::value::Kind;
    match &value.kind {
        Some(Kind::NullValue(_)) | None => serde_json::Value::Null,
        Some(Kind::BoolValue(on)) => serde_json::Value::Bool(*on),
        // JSON has no NaN or infinity, so those become null.
        Some(Kind::NumberValue(number)) => serde_json::Number::from_f64(*number)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        Some(Kind::StringValue(text)) => serde_json::Value::String(text.clone()),
        Some(Kind::ListValue(list)) => {
            serde_json::Value::Array(list.values.iter().map(from_value).collect())
        }
        Some(Kind::StructValue(object)) => from_struct(object),
    }
}

/// Sends `request` to the `DoCommand` of the component `name`, whose gRPC service is
/// `service`, and gives back the reply as JSON.
pub(crate) async fn do_command(
    client: &Client,
    service: &str,
    name: &str,
    request: prost_types::Struct,
) -> Result<serde_json::Value, MachineError> {
    let reply: common::DoCommandResponse = client
        .call_dynamic(
            format!("/{service}/DoCommand"),
            common::DoCommandRequest {
                name: name.to_owned(),
                command: Some(request),
            },
        )
        .await?;
    Ok(reply
        .result
        .as_ref()
        .map_or_else(|| serde_json::json!({}), from_struct))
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
        "gantry" => {
            let _: gantry::v1::StopResponse = client
                .call(
                    "/viam.component.gantry.v1.GantryService/Stop",
                    gantry::v1::StopRequest { name, extra: None },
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

    fn pose(o_x: f64, o_y: f64, o_z: f64) -> Pose {
        Pose {
            x: 300.0,
            y: 0.0,
            z: 200.0,
            o_x,
            o_y,
            o_z,
            theta: 0.0,
        }
    }

    #[test]
    fn check_should_accept_an_arm_pose_with_a_direction() {
        let command = Command::ArmPose {
            pose: pose(0.0, 0.0, 1.0),
        };

        assert_eq!(command.check("arm", "rdk:component:arm"), Ok(()));
    }

    #[test]
    fn check_should_refuse_an_arm_pose_that_points_nowhere() {
        let command = Command::ArmPose {
            pose: pose(0.0, 0.0, 0.0),
        };

        assert_eq!(
            reason(command.check("arm", "rdk:component:arm")),
            "an orientation needs a direction that is not all zeros"
        );
    }

    #[test]
    fn check_should_refuse_an_arm_pose_that_is_not_finite() {
        let mut target = pose(0.0, 0.0, 1.0);
        target.z = f64::INFINITY;

        assert_eq!(
            reason(Command::ArmPose { pose: target }.check("arm", "rdk:component:arm")),
            "MoveToPosition needs numbers"
        );
    }

    #[test]
    fn check_should_refuse_a_gantry_move_with_no_axes() {
        let command = Command::GantryMove {
            positions: Vec::new(),
            speeds: Vec::new(),
        };

        assert_eq!(
            reason(command.check("g", "rdk:component:gantry")),
            "a gantry needs a position for each axis"
        );
    }

    #[test]
    fn check_should_refuse_a_gantry_move_missing_a_speed() {
        let command = Command::GantryMove {
            positions: vec![10.0, 20.0],
            speeds: vec![50.0],
        };

        assert_eq!(
            reason(command.check("g", "rdk:component:gantry")),
            "a gantry needs a speed for each axis: 2 positions, 1 speeds"
        );
    }

    #[test]
    fn check_should_refuse_a_gantry_speed_of_zero() {
        let command = Command::GantryMove {
            positions: vec![10.0],
            speeds: vec![0.0],
        };

        assert_eq!(
            reason(command.check("g", "rdk:component:gantry")),
            "a gantry's speeds must be above zero"
        );
    }

    #[test]
    fn check_should_let_a_gantry_be_stopped() {
        assert_eq!(Command::Stop.check("g", "rdk:component:gantry"), Ok(()));
    }

    #[test]
    fn check_should_refuse_to_stop_a_switch() {
        assert_eq!(
            reason(Command::Stop.check("s", "rdk:component:switch")),
            "s is a switch, which cannot move"
        );
    }

    #[test]
    fn check_should_refuse_a_board_command_with_no_pin() {
        let command = Command::BoardGpio {
            pin: " ".to_owned(),
            high: true,
        };

        assert_eq!(
            reason(command.check("b", "rdk:component:board")),
            "SetGPIO needs a pin"
        );
    }

    #[test]
    fn check_should_refuse_a_duty_cycle_beyond_full() {
        let command = Command::BoardPwm {
            pin: "12".to_owned(),
            duty: 1.2,
        };

        assert_eq!(
            reason(command.check("b", "rdk:component:board")),
            "a duty cycle goes from 0 to 1"
        );
    }

    #[test]
    fn check_should_refuse_a_pwm_frequency_of_zero() {
        let command = Command::BoardPwmFrequency {
            pin: "12".to_owned(),
            hz: 0,
        };

        assert_eq!(
            reason(command.check("b", "rdk:component:board")),
            "a frequency must be above zero"
        );
    }

    fn input(control: &str, event: &str, value: f64) -> Command {
        Command::InputEvent {
            control: control.to_owned(),
            event: event.to_owned(),
            value,
        }
    }

    #[test]
    fn check_should_accept_an_input_event_for_an_input_controller() {
        assert_eq!(
            input("ButtonSouth", "ButtonPress", 1.0).check("pad", "rdk:component:input_controller"),
            Ok(())
        );
    }

    #[test]
    fn check_should_refuse_an_input_event_with_no_control() {
        assert_eq!(
            reason(input(" ", "ButtonPress", 1.0).check("pad", "rdk:component:input_controller")),
            "TriggerEvent needs a control"
        );
    }

    #[test]
    fn check_should_refuse_an_input_event_with_no_event() {
        assert_eq!(
            reason(input("ButtonSouth", "", 1.0).check("pad", "rdk:component:input_controller")),
            "TriggerEvent needs an event"
        );
    }

    #[test]
    fn check_should_refuse_an_input_value_beyond_full() {
        assert_eq!(
            reason(
                input("AbsoluteX", "PositionChangeAbs", 1.5)
                    .check("pad", "rdk:component:input_controller")
            ),
            "an input's value goes from -1 to 1"
        );
    }

    #[test]
    fn check_should_refuse_to_stop_an_input_controller() {
        assert!(
            Command::Stop
                .check("pad", "rdk:component:input_controller")
                .is_err()
        );
    }

    #[test]
    fn check_should_refuse_a_button_push_sent_to_a_switch() {
        assert_eq!(
            reason(Command::ButtonPush.check("s", "rdk:component:switch")),
            "Push is for a button, and s is a switch"
        );
    }

    #[test]
    fn can_move_should_say_a_gantry_moves_and_a_board_does_not() {
        assert!(can_move("rdk:component:gantry"));
        assert!(!can_move("rdk:component:board"));
    }

    #[test]
    fn service_of_should_find_a_built_in_kinds_service() {
        assert_eq!(
            service_of("rdk:component:movement_sensor"),
            Some("viam.component.movementsensor.v1.MovementSensorService")
        );
    }

    #[test]
    fn service_of_should_not_guess_a_service_a_module_defines() {
        assert_eq!(service_of("acme:component:laser"), None);
    }

    #[test]
    fn to_struct_should_refuse_anything_but_an_object() {
        assert_eq!(
            to_struct(&serde_json::json!([1, 2])),
            Err(MachineError::InvalidCommand {
                reason: "DoCommand takes a JSON object".to_owned()
            })
        );
    }

    #[test]
    fn to_struct_and_from_struct_should_keep_nested_json() {
        let json = serde_json::json!({
            "command": "calibrate",
            "steps": [1.5, 2.0],
            "options": { "fast": true, "note": null }
        });

        let back = from_struct(&to_struct(&json).expect("an object"));

        assert_eq!(back, json);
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
