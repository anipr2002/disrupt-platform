//! What can be plotted from each kind of component, and how it is read.

use crate::client::{Client, ResourceName};
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::component::encoder::v1 as encoder;
use crate::rover::{self, GeoOrigins};
use crate::{MachineError, readings};

const SENSOR: &str = "viam.component.sensor.v1.SensorService";
const MOVEMENT_SENSOR: &str = "viam.component.movementsensor.v1.MovementSensorService";
const POWER_SENSOR: &str = "viam.component.powersensor.v1.PowerSensorService";

/// A kind of component this app reads numbers from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Anything that reports a map of readings, through the gRPC service named.
    Readings(&'static str),
    Motor,
    Servo,
    Encoder,
    Arm,
    Gantry,
    Switch,
    InputController,
    /// A SLAM service, for where it says it is (see `rover`).
    Slam,
}

impl Kind {
    /// The kind of `resource`, or `None` if it has nothing to plot.
    pub(crate) fn of(resource: &ResourceName) -> Option<Self> {
        Some(match resource.api.as_str() {
            "rdk:component:sensor" => Self::Readings(SENSOR),
            "rdk:component:movement_sensor" => Self::Readings(MOVEMENT_SENSOR),
            "rdk:component:power_sensor" => Self::Readings(POWER_SENSOR),
            "rdk:component:motor" => Self::Motor,
            "rdk:component:servo" => Self::Servo,
            "rdk:component:encoder" => Self::Encoder,
            "rdk:component:arm" => Self::Arm,
            "rdk:component:gantry" => Self::Gantry,
            "rdk:component:switch" => Self::Switch,
            "rdk:component:input_controller" => Self::InputController,
            rover::SLAM => Self::Slam,
            _ => return None,
        })
    }
}

/// One number read from a component, named within it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Value {
    pub(crate) name: String,
    pub(crate) unit: &'static str,
    pub(crate) value: f64,
}

fn value(name: impl Into<String>, unit: &'static str, value: f64) -> Value {
    Value {
        name: name.into(),
        unit,
        value,
    }
}

/// Reads every number `kind` offers from the component called `name`. A movement
/// sensor that says where it is also gives where it has driven, from `origins` for a
/// GPS (see `rover`).
pub(crate) async fn read(
    client: &Client,
    kind: Kind,
    name: &str,
    origins: &GeoOrigins,
) -> Result<Vec<Value>, MachineError> {
    Ok(match kind {
        Kind::Readings(service) => {
            let raw = client.readings(service, name).await?;
            let mut values: Vec<Value> = readings::flatten(&raw)
                .into_iter()
                .map(|(key, number)| {
                    let unit = unit_of(service, &key);
                    value(key, unit, number)
                })
                .collect();
            if service == MOVEMENT_SENSOR {
                values.extend(rover::pose_values(&raw, name, origins));
            }
            values
        }
        Kind::Slam => rover::slam_values(&client.slam_position(name).await?),
        Kind::Motor => {
            let (position, power) =
                tokio::join!(client.motor_position(name), client.motor_power(name));
            // A motor with no encoder cannot say where it is, but can still say how
            // hard it is being driven.
            motor_values(position.ok(), power?)
        }
        Kind::Servo => vec![value("position", "°", client.servo_position(name).await?)],
        Kind::Encoder => encoder_values(&client.encoder_position(name).await?),
        Kind::Arm => {
            let (joints, end) = tokio::join!(client.arm_joints(name), client.arm_end_pose(name));
            let mut values = arm_values(&joints?);
            // An arm that cannot say where its end is can still say where its joints are.
            if let Ok(end) = end {
                values.extend(pose_values(&end));
            }
            values
        }
        Kind::Gantry => gantry_values(&client.gantry_positions(name).await?),
        Kind::Switch => vec![value(
            "position",
            "",
            f64::from(client.switch_position(name).await?),
        )],
        // One signal per control that has done something since the controller started:
        // 0 or 1 for a button, -1 to 1 for an axis.
        Kind::InputController => client
            .input_events(name)
            .await?
            .into_iter()
            .map(|(control, number)| value(control, "", number))
            .collect(),
    })
}

fn motor_values(position: Option<f64>, power: f64) -> Vec<Value> {
    let mut values = Vec::with_capacity(2);
    if let Some(position) = position {
        values.push(value("position", "rev", position));
    }
    values.push(value("power", "", power));
    values
}

