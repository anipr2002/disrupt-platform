//! Where every part of a machine and every shape on it is, for given joint positions:
//! the arithmetic behind checking a plan before it runs.
//!
//! The rules are the Scene's (`apps/desktop/src/lib/scene/frame-system.ts`), so what
//! the app says about a plan and what it draws agree, and both are checked against
//! viam-server's own answers. A frame hangs from its parent's end. A part with a model
//! hangs the model from its own origin, and its children from the model's end. A
//! link's geometry is centred relative to where the link starts, its parent's end.
//!
//! Joint positions are in the units an arm's API uses: degrees for a joint that turns,
//! millimetres for one that slides.

use std::collections::{HashMap, HashSet};

use crate::frames::{FrameSystem, Joint, JointKind, Model, Placement, Rotation, Shape, WORLD};

impl Rotation {
    /// `v` turned by this.
    pub(crate) fn rotate(self, v: [f64; 3]) -> [f64; 3] {
        // v + 2w(u × v) + 2u × (u × v), with u the quaternion's vector part.
        let [vx, vy, vz] = v;
        let tx = 2.0 * (self.y * vz - self.z * vy);
        let ty = 2.0 * (self.z * vx - self.x * vz);
        let tz = 2.0 * (self.x * vy - self.y * vx);
        [
            vx + self.w * tx + (self.y * tz - self.z * ty),
            vy + self.w * ty + (self.z * tx - self.x * tz),
            vz + self.w * tz + (self.x * ty - self.y * tx),
        ]
    }
}

impl Placement {
    /// Where `inner`, placed relative to the frame this describes, is relative to the
    /// frame this is placed in.
    pub(crate) fn then(self, inner: Self) -> Self {
        let [x, y, z] = self.rotation.rotate([inner.x, inner.y, inner.z]);
        Self {
            x: self.x + x,
            y: self.y + y,
            z: self.z + z,
            rotation: self.rotation.then(inner.rotation),
        }
    }

    /// Where its origin is, as a vector.
    pub(crate) fn point(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }

    /// A move of `millimetres` along `axis`, with no turn; nothing for an axis of no
    /// length.
    fn along(axis: [f64; 3], millimetres: f64) -> Self {
        let length = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        if length == 0.0 {
            return Self::ORIGIN;
        }
        let k = millimetres / length;
        Self {
            x: axis[0] * k,
            y: axis[1] * k,
            z: axis[2] * k,
            rotation: Rotation::NONE,
        }
    }
}

/// One of a model's parts: a link or a joint.
enum Part<'a> {
    Link(&'a crate::frames::Link),
    Joint(&'a Joint),
}

impl<'a> Part<'a> {
    fn id(&self) -> &'a str {
        match self {
            Self::Link(link) => &link.id,
            Self::Joint(joint) => &joint.id,
        }
    }

    fn parent(&self) -> &'a str {
        match self {
            Self::Link(link) => &link.parent,
            Self::Joint(joint) => &joint.parent,
        }
    }
}

/// A model's parts by what they hang from, links before joints, as the Scene walks
/// them. A part that hangs from nothing in the model hangs from its base.
fn children(model: &Model) -> HashMap<&str, Vec<Part<'_>>> {
    let parts: Vec<Part<'_>> = model
        .links
        .iter()
        .map(Part::Link)
        .chain(model.joints.iter().map(Part::Joint))
        .collect();
    let ids: HashSet<&str> = parts.iter().map(Part::id).collect();
    let mut children: HashMap<&str, Vec<Part<'_>>> = HashMap::new();
    for part in parts {
        let parent = if ids.contains(part.parent()) {
            part.parent()
        } else {
            WORLD
        };
        children.entry(parent).or_default().push(part);
    }
    children
}

/// The joints of `model` in the order their positions come, from its root outwards:
/// the order an arm reports its joints in and the motion service plans them in.
pub(crate) fn joint_order(model: &Model) -> Vec<&Joint> {
    walk(model, &[]).order
}

