//! Reads recordings of robot data and hands back their messages as they were stored:
//! bytes, with the channel and schema to decode them by. Decoding is `disrupt-decode`'s
//! job; nothing here looks inside a message.
//!
//! Four formats:
//!
//! - **MCAP**, read by its index. [`Recording::open`] reads only the summary at the end
//!   of the file (topics, schemas, time range, and message counts from its Statistics
//!   record), so a file's topics appear at once whatever its size. Messages are read for
//!   a time range and a set of topics chunk by chunk: only the chunks that can hold them
//!   are read and decompressed (lz4, zstd), and they are merged in log-time order.
//! - **ROS 1 bags**, version 2.0, by a reader of our own: the connection and chunk
//!   information records of its index, and chunks stored plain or compressed with bz2 or
//!   lz4. Their messages come back exactly like MCAP's, in the `ros1` encoding with
//!   `ros1msg` schemas.
//! - **ROS 2 bags in SQLite** (`.db3`), through SQLite itself: their topics, the
//!   definitions rosbag2 has written into them since Iron, and their messages by the
//!   index on time, as `cdr` with `ros2msg` or `ros2idl` schemas, decompressed when
//!   rosbag2 compressed each message. A topic with no definition is listed and said to
//!   be unreadable ([`ChannelSummary::unreadable`]), and its messages come back as bytes.
//! - **PX4 ULog**, by a reader of our own, read through once when opened, since it has no
//!   index. Each format becomes a `ros1msg` definition, since a sample is laid out as
//!   ROS 1 writes fixed-size fields, and samples come back in the `ros1` encoding; text
//!   is rewritten as ROS strings. Strings logged come back on `Log` as
//!   `rosgraph_msgs/Log`.
//!
//! A file with no usable index, such as one whose writing was cut off, is read through
//! once when it is opened and indexed in memory. Its summary says so, why, and what it
//! cost ([`Summary::read_through`]).
//!
//! [`Recording::latest`] answers "the last message on each topic at or before this
//! time", which is how a seek shows latched data (a map, a robot description) at once.
//! [`Source`] opens several files as one, merged by log time.
//!
//! [`Recording::times`] gives when every message on each topic was logged, without
//! decoding any, for a timeline's tracks: from an MCAP file's message indexes, reading
//! none of its chunks, and from every other file's blocks.
//!
//! ```no_run
//! use disrupt_files::{Recording, Topics};
//!
//! # fn main() -> Result<(), disrupt_files::FileError> {
//! let recording = Recording::open("drive.mcap")?;
//! let start = recording.summary().time.as_ref().map_or(0, |t| *t.start());
//! // Ten seconds of the IMU, reading only the chunks that hold it.
//! for message in recording.messages(&Topics::only(["/imu"]), start..start + 10_000_000_000) {
//!     let message = message?;
//!     // `message.channel` says how to decode `message.data`.
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Times are nanoseconds since the Unix epoch, as MCAP stores them; a bag's seconds and
//! nanoseconds are converted. Every call that reads a file blocks, so none of them
//! belongs on an async thread. A [`Recording`] reads with positioned reads and holds no
//! cursor, so it can be shared between threads.
//!
//! [`Recording::open_url`] reads MCAP files, bags and ULog files over HTTP, by range
//! requests through one cache of the file's pages shared by every read of it, so many
//! topics read at once fetch each page once ([`Http`]).
//!
//! A read of many blocks, such as one topic over a whole file, decompresses them on
//! rayon's thread pool, several at once and ahead of need, so it takes the time of the
//! file divided by the cores; what it holds ahead is bounded by bytes ([`Messages`],
//! [`READ_AHEAD`]).
//!
//! [`Format`] is where formats are told apart, and each is one more way of finding a
//! file's blocks of messages (MCAP's chunks, a bag's chunks, spans of a ROS 2 bag's time,
//! runs of a ULog file) and the messages in a block; reading ranges, finding the latest
//! messages and merging files are shared by every format.

mod bag;
mod compression;
mod db3;
mod disk;
mod index;
mod mcap;
mod read;
mod recording;
mod remote;
mod source;
mod times;
mod ulog;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;

