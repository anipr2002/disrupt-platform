//! What the tests share: fixtures, and messages reduced to what can be compared.

#![allow(dead_code, reason = "each test file uses some of these")]
#![expect(clippy::expect_used, reason = "tests")]

pub mod bag;
pub mod records;
pub mod server;
pub mod ulog;

use std::path::{Path, PathBuf};

use disrupt_files::{FileError, Message};

/// A file in `fixtures/`.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

/// A message, as it can be compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub topic: String,
    pub log_time: u64,
    pub publish_time: u64,
    pub data: Vec<u8>,
}

impl From<&Message> for Seen {
    fn from(message: &Message) -> Self {
        Self {
            topic: message.channel.topic.clone(),
            log_time: message.log_time,
            publish_time: message.publish_time,
            data: message.data.to_vec(),
        }
    }
}

/// Every message, or the first error.
pub fn seen(messages: impl Iterator<Item = Result<Message, FileError>>) -> Vec<Seen> {
    messages
        .map(|message| message.map(|m| Seen::from(&m)))
        .collect::<Result<_, _>>()
        .expect("every message reads")
}

/// A message as ROS's own `rosbag` Python API read it from a bag (`*.messages.tsv`):
/// topic, time in nanoseconds, type, and the bytes in hex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rosbag {
    pub topic: String,
    pub time: u64,
    pub type_name: String,
    pub data: Vec<u8>,
}

/// What `rosbag` read from the fixture bag `name`.
pub fn rosbag_read(name: &str) -> Vec<Rosbag> {
    read_tsv(&format!("bags/{name}.messages.tsv"))
}

/// What a ROS tool read from a fixture, kept in `fixtures/` at `path` as lines of topic,
/// time in nanoseconds, type, and the bytes in hex.
pub fn read_tsv(path: &str) -> Vec<Rosbag> {
    let text = std::fs::read_to_string(fixture(path)).expect("what the ROS tool read");
    text.lines()
        .map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            Rosbag {
                topic: fields[0].to_owned(),
                time: fields[1].parse().expect("a time"),
                type_name: fields[2].to_owned(),
                data: (0..fields[3].len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&fields[3][i..i + 2], 16).expect("hex"))
                    .collect(),
            }
        })
        .collect()
}

/// What `rosbag` read, as messages to compare: a bag's publish time is its log time.
pub fn as_seen(read: &[Rosbag]) -> Vec<Seen> {
    read.iter()
        .map(|r| Seen {
            topic: r.topic.clone(),
            log_time: r.time,
            publish_time: r.time,
            data: r.data.clone(),
        })
        .collect()
}