/// The unit this app gives the reading `path` of a component of `kind`, for a reading
/// read elsewhere, as the machine's sampler reads them.
pub(crate) fn reading_unit(kind: Kind, path: &str) -> &'static str {
    match kind {
        Kind::Readings(service) => unit_of(service, path),
        _ => "",
    }
}

/// The unit of a reading, for the kinds whose readings Viam documents with units.
/// Anything else is left blank rather than guessed.
fn unit_of(service: &str, path: &str) -> &'static str {
    let top = path.split('/').next().unwrap_or_default();
    match (service, top) {
        (MOVEMENT_SENSOR, "linear_velocity") => "m/s",
        (MOVEMENT_SENSOR, "angular_velocity") => "°/s",
        (MOVEMENT_SENSOR, "linear_acceleration") => "m/s²",
        (MOVEMENT_SENSOR, "compass") => "°",
        (MOVEMENT_SENSOR, "altitude") => "m",
        (MOVEMENT_SENSOR, "position") => "°",
        (POWER_SENSOR, "volts") => "V",
        (POWER_SENSOR, "amps") => "A",
        (POWER_SENSOR, "watts") => "W",
        _ => "",
    }
}

fn encoder_values(reply: &encoder::GetPositionResponse) -> Vec<Value> {
    let unit = match encoder::PositionType::from_i32(reply.position_type) {
        Some(encoder::PositionType::AngleDegrees) => "°",
        Some(encoder::PositionType::TicksCount) => "ticks",
        _ => "",
    };
    vec![value("position", unit, f64::from(reply.value))]
}

fn arm_values(joints: &[f64]) -> Vec<Value> {
    // A joint may turn (degrees) or slide (millimetres), and the reply does not say
    // which, so the unit is left blank rather than guessed.
    joints
        .iter()
        .enumerate()
        .map(|(index, &position)| value(format!("joint{index}"), "", position))
        .collect()
}

/// Where the end of an arm is: `end/x`, `end/y`, `end/z` in millimetres, the direction
/// it points (`end/o_x`, `end/o_y`, `end/o_z`) and the turn about it (`end/theta`).
fn pose_values(pose: &common::Pose) -> Vec<Value> {
    vec![
        value("end/x", "mm", pose.x),
        value("end/y", "mm", pose.y),
        value("end/z", "mm", pose.z),
        value("end/o_x", "", pose.o_x),
        value("end/o_y", "", pose.o_y),
        value("end/o_z", "", pose.o_z),
        value("end/theta", "°", pose.theta),
    ]
}

