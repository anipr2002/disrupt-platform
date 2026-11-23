//! Where a rover is: what a movement sensor or SLAM service says of where a base has
//! driven, turned into three signals the engine keeps like any other, and which of
//! those sources places which base in the scene.
//!
//! # The signals
//!
//! Every movement sensor that reports a position, and every SLAM service, gets
//! `<source>/pose/x` and `<source>/pose/y` in millimetres and, when it says which way
//! it faces, `<source>/pose/theta` in degrees anticlockwise about z from facing +y,
//! as a Viam base drives forwards along its own y. They are read with its other
//! readings, at its rate, so a recording of them is a recording of where the rover was.
//!
//! What each kind of source says, from viam-server 1.16's own code (see
//! `docs/learnings.md`):
//!
//! - **Wheeled odometry** (`rdk:builtin:wheeled-odometry`) adds `position_meters_X` and
//!   `position_meters_Y` to its readings: metres from where it started, in the frame
//!   the base started in. Those are taken exactly. Its `orientation` is a turn about z
//!   of theta *radians* (an orientation vector tagged `orientation_vector_radians`),
//!   anticlockwise, in that same frame. Its `position` is a latitude and longitude
//!   near 0, 0 that encodes the same metres less exactly, and is not used.
//! - **A GPS** gives a latitude and longitude, and a compass heading if it can. They
//!   become metres east (x) and north (y) of the first fix seen while connected, which
//!   is kept across reconnections, and the heading clockwise from north becomes its
//!   negative about z. A sensor with no compass is turned by its orientation, if any.
//! - **An IMU** gives an orientation and no position, so it places nothing.
//! - **A SLAM service**'s `GetPosition` is a pose in millimetres in its map; x, y and
//!   its turn about z are taken.
//!
//! # Which source places which base
//!
//! For each base with a frame, in order: what the person chose (which may be nothing);
//! what the configuration says, when it can be read (a movement sensor whose `base`
//! attribute names the base, as wheeled odometry's does, or a base whose
//! `movement_sensor` attribute names a source, as a sensor-controlled base's does); a
//! source whose frame hangs from the base's; and, when the machine has one base with a
//! frame and one source, that one. Otherwise nothing places it, and the Scene offers
//! the choice.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};

use prost_types::value::Kind as ValueKind;
use serde::Serialize;

use crate::client::ResourceName;
use crate::frames::{FrameSystem, Rotation};
use crate::proto::viam::common::v1 as common;
use crate::watch::Value;

/// The kind of a SLAM service.
pub(crate) const SLAM: &str = "rdk:service:slam";
/// The kind of a base.
pub(crate) const BASE: &str = "rdk:component:base";

/// The radius of the Earth that golang-geo, which viam-server uses, takes, in metres.
const EARTH_RADIUS_M: f64 = 6_371_000.0;

/// Where each GPS's first fix was, by sensor, in degrees: the origin of its metres.
#[derive(Debug, Default)]
pub(crate) struct GeoOrigins(Mutex<HashMap<String, (f64, f64)>>);

impl GeoOrigins {
    /// The origin of `sensor`'s metres, taking `fix` as it if it has none yet.
    fn origin(&self, sensor: &str, fix: (f64, f64)) -> (f64, f64) {
        *self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(sensor.to_owned())
            .or_insert(fix)
    }

