//! Turns each message Foxglove's 3D panel draws into compact buffers ready to draw.

mod drawing;
mod geometry;
mod points;
mod read;
mod thin;

pub use disrupt_clouds::{Pose, Time};
pub use points::{ColourBy, MOST_POINTS, PointOptions};
pub use drawing::{
    Drawing, Grid, GridCells, Group, Instance, LineKind, Lines, Model, PointColours, PointField,
    Points, Rgba, Shape, Text, Triangles, VertexColours,
};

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