pub use read::{Messages, READ_AHEAD};
pub use recording::Recording;
pub use remote::{Http, Tokens, authorize_origin, forget_origin};
pub use source::{Merged, Placing, Source, TIMES_BATCH};
pub use times::Times;

/// What kind of file a recording is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// An MCAP file.
    Mcap,
    /// A ROS 1 bag, version 2.0.
    Bag,
    /// A ROS 2 bag in rosbag2's SQLite storage (`.db3`).
    Db3,
    /// A PX4 ULog file (`.ulg`).
    Ulog,
}

/// How the messages of a channel are laid out: what a decoder needs besides the bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    /// The name of the type, such as `geometry_msgs/PoseStamped`.
    pub name: String,
    /// How the schema itself is written, such as `ros1msg`, `ros2msg` or `jsonschema`.
    pub encoding: String,
    /// The schema, as the file holds it: for ROS, the message definition with its
    /// dependencies.
    pub data: Bytes,
}

/// A stream of messages on one topic, all in one encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The topic, such as `/fixture/pose`.
    pub topic: String,
    /// How each message is encoded, such as `ros1`, `cdr` or `json`.
    pub message_encoding: String,
    /// The schema its messages follow, or `None` for an encoding that needs none.
    pub schema: Option<Arc<Schema>>,
    /// Whatever else the file says about the channel. A bag's connection gives its
    /// `md5sum`, and `callerid` and `latching` when they were recorded.
    pub metadata: BTreeMap<String, String>,
}

/// A metadata record: a name and a map of strings, which MCAP files carry beside their
/// messages for whatever a writer wants to say about the recording (the app's own say
/// which machine was recorded; others mark events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    /// What the record is called.
    pub name: String,
    /// What it says.
    pub metadata: BTreeMap<String, String>,
}

/// One message, as it was stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The channel it was recorded on, with its topic, encoding and schema.
    pub channel: Arc<Channel>,
    /// When it was recorded, in nanoseconds since the Unix epoch.
    pub log_time: u64,
    /// When it was published, in nanoseconds since the Unix epoch. A bag records only
    /// when a message arrived, so for a bag this is the log time.
    pub publish_time: u64,
    /// The message's bytes, in the channel's encoding. A slice of the block it was read
    /// from, so it costs no copy.
    pub data: Bytes,
}

/// A channel of a recording, and how many messages it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSummary {
    /// The channel.
    pub channel: Arc<Channel>,
    /// How many messages it holds, or `None` when the file does not say (an MCAP
    /// summary without a Statistics record; a ROS 2 bag whose recording was killed).
    pub message_count: Option<u64>,
    /// Why its messages cannot be decoded, though they can still be read as bytes, or
    /// `None` when they can be.
    pub unreadable: Option<Unreadable>,
}

/// Why a channel's messages cannot be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unreadable {
    /// The file holds no definition of the channel's type. ROS 2 bags in SQLite hold
    /// none if they were recorded before Iron, and none for a type rosbag2 could not
    /// find; converting such a bag to MCAP on a computer with its types installed adds
    /// them.
    NoDefinition,
    /// The format the file gives the channel cannot be made a definition to decode it
    /// by, or its messages cannot be placed in time: a ULog format that names one never
    /// given, holds itself, or does not start with its time.
    Format(String),
}

impl std::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDefinition => write!(
                f,
                "the recording holds no definition of its message type, so its messages cannot be decoded"
            ),
            Self::Format(what) => write!(f, "its format cannot be read: {what}"),
        }
    }
}

/// What a recording holds, known without reading its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// Its channels, in the order the file numbers them.
    pub channels: Vec<ChannelSummary>,
    /// The log times of its first and last messages, or `None` when it holds none or
    /// does not say.
    pub time: Option<RangeInclusive<u64>>,
    /// How many messages it holds, or `None` when the file does not say.
    pub message_count: Option<u64>,
    /// The files that had to be read through to be opened, and why. Empty when every
    /// file was opened by its index.
    pub read_through: Vec<ReadThrough>,
}