/// The unit a joint's position is in, as an arm's API gives it.
pub(crate) fn unit_of(joint: &Joint) -> &'static str {
    match joint.kind {
        JointKind::Prismatic => "mm",
        JointKind::Revolute | JointKind::Continuous => "deg",
    }
}

/// Where each link of a model starts, relative to the model's base, and where it ends.
struct ModelPose {
    /// Each link's start, by id, and whether a joint lies between it and the base, so
    /// that it moves when the joints do.
    starts: HashMap<String, (Placement, bool)>,
    end: Placement,
}

/// Places a model's links for the joint positions `values`, from its root outwards. A
/// joint with no value is placed at zero.
fn pose_model(model: &Model, values: &[f64]) -> ModelPose {
    let walked = walk(model, values);
    ModelPose {
        starts: walked.starts,
        end: walked.end,
    }
}

/// What walking a model from its base gives.
struct Walked<'a> {
    starts: HashMap<String, (Placement, bool)>,
    end: Placement,
    /// Its joints, in the order they took their values.
    order: Vec<&'a Joint>,
}

/// Walks `model` depth first in the order its parts are listed, as the Scene does,
/// giving each joint the next of `values`.
fn walk<'a>(model: &'a Model, values: &[f64]) -> Walked<'a> {
    let children = children(model);
    let mut walked = Walked {
        starts: HashMap::new(),
        end: Placement::ORIGIN,
        order: Vec::new(),
    };
    visit(
        &children,
        WORLD,
        Placement::ORIGIN,
        false,
        values,
        &mut walked,
    );
    walked
}

fn visit<'a>(
    children: &HashMap<&str, Vec<Part<'a>>>,
    parent: &str,
    at: Placement,
    moved: bool,
    values: &[f64],
    walked: &mut Walked<'a>,
) {
    let Some(parts) = children.get(parent) else {
        walked.end = at;
        return;
    };
    for part in parts {
        match part {
            Part::Link(link) => {
                walked.starts.insert(link.id.clone(), (at, moved));
                visit(
                    children,
                    &link.id,
                    at.then(link.placement),
                    moved,
                    values,
                    walked,
                );
            }
            Part::Joint(joint) => {
                let value = values.get(walked.order.len()).copied().unwrap_or(0.0);
                walked.order.push(joint);
                visit(
                    children,
                    &joint.id,
                    at.then(joint_move(joint, value)),
                    true,
                    values,
                    walked,
                );
            }
        }
    }
}

fn joint_move(joint: &Joint, value: f64) -> Placement {
    match joint.kind {
        JointKind::Prismatic => Placement::along(joint.axis, value),
        JointKind::Revolute | JointKind::Continuous => Placement {
            rotation: Rotation::from_axis_angle(joint.axis[0], joint.axis[1], joint.axis[2], value),
            ..Placement::ORIGIN
        },
    }
}

/// One shape where it is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlacedShape {
    /// The frame it belongs to.
    pub frame: String,
    /// The link of the frame's model it belongs to, or `None` for the frame's own shape.
    pub link: Option<String>,
    /// Whether a joint of its frame's own model lies between it and the frame's
    /// origin, so it moves when that frame's joints do.
    pub after_joint: bool,
    pub shape: Shape,
    /// Where its centre is in the world.
    pub world: Placement,
}

/// Every frame and shape of a machine, placed.
#[derive(Debug, Default)]
pub(crate) struct Placed {
    /// Each frame's origin in the world, after its joints, by name.
    pub frames: HashMap<String, Placement>,
    pub shapes: Vec<PlacedShape>,
}

impl Placed {
    /// Where `frame` is in the world, if it is placed.
    pub(crate) fn frame(&self, frame: &str) -> Option<Placement> {
        if frame == WORLD {
            return Some(Placement::ORIGIN);
        }
        self.frames.get(frame).copied()
    }
}