    /// Forgets every origin, for another machine.
    pub(crate) fn clear(&self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn pose_value(name: &str, unit: &'static str, value: f64) -> Value {
    Value {
        name: format!("pose/{name}"),
        unit,
        value,
    }
}

fn number(value: Option<&prost_types::Value>) -> Option<f64> {
    match value?.kind.as_ref()? {
        ValueKind::NumberValue(n) => Some(*n),
        _ => None,
    }
}

fn fields(value: Option<&prost_types::Value>) -> Option<&prost_types::Struct> {
    match value?.kind.as_ref()? {
        ValueKind::StructValue(s) => Some(s),
        _ => None,
    }
}

fn text(value: Option<&prost_types::Value>) -> Option<&str> {
    match value?.kind.as_ref()? {
        ValueKind::StringValue(s) => Some(s),
        _ => None,
    }
}

/// The turn an orientation in a movement sensor's readings describes, from the type
/// viam-server tags it with. One with no tag is taken as an orientation vector in
/// degrees, the form of Viam's API.
fn orientation(value: Option<&prost_types::Value>) -> Option<Rotation> {
    let s = fields(value)?;
    let get = |key: &str| number(s.fields.get(key));
    let tag = text(s.fields.get("_type")).unwrap_or("orientation_vector_degrees");
    let turn = match tag {
        "orientation_vector_radians" => Rotation::from_orientation_vector(
            get("ox")?,
            get("oy")?,
            get("oz")?,
            get("theta")?.to_degrees(),
        ),
        "orientation_vector_degrees" => {
            Rotation::from_orientation_vector(get("ox")?, get("oy")?, get("oz")?, get("theta")?)
        }
        "quat" => Rotation {
            w: get("r")?,
            x: get("i")?,
            y: get("j")?,
            z: get("k")?,
        }
        .normalized(),
        "euler" => Rotation::from_euler(
            get("roll")?.to_degrees(),
            get("pitch")?.to_degrees(),
            get("yaw")?.to_degrees(),
        ),
        "r4aa" => Rotation::from_axis_angle(
            get("rx")?,
            get("ry")?,
            get("rz")?,
            get("theta")?.to_degrees(),
        ),
        _ => return None,
    };
    Some(turn)
}

/// How far `turn` is turned about z, in degrees anticlockwise: its yaw, taken first of
/// yaw, pitch and roll, as viam turns them.
pub(crate) fn yaw(turn: Rotation) -> f64 {
    let Rotation { w, x, y, z } = turn.normalized();
    (2.0 * (w * z + x * y))
        .atan2(1.0 - 2.0 * (y * y + z * z))
        .to_degrees()
}

/// Where a movement sensor says it is, from its readings, as the signals described
/// above. Nothing for a sensor that reports no position; gaps for one that reports a
/// position it does not have, as a GPS with no fix does.
pub(crate) fn pose_values(
    readings: &HashMap<String, prost_types::Value>,
    sensor: &str,
    origins: &GeoOrigins,
) -> Vec<Value> {
    let turn = orientation(readings.get("orientation")).map(yaw);
    // Clockwise from north, so its negative about z.
    let compass = number(readings.get("compass")).map(|heading| -heading);
    let metres = (
        number(readings.get("position_meters_X")),
        number(readings.get("position_meters_Y")),
    );
    let (x, y, theta) = if let (Some(x), Some(y)) = metres {
        (x * 1000.0, y * 1000.0, turn.or(compass))
    } else if let Some(position) = fields(readings.get("position")) {
        let lat = number(position.fields.get("lat")).unwrap_or(f64::NAN);
        let lng = number(position.fields.get("lng")).unwrap_or(f64::NAN);
        if !lat.is_finite() || !lng.is_finite() {
            (f64::NAN, f64::NAN, None)
        } else {
            let (east, north) = local_metres(origins.origin(sensor, (lat, lng)), (lat, lng));
            (east * 1000.0, north * 1000.0, compass.or(turn))
        }
    } else {
        return Vec::new();
    };
    let mut values = vec![pose_value("x", "mm", x), pose_value("y", "mm", y)];
    if let Some(theta) = theta.filter(|t| t.is_finite()) {
        values.push(pose_value("theta", "°", theta));
    } else if x.is_nan() {
        values.push(pose_value("theta", "°", f64::NAN));
    }
    values
}

/// Metres east and north of `origin` that `at` is, both in degrees of latitude and
/// longitude: exact enough over the few kilometres a rover drives.
fn local_metres(origin: (f64, f64), at: (f64, f64)) -> (f64, f64) {
    let north = (at.0 - origin.0).to_radians() * EARTH_RADIUS_M;
    let east = (at.1 - origin.1).to_radians() * EARTH_RADIUS_M * origin.0.to_radians().cos();
    (east, north)
}

/// Where a SLAM service says it is, as the signals described above.
pub(crate) fn slam_values(pose: &common::Pose) -> Vec<Value> {
    vec![
        pose_value("x", "mm", pose.x),
        pose_value("y", "mm", pose.y),
        pose_value(
            "theta",
            "°",
            yaw(Rotation::from_orientation_vector(
                pose.o_x, pose.o_y, pose.o_z, pose.theta,
            )),
        ),
    ]
}

/// Why a base is placed by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The person chose it, or chose nothing.
    Chosen,
    /// The configuration names one for the other.
    Configuration,
    /// The source's frame hangs from the base's.
    Mounted,
    /// The machine has one base with a frame and one source.
    Only,
    /// Nothing places it.
    None,
}

/// What places one base in the scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasePlacing {
    /// The base, by name.
    pub base: String,
    /// The movement sensor or SLAM service that moves its frame, if any.
    pub source: Option<String>,
    /// Why that one.
    pub how: How,
}

