//! Turns each message Foxglove's 3D panel draws into compact buffers ready to draw.
//!
//! A message reaches this crate decoded (a [`disrupt_decode::Value`], from any encoding)
//! and leaves it as a [`Drawing`]: groups, each in one frame at one stamp, holding points
//! (positions as `f32` and the value or colour the panel's colour mode needs), instanced
//! cubes, spheres and cylinders (arrows are a cylinder and a cone), lines and triangles as
//! vertex arrays, text with poses, models to fetch, and grids as textures. Nothing is
//! moved between frames here: placing a group in the fixed frame, by the transform at its
//! stamp or the newest when it is frame-locked, is the panel's job.
//!
//! - [`laser_scan`], [`foxglove_laser_scan`], [`point_cloud2`], [`foxglove_point_cloud`]
//!   and [`compressed_point_cloud`] draw one message, thinned to the [`PointOptions`]'
//!   budget of points (rule 1: the UI never receives more than it can show), evenly in
//!   space as the engine thins clouds.
//! - [`occupancy_grid`] and [`foxglove_grid`] draw a grid as one texture; [`path`],
//!   [`pose_stamped`], [`pose_array`], [`foxglove_pose`] and [`foxglove_poses`] draw
//!   poses as arrows and a path as a line.
//! - [`Markers`] and [`Entities`] hold what `visualization_msgs/Marker(Array)` and
//!   `foxglove.SceneUpdate` add and delete, and draw what is held at a time.
//! - [`Calibration`] reads a camera's calibration, [`frustum`] draws it as Foxglove does,
//!   and [`picture`] places a camera's picture by it, on a mesh ([`Picture`]).
//! - [`Topic`] does either by a channel's schema name ([`Kind::of`]).
//! - [`encode`] writes a drawing in the binary layout the renderer reads
//!   (`apps/desktop/src/lib/scene-data/drawing.ts`), described in the module `wire`.
//!
//! What each message's rules are, and where each came from (RViz, laser_geometry,
//! Foxglove's panel and schemas), is in the module that reads it. A message from a robot
//! or a file is not trusted: a field holding the wrong thing, or describing more than the
//! message holds, is an error or a problem, never a panic.
//!
//! The crate does no I/O and runs no async. A million-point cloud takes milliseconds of
//! one core, so callers keep it off async threads.

mod camera;
mod cloud;
mod drawing;
mod entities;
mod geometry;
mod grid;
mod markers;
mod points;
mod poses;
mod read;
mod scan;
#[cfg(test)]
mod testing;
mod thin;
mod topic;
mod wire;

pub use camera::{
    Calibration, CameraModel, PICTURE_CELLS, Projection, frustum, is_calibration, is_picture,
    picture,
};
pub use cloud::{compressed_point_cloud, foxglove_point_cloud, point_cloud2};
pub use disrupt_clouds::{Pose, Time};
pub use drawing::{
    Drawing, Grid, GridCells, Group, Instance, LineKind, Lines, Model, Picture, PointColours,
    PointField, Points, Rgba, Shape, Text, Triangles, VertexColours,
};
pub use entities::Entities;
pub use grid::{MOST_CELLS, foxglove_grid, occupancy_grid};
pub use markers::Markers;
pub use points::{ColourBy, MOST_POINTS, PointOptions};
pub use poses::{foxglove_pose, foxglove_poses, path, pose_array, pose_stamped};
pub use scan::{foxglove_laser_scan, laser_scan};
pub use topic::{Kind, Topic, grid_field};
pub use wire::{MAGIC, VERSION, encode, encode_placed};

/// Why a message could not be drawn.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SceneError {
    /// The schema names a message the 3D panel does not draw.
    #[error("`{0}` is not a message the 3D panel draws")]
    Unsupported(String),
    /// A field holds something it cannot.
    #[error("`{field}` {reason}")]
    Message {
        /// The field.
        field: String,
        /// What was wrong with it.
        reason: String,
    },
    /// The message describes something it does not hold: a cloud whose points run past
    /// its data, a grid with fewer cells than it says.
    #[error("{0}")]
    Invalid(String),
    /// A compressed point cloud could not be decoded.
    #[error(transparent)]
    Cloud(#[from] disrupt_clouds::CloudError),
}
