//! A machine's frame system: where each part sits and relative to what, what shape it
//! is, and which joints move it, as viam-server's `FrameSystemConfig` says.
//!
//! This is the scene's structure, not its motion. A part that moves (an arm, a gantry)
//! comes with its kinematic model, and [`Frame::inputs`] names the signals that hold
//! where its joints are, which this crate already reads into the engine. Where every
//! frame is at a moment is worked out from the two, so a recording of those signals
//! is a recording of the scene, and the scene can be shown at any moment the engine or
//! a recording holds.
//!
//! What viam-server sends is turned into one form here: millimetres, and every turn a
//! unit quaternion, whichever of viam's four ways of writing an orientation it came in.
//! The form is what [`FrameSystem`] serialises to, which is what the data link sends
//! and what a recording keeps.
//!
//! # What viam-server says, and where (see `docs/learnings.md`)
//!
//! - A frame's offset is the pose of its origin in its parent's frame, and its
//!   geometry is centred relative to its own origin.
//! - A model's link is placed relative to its parent link or joint, but the link's
//!   collision geometry is centred relative to where the link starts, its parent's
//!   end, not where it ends.
//! - A model hangs from its frame's origin, and the frame's children hang from the
//!   model's end.
//! - Visual meshes come as compressed glTF of hundreds of kilobytes; they are dropped
//!   here, and meshes are kept only as a kind with no shape.

use serde::{Deserialize, Serialize};

use crate::MachineError;
use crate::client::{Client, ResourceName};
use crate::proto::viam::common::v1 as common;
use crate::proto::viam::robot::v1 as robot;

/// The frame every other frame hangs from, in the end.
pub const WORLD: &str = "world";

/// A turn, as a unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rotation {
    /// The real part.
    pub w: f64,
    /// The imaginary parts.
    pub x: f64,
    /// See `x`.
    pub y: f64,
    /// See `x`.
    pub z: f64,
}

/// How close to straight up or down, as 1 − |o_z| of the unit direction, viam-server
/// measures an orientation vector's theta as if its longitude were zero: within about
/// 0.81°. The same as viam's own (`orientationVectorPoleRadius`).
const NEAR_THE_POLE: f64 = 1e-4;