/// The pairs of base and source a machine's configuration names, from its text. A
/// configuration that cannot be read names none.
pub(crate) fn configured_pairs(config: &str) -> Vec<(String, String)> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(config) else {
        return Vec::new();
    };
    let components = json
        .get("components")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let kind = |c: &serde_json::Value| {
        let api = c
            .get("api")
            .or_else(|| c.get("type"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        api.rsplit(':').next().unwrap_or_default().to_owned()
    };
    let mut pairs = Vec::new();
    for c in components {
        let Some(name) = c.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let attributes = c.get("attributes");
        match kind(c).as_str() {
            "movement_sensor" => {
                if let Some(base) = attributes
                    .and_then(|a| a.get("base"))
                    .and_then(serde_json::Value::as_str)
                {
                    pairs.push((base.to_owned(), name.to_owned()));
                }
            }
            "base" => match attributes.and_then(|a| a.get("movement_sensor")) {
                Some(serde_json::Value::String(sensor)) => {
                    pairs.push((name.to_owned(), sensor.clone()));
                }
                Some(serde_json::Value::Array(sensors)) => {
                    for sensor in sensors.iter().filter_map(serde_json::Value::as_str) {
                        pairs.push((name.to_owned(), sensor.to_owned()));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    pairs
}

/// What a base's place is chosen from.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Choosing {
    /// What can place a base: movement sensors that have said where they are, and SLAM
    /// services.
    pub(crate) sources: BTreeSet<String>,
    /// What the configuration names, base then source.
    pub(crate) configured: Vec<(String, String)>,
    /// What the person chose, by base: a source, or nothing.
    pub(crate) chosen: HashMap<String, Option<String>>,
}

/// Decides what places each base of `system` that `resources` says is a base, sets
/// each one's `placed_by`, and says what it decided.
pub(crate) fn place_bases(
    system: &mut FrameSystem,
    resources: &[ResourceName],
    choosing: &Choosing,
) -> Vec<BasePlacing> {
    let is_base = |name: &str| resources.iter().any(|r| r.api == BASE && r.name == name);
    let bases: Vec<String> = system
        .frames
        .iter()
        .filter(|f| is_base(&f.name))
        .map(|f| f.name.clone())
        .collect();
    let hangs_from = |source: &str, base: &str| {
        let mut at = system.frames.iter().find(|f| f.name == source);
        let mut steps = 0;
        while let Some(frame) = at {
            if frame.parent == base {
                return true;
            }
            steps += 1;
            if steps > system.frames.len() {
                return false;
            }
            at = system.frames.iter().find(|f| f.name == frame.parent);
        }
        false
    };
    let placings: Vec<BasePlacing> = bases
        .iter()
        .map(|base| {
            let (source, how) = if let Some(chosen) = choosing.chosen.get(base) {
                (chosen.clone(), How::Chosen)
            } else if let Some((_, source)) = choosing
                .configured
                .iter()
                .find(|(b, s)| b == base && choosing.sources.contains(s))
            {
                (Some(source.clone()), How::Configuration)
            } else if let Some(source) = choosing.sources.iter().find(|s| hangs_from(s, base)) {
                (Some(source.clone()), How::Mounted)
            } else if bases.len() == 1 && choosing.sources.len() == 1 {
                (choosing.sources.iter().next().cloned(), How::Only)
            } else {
                (None, How::None)
            };
            let how = if source.is_none() && how != How::Chosen {
                How::None
            } else {
                how
            };
            BasePlacing {
                base: base.clone(),
                source,
                how,
            }
        })
        .collect();
    for frame in &mut system.frames {
        frame.placed_by = placings
            .iter()
            .find(|p| p.base == frame.name)
            .and_then(|p| p.source.clone());
    }
    placings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{Frame, Placement};

    const MOVEMENT_SENSOR: &str = "rdk:component:movement_sensor";

    fn number(n: f64) -> prost_types::Value {
        prost_types::Value {
            kind: Some(ValueKind::NumberValue(n)),
        }
    }

    fn word(s: &str) -> prost_types::Value {
        prost_types::Value {
            kind: Some(ValueKind::StringValue(s.to_owned())),
        }
    }

    fn object(fields: &[(&str, prost_types::Value)]) -> prost_types::Value {
        prost_types::Value {
            kind: Some(ValueKind::StructValue(prost_types::Struct {
                fields: fields
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            })),
        }
    }

    fn readings(fields: &[(&str, prost_types::Value)]) -> HashMap<String, prost_types::Value> {
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn get(values: &[Value], name: &str) -> Option<f64> {
        values
            .iter()
            .find(|v| v.name == format!("pose/{name}"))
            .map(|v| v.value)
    }

    /// What viam-server's wheeled odometry reads, as `modules/robot`'s simulated one
    /// was seen to give through viam-server: metres, and a turn in radians.
    fn odometry(x_m: f64, y_m: f64, theta_rad: f64) -> HashMap<String, prost_types::Value> {
        readings(&[
            ("position_meters_X", number(x_m)),
            ("position_meters_Y", number(y_m)),
            (
                "position",
                object(&[("lat", number(1e-5)), ("lng", number(-1e-5))]),
            ),
            (
                "orientation",
                object(&[
                    ("_type", word("orientation_vector_radians")),
                    ("ox", number(0.0)),
                    ("oy", number(0.0)),
                    ("oz", number(1.0)),
                    ("theta", number(theta_rad)),
                ]),
            ),
        ])
    }

    #[test]
    fn pose_values_should_take_wheeled_odometrys_metres_exactly() {
        let values = pose_values(
            &odometry(-0.25, 1.5, 0.0),
            "odometry",
            &GeoOrigins::default(),
        );

        assert_eq!(get(&values, "x"), Some(-250.0));
        assert_eq!(get(&values, "y"), Some(1500.0));
    }

    #[test]
    fn pose_values_should_read_wheeled_odometrys_turn_as_radians() {
        let values = pose_values(
            &odometry(0.0, 0.0, std::f64::consts::FRAC_PI_2),
            "odometry",
            &GeoOrigins::default(),
        );

        let theta = get(&values, "theta").expect("a heading");
        assert!((theta - 90.0).abs() < 1e-9, "{theta}");
    }

    #[test]
    fn pose_values_should_put_a_gps_in_metres_from_its_first_fix() {
        let origins = GeoOrigins::default();
        let fix = |lat: f64, lng: f64| {
            readings(&[(
                "position",
                object(&[("lat", number(lat)), ("lng", number(lng))]),
            )])
        };
        let _ = pose_values(&fix(40.0, -74.0), "gps", &origins);

        // A ten-thousandth of a degree north, and east at 40° latitude.
        let values = pose_values(&fix(40.0001, -73.9999), "gps", &origins);

        let north = 1e-4_f64.to_radians() * EARTH_RADIUS_M * 1000.0;
        let east = north * 40_f64.to_radians().cos();
        assert!((get(&values, "y").expect("y") - north).abs() < 1e-6);
        assert!((get(&values, "x").expect("x") - east).abs() < 1e-6);
    }

    #[test]
    fn pose_values_should_turn_a_gps_by_its_compass() {
        let values = pose_values(
            &readings(&[
                (
                    "position",
                    object(&[("lat", number(1.0)), ("lng", number(2.0))]),
                ),
                ("compass", number(90.0)),
            ]),
            "gps",
            &GeoOrigins::default(),
        );

        // Facing east is a quarter turn clockwise from north.
        assert_eq!(get(&values, "theta"), Some(-90.0));
    }

    #[test]
    fn pose_values_should_leave_a_heading_out_when_none_is_given() {
        let values = pose_values(
            &readings(&[(
                "position",
                object(&[("lat", number(1.0)), ("lng", number(2.0))]),
            )]),
            "gps",
            &GeoOrigins::default(),
        );

        assert_eq!(values.len(), 2);
    }

    #[test]
    fn pose_values_should_give_gaps_for_a_gps_with_no_fix() {
        let values = pose_values(
            &readings(&[(
                "position",
                object(&[("lat", number(f64::NAN)), ("lng", number(f64::NAN))]),
            )]),
            "gps",
            &GeoOrigins::default(),
        );

        assert!(values.iter().all(|v| v.value.is_nan()));
        assert_eq!(values.len(), 3);
    }

    #[test]
    fn pose_values_should_give_nothing_for_a_sensor_with_no_position() {
        let imu = readings(&[(
            "orientation",
            object(&[
                ("_type", word("quat")),
                ("r", number(1.0)),
                ("i", number(0.0)),
                ("j", number(0.0)),
                ("k", number(0.0)),
            ]),
        )]);

        assert!(pose_values(&imu, "imu", &GeoOrigins::default()).is_empty());
    }

    #[test]
    fn yaw_should_read_the_turn_about_z_of_a_quaternion() {
        let half = 30_f64.to_radians() / 2.0;
        let turn = Rotation {
            w: half.cos(),
            x: 0.0,
            y: 0.0,
            z: half.sin(),
        };

        assert!((yaw(turn) - 30.0).abs() < 1e-9);
    }

    #[test]
    fn slam_values_should_take_x_y_and_the_turn_about_z() {
        let pose = common::Pose {
            x: 120.0,
            y: -40.0,
            z: 7.0,
            o_x: 0.0,
            o_y: 0.0,
            o_z: 1.0,
            theta: 45.0,
        };

        let values = slam_values(&pose);

        assert_eq!(get(&values, "x"), Some(120.0));
        assert_eq!(get(&values, "y"), Some(-40.0));
        assert!((get(&values, "theta").expect("a heading") - 45.0).abs() < 1e-9);
    }

    #[test]
    fn configured_pairs_should_pair_wheeled_odometry_with_its_base() {
        let config = r#"{"components":[
            {"name":"odo","api":"rdk:component:movement_sensor","model":"wheeled-odometry","attributes":{"base":"rover"}},
            {"name":"rover","type":"base","model":"wheeled"}]}"#;

        assert_eq!(configured_pairs(config), [("rover".into(), "odo".into())]);
    }

    #[test]
    fn configured_pairs_should_pair_a_sensor_controlled_base_with_its_sensors() {
        let config = r#"{"components":[
            {"name":"rover","api":"rdk:component:base","model":"sensor-controlled","attributes":{"movement_sensor":["imu","gps"],"base":"wheels"}}]}"#;

        assert_eq!(
            configured_pairs(config),
            [
                ("rover".into(), "imu".into()),
                ("rover".into(), "gps".into())
            ]
        );
    }

    #[test]
    fn configured_pairs_should_find_none_in_what_cannot_be_read() {
        assert!(configured_pairs("{not json").is_empty());
    }

    fn frame(name: &str, parent: &str) -> Frame {
        Frame {
            name: name.into(),
            parent: parent.into(),
            offset: Placement::ORIGIN,
            geometry: None,
            model: None,
            inputs: Vec::new(),
            placed_by: None,
        }
    }

    fn resource(api: &str, name: &str) -> ResourceName {
        ResourceName {
            api: api.into(),
            name: name.into(),
        }
    }

    fn rover_machine() -> (FrameSystem, Vec<ResourceName>) {
        (
            FrameSystem {
                frames: vec![frame("rover", "world"), frame("gps", "rover")],
            },
            vec![
                resource(BASE, "rover"),
                resource(MOVEMENT_SENSOR, "gps"),
                resource(MOVEMENT_SENSOR, "odo"),
            ],
        )
    }

    fn sources(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn place_bases_should_follow_the_persons_choice_first() {
        let (mut system, resources) = rover_machine();
        let choosing = Choosing {
            sources: sources(&["gps", "odo"]),
            configured: vec![("rover".into(), "gps".into())],
            chosen: HashMap::from([("rover".into(), Some("odo".into()))]),
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source.as_deref(), Some("odo"));
        assert_eq!(placings[0].how, How::Chosen);
        assert_eq!(system.frames[0].placed_by.as_deref(), Some("odo"));
    }

    #[test]
    fn place_bases_should_keep_a_choice_of_nothing() {
        let (mut system, resources) = rover_machine();
        let choosing = Choosing {
            sources: sources(&["gps"]),
            chosen: HashMap::from([("rover".into(), None)]),
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source, None);
        assert_eq!(placings[0].how, How::Chosen);
        assert_eq!(system.frames[0].placed_by, None);
    }

    #[test]
    fn place_bases_should_follow_the_configuration_next() {
        let (mut system, resources) = rover_machine();
        let choosing = Choosing {
            sources: sources(&["gps", "odo"]),
            configured: vec![("rover".into(), "odo".into())],
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source.as_deref(), Some("odo"));
        assert_eq!(placings[0].how, How::Configuration);
    }

    #[test]
    fn place_bases_should_pass_over_a_configured_sensor_with_no_position() {
        let (mut system, resources) = rover_machine();
        let choosing = Choosing {
            sources: sources(&["gps"]),
            configured: vec![("rover".into(), "imu".into())],
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].how, How::Mounted);
    }

    #[test]
    fn place_bases_should_take_a_source_mounted_on_the_base() {
        let (mut system, resources) = rover_machine();
        let choosing = Choosing {
            sources: sources(&["gps", "odo"]),
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source.as_deref(), Some("gps"));
        assert_eq!(placings[0].how, How::Mounted);
    }

    #[test]
    fn place_bases_should_pair_the_only_base_with_the_only_source() {
        let mut system = FrameSystem {
            frames: vec![frame("rover", "world")],
        };
        let resources = [resource(BASE, "rover"), resource(SLAM, "slam")];
        let choosing = Choosing {
            sources: sources(&["slam"]),
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source.as_deref(), Some("slam"));
        assert_eq!(placings[0].how, How::Only);
    }

    #[test]
    fn place_bases_should_place_nothing_when_nothing_says_which() {
        let mut system = FrameSystem {
            frames: vec![frame("rover", "world")],
        };
        let resources = [resource(BASE, "rover")];
        let choosing = Choosing {
            sources: sources(&["gps", "odo"]),
            ..Choosing::default()
        };

        let placings = place_bases(&mut system, &resources, &choosing);

        assert_eq!(placings[0].source, None);
        assert_eq!(placings[0].how, How::None);
    }

    #[test]
    fn place_bases_should_leave_out_parts_that_are_not_bases() {
        let (mut system, resources) = rover_machine();

        let placings = place_bases(&mut system, &resources, &Choosing::default());

        assert_eq!(placings.len(), 1);
        assert_eq!(system.frames[1].placed_by, None);
    }
}
