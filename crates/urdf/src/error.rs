//! What can be wrong with a URDF, said so a person can find it and fix it.

use crate::model::Span;

/// Why a URDF could not be read, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{span}: {kind}")]
pub struct UrdfError {
    /// Where in the text.
    pub span: Span,
    /// What is wrong.
    pub kind: ErrorKind,
}

/// What is wrong with a URDF.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ErrorKind {
    /// The text is not well-formed XML.
    #[error("this is not well-formed XML: {0}")]
    Xml(String),
    /// The outermost element is not `<robot>`.
    #[error("the outermost element is <{0}>, not <robot>")]
    NotARobot(String),
    /// An element lacks an attribute it must have.
    #[error("<{element}> has no {attribute}=\"…\", which it needs")]
    MissingAttribute {
        /// The element.
        element: String,
        /// The attribute.
        attribute: &'static str,
    },
    /// An element lacks a child element it must have.
    #[error("<{element}> has no <{child}>, which it needs")]
    MissingElement {
        /// The element.
        element: String,
        /// The child it needs.
        child: &'static str,
    },
    /// A value is not a number.
    #[error("{attribute}=\"{value}\" of <{element}>: \"{part}\" is not a number")]
    NotANumber {
        /// The element.
        element: String,
        /// The attribute.
        attribute: String,
        /// The whole value.
        value: String,
        /// The part that is not a number.
        part: String,
    },
    /// A value has the wrong count of numbers.
    #[error("{attribute}=\"{value}\" of <{element}> holds {found} numbers; it needs {expected}")]
    WrongCount {
        /// The element.
        element: String,
        /// The attribute.
        attribute: String,
        /// The whole value.
        value: String,
        /// How many it needs.
        expected: usize,
        /// How many it holds.
        found: usize,
    },
    /// A joint's type is not one URDF has.
    #[error(
        "joint \"{joint}\" has type \"{kind}\"; URDF's are revolute, continuous, prismatic, \
         fixed, floating and planar"
    )]
    UnknownJointType {
        /// The joint.
        joint: String,
        /// The type written.
        kind: String,
    },
    /// A `<geometry>` holds a shape URDF does not have.
    #[error("<geometry> holds <{0}>; URDF's shapes are box, cylinder, sphere and mesh")]
    UnknownGeometry(String),
    /// A joint's axis has no length, so it says nothing about how the joint moves.
    #[error("joint \"{0}\" has an axis of no length")]
    ZeroAxis(String),
    /// Two links share a name.
    #[error("a link named \"{name}\" was already written at {first}")]
    DuplicateLink {
        /// The name.
        name: String,
        /// Where the first was written.
        first: Span,
    },
    /// Two joints share a name.
    #[error("a joint named \"{name}\" was already written at {first}")]
    DuplicateJoint {
        /// The name.
        name: String,
        /// Where the first was written.
        first: Span,
    },
    /// A joint names a link the URDF does not have.
    #[error("joint \"{joint}\" names {role} link \"{link}\", which no <link> defines")]
    UnknownLink {
        /// The joint.
        joint: String,
        /// `parent` or `child`.
        role: &'static str,
        /// The link it names.
        link: String,
    },
    /// A link is the child of two joints.
    #[error(
        "link \"{link}\" is the child of joint \"{first}\" at {first_span} and of joint \"{second}\""
    )]
    TwoParents {
        /// The link.
        link: String,
        /// The first joint.
        first: String,
        /// Where the first joint was written.
        first_span: Span,
        /// The second joint.
        second: String,
    },
    /// Following parents from a link comes back to it.
    #[error("the joints make a loop through link \"{0}\"")]
    Loop(String),
    /// The robot has no links.
    #[error("the robot has no links")]
    NoLinks,
}

/// What urdfdom would refuse or warn of, but which leaves the robot drawable, as Foxglove
/// draws it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Warning {
    /// A revolute or prismatic joint gives no `<limit>`, which urdfdom refuses.
    #[error("{span}: joint \"{joint}\" is {kind} but gives no <limit>, which urdfdom refuses")]
    NoLimit {
        /// The joint.
        joint: String,
        /// `revolute` or `prismatic`.
        kind: &'static str,
        /// Where it was written.
        span: Span,
    },
    /// More than one link has no parent: the URDF describes several trees, which urdfdom
    /// refuses.
    #[error("links \"{first}\" and \"{second}\" both have no parent; urdfdom allows one root")]
    SeveralRoots {
        /// The first root.
        first: String,
        /// The second.
        second: String,
    },
    /// A visual names a material neither it nor the robot defines.
    #[error("{span}: material \"{material}\" of link \"{link}\" is defined nowhere")]
    UndefinedMaterial {
        /// The link.
        link: String,
        /// The material's name.
        material: String,
        /// Where the visual was written.
        span: Span,
    },
    /// A material at the top of the robot has neither a colour nor a texture.
    #[error("{span}: material \"{material}\" has neither a colour nor a texture")]
    EmptyMaterial {
        /// The material.
        material: String,
        /// Where it was written.
        span: Span,
    },
    /// Two materials at the top of the robot share a name; the first is kept, as urdfdom
    /// keeps it.
    #[error("{span}: a second material named \"{material}\" was ignored")]
    DuplicateMaterial {
        /// The material.
        material: String,
        /// Where the second was written.
        span: Span,
    },
    /// A joint follows a joint the URDF does not have, and does not move.
    #[error("{span}: joint \"{joint}\" follows joint \"{mimicked}\", which does not exist")]
    UnknownMimic {
        /// The joint.
        joint: String,
        /// The joint it names.
        mimicked: String,
        /// Where it was written.
        span: Span,
    },
}