impl Rotation {
    /// No turn at all.
    pub const NONE: Self = Self {
        w: 1.0,
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// The turn an orientation vector describes: the frame's z axis pointing along
    /// (`o_x`, `o_y`, `o_z`), then turned `theta` degrees about it. A vector of no length
    /// points straight up, as in viam.
    ///
    /// Read exactly as RDK 1.16 reads one (`OrientationVector.Quaternion`): a turn
    /// about z by the longitude, then about y by the latitude, then about z by theta.
    /// Within viam's pole radius theta is measured as if the longitude were zero, so
    /// the last turn is by theta less the longitude pointing up, or plus it pointing
    /// down, and the frame still leans the way (`o_x`, `o_y`) says.
    pub fn from_orientation_vector(o_x: f64, o_y: f64, o_z: f64, theta: f64) -> Self {
        let length = (o_x * o_x + o_y * o_y + o_z * o_z).sqrt();
        let (o_x, o_y, o_z) = if length == 0.0 {
            (0.0, 0.0, 1.0)
        } else {
            (o_x / length, o_y / length, o_z / length)
        };
        let lat = o_z.clamp(-1.0, 1.0).acos();
        let lon = o_y.atan2(o_x);
        // As RDK converts degrees, so the numbers round alike.
        let mut theta = theta * std::f64::consts::PI / 180.0;
        if 1.0 - o_z.abs() <= NEAR_THE_POLE {
            theta += if o_z > 0.0 { -lon } else { lon };
        }
        zyz(lon, lat, theta)
    }

    /// The turn of Euler angles in degrees: yaw about z, then pitch about y, then roll
    /// about x, as viam turns them.
    pub fn from_euler(roll: f64, pitch: f64, yaw: f64) -> Self {
        let (sr, cr) = (roll.to_radians() / 2.0).sin_cos();
        let (sp, cp) = (pitch.to_radians() / 2.0).sin_cos();
        let (sy, cy) = (yaw.to_radians() / 2.0).sin_cos();
        Self {
            w: cr * cp * cy + sr * sp * sy,
            x: sr * cp * cy - cr * sp * sy,
            y: cr * sp * cy + sr * cp * sy,
            z: cr * cp * sy - sr * sp * cy,
        }
    }

    /// A turn of `theta` degrees about the axis (`x`, `y`, `z`). An axis of no length
    /// turns nothing.
    pub fn from_axis_angle(x: f64, y: f64, z: f64, theta: f64) -> Self {
        let length = (x * x + y * y + z * z).sqrt();
        if length == 0.0 {
            return Self::NONE;
        }
        let (s, c) = (theta.to_radians() / 2.0).sin_cos();
        Self {
            w: c,
            x: s * x / length,
            y: s * y / length,
            z: s * z / length,
        }
    }

    /// The same quaternion scaled to unit length; one of no length is no turn.
    pub fn normalized(self) -> Self {
        let length = (self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z).sqrt();
        if length == 0.0 || !length.is_finite() {
            return Self::NONE;
        }
        Self {
            w: self.w / length,
            x: self.x / length,
            y: self.y / length,
            z: self.z / length,
        }
    }

    /// This turn followed by `next`, which turns about the axes this one left.
    pub(crate) fn then(self, next: Self) -> Self {
        let (a, b) = (self, next);
        Self {
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
        }
    }

    /// The orientation vector, `theta` in degrees, that viam-server reads back as this
    /// turn: where the turned z axis points, then the twist about it after the turn
    /// about z by the longitude and about y by the latitude. Within viam's pole radius
    /// viam-server measures the twist as if the longitude were zero and turns by it
    /// again (RDK 1.16, `OrientationVector.Quaternion`), so the twist carries it here.
    pub(crate) fn orientation_vector(self) -> (f64, f64, f64, f64) {
        let q = self.normalized();
        let [o_x, o_y, o_z] = q.rotate([0.0, 0.0, 1.0]);
        let lat = o_z.clamp(-1.0, 1.0).acos();
        let lon = if o_x == 0.0 && o_y == 0.0 {
            0.0
        } else {
            o_y.atan2(o_x)
        };
        let base = zyz(lon, lat, 0.0);
        let unturned = Self {
            w: base.w,
            x: -base.x,
            y: -base.y,
            z: -base.z,
        };
        let twist = unturned.then(q);
        let mut theta = 2.0 * twist.z.atan2(twist.w);
        if 1.0 - o_z.abs() <= NEAR_THE_POLE {
            theta += if o_z > 0.0 { lon } else { -lon };
        }
        let theta = theta.sin().atan2(theta.cos());
        (o_x, o_y, o_z, theta.to_degrees())
    }
}

/// Turns about z by `a`, then y by `b`, then z by `c`, in radians, written out as RDK
/// computes it (mathgl's `AnglesToQuat` in ZYZ order), so the numbers round alike.
fn zyz(a: f64, b: f64, c: f64) -> Rotation {
    let (s0, c0) = (a / 2.0).sin_cos();
    let (s1, c1) = (b / 2.0).sin_cos();
    let (s2, c2) = (c / 2.0).sin_cos();
    Rotation {
        w: c0 * c1 * c2 - s0 * c1 * s2,
        x: c0 * s1 * s2 - s0 * s1 * c2,
        y: c0 * s1 * c2 + s0 * s1 * s2,
        z: s0 * c1 * c2 + c0 * c1 * s2,
    }
}

/// Where something sits relative to a frame: how far along each axis, in millimetres,
/// and how it is turned.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Millimetres.
    pub x: f64,
    /// Millimetres.
    pub y: f64,
    /// Millimetres.
    pub z: f64,
    /// How it is turned.
    pub rotation: Rotation,
}

impl Placement {
    /// Where the frame itself is: nowhere along, not turned.
    pub const ORIGIN: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        rotation: Rotation::NONE,
    };

    pub(crate) fn of_pose(pose: Option<&common::Pose>) -> Self {
        pose.map_or(Self::ORIGIN, |p| Self {
            x: p.x,
            y: p.y,
            z: p.z,
            rotation: Rotation::from_orientation_vector(p.o_x, p.o_y, p.o_z, p.theta),
        })
    }

    fn of_link_pose(pose: Option<&common::LinkPose>) -> Self {
        use common::link_pose::Orientation;
        let Some(pose) = pose else {
            return Self::ORIGIN;
        };
        let translation = pose.translation.clone().unwrap_or_default();
        let rotation = match &pose.orientation {
            None => Rotation::NONE,
            Some(Orientation::Quaternion(q)) => Rotation {
                w: q.w,
                x: q.x,
                y: q.y,
                z: q.z,
            }
            .normalized(),
            Some(Orientation::OrientationVector(o)) => {
                Rotation::from_orientation_vector(o.o_x, o.o_y, o.o_z, o.theta)
            }
            Some(Orientation::EulerAngles(e)) => Rotation::from_euler(e.roll, e.pitch, e.yaw),
            Some(Orientation::AxisAngles(a)) => {
                Rotation::from_axis_angle(a.rx, a.ry, a.rz, a.theta)
            }
        };
        Self {
            x: translation.x,
            y: translation.y,
            z: translation.z,
            rotation,
        }
    }
}

