//! A robot from its URDF: what a 3D panel needs to draw a robot's own model where its
//! transforms say it is.
//!
//! [`parse`] reads URDF XML as `/robot_description` carries it, already expanded (Foxglove
//! does not run xacro): links, joints of every kind with their limits, axes, origins in
//! roll, pitch and yaw, and mimic joints; visuals and collisions of boxes, cylinders,
//! spheres and scaled meshes; materials by name or inline, with colour and texture. It
//! refuses what urdfdom refuses where nothing sensible could be drawn, saying the line
//! and column ([`UrdfError`]), and warns where Foxglove draws anyway ([`Warning`]).
//!
//! [`Robot::transforms`] turns joint positions into each link's transform as
//! robot_state_publisher computes them, and [`Robot::static_transforms`] gives the fixed
//! joints it puts on `/tf_static`; both are `disrupt_transforms::TransformStamped`, ready
//! for a `disrupt_transforms::Buffer`. [`joint_state`] reads a decoded
//! `sensor_msgs/JointState`. [`Robot::rest_transforms`] places every joint at zero, as
//! Foxglove shows a robot before its joint states arrive.
//!
//! [`resolve`] says where each mesh is to be fetched from and how, by Foxglove's rules
//! (the bridge's `fetchAsset`, `ROS_PACKAGE_PATH`, files, HTTP, names relative to the
//! URDF); it fetches nothing. Meshes are loaded later, in the UI, with three.js's loaders.
//!
//! No I/O, no async.

mod error;
mod kinematics;
mod mesh;
mod model;
mod parse;

pub use error::{ErrorKind, UrdfError, Warning};
pub use kinematics::joint_state;
pub use mesh::{Fetch, PackageFiles, ResolveError, Sources, find_package, package_name, resolve};
pub use model::{
    Collision, Dynamics, Geometry, Inertial, Joint, JointKind, Limit, Link, Material, Mimic, Robot,
    Span, Visual,
};
pub use parse::parse;
