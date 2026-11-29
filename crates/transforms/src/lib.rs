//! A transform buffer as tf2 keeps one: every frame, its parent and its transform to that
//! parent over time, and any frame's place in any other at a time, through their common
//! ancestor. What a 3D panel needs to put a robot's model, its scans and its clouds where
//! they were.
//!
//! Transforms come from decoded messages ([`transforms_from`], [`Buffer::insert_message`]):
//! `tf2_msgs/TFMessage` on `/tf` and `/tf_static`, `geometry_msgs/TransformStamped`, and
//! `foxglove.FrameTransform(s)`; and from a robot's URDF (`crates/urdf` turns joint
//! positions into transforms). [`Buffer::insert`] keeps one by tf2's rules
//! (`BufferCore::setTransform`, geometry2 0.36 on ROS 2 Jazzy):
//!
//! - A frame keeps its transforms for a window behind its newest (ten seconds unless
//!   [`Buffer::with_window`] says otherwise), and at most 10,000 of them, Foxglove's limit.
//!   A static transform holds forever, and a frame turning from one to the other loses
//!   what it had.
//! - Transforms may arrive in any order; one older than the window is refused. A second
//!   transform at a stamp already held is kept unless identical, and wins between stamps.
//! - A frame may be given a new parent at any time. Lookups before the change go through
//!   the old parent: between a transform to one parent and a later one to another, tf2
//!   takes the older whole rather than interpolate.
//! - Names lose one leading `/`. A transform from a frame to itself, with no frame, or
//!   holding a number that is not finite is refused ([`Refused`], with the name tf2 logs).
//!   A rotation tf2 would refuse as not unit length is kept scaled, as Foxglove keeps it,
//!   and [`Inserted`] says so.
//!
//! [`Buffer::lookup`] is tf2's `lookupTransform`, step for step: through the common
//! ancestor, each transform interpolated between the stamps either side of the time (the
//! translation linearly, the rotation by slerp), never beyond a frame's stamps, and a time
//! of zero meaning the latest time every frame on the way is known at
//! ([`Buffer::latest_common_time`]). Its errors are tf2's, said plainly and naming the frame
//! at fault ([`LookupError`]). [`Buffer::lookup_holding`] holds a frame's first and last
//! transforms past the ends of its history, as Foxglove's 3D panel does.
//!
//! For a 3D panel: [`Buffer::frame_tree`] lists the frames under their parents,
//! [`Buffer::default_display_frame`] chooses one to follow as Foxglove does,
//! [`Buffer::place`] places every frame in one fixed frame at once, sharing each frame's
//! transform with everything below it, and [`Follow`] is Foxglove's follow modes.
//!
//! Checked against tf2 itself: the cases in `fixtures/tf2_cases.json` are random trees,
//! transforms and lookups answered by `tf2_ros.Buffer` in ROS 2 Jazzy
//! (`fixtures/tf2_cases.py`, run in the Jazzy container), replayed here.
//!
//! Times are nanoseconds in an `i64`, as tf2's `TimePoint`. No I/O, no async.

mod buffer;
mod cache;
mod error;
mod follow;
mod message;
mod place;
mod transform;
mod tree;

pub use buffer::{
    Buffer, DEFAULT_CACHE_NS, FrameId, FrameInfo, Inserted, Kind, Located, MAX_PER_FRAME,
    TransformStamped,
};
pub use cache::Gap;
pub use error::{LookupError, Refused, Role, Stamp};
pub use follow::{Follow, heading};
pub use message::{MessageError, carries_transforms, is_static_topic, transforms_from};
pub use place::{Placement, Unplaced};
pub use transform::{Transform, normalize, quat_mul, quat_rotate, quaternion_from_rpy, slerp};