/// A shape, centred on its geometry's placement, with its long axis along z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    /// A box, by its full size along each axis, in millimetres.
    Box {
        /// Millimetres.
        x: f64,
        /// Millimetres.
        y: f64,
        /// Millimetres.
        z: f64,
    },
    /// A ball.
    Sphere {
        /// Millimetres.
        radius: f64,
    },
    /// A cylinder with rounded ends, along z.
    Capsule {
        /// Millimetres.
        radius: f64,
        /// End to end, ends included, in millimetres.
        length: f64,
    },
    /// A mesh, whose shape is not kept.
    Mesh {
        /// What it was, such as `model/stl`.
        content_type: String,
    },
    /// A cloud of points, whose points are not kept.
    Points,
}

/// A shape placed relative to a frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Geometry {
    /// What the configuration calls it, or empty.
    pub label: String,
    /// Where its centre is, and how it is turned.
    pub center: Placement,
    /// Its shape and size.
    pub shape: Shape,
}

impl Geometry {
    pub(crate) fn of(geometry: &common::Geometry) -> Option<Self> {
        use common::geometry::GeometryType;
        let shape = match geometry.geometry_type.as_ref()? {
            GeometryType::Box(b) => {
                let dims = b.dims_mm.clone().unwrap_or_default();
                Shape::Box {
                    x: dims.x,
                    y: dims.y,
                    z: dims.z,
                }
            }
            GeometryType::Sphere(s) => Shape::Sphere {
                radius: s.radius_mm,
            },
            GeometryType::Capsule(c) => Shape::Capsule {
                radius: c.radius_mm,
                length: c.length_mm,
            },
            GeometryType::Mesh(m) => Shape::Mesh {
                content_type: m.content_type.clone(),
            },
            GeometryType::Pointcloud(_) => Shape::Points,
        };
        Some(Self {
            label: geometry.label.clone(),
            center: Placement::of_pose(geometry.center.as_ref()),
            shape,
        })
    }
}

/// How a joint moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    /// Turns about its axis, in degrees, within limits.
    Revolute,
    /// Slides along its axis, in millimetres.
    Prismatic,
    /// Turns about its axis with no limit.
    Continuous,
}

/// One joint of a model: it moves the link after it relative to the link before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    /// Its name in the model.
    pub id: String,
    /// The link it moves from.
    pub parent: String,
    /// How it moves.
    pub kind: JointKind,
    /// The axis it turns about or slides along, in its parent's frame.
    pub axis: [f64; 3],
    /// Its least position, in degrees or millimetres, if limited.
    pub min: Option<f64>,
    /// Its greatest position, if limited.
    pub max: Option<f64>,
}

/// One rigid link of a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    /// Its name in the model.
    pub id: String,
    /// The joint or link it hangs from, or [`WORLD`] for the model's first.
    pub parent: String,
    /// Where its end is relative to its start.
    pub placement: Placement,
    /// Its collision geometry, centred relative to its start.
    pub geometries: Vec<Geometry>,
}

