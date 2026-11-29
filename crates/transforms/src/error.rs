//! What can go wrong putting a transform in or looking one up, said plainly.

use std::fmt;
use std::sync::Arc;

/// A time in nanoseconds, shown as seconds to the nanosecond.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp(pub i64);

impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let ns = self.0.unsigned_abs();
        write!(
            f,
            "{sign}{}.{:09} s",
            ns / 1_000_000_000,
            ns % 1_000_000_000
        )
    }
}

/// Which frame of a lookup a name was given for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The frame the answer is expressed in.
    Target,
    /// The frame whose place is asked for.
    Source,
    /// The frame held still between two times.
    Fixed,
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Role::Target => "target frame",
            Role::Source => "source frame",
            Role::Fixed => "fixed frame",
        })
    }
}

/// Why a lookup has no answer. Each is one of tf2's exceptions ([`tf2_kind`](Self::tf2_kind)),
/// and names the frames involved.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LookupError {
    /// A frame's name was empty (tf2's `InvalidArgumentException`).
    #[error("no {0} was given: its name is empty")]
    EmptyName(Role),
    /// A frame's name started with `/`, which tf2 refuses in a lookup though it strips one
    /// from a transform's frames (`InvalidArgumentException`).
    #[error("the {role} \"{name}\" starts with '/', which tf2 does not allow in a lookup")]
    LeadingSlash {
        /// Which frame of the lookup.
        role: Role,
        /// The name as given.
        name: Arc<str>,
    },
    /// No transform has named the frame, as child or parent (`LookupException`).
    #[error("no transform has named a frame \"{0}\"")]
    UnknownFrame(Arc<str>),
    /// The two frames are in trees no transform joins (`ConnectivityException`).
    #[error("\"{source_frame}\" and \"{target}\" are in trees that no transform joins")]
    NotConnected {
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
    /// Walking from one frame to the other went round a loop of parents, or through more
    /// than tf2's 1,000 (`LookupException`).
    #[error(
        "the parents between \"{source_frame}\" and \"{target}\" run in a loop, or through more \
         than 1,000 frames"
    )]
    Loop {
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
    /// A frame on the way is known only from a later time; tf2 does not extrapolate
    /// (`BackwardExtrapolationException`).
    #[error(
        "\"{frame}\"'s transform to its parent is known from {earliest}, and {requested} is \
         before that (placing \"{source_frame}\" in \"{target}\")"
    )]
    BeforeHistory {
        /// The frame whose transform to its parent is not known at the time.
        frame: Arc<str>,
        /// The time asked for.
        requested: Stamp,
        /// The oldest time it is known at.
        earliest: Stamp,
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
    /// A frame on the way is known only up to an earlier time; tf2 does not extrapolate
    /// (`ForwardExtrapolationException`).
    #[error(
        "\"{frame}\"'s transform to its parent is known up to {latest}, and {requested} is \
         after that (placing \"{source_frame}\" in \"{target}\")"
    )]
    AfterHistory {
        /// The frame whose transform to its parent is not known at the time.
        frame: Arc<str>,
        /// The time asked for.
        requested: Stamp,
        /// The newest time it is known at.
        latest: Stamp,
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
    /// A frame on the way holds no transforms at all (`NoDataForExtrapolationException`).
    #[error(
        "\"{frame}\" holds no transforms to place it at {requested} (placing \"{source_frame}\" in \
         \"{target}\")"
    )]
    NoData {
        /// The frame with no transforms.
        frame: Arc<str>,
        /// The time asked for.
        requested: Stamp,
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
    /// A frame on the way is known at one time only, and not the one asked for
    /// (`NoDataForExtrapolationException`).
    #[error(
        "\"{frame}\"'s transform to its parent is known at {only} only, not at {requested} \
         (placing \"{source_frame}\" in \"{target}\")"
    )]
    OnlyOneStamp {
        /// The frame whose transform to its parent is not known at the time.
        frame: Arc<str>,
        /// The time asked for.
        requested: Stamp,
        /// The one time it is known at.
        only: Stamp,
        /// The frame the answer was to be expressed in.
        target: Arc<str>,
        /// The frame whose place was asked for.
        source_frame: Arc<str>,
    },
}

impl LookupError {
    /// The exception tf2 raises for the same lookup: `InvalidArgumentException`,
    /// `LookupException`, `ConnectivityException`, `BackwardExtrapolationException`,
    /// `ForwardExtrapolationException` or `NoDataForExtrapolationException`.
    pub fn tf2_kind(&self) -> &'static str {
        match self {
            LookupError::EmptyName(_) | LookupError::LeadingSlash { .. } => {
                "InvalidArgumentException"
            }
            LookupError::UnknownFrame(_) | LookupError::Loop { .. } => "LookupException",
            LookupError::NotConnected { .. } => "ConnectivityException",
            LookupError::BeforeHistory { .. } => "BackwardExtrapolationException",
            LookupError::AfterHistory { .. } => "ForwardExtrapolationException",
            LookupError::OnlyOneStamp { .. } | LookupError::NoData { .. } => {
                "NoDataForExtrapolationException"
            }
        }
    }
}

/// Why a transform was not kept. tf2 refuses the same ones, and logs each with the name in
/// [`tf2_code`](Self::tf2_code).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The child and parent frames are the same (`TF_SELF_TRANSFORM`).
    #[error("a transform from \"{0}\" to itself was ignored")]
    SelfTransform(String),
    /// The child frame's name is empty (`TF_NO_CHILD_FRAME_ID`).
    #[error("a transform with no child frame was ignored")]
    NoChildFrame,
    /// The parent frame's name is empty (`TF_NO_FRAME_ID`).
    #[error("a transform of \"{0}\" with no parent frame was ignored")]
    NoParentFrame(String),
    /// A number is NaN or infinite, or the rotation has no length (`TF_NAN_INPUT`; tf2
    /// lets an infinite number through, which would place everything below it nowhere).
    #[error(
        "the transform of \"{0}\" holds a number that is not finite, or a rotation of no \
         length, and was ignored"
    )]
    NotFinite(String),
    /// It is older than the newest transform of its frame by more than the buffer keeps
    /// (`TF_OLD_DATA`).
    #[error(
        "the transform of \"{child}\" at {stamp} is older than the {kept} kept before its \
         newest, {latest}, and was ignored"
    )]
    TooOld {
        /// The child frame.
        child: String,
        /// Its stamp.
        stamp: Stamp,
        /// The newest stamp of that frame.
        latest: Stamp,
        /// How long the buffer keeps.
        kept: Stamp,
    },
}

impl Refused {
    /// The name tf2 logs the same refusal under.
    pub fn tf2_code(&self) -> &'static str {
        match self {
            Refused::SelfTransform(_) => "TF_SELF_TRANSFORM",
            Refused::NoChildFrame => "TF_NO_CHILD_FRAME_ID",
            Refused::NoParentFrame(_) => "TF_NO_FRAME_ID",
            Refused::NotFinite(_) => "TF_NAN_INPUT",
            Refused::TooOld { .. } => "TF_OLD_DATA",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_should_show_seconds_to_the_nanosecond() {
        assert_eq!(Stamp(12_000_000_005).to_string(), "12.000000005 s");
        assert_eq!(Stamp(-1_500_000_000).to_string(), "-1.500000000 s");
    }
}
