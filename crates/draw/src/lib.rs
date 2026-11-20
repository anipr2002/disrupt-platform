//! Takes the draw calls of Viam's standalone visualizer, so programs written for it draw
//! in the Scene unchanged.
//!
//! Viam's visualizer (`viamrobotics/visualization`, formerly `viam-labs/motion-tools`)
//! is a draw server of its own on `localhost:3030` and a page that shows what it holds.
//! Programs draw into it with its Go client (`client/api`: `DrawGeometry`,
//! `DrawPointCloud`, `DrawLine` and the rest), which speaks Connect, protobuf over
//! HTTP, to `draw.v1.DrawService`. This crate is that service, on the same port, with
//! no key, as the owner decided (`docs/plan.md`): [`run`] listens on this computer's
//! loopback and keeps what arrives in [`Drawings`], which the data link hands to the
//! Scene.
//!
//! What a program can do here is draw. The crate holds no connection to a machine and
//! no configuration, so nothing it receives can move anything or change anything but
//! what is drawn.
//!
//! # What is served
//!
//! The unary methods a program calls: `AddEntity`, `AddEntities`, `UpdateEntity`
//! (whole, by named fields, or as the next chunk of a large cloud), `RemoveEntity`,
//! `RemoveAll`, `RemoveAllTransforms`, `RemoveAllDrawings`, `SetScene` (taken, and the
//! camera not followed: the view is the operator's), `CreateRelationship` and
//! `DeleteRelationship` (checked, and not drawn). The streaming methods and
//! `GetEntityChunk`, which only Viam's own page calls, are answered `unimplemented`.
//! See [`connect`] for what travels on the wire, and [`entity`] for what becomes of
//! each kind of thing drawn.
//!
//! # Bounds
//!
//! A call may carry at most [`MOST_REQUEST_BYTES`]; larger clouds come in chunks, as
//! Viam's client sends them when asked. All drawn points together are at most
//! [`MOST_POINTS_KEPT`], all entities at most [`MOST_ENTITIES`], and a line or set of
//! arrows at most [`MOST_LINE_POINTS`] points. Anything over is refused with
//! `resource_exhausted` and a sentence saying which bound it crossed.

mod connect;
pub mod entity;
mod listen;
mod proto;
mod store;

pub use entity::{Entity, Pose, Shape};
pub use listen::{listen, port_of, run, serve};
pub use store::{Change, Changed, Drawings, Snapshot, WithPoints};

use serde::Serialize;

/// The port Viam's visualizer takes draw calls on, and so this app.
pub const DEFAULT_PORT: u16 = 3030;

/// The most bytes one draw call may carry: as much as viam-server sends of a camera's
/// cloud, about two million coloured points.
pub const MOST_REQUEST_BYTES: usize = 32 * 1024 * 1024;

/// The most things drawn at once.
pub const MOST_ENTITIES: usize = 10_000;

/// The most points all drawn things hold together: about 115 MB kept ready to thin.
pub const MOST_POINTS_KEPT: usize = 5_000_000;

/// The most points one line, or one set of arrows, may have. Lines travel to the
/// renderer whole, not thinned.
pub const MOST_LINE_POINTS: usize = 100_000;

/// Whether programs can draw in the Scene.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Listening {
    /// Not asked to listen, as for an engine started without a draw port.
    #[default]
    Off,
    /// Taking draw calls at `localhost:<port>`.
    On {
        /// The port.
        port: u16,
    },
    /// Asked to listen, and could not.
    Failed {
        /// The port asked for.
        port: u16,
        /// Why not, as a sentence's end: "port 3030 is taken, …".
        problem: String,
    },
}

/// Why draw calls cannot be taken.
#[derive(Debug, thiserror::Error)]
pub enum DrawError {
    /// Something else answers on the port, or holds it.
    #[error("port {port} is taken by another program, perhaps Viam's own visualizer")]
    Taken {
        /// The port.
        port: u16,
    },
    /// Listening failed for another reason.
    #[error("could not listen on port {port}: {source}")]
    Listen {
        /// The port.
        port: u16,
        /// What the system said.
        source: std::io::Error,
    },
}

/// A draw call refused, with the Connect code its client expects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub code: Code,
    pub message: String,
}

impl Refusal {
    pub(crate) fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidArgument, message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(Code::NotFound, message)
    }

    pub(crate) fn exhausted(message: impl Into<String>) -> Self {
        Self::new(Code::ResourceExhausted, message)
    }

    pub(crate) fn unimplemented(message: impl Into<String>) -> Self {
        Self::new(Code::Unimplemented, message)
    }

    pub(crate) fn aborted(message: impl Into<String>) -> Self {
        Self::new(Code::Aborted, message)
    }
}

/// The Connect error codes this service answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Code {
    InvalidArgument,
    NotFound,
    PermissionDenied,
    ResourceExhausted,
    Aborted,
    Unimplemented,
    /// A request in a form not read here; Connect says so with HTTP 415.
    Unsupported,
    Internal,
    Unavailable,
}

impl Code {
    /// The code as Connect writes it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::InvalidArgument => "invalid_argument",
            Self::NotFound => "not_found",
            Self::PermissionDenied => "permission_denied",
            Self::ResourceExhausted => "resource_exhausted",
            Self::Aborted => "aborted",
            Self::Unimplemented | Self::Unsupported => "unimplemented",
            Self::Internal => "internal",
            Self::Unavailable => "unavailable",
        }
    }

    /// The HTTP status Connect gives the code.
    pub(crate) fn status(self) -> u16 {
        match self {
            Self::InvalidArgument => 400,
            Self::NotFound => 404,
            Self::PermissionDenied => 403,
            Self::ResourceExhausted => 429,
            Self::Aborted => 409,
            Self::Unimplemented => 501,
            Self::Unsupported => 415,
            Self::Internal => 500,
            Self::Unavailable => 503,
        }
    }
}
