//! A robot as its URDF describes it, once read: links, joints, what each link looks like,
//! and where each element was written, for messages that point at the line.

use disrupt_transforms::Transform;

use crate::error::Warning;

/// Where in the URDF's text something was written: lines and columns from one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// The line, from one.
    pub line: u32,
    /// The column, from one, in characters.
    pub column: u32,
}

impl std::fmt::Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}", self.line, self.column)
    }
}

/// A robot read from its URDF.
#[derive(Debug, Clone, PartialEq)]
pub struct Robot {
    /// The `<robot>`'s name.
    pub name: String,
    /// Every link, in the order written.
    pub links: Vec<Link>,
    /// Every joint, in the order written.
    pub joints: Vec<Joint>,
    /// The materials named at the top of the robot, in the order written.
    pub materials: Vec<Material>,
    /// The links no joint has as its child, in the order written: one, unless the URDF
    /// describes several robots, which urdfdom refuses and Foxglove draws.
    pub roots: Vec<usize>,
    /// What urdfdom would refuse or warn of but the robot can still be drawn without.
    pub warnings: Vec<Warning>,
}

impl Robot {
    /// The link with this name.
    pub fn link(&self, name: &str) -> Option<usize> {
        self.links.iter().position(|l| l.name == name)
    }

    /// The joint with this name.
    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// The first root link, the top of the robot's tree.
    pub fn root(&self) -> Option<&Link> {
        self.roots.first().and_then(|&i| self.links.get(i))
    }
}

/// A rigid part of the robot, and a frame of the same name.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// Its name, which is its frame's name.
    pub name: String,
    /// How it is drawn: any number of shapes, each placed in the link's frame.
    pub visuals: Vec<Visual>,
    /// The shapes collisions are checked against, drawn when it has no visuals.
    pub collisions: Vec<Collision>,
    /// Its mass and inertia, if given.
    pub inertial: Option<Inertial>,
    /// Where it was written.
    pub span: Span,
}

/// One shape a link is drawn with.
#[derive(Debug, Clone, PartialEq)]
pub struct Visual {
    /// Its name, if given.
    pub name: Option<String>,
    /// Where the shape is in the link's frame.
    pub origin: Transform,
    /// The shape.
    pub geometry: Geometry,
    /// Its colour and texture, the inline ones taking precedence over the robot's material
    /// of the same name, as Foxglove takes them.
    pub material: Option<Material>,
    /// Where it was written.
    pub span: Span,
}

/// One shape collisions are checked against.
#[derive(Debug, Clone, PartialEq)]
pub struct Collision {
    /// Its name, if given.
    pub name: Option<String>,
    /// Where the shape is in the link's frame.
    pub origin: Transform,
    /// The shape.
    pub geometry: Geometry,
    /// Where it was written.
    pub span: Span,
}

/// A shape, in metres, centred on its origin.
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// A box of these sides along x, y and z.
    Box {
        /// Its sides.
        size: [f64; 3],
    },
    /// A cylinder along z.
    Cylinder {
        /// Its radius.
        radius: f64,
        /// Its length along z.
        length: f64,
    },
    /// A sphere.
    Sphere {
        /// Its radius.
        radius: f64,
    },
    /// A mesh from a file, scaled along each axis.
    Mesh {
        /// The file, as written: `package://`, `file://`, `http(s)://` or relative to the
        /// URDF. [`resolve`](crate::resolve) says how to fetch it.
        filename: String,
        /// Its scale along x, y and z; one if not given.
        scale: [f64; 3],
    },
}

/// A colour, a texture, or both.
#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    /// Its name; empty for one written inline without a name.
    pub name: String,
    /// Red, green, blue and alpha, each from zero to one.
    pub color: Option<[f64; 4]>,
    /// The texture's file, as written.
    pub texture: Option<String>,
}

/// A link's mass and inertia.
#[derive(Debug, Clone, PartialEq)]
pub struct Inertial {
    /// Where its centre of mass and principal axes are in the link's frame.
    pub origin: Transform,
    /// Its mass, in kilograms.
    pub mass: f64,
    /// Its inertia about the origin: `ixx`, `ixy`, `ixz`, `iyy`, `iyz`, `izz`.
    pub inertia: [f64; 6],
}

/// How a joint lets its child link move against its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointKind {
    /// Turns about its axis, between limits.
    Revolute,
    /// Turns about its axis, without limits.
    Continuous,
    /// Slides along its axis, between limits.
    Prismatic,
    /// Does not move.
    Fixed,
    /// Moves freely in all six directions; robot_state_publisher gives it no transform.
    Floating,
    /// Moves in the plane normal to its axis; robot_state_publisher, through KDL, holds it
    /// still at its origin.
    Planar,
}

impl JointKind {
    /// The name URDF writes it by.
    pub fn name(self) -> &'static str {
        match self {
            JointKind::Revolute => "revolute",
            JointKind::Continuous => "continuous",
            JointKind::Prismatic => "prismatic",
            JointKind::Fixed => "fixed",
            JointKind::Floating => "floating",
            JointKind::Planar => "planar",
        }
    }

    /// Whether a joint position moves it, by robot_state_publisher's rule: revolute,
    /// continuous and prismatic.
    pub fn moves(self) -> bool {
        matches!(
            self,
            JointKind::Revolute | JointKind::Continuous | JointKind::Prismatic
        )
    }
}

/// How far, and how hard and fast, a joint may move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    /// The lowest position, in radians or metres; zero if not given.
    pub lower: f64,
    /// The highest position; zero if not given.
    pub upper: f64,
    /// The most effort, in newton metres or newtons.
    pub effort: f64,
    /// The fastest speed, in radians or metres a second.
    pub velocity: f64,
}

/// A joint that follows another: its position is `multiplier` times the other's, plus
/// `offset`.
#[derive(Debug, Clone, PartialEq)]
pub struct Mimic {
    /// The joint it follows.
    pub joint: String,
    /// One if not given.
    pub multiplier: f64,
    /// Zero if not given.
    pub offset: f64,
}

/// A joint's damping and friction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dynamics {
    /// Zero if not given.
    pub damping: f64,
    /// Zero if not given.
    pub friction: f64,
}

/// A connection from a parent link to a child link.
#[derive(Debug, Clone, PartialEq)]
pub struct Joint {
    /// Its name, which joint states use.
    pub name: String,
    /// How it moves.
    pub kind: JointKind,
    /// The parent link's index in [`Robot::links`].
    pub parent: usize,
    /// The child link's index in [`Robot::links`].
    pub child: usize,
    /// The joint's frame in the parent link's, which is the child link's frame when the
    /// joint is at zero.
    pub origin: Transform,
    /// The axis it turns about or slides along, in the joint's frame, of unit length; x if
    /// not given.
    pub axis: [f64; 3],
    /// Its limits, if given.
    pub limit: Option<Limit>,
    /// The joint it follows, if any.
    pub mimic: Option<Mimic>,
    /// Its damping and friction, if given.
    pub dynamics: Option<Dynamics>,
    /// Where it was written.
    pub span: Span,
}