impl Summary {
    /// The distinct topics, in order.
    pub fn topics(&self) -> BTreeSet<&str> {
        self.channels
            .iter()
            .map(|c| c.channel.topic.as_str())
            .collect()
    }
}

/// A file that could not be opened by its index and was read through instead, which is
/// slower, and what that cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadThrough {
    /// The file.
    pub path: PathBuf,
    /// Why it had to be read through.
    pub why: Unindexed,
    /// How long reading it through took.
    pub took: Duration,
    /// How many bytes of the file it went through: all of it but what could not be read.
    pub bytes: u64,
    /// How many bytes at its end did not form a whole record and could not be read: what
    /// was being written when writing stopped.
    pub unread: u64,
}

/// Why a file's index could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Unindexed {
    /// The file stops before its index, as when the program writing it was killed.
    CutOff,
    /// The file was finished without an index of its messages.
    NoIndex,
    /// The file has an index, but it cannot be read or does not cover the file.
    BadIndex(String),
}

impl std::fmt::Display for Unindexed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CutOff => write!(
                f,
                "the file stops before its index, as when writing it was cut off"
            ),
            Self::NoIndex => write!(f, "the file was written without an index of its messages"),
            Self::BadIndex(what) => write!(f, "the file's index cannot be used: {what}"),
        }
    }
}

/// Which topics to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Topics {
    /// Every topic.
    All,
    /// Only these. An empty set reads nothing.
    Only(BTreeSet<String>),
}

impl Topics {
    /// Only the topics given.
    pub fn only<I, S>(topics: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::Only(topics.into_iter().map(Into::into).collect())
    }

    /// Whether `topic` is one to read.
    pub fn wants(&self, topic: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(topics) => topics.contains(topic),
        }
    }
}

/// Why a recording could not be read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FileError {
    /// The operating system could not read the file.
    #[error("could not read {}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The file is not in a format read here.
    #[error(
        "{} is not an MCAP file, a ROS 1 bag of version 2.0, a ROS 2 bag in SQLite or a ULog file",
        path.display()
    )]
    Unrecognised {
        /// The file.
        path: PathBuf,
    },
    /// The file holds something that cannot be what it claims to be.
    #[error("{} is damaged at byte {offset}: {what}", path.display())]
    Damaged {
        /// The file.
        path: PathBuf,
        /// Where in the file.
        offset: u64,
        /// What is wrong there.
        what: String,
    },
    /// The file asks for something this reader does not know.
    #[error("{} uses {what}, which cannot be read", path.display())]
    Unsupported {
        /// The file.
        path: PathBuf,
        /// What it uses.
        what: String,
    },
    /// A recording could not be read over HTTP.
    #[error("could not read {url} over HTTP: {what}")]
    Http {
        /// Where it was read from.
        url: String,
        /// What went wrong.
        what: String,
    },
    /// SQLite could not read a ROS 2 bag.
    #[error("SQLite could not read {}: {what}", path.display())]
    Database {
        /// The file.
        path: PathBuf,
        /// What SQLite said.
        what: String,
    },
    /// A chunk is compressed in a way not read here.
    #[error("{} has a chunk at byte {offset} compressed with {compression:?}, which cannot be read", path.display())]
    Compression {
        /// The file.
        path: PathBuf,
        /// Where the chunk is.
        offset: u64,
        /// The compression the file names.
        compression: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn why_a_file_was_read_through_should_be_said_in_words() {
        assert_eq!(
            [
                Unindexed::CutOff.to_string(),
                Unindexed::NoIndex.to_string(),
                Unindexed::BadIndex("it lists 2 of 5 chunks".into()).to_string(),
            ],
            [
                "the file stops before its index, as when writing it was cut off",
                "the file was written without an index of its messages",
                "the file's index cannot be used: it lists 2 of 5 chunks",
            ]
        );
    }

    #[test]
    fn topics_should_want_only_those_given() {
        let topics = Topics::only(["/a"]);

        assert_eq!(
            [
                topics.wants("/a"),
                topics.wants("/b"),
                Topics::All.wants("/b")
            ],
            [true, false, true]
        );
    }
}