/// Where every frame and shape of `system` is, with each part's joint positions read by
/// `inputs`, in the order of its joints from the root; a part with none is placed at
/// zero. A frame whose parent cannot be found is left out.
pub(crate) fn place(system: &FrameSystem, inputs: &dyn Fn(&str) -> Vec<f64>) -> Placed {
    let by_name: HashMap<&str, &crate::frames::Frame> = system
        .frames
        .iter()
        .map(|frame| (frame.name.as_str(), frame))
        .collect();
    let mut placed = Placed::default();
    let mut visiting = HashSet::new();
    for frame in &system.frames {
        place_one(&frame.name, &by_name, inputs, &mut placed, &mut visiting);
    }
    placed
}

fn place_one(
    name: &str,
    by_name: &HashMap<&str, &crate::frames::Frame>,
    inputs: &dyn Fn(&str) -> Vec<f64>,
    placed: &mut Placed,
    visiting: &mut HashSet<String>,
) -> Option<Placement> {
    if let Some(known) = placed.frames.get(name) {
        return Some(*known);
    }
    let frame = by_name.get(name)?;
    if !visiting.insert(name.to_owned()) {
        return None;
    }
    let parent = if frame.parent == WORLD {
        Some(Placement::ORIGIN)
    } else {
        place_one(&frame.parent, by_name, inputs, placed, visiting)
    };
    visiting.remove(name);
    let origin = parent?.then(frame.offset);

    let pose = frame
        .model
        .as_ref()
        .map(|model| pose_model(model, &inputs(name)));
    let world = pose.as_ref().map_or(origin, |pose| origin.then(pose.end));
    placed.frames.insert(name.to_owned(), world);

    let model_shapes = frame
        .model
        .as_ref()
        .is_some_and(|m| m.links.iter().any(|link| !link.geometries.is_empty()));
    match (&frame.model, &pose) {
        (Some(model), Some(pose)) if model_shapes => {
            for link in &model.links {
                let (start, moved) = pose
                    .starts
                    .get(&link.id)
                    .copied()
                    .unwrap_or((Placement::ORIGIN, false));
                let start = origin.then(start);
                for geometry in &link.geometries {
                    placed.shapes.push(PlacedShape {
                        frame: name.to_owned(),
                        link: Some(link.id.clone()),
                        after_joint: moved,
                        shape: geometry.shape.clone(),
                        world: start.then(geometry.center),
                    });
                }
            }
        }
        _ => {
            if let Some(geometry) = &frame.geometry {
                placed.shapes.push(PlacedShape {
                    frame: name.to_owned(),
                    link: None,
                    after_joint: pose.is_some(),
                    shape: geometry.shape.clone(),
                    world: world.then(geometry.center),
                });
            }
        }
    }
    Some(world)
}

