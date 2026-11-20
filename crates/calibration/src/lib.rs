//! Camera calibration from pictures of a checkerboard.
//!
//! What the Scene's calibration asks of a camera, worked out with no I/O, no async and
//! no UI, so it can be tested and timed on its own:
//!
//! - [`corners::find_corners`]: a checkerboard's inner corners in a grey picture, to a
//!   fraction of a pixel, in the board's own order ([`board`]).
//! - [`intrinsics::calibrate`]: a camera's focal lengths, principal point and
//!   Brown–Conrady distortion from pictures of the board at several angles, by Zhang's
//!   method, then refined over every picture at once. The result is in the form Viam's
//!   configuration takes (`intrinsic_parameters`, `distortion_parameters`), with how
//!   far, in pixels, the corners the model puts back are from those found.
//! - [`place::place`]: where a camera is in its parent frame, from pictures of the
//!   board at a known place.
//!
//! [`picture::gray`] reads a camera's JPEG or PNG into grey, and [`synthetic`] draws
//! pictures of a board through a known lens, for tests and benchmarks.
//!
//! Every length is in millimetres, as Viam's poses are; pixels have their centres at
//! whole numbers. All of it is work for the CPU: call it off async threads.

pub mod board;
pub mod corners;
pub mod intrinsics;
mod lm;
pub mod model;
pub mod picture;
pub mod place;
pub mod synthetic;

pub use board::Board;
pub use corners::{Gray, find_corners};
pub use intrinsics::{Calibration, calibrate};
pub use model::{Distortion, Intrinsics};
pub use place::{Placement, Sighting, place};

/// Why a calibration could not be made.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CalibrationError {
    /// The board described is not one that can be used.
    #[error("{what}")]
    Board {
        /// What is wrong with it.
        what: String,
    },
    /// A picture could not be read.
    #[error("{what}")]
    Picture {
        /// Why.
        what: String,
    },
    /// Too few pictures, or pictures that do not pin the answer down.
    #[error("{what}")]
    Pictures {
        /// What is needed.
        what: String,
    },
    /// The numbers did not settle on an answer.
    #[error("{what}")]
    NoAnswer {
        /// What went wrong.
        what: String,
    },
}