fn gantry_values(positions: &[f64]) -> Vec<Value> {
    positions
        .iter()
        .enumerate()
        .map(|(index, &position)| value(format!("axis{index}"), "mm", position))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(api: &str) -> ResourceName {
        ResourceName {
            api: api.to_owned(),
            name: "x".to_owned(),
        }
    }

    #[test]
    fn of_should_read_a_sensor_through_the_sensor_service() {
        assert_eq!(
            Kind::of(&resource("rdk:component:sensor")),
            Some(Kind::Readings(SENSOR))
        );
    }

    #[test]
    fn of_should_read_a_movement_sensor_through_its_own_service() {
        assert_eq!(
            Kind::of(&resource("rdk:component:movement_sensor")),
            Some(Kind::Readings(MOVEMENT_SENSOR))
        );
    }

    #[test]
    fn of_should_read_a_power_sensor_through_its_own_service() {
        assert_eq!(
            Kind::of(&resource("rdk:component:power_sensor")),
            Some(Kind::Readings(POWER_SENSOR))
        );
    }

    #[test]
    fn of_should_know_motors_servos_encoders_and_arms() {
        let kinds: Vec<Option<Kind>> = ["motor", "servo", "encoder", "arm"]
            .iter()
            .map(|subtype| Kind::of(&resource(&format!("rdk:component:{subtype}"))))
            .collect();

        assert_eq!(
            kinds,
            [
                Some(Kind::Motor),
                Some(Kind::Servo),
                Some(Kind::Encoder),
                Some(Kind::Arm)
            ]
        );
    }

    #[test]
    fn of_should_skip_what_has_nothing_to_plot() {
        assert_eq!(Kind::of(&resource("rdk:component:camera")), None);
    }

    #[test]
    fn of_should_skip_services() {
        assert_eq!(Kind::of(&resource("rdk:service:motion")), None);
    }

    #[test]
    fn motor_values_should_give_position_in_revolutions_and_power() {
        assert_eq!(
            motor_values(Some(2.5), -0.25),
            [value("position", "rev", 2.5), value("power", "", -0.25)]
        );
    }

    #[test]
    fn motor_values_should_give_power_alone_for_a_motor_with_no_encoder() {
        assert_eq!(motor_values(None, 0.5), [value("power", "", 0.5)]);
    }

    #[test]
    fn unit_of_should_give_a_movement_sensors_velocity_in_metres_a_second() {
        assert_eq!(unit_of(MOVEMENT_SENSOR, "linear_velocity/x"), "m/s");
    }

    #[test]
    fn unit_of_should_give_a_movement_sensors_turn_rate_in_degrees_a_second() {
        assert_eq!(unit_of(MOVEMENT_SENSOR, "angular_velocity/z"), "°/s");
    }

    #[test]
    fn unit_of_should_give_a_power_sensors_volts_amps_and_watts() {
        let units: Vec<&str> = ["volts", "amps", "watts"]
            .iter()
            .map(|key| unit_of(POWER_SENSOR, key))
            .collect();

        assert_eq!(units, ["V", "A", "W"]);
    }

    #[test]
    fn unit_of_should_leave_a_plain_sensors_readings_blank() {
        assert_eq!(unit_of(SENSOR, "volts"), "");
    }

    #[test]
    fn unit_of_should_leave_an_undocumented_reading_blank() {
        assert_eq!(unit_of(MOVEMENT_SENSOR, "orientation/i"), "");
    }

    #[test]
    fn encoder_values_should_say_degrees_for_an_absolute_encoder() {
        let reply = encoder::GetPositionResponse {
            value: 90.0,
            position_type: encoder::PositionType::AngleDegrees.into(),
        };

        assert_eq!(encoder_values(&reply), [value("position", "°", 90.0)]);
    }

    #[test]
    fn encoder_values_should_say_ticks_for_a_relative_encoder() {
        let reply = encoder::GetPositionResponse {
            value: 1200.0,
            position_type: encoder::PositionType::TicksCount.into(),
        };

        assert_eq!(encoder_values(&reply), [value("position", "ticks", 1200.0)]);
    }

    #[test]
    fn encoder_values_should_leave_the_unit_blank_when_not_told() {
        let reply = encoder::GetPositionResponse {
            value: 3.0,
            position_type: encoder::PositionType::Unspecified.into(),
        };

        assert_eq!(encoder_values(&reply), [value("position", "", 3.0)]);
    }

    #[test]
    fn of_should_know_gantries_and_switches() {
        assert_eq!(
            Kind::of(&resource("rdk:component:gantry")),
            Some(Kind::Gantry)
        );
        assert_eq!(
            Kind::of(&resource("rdk:component:switch")),
            Some(Kind::Switch)
        );
    }

    #[test]
    fn of_should_read_an_input_controller() {
        assert_eq!(
            Kind::of(&resource("rdk:component:input_controller")),
            Some(Kind::InputController)
        );
    }

    #[test]
    fn of_should_leave_out_a_camera() {
        assert_eq!(Kind::of(&resource("rdk:component:camera")), None);
    }

    #[test]
    fn gantry_values_should_number_axes_in_millimetres() {
        assert_eq!(
            gantry_values(&[12.5, 40.0]),
            [value("axis0", "mm", 12.5), value("axis1", "mm", 40.0)]
        );
    }

    #[test]
    fn pose_values_should_give_position_in_millimetres_and_turn_in_degrees() {
        let pose = common::Pose {
            x: 1.0,
            y: 2.0,
            z: 3.0,
            o_x: 0.0,
            o_y: 0.0,
            o_z: 1.0,
            theta: 90.0,
        };

        let values = pose_values(&pose);

        assert_eq!(values[0], value("end/x", "mm", 1.0));
        assert_eq!(values[2], value("end/z", "mm", 3.0));
        assert_eq!(values[6], value("end/theta", "°", 90.0));
        assert_eq!(values.len(), 7);
    }

    #[test]
    fn arm_values_should_number_joints_from_the_base() {
        assert_eq!(
            arm_values(&[10.0, -20.0]),
            [value("joint0", "", 10.0), value("joint1", "", -20.0)]
        );
    }
}