/// Whether the frame `name` hangs below `ancestor`, however far down.
pub(crate) fn hangs_below(system: &FrameSystem, name: &str, ancestor: &str) -> bool {
    let mut current = name;
    // A frame system has no loops, but one sent wrongly must not hang this.
    for _ in 0..=system.frames.len() {
        let Some(frame) = system.frames.iter().find(|f| f.name == current) else {
            return false;
        };
        if frame.parent == ancestor {
            return true;
        }
        if frame.parent == WORLD {
            return false;
        }
        current = &frame.parent;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::{Frame, Geometry, Link};

    const CLOSE: f64 = 1e-9;

    fn near(a: [f64; 3], b: [f64; 3], within: f64) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < within)
    }

    fn turns_alike(a: Rotation, b: Rotation) -> bool {
        let dot = a.w * b.w + a.x * b.x + a.y * b.y + a.z * b.z;
        (dot.abs() - 1.0).abs() < 1e-9
    }

    fn at(x: f64, y: f64, z: f64) -> Placement {
        Placement {
            x,
            y,
            z,
            rotation: Rotation::NONE,
        }
    }

    #[test]
    fn then_should_turn_the_inner_offset_by_the_outer_turn() {
        let outer = Placement {
            rotation: Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0),
            ..at(10.0, 0.0, 0.0)
        };

        let placed = outer.then(at(5.0, 0.0, 0.0));

        assert!(near(placed.point(), [10.0, 5.0, 0.0], CLOSE));
    }

    #[test]
    fn then_should_add_the_turns() {
        let quarter = Rotation::from_axis_angle(0.0, 0.0, 1.0, 90.0);
        let turned = Placement {
            rotation: quarter,
            ..Placement::ORIGIN
        };

        let placed = turned.then(turned);

        assert!(turns_alike(
            placed.rotation,
            Rotation::from_axis_angle(0.0, 0.0, 1.0, 180.0)
        ));
    }

    fn link(id: &str, parent: &str, length: f64) -> Link {
        Link {
            id: id.to_owned(),
            parent: parent.to_owned(),
            placement: at(length, 0.0, 0.0),
            geometries: vec![Geometry {
                label: id.to_owned(),
                center: at(length / 2.0, 0.0, 0.0),
                shape: Shape::Sphere { radius: 10.0 },
            }],
        }
    }

    fn joint(id: &str, parent: &str, kind: JointKind) -> Joint {
        Joint {
            id: id.to_owned(),
            parent: parent.to_owned(),
            kind,
            axis: [0.0, 0.0, 1.0],
            min: None,
            max: None,
        }
    }

    /// Two links of 100 mm, each after a joint about z, along x.
    fn two_links() -> Model {
        Model {
            links: vec![
                link("base", WORLD, 0.0),
                link("upper", "j0", 100.0),
                link("fore", "j1", 100.0),
            ],
            joints: vec![
                joint("j0", "base", JointKind::Revolute),
                joint("j1", "upper", JointKind::Revolute),
            ],
        }
    }

    #[test]
    fn pose_model_should_turn_everything_after_a_joint() {
        let pose = pose_model(&two_links(), &[90.0, 0.0]);

        assert!(near(pose.end.point(), [0.0, 200.0, 0.0], CLOSE));
    }

    #[test]
    fn pose_model_should_turn_each_joint_by_its_own_value() {
        let pose = pose_model(&two_links(), &[0.0, 90.0]);

        assert!(near(pose.end.point(), [100.0, 100.0, 0.0], CLOSE));
    }

    #[test]
    fn pose_model_should_say_which_links_come_after_a_joint() {
        let pose = pose_model(&two_links(), &[0.0, 0.0]);

        assert!(!pose.starts["base"].1);
        assert!(pose.starts["upper"].1);
    }

    #[test]
    fn pose_model_should_slide_a_prismatic_joint_along_its_axis() {
        let model = Model {
            links: vec![link("carriage", "j0", 0.0)],
            joints: vec![joint("j0", WORLD, JointKind::Prismatic)],
        };

        let pose = pose_model(&model, &[250.0]);

        assert!(near(pose.end.point(), [0.0, 0.0, 250.0], CLOSE));
    }

    #[test]
    fn joint_order_should_go_from_the_root_outwards() {
        let mut model = two_links();
        model.joints.reverse();

        let order: Vec<&str> = joint_order(&model).iter().map(|j| j.id.as_str()).collect();

        assert_eq!(order, ["j0", "j1"]);
    }

    fn frame(name: &str, parent: &str, offset: Placement) -> Frame {
        Frame {
            name: name.to_owned(),
            parent: parent.to_owned(),
            offset,
            geometry: None,
            model: None,
            inputs: Vec::new(),
            placed_by: None,
        }
    }

    #[test]
    fn place_should_hang_a_frame_from_its_parents_end() {
        let mut arm = frame("arm", WORLD, at(0.0, 0.0, 50.0));
        arm.model = Some(two_links());
        let tool = frame("tool", "arm", at(0.0, 0.0, 10.0));
        let system = FrameSystem {
            frames: vec![tool, arm],
        };

        let placed = place(&system, &|name| {
            if name == "arm" {
                vec![90.0, 0.0]
            } else {
                Vec::new()
            }
        });

        assert!(near(
            placed.frames["tool"].point(),
            [0.0, 200.0, 60.0],
            CLOSE
        ));
    }

    #[test]
    fn place_should_count_a_frames_own_shape_on_a_model_as_moving() {
        let mut gripper = frame("gripper", WORLD, Placement::ORIGIN);
        gripper.model = Some(Model {
            links: Vec::new(),
            joints: Vec::new(),
        });
        gripper.geometry = Some(Geometry {
            label: String::new(),
            center: Placement::ORIGIN,
            shape: Shape::Sphere { radius: 1.0 },
        });
        let system = FrameSystem {
            frames: vec![gripper],
        };

        let placed = place(&system, &|_| Vec::new());

        assert_eq!(placed.shapes.len(), 1);
    }

    #[test]
    fn place_should_leave_out_a_frame_whose_parent_is_missing() {
        let system = FrameSystem {
            frames: vec![frame("cam", "stand", Placement::ORIGIN)],
        };

        let placed = place(&system, &|_| Vec::new());

        assert!(placed.frames.is_empty());
    }

    #[test]
    fn hangs_below_should_follow_parents_up() {
        let system = FrameSystem {
            frames: vec![
                frame("arm", WORLD, Placement::ORIGIN),
                frame("gripper", "arm", Placement::ORIGIN),
                frame("finger", "gripper", Placement::ORIGIN),
                frame("table", WORLD, Placement::ORIGIN),
            ],
        };

        assert!(hangs_below(&system, "finger", "arm"));
        assert!(!hangs_below(&system, "table", "arm"));
        assert!(!hangs_below(&system, "arm", "arm"));
    }

    /// The scene machine's frame system, and viam-server's own answers for where each
    /// frame is (`apps/desktop/e2e/fixtures/capture-scene-poses.py`), shared with the
    /// Scene's own tests.
    const SCENE: &str =
        include_str!("../../../apps/desktop/src/lib/scene/fixtures/scene-machine.frames.json");
    const VIAM: &str =
        include_str!("../../../apps/desktop/src/lib/scene/fixtures/scene-machine.poses.json");

    #[test]
    fn place_should_put_every_frame_where_viam_server_says_it_is() {
        let system: FrameSystem = serde_json::from_str(SCENE).unwrap();
        let viam: serde_json::Value = serde_json::from_str(VIAM).unwrap();
        let number = |pose: &serde_json::Value, key: &str| pose[key].as_f64().unwrap_or(0.0);

        for case in viam["cases"].as_array().unwrap() {
            let joints: Vec<f64> = case["joints"]
                .as_array()
                .unwrap()
                .iter()
                .map(|j| j.as_f64().unwrap())
                .collect();
            let placed = place(&system, &|name| {
                if name == "arm1" {
                    joints.clone()
                } else {
                    Vec::new()
                }
            });
            for name in ["table", "arm1", "gripper1", "cam1", "ball"] {
                let pose = &case["poses"][name];
                let world = placed.frames[name];
                let expected = [number(pose, "x"), number(pose, "y"), number(pose, "z")];
                assert!(
                    near(world.point(), expected, 1e-3),
                    "{name} at {joints:?}: {:?} is not {expected:?}",
                    world.point()
                );
                let turn = Rotation::from_orientation_vector(
                    number(pose, "oX"),
                    number(pose, "oY"),
                    number(pose, "oZ"),
                    number(pose, "theta"),
                );
                assert!(
                    turns_alike(world.rotation, turn),
                    "{name} is turned otherwise"
                );
            }
        }
    }
}
