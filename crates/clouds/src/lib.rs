//! Turns a Draco-compressed point cloud into the cloud Foxglove's app makes of it.
//!
//! A `foxglove.CompressedPointCloud` holds one Draco point cloud in `data` and says so in
//! `format`, the only value of which is `draco`. Foxglove's app decodes it with Google's
//! Draco, in WebAssembly in a worker, and packs the result as a `foxglove.PointCloud`:
//! every point one after another, each holding its fields little-endian. This crate does
//! the same with `draco-core`, Draco in pure Rust, and gives the same cloud: the same
//! fields, with the same names, offsets and types, and the same bytes.
//!
//! - [`decode_draco`] takes a payload and gives a [`PackedCloud`], or says why not. The
//!   rules it follows, and where each came from, are in its module, `draco`.
//! - [`CompressedPointCloud::from_value`] reads the message from the [`Value`] that
//!   `disrupt-decode` makes of it in any encoding (protobuf, JSON, FlatBuffers, ROS 2 and
//!   OMG IDL in CDR), borrowing the payload, and [`decode`](CompressedPointCloud::decode)
//!   gives a [`PointCloud`] that keeps its time, frame and pose. [`decode_message`] does
//!   both.
//!
//! A robot or a file can send anything, so nothing here trusts a payload: a truncated or
//! corrupted one is an error, never a panic, and none may make it allocate more than
//! [`MAX_DECODED_BYTES`], Foxglove's own limit, for the cloud it describes.
//!
//! The crate does no I/O and runs no async. Decoding a large cloud takes milliseconds of
//! one core, so callers keep it off async threads.
//!
//! [`Value`]: disrupt_decode::Value

mod draco;
mod message;
mod packed;
#[cfg(test)]
mod testing;

pub use draco::{MAX_DECODED_BYTES, decode_draco};
pub use message::{CompressedPointCloud, PointCloud, Pose, Time, decode_message};
pub use packed::{Field, NumericType, PackedCloud};

/// Why a compressed point cloud could not be decoded.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CloudError {
    /// The message names a format other than `draco`, which is all Foxglove's app reads.
    #[error("point clouds compressed as `{0}` cannot be read: only `draco` is")]
    Format(String),
    /// A field of the message holds something it cannot.
    #[error("`{field}` {reason}")]
    Message {
        /// The field.
        field: &'static str,
        /// What was wrong with it.
        reason: String,
    },
    /// The payload's header says it holds something other than a point cloud: 1 is a
    /// mesh.
    #[error("the Draco payload holds geometry of type {geometry}, not a point cloud")]
    NotPointCloud {
        /// The geometry type the header names.
        geometry: u8,
    },
    /// Draco could not decode the payload: it is truncated, corrupted, or not Draco.
    #[error("the Draco payload cannot be decoded: {0}")]
    Draco(String),
    /// The decoded cloud would take more than [`MAX_DECODED_BYTES`].
    #[error("the decoded cloud would take more than 268,435,456 bytes: {0}")]
    TooLarge(String),
    /// The payload has no POSITION attribute, so its points have nowhere to be.
    #[error("the Draco payload has no POSITION attribute")]
    NoPosition,
    /// The POSITION attribute is not three float32 components.
    #[error(
        "the Draco POSITION attribute is {components} components of {data_type}, not 3 of float32"
    )]
    Position {
        /// What its values are.
        data_type: String,
        /// How many components each has.
        components: u8,
    },
    /// An attribute holds values no `foxglove.PackedElementField` can: 64-bit integers or
    /// booleans.
    #[error("Draco attribute {unique_id} holds {data_type}, which no point field can")]
    DataType {
        /// The attribute's unique id.
        unique_id: u32,
        /// What its values are.
        data_type: String,
    },
    /// An attribute does not hold a value for every point.
    #[error("Draco attribute {unique_id} does not hold a whole value for each of {points} points")]
    Values {
        /// The attribute's unique id.
        unique_id: u32,
        /// How many points the cloud has.
        points: usize,
    },
}
