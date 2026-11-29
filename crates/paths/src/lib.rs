//! Message paths: Foxglove's FoxQL, the language that names a value in a topic's messages,
//! as `/imu.linear_acceleration.x`, `/markers.markers[:]{ns=="arm"}.pose.position.z` or
//! `/odom.orientation.@rpy.yaw.@degrees`.
//!
//! A path is [parsed](Path::parse) from its text, then [checked](Path::check) against the
//! definition of its topic's messages ([`disrupt_decode::Definitions`]): its fields must
//! exist, its filters must compare like with like, its functions must get what they take,
//! and enum names in its filters become numbers. A checked path can then be:
//!
//! - [evaluated](Checked::evaluate) on a decoded message ([`disrupt_decode::Value`]), for
//!   Raw Messages and anything else that already holds the whole message; or
//! - [compiled](Checked::compile) into a [`Reader`] that goes from a message's bytes, in
//!   ROS 1 or ROS 2's CDR, straight to the values, decoding nothing else. Plots read one
//!   field from each of millions of messages, so this is where their speed comes from.
//!   Where everything before the field has a fixed size, reading it is a load at a
//!   constant offset; [`Reader::read_number`] reads a numeric field straight to an `f64`,
//!   which is what a plot wants. Reading `/pose.pose.position.x` from a ROS 2
//!   PoseStamped takes about 17 ns this way against about 400 ns to decode the message
//!   (`examples/path_bench.rs`).
//!
//! The two give the same values; the tests hold them to it on real captured messages.
//! A path that ends in a series function (`@delta`, `@derivative`, `@integral`,
//! `@timedelta`) is read message by message up to that function, and the values go through
//! a [`Series`], which needs the samples before each one.
//!
//! [`complete`] suggests what can come next as a path is typed, from the real definition.
//!
//! What a path gives from one message is a list, as Foxglove's evaluator gives: one value
//! or none for a path without a slice ([`Path::is_multi`]), any number for one with. "No
//! value" (a filter that does not match, an index past the end) is an empty list, never
//! an error. The crate does no I/O and runs no async.
//!
//! Variables (`$name`) appear only in slices, filters and functions' numbers, as in
//! Foxglove; their values come in a [`Variables`] map at each evaluation or read.

mod check;
mod complete;
mod eval;
mod function;
mod layout;
mod reader;
mod series;
mod syntax;

use std::collections::HashMap;

pub use check::{CheckError, Checked, FieldInfo};
pub use complete::{Completion, Completions, complete};
pub use function::SeriesKind;
pub use reader::{Encoding, ReadError, Reader};
pub use series::Series;
pub use syntax::{ParseError, Path, Span};

/// The values of variables a path may use, by name without the `$`: numbers for slices
/// and functions, numbers, text or booleans for filters.
pub type Variables = HashMap<String, disrupt_decode::Value>;