/// How a part with joints is built: links and the joints between them, a tree whose
/// root hangs from the part's frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Its links.
    pub links: Vec<Link>,
    /// Its joints.
    pub joints: Vec<Joint>,
    /// The link or joint whose end is the model's end, where the frame's children hang,
    /// for a model that branches, such as a humanoid's body whose end is its torso.
    /// `None` for a model that does not say, whose end is its one leaf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl Model {
    fn of(model: &common::KinematicModel) -> Self {
        let links = model
            .links
            .iter()
            .map(|link| Link {
                id: link.id.clone(),
                parent: link.parent.clone(),
                placement: Placement::of_link_pose(link.pose.as_ref()),
                geometries: link.collision.iter().filter_map(Geometry::of).collect(),
            })
            .collect();
        let joints = model
            .joints
            .iter()
            .map(|joint| {
                let axis = joint.axis.clone().unwrap_or_default();
                let limits = joint.limits.clone().unwrap_or_default();
                Joint {
                    id: joint.id.clone(),
                    parent: joint.parent.clone(),
                    kind: match common::JointType::from_i32(joint.r#type) {
                        Some(common::JointType::Prismatic) => JointKind::Prismatic,
                        Some(common::JointType::Continuous) => JointKind::Continuous,
                        _ => JointKind::Revolute,
                    },
                    axis: [axis.x, axis.y, axis.z],
                    min: limits.min,
                    max: limits.max,
                }
            })
            .collect();
        Self {
            links,
            joints,
            output: model.output_frames.first().cloned(),
        }
    }
}

/// One part's frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// The part it belongs to, by its name in the configuration.
    pub name: String,
    /// The frame it hangs from: [`WORLD`] or another part's.
    pub parent: String,
    /// Where its origin is in its parent's frame.
    pub offset: Placement,
    /// Its shape, centred relative to its origin, if the configuration gives one.
    pub geometry: Option<Geometry>,
    /// How it is built, for a part with links and joints, such as an arm.
    pub model: Option<Model>,
    /// The engine signals that say where its joints are, in the model's order of
    /// joints from its root: `arm1/joint0`, `arm1/joint1`, …. Empty for a part whose
    /// joints this app does not read.
    pub inputs: Vec<String>,
    /// For a base that drives, the movement sensor or SLAM service whose signals
    /// `<source>/pose/x`, `…/y` and `…/theta` say where it has driven from where its
    /// frame puts it (see `rover`). `None` for a frame that stays put.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placed_by: Option<String>,
}

/// Every frame of a machine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameSystem {
    /// One per part that has a frame, by name.
    pub frames: Vec<Frame>,
}

impl FrameSystem {
    /// The frame system viam-server described, with the signals that move each part
    /// found from what kind of part it is among `resources`.
    pub(crate) fn of(configs: &[robot::FrameSystemConfig], resources: &[ResourceName]) -> Self {
        let mut frames: Vec<Frame> = configs
            .iter()
            .filter_map(|config| {
                let transform = config.frame.as_ref()?;
                let observed = transform.pose_in_observer_frame.as_ref();
                let parent = observed
                    .map(|p| p.reference_frame.clone())
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| WORLD.to_owned());
                let model = config.model.as_ref().map(Model::of);
                let joints = model.as_ref().map_or(0, |m| m.joints.len());
                let name = transform.reference_frame.clone();
                Some(Frame {
                    inputs: inputs_of(&name, resources, joints),
                    name,
                    parent,
                    offset: Placement::of_pose(observed.and_then(|p| p.pose.as_ref())),
                    geometry: transform.physical_object.as_ref().and_then(Geometry::of),
                    model,
                    placed_by: None,
                })
            })
            .collect();
        // viam-server lists them in a different order each time it starts.
        frames.sort_by(|a, b| a.name.cmp(&b.name));
        Self { frames }
    }
}

/// The signals that say where the `joints` joints of the part called `name` are: an
/// arm's joints and a gantry's axes, which this crate reads (see `watch`).
fn inputs_of(name: &str, resources: &[ResourceName], joints: usize) -> Vec<String> {
    let kind = resources
        .iter()
        .find(|r| r.name == name && r.api.contains(":component:"))
        .map(|r| r.api.rsplit(':').next().unwrap_or_default());
    let reading = match kind {
        Some("arm") => "joint",
        Some("gantry") => "axis",
        _ => return Vec::new(),
    };
    (0..joints)
        .map(|i| format!("{name}/{reading}{i}"))
        .collect()
}

/// What the connection knows of the machine's frame system, for showing to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramesSeen {
    /// How many parts have a frame.
    pub frames: usize,
    /// Changes whenever the frame system read from the machine differs from the one
    /// read before, on this connection or another, so a renderer knows to ask again.
    pub revision: u64,
    /// Each base with a frame, and what places it.
    pub bases: Vec<crate::rover::BasePlacing>,
    /// What can place a base: movement sensors that have said where they are, and SLAM
    /// services, by name.
    pub sources: Vec<String>,
}

/// A number that changes when the machine's parts may have changed in a way that
/// moves their frames: one is added or removed, or viam-server builds one again, which
/// it does when its configuration, frame included, changes. Read from what the
/// connection already knows, so working it out asks the machine nothing.
pub(crate) fn parts_key(status: &crate::Status) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for resource in &status.resources {
        (&resource.api, &resource.name).hash(&mut hasher);
    }
    if let Some(health) = &status.health {
        for part in &health.parts {
            (&part.name, part.since_ns).hash(&mut hasher);
        }
    }
    hasher.finish()
}

impl Client {
    /// The machine's frame system, with the signals that move each part found among
    /// `resources`.
    pub async fn frame_system(
        &self,
        resources: &[ResourceName],
    ) -> Result<FrameSystem, MachineError> {
        let reply: robot::FrameSystemConfigResponse = self
            .call(
                "/viam.robot.v1.RobotService/FrameSystemConfig",
                robot::FrameSystemConfigRequest {
                    supplemental_transforms: Vec::new(),
                },
            )
            .await?;
        Ok(FrameSystem::of(&reply.frame_system_configs, resources))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSE: f64 = 1e-12;

    fn assert_turns_alike(a: Rotation, b: Rotation) {
        // q and -q are the same turn.
        let dot = a.w * b.w + a.x * b.x + a.y * b.y + a.z * b.z;
        assert!((dot.abs() - 1.0).abs() < 1e-9, "{a:?} is not {b:?}");
    }

    /// Orientation vectors and back, theta in degrees, for turns away from the pole,
    /// on it and inside viam's pole radius.
    fn round_trip(o_x: f64, o_y: f64, o_z: f64, theta: f64) -> (f64, f64, f64, f64) {
        Rotation::from_orientation_vector(o_x, o_y, o_z, theta).orientation_vector()
    }

    fn assert_vector_alike(got: (f64, f64, f64, f64), want: (f64, f64, f64, f64)) {
        let length = (want.0 * want.0 + want.1 * want.1 + want.2 * want.2).sqrt();
        let unit = (want.0 / length, want.1 / length, want.2 / length);
        let off = [got.0 - unit.0, got.1 - unit.1, got.2 - unit.2];
        let turn = (got.3 - want.3 + 540.0).rem_euclid(360.0) - 180.0;
        assert!(
            off.iter().all(|d| d.abs() < 1e-9) && turn.abs() < 1e-7,
            "{got:?} is not {want:?}"
        );
    }

    #[test]
    fn orientation_vector_should_come_back_from_a_turn_it_made() {
        for want in [
            (0.3, -0.4, 0.5, 25.0),
            (1.0, 0.0, 0.0, -90.0),
            (0.0, -1.0, 0.0, 170.0),
            (-0.2, 0.1, -0.9, 45.0),
        ] {
            assert_vector_alike(round_trip(want.0, want.1, want.2, want.3), want);
        }
    }

    #[test]
    fn orientation_vector_should_come_back_on_the_poles() {
        assert_vector_alike(round_trip(0.0, 0.0, 1.0, 90.0), (0.0, 0.0, 1.0, 90.0));
        assert_vector_alike(round_trip(0.0, 0.0, -1.0, -30.0), (0.0, 0.0, -1.0, -30.0));
    }

    /// Orientation vectors at and around the poles, the turns RDK 1.16 reads them as and
    /// the vectors it writes those turns back as, computed by RDK itself
    /// (`modules/robot/ovfixture`).
    const RDK_VECTORS: &str =
        include_str!("../../../apps/desktop/src/lib/scene/fixtures/orientation-vectors.json");

    struct RdkCase {
        name: String,
        vector: (f64, f64, f64, f64),
        turn: Rotation,
        back: (f64, f64, f64, f64),
    }

    fn rdk_cases() -> Vec<RdkCase> {
        let cases: serde_json::Value = serde_json::from_str(RDK_VECTORS).unwrap();
        let vector = |v: &serde_json::Value| {
            let n = |k: &str| v[k].as_f64().unwrap();
            (n("x"), n("y"), n("z"), n("th"))
        };
        cases
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let q = &c["quaternion"];
                let n = |k: &str| q[k].as_f64().unwrap();
                RdkCase {
                    name: c["name"].as_str().unwrap().to_owned(),
                    vector: vector(&c["vector"]),
                    turn: Rotation {
                        w: n("w"),
                        x: n("x"),
                        y: n("y"),
                        z: n("z"),
                    },
                    back: vector(&c["back"]),
                }
            })
            .collect()
    }

    fn same_turn(a: Rotation, b: Rotation) -> bool {
        let sign = if a.w * b.w + a.x * b.x + a.y * b.y + a.z * b.z < 0.0 {
            -1.0
        } else {
            1.0
        };
        [
            a.w - sign * b.w,
            a.x - sign * b.x,
            a.y - sign * b.y,
            a.z - sign * b.z,
        ]
        .iter()
        .all(|d| d.abs() < 1e-12)
    }

    #[test]
    fn orientation_vector_should_turn_as_rdk_reads_it_at_and_around_the_poles() {
        let cases = rdk_cases();
        assert!(cases.len() > 200);
        for case in cases {
            let (x, y, z, th) = case.vector;
            let got = Rotation::from_orientation_vector(x, y, z, th);
            assert!(
                same_turn(got, case.turn),
                "{}: {got:?} is not RDK's {:?}",
                case.name,
                case.turn
            );
        }
    }

    #[test]
    fn orientation_vector_should_be_written_as_rdk_writes_it_at_and_around_the_poles() {
        for case in rdk_cases() {
            let got = case.turn.orientation_vector();
            let (want, got_dir) = (case.back, (got.0, got.1, got.2));
            let turn = (got.3 - want.3 + 540.0).rem_euclid(360.0) - 180.0;
            assert!(
                [got_dir.0 - want.0, got_dir.1 - want.1, got_dir.2 - want.2]
                    .iter()
                    .all(|d| d.abs() < 1e-12)
                    && turn.abs() < 1e-6,
                "{}: {got:?} is not RDK's {want:?}",
                case.name
            );
        }
    }

    #[test]
    fn orientation_vector_should_come_back_to_the_same_turn_at_and_around_the_poles() {
        for case in rdk_cases() {
            let (x, y, z, th) = case.turn.orientation_vector();
            let got = Rotation::from_orientation_vector(x, y, z, th);
            assert!(same_turn(got, case.turn), "{}: {got:?}", case.name);
        }
    }

    #[test]
    fn orientation_vector_should_be_no_turn_when_it_points_up() {
        assert_turns_alike(
            Rotation::from_orientation_vector(0.0, 0.0, 1.0, 0.0),
            Rotation::NONE,
        );
    }

    #[test]
    fn orientation_vector_should_turn_about_z_by_theta_when_it_points_up() {
        assert_turns_alike(
            Rotation::from_orientation_vector(0.0, 0.0, 1.0, 90.0),
            Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0),
        );
    }

    #[test]
    fn orientation_vector_should_point_the_z_axis_along_it() {
        // Pointing along x: z is turned a quarter about y.
        assert_turns_alike(
            Rotation::from_orientation_vector(1.0, 0.0, 0.0, 0.0),
            Rotation::from_axis_angle(0.0, 1.0, 0.0, 90.0),
        );
    }

    #[test]
    fn orientation_vector_should_point_down_by_a_half_turn_about_y() {
        assert_turns_alike(
            Rotation::from_orientation_vector(0.0, 0.0, -1.0, 0.0),
            Rotation::from_axis_angle(0.0, 1.0, 0.0, 180.0),
        );
    }

    #[test]
    fn orientation_vector_of_no_length_should_point_up() {
        assert_turns_alike(
            Rotation::from_orientation_vector(0.0, 0.0, 0.0, 30.0),
            Rotation::from_axis_angle(0.0, 0.0, 1.0, 30.0),
        );
    }

    #[test]
    fn euler_angles_should_turn_yaw_about_z() {
        assert_turns_alike(
            Rotation::from_euler(0.0, 0.0, 90.0),
            Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0),
        );
    }

    #[test]
    fn euler_angles_should_turn_roll_about_x() {
        assert_turns_alike(
            Rotation::from_euler(90.0, 0.0, 0.0),
            Rotation::from_axis_angle(1.0, 0.0, 0.0, 90.0),
        );
    }

    #[test]
    fn axis_angle_should_turn_nothing_about_an_axis_of_no_length() {
        assert_eq!(
            Rotation::from_axis_angle(0.0, 0.0, 0.0, 90.0),
            Rotation::NONE
        );
    }

    #[test]
    fn normalized_should_scale_to_unit_length() {
        let q = Rotation {
            w: 2.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        }
        .normalized();
        assert!((q.w - 1.0).abs() < CLOSE);
    }

    fn pose(x: f64, y: f64, z: f64) -> common::Pose {
        common::Pose {
            x,
            y,
            z,
            o_z: 1.0,
            ..Default::default()
        }
    }

    fn config(
        name: &str,
        parent: &str,
        geometry: Option<common::Geometry>,
    ) -> robot::FrameSystemConfig {
        robot::FrameSystemConfig {
            frame: Some(common::Transform {
                reference_frame: name.to_owned(),
                pose_in_observer_frame: Some(common::PoseInFrame {
                    reference_frame: parent.to_owned(),
                    pose: Some(pose(500.0, -300.0, 800.0)),
                    goal_cloud: None,
                }),
                physical_object: geometry,
                uuid: Vec::new(),
                metadata: None,
            }),
            ..Default::default()
        }
    }

    fn arm_model(joints: usize) -> common::KinematicModel {
        common::KinematicModel {
            joints: (0..joints)
                .map(|i| common::KinematicJoint {
                    id: format!("j{i}"),
                    parent: "base".to_owned(),
                    r#type: common::JointType::Revolute as i32,
                    axis: Some(common::Vector3 {
                        x: 0.0,
                        y: 0.0,
                        z: 1.0,
                    }),
                    ..Default::default()
                })
                .collect(),
            links: vec![common::KinematicLink {
                id: "base".to_owned(),
                parent: WORLD.to_owned(),
                pose: Some(common::LinkPose {
                    translation: Some(common::Vector3 {
                        x: 0.0,
                        y: 0.0,
                        z: 162.5,
                    }),
                    orientation: Some(common::link_pose::Orientation::EulerAngles(
                        common::EulerAngles {
                            roll: 0.0,
                            pitch: 0.0,
                            yaw: 90.0,
                        },
                    )),
                }),
                collision: vec![common::Geometry {
                    center: Some(pose(0.0, 0.0, 130.0)),
                    label: "base_link".to_owned(),
                    geometry_type: Some(common::geometry::GeometryType::Capsule(common::Capsule {
                        radius_mm: 60.0,
                        length_mm: 260.0,
                    })),
                }],
                visual: vec![common::Geometry {
                    center: None,
                    label: "base_link".to_owned(),
                    geometry_type: Some(common::geometry::GeometryType::Mesh(common::Mesh {
                        content_type: "model/gltf-binary".to_owned(),
                        mesh: vec![0; 1000],
                        original_file_source_path_diagnostic: None,
                    })),
                }],
            }],
            ..Default::default()
        }
    }

    fn resource(api: &str, name: &str) -> ResourceName {
        ResourceName {
            api: api.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn frame_system_should_keep_each_frames_parent_and_offset() {
        let system = FrameSystem::of(&[config("cam1", "table", None)], &[]);

        let frame = &system.frames[0];
        assert_eq!(frame.name, "cam1");
        assert_eq!(frame.parent, "table");
        assert_eq!(
            (frame.offset.x, frame.offset.y, frame.offset.z),
            (500.0, -300.0, 800.0)
        );
    }

    #[test]
    fn frame_system_should_list_frames_by_name() {
        let system = FrameSystem::of(
            &[config("table", WORLD, None), config("cam1", WORLD, None)],
            &[],
        );

        let names: Vec<&str> = system.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["cam1", "table"]);
    }

    #[test]
    fn frame_system_should_hang_a_frame_with_no_parent_from_the_world() {
        let system = FrameSystem::of(&[config("cam1", "", None)], &[]);

        assert_eq!(system.frames[0].parent, WORLD);
    }

    #[test]
    fn frame_system_should_keep_a_frames_box() {
        let geometry = common::Geometry {
            center: None,
            label: "table top".to_owned(),
            geometry_type: Some(common::geometry::GeometryType::Box(
                common::RectangularPrism {
                    dims_mm: Some(common::Vector3 {
                        x: 800.0,
                        y: 600.0,
                        z: 40.0,
                    }),
                },
            )),
        };
        let system = FrameSystem::of(&[config("table", WORLD, Some(geometry))], &[]);

        let kept = system.frames[0].geometry.as_ref().expect("a geometry");
        assert_eq!(kept.label, "table top");
        assert_eq!(
            kept.shape,
            Shape::Box {
                x: 800.0,
                y: 600.0,
                z: 40.0
            }
        );
        assert_eq!(kept.center, Placement::ORIGIN);
    }

    #[test]
    fn frame_system_should_keep_a_models_collision_geometry_and_not_its_meshes() {
        let mut arm = config("arm1", WORLD, None);
        arm.model = Some(arm_model(0));

        let system = FrameSystem::of(&[arm], &[]);

        let link = &system.frames[0].model.as_ref().expect("a model").links[0];
        assert_eq!(link.geometries.len(), 1);
        assert_eq!(
            link.geometries[0].shape,
            Shape::Capsule {
                radius: 60.0,
                length: 260.0
            }
        );
        assert_eq!(link.geometries[0].center.z, 130.0);
    }

    #[test]
    fn frame_system_should_turn_a_links_euler_angles_into_a_quaternion() {
        let mut arm = config("arm1", WORLD, None);
        arm.model = Some(arm_model(0));

        let system = FrameSystem::of(&[arm], &[]);

        let link = &system.frames[0].model.as_ref().expect("a model").links[0];
        assert_turns_alike(
            link.placement.rotation,
            Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0),
        );
        assert_eq!(link.placement.z, 162.5);
    }

    #[test]
    fn frame_system_should_name_an_arms_joint_signals_as_its_inputs() {
        let mut arm = config("arm1", WORLD, None);
        arm.model = Some(arm_model(2));

        let system = FrameSystem::of(&[arm], &[resource("rdk:component:arm", "arm1")]);

        assert_eq!(system.frames[0].inputs, ["arm1/joint0", "arm1/joint1"]);
    }

    #[test]
    fn frame_system_should_name_a_gantrys_axis_signals_as_its_inputs() {
        let mut gantry = config("gantry1", WORLD, None);
        gantry.model = Some(arm_model(1));

        let system = FrameSystem::of(&[gantry], &[resource("rdk:component:gantry", "gantry1")]);

        assert_eq!(system.frames[0].inputs, ["gantry1/axis0"]);
    }

    #[test]
    fn frame_system_should_give_no_inputs_to_a_part_this_app_does_not_read_joints_of() {
        let mut gripper = config("gripper1", WORLD, None);
        gripper.model = Some(arm_model(1));

        let system = FrameSystem::of(&[gripper], &[resource("rdk:component:gripper", "gripper1")]);

        assert!(system.frames[0].inputs.is_empty());
    }

    fn status_with(resources: &[(&str, &str)], since: Option<i64>) -> crate::Status {
        let mut status = crate::Status {
            resources: resources
                .iter()
                .map(|(api, name)| crate::Resource {
                    api: (*api).to_owned(),
                    name: (*name).to_owned(),
                    plotted: true,
                    problem: None,
                    model: None,
                })
                .collect(),
            ..crate::Connector::new(
                std::sync::Arc::new(disrupt_engine::Engine::new(1)),
                std::time::Duration::from_secs(1),
            )
            .status()
        };
        status.health = since.map(|since_ns| crate::Health {
            starting: false,
            parts: vec![crate::PartHealth {
                name: resource("rdk:component:arm", "arm1"),
                state: crate::PartState::Ready,
                error: None,
                since_ns: Some(since_ns),
            }],
            modules: Vec::new(),
        });
        status
    }

    #[test]
    fn parts_key_should_change_when_a_part_is_added() {
        let before = status_with(&[("rdk:component:arm", "arm1")], None);
        let after = status_with(
            &[
                ("rdk:component:arm", "arm1"),
                ("rdk:component:camera", "cam1"),
            ],
            None,
        );

        assert_ne!(parts_key(&before), parts_key(&after));
    }

    #[test]
    fn parts_key_should_change_when_viam_server_builds_a_part_again() {
        let before = status_with(&[("rdk:component:arm", "arm1")], Some(100));
        let after = status_with(&[("rdk:component:arm", "arm1")], Some(200));

        assert_ne!(parts_key(&before), parts_key(&after));
    }

    #[test]
    fn parts_key_should_stay_while_nothing_changes() {
        let status = status_with(&[("rdk:component:arm", "arm1")], Some(100));

        assert_eq!(parts_key(&status), parts_key(&status.clone()));
    }

    #[test]
    fn frame_system_should_serialise_shapes_by_their_kind() {
        let json = serde_json::to_value(Shape::Sphere { radius: 50.0 }).expect("serialises");

        assert_eq!(
            json,
            serde_json::json!({ "kind": "sphere", "radius": 50.0 })
        );
    }
}
