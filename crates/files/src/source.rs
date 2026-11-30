//! Several recordings opened as one source, their messages merged by log time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::ops::RangeBounds;
use std::path::Path;

use crate::{FileError, Message, Messages, READ_AHEAD, Recording, Summary, Times, Topics};

/// Recordings opened as one, as when a robot's day is split across files, or a bag and
/// an MCAP file were recorded side by side. Their messages are merged into one stream in
/// log-time order.
#[derive(Debug)]
pub struct Source {
    recordings: Vec<Recording>,
}

impl Source {
    /// Opens each of `paths` (see [`Recording::open`]) as one source. Blocks.
    pub fn open<P: AsRef<Path>>(paths: impl IntoIterator<Item = P>) -> Result<Self, FileError> {
        let recordings = paths
            .into_iter()
            .map(Recording::open)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::from(recordings))
    }

    /// The recordings, in the order given.
    pub fn recordings(&self) -> &[Recording] {
        &self.recordings
    }

    /// What the recordings hold between them: every channel of each, in the order the
    /// recordings were given; the time from the earliest message to the latest; how many
    /// messages in all, when each recording says; and every recording that had to be
    /// read through.
    pub fn summary(&self) -> Summary {
        let summaries: Vec<&Summary> = self.recordings.iter().map(Recording::summary).collect();
        let start = summaries
            .iter()
            .filter_map(|s| s.time.as_ref())
            .map(|t| *t.start())
            .min();
        let end = summaries
            .iter()
            .filter_map(|s| s.time.as_ref())
            .map(|t| *t.end())
            .max();
        Summary {
            channels: summaries
                .iter()
                .flat_map(|s| s.channels.iter().cloned())
                .collect(),
            time: start.zip(end).map(|(start, end)| start..=end),
            message_count: summaries.iter().map(|s| s.message_count).sum(),
            read_through: summaries
                .iter()
                .flat_map(|s| s.read_through.iter().cloned())
                .collect(),
        }
    }

    /// The messages on `topics` logged within `range`, from every recording, in log-time
    /// order. Of messages logged at the same time, those of a recording given earlier
    /// come first. Reads as [`Recording::messages`] does, the recordings sharing one
    /// budget for reading ahead, so iterating blocks.
    pub fn messages(&self, topics: &Topics, range: impl RangeBounds<u64> + Clone) -> Merged {
        Merged::new(
            self.recordings
                .iter()
                .map(|recording| recording.messages(topics, range.clone()))
                .collect(),
        )
    }

    /// The last message on each of `topics` logged at or before `at`, across every
    /// recording, one per topic, in order of topic. Of messages logged at the same time,
    /// the one in the recording given last. Blocks.
    pub fn latest(&self, topics: &Topics, at: u64) -> Result<Vec<Message>, FileError> {
        let mut latest: BTreeMap<String, Message> = BTreeMap::new();
        for recording in &self.recordings {
            for message in recording.latest(topics, at)? {
                match latest.get(&message.channel.topic) {
                    Some(kept) if kept.log_time > message.log_time => {}
                    _ => {
                        latest.insert(message.channel.topic.clone(), message);
                    }
                }
            }
        }
        Ok(latest.into_values().collect())
    }
}

impl Source {
    /// When every message on each topic was logged, across every recording, in order, by
    /// topic, without decoding any ([`Recording::times`]). Blocks.
    pub fn times(&self) -> Result<Times, FileError> {
        let mut times = Times::new();
        for recording in &self.recordings {
            crate::times::merge(&mut times, recording.times()?);
        }
        Ok(times)
    }
}

impl From<Vec<Recording>> for Source {
    fn from(recordings: Vec<Recording>) -> Self {
        Self { recordings }
    }
}

/// The messages of several recordings merged into log-time order, read as they are asked
/// for, so iterating blocks. Each recording reads ahead as [`Messages`] does, within an
/// equal share of one budget ([`READ_AHEAD`] unless set by [`Merged::read_ahead`]).
///
/// An error from any recording ends the iteration: after one, nothing more is returned.
pub struct Merged {
    streams: Vec<Messages>,
    /// The next message of each stream, once it has been read.
    heads: Vec<Option<Message>>,
    /// The log time of each stream's next message, and which stream.
    order: BinaryHeap<Reverse<(u64, usize)>>,
    started: bool,
    /// An error met while reading ahead, returned after the message before it.
    error: Option<FileError>,
    failed: bool,
}

impl Merged {
    fn new(streams: Vec<Messages>) -> Self {
        let heads = streams.iter().map(|_| None).collect();
        Self {
            streams,
            heads,
            order: BinaryHeap::new(),
            started: false,
            error: None,
            failed: false,
        }
        .read_ahead(READ_AHEAD)
    }

    /// Reads ahead by at most `bytes` of decompressed blocks in all, each recording by an
    /// equal share, instead of [`READ_AHEAD`]. Zero reads each recording one block at a
    /// time, on the calling thread. Takes effect from the next block read.
    #[must_use]
    pub fn read_ahead(mut self, bytes: u64) -> Self {
        let share = bytes / u64::try_from(self.streams.len().max(1)).unwrap_or(u64::MAX);
        self.streams = self
            .streams
            .into_iter()
            .map(|stream| stream.read_ahead(share))
            .collect();
        self
    }

    /// Reads the next message of stream `i` into its place.
    fn advance(&mut self, i: usize) -> Result<(), FileError> {
        if let Some(message) = self.streams[i].next().transpose()? {
            self.order.push(Reverse((message.log_time, i)));
            self.heads[i] = Some(message);
        }
        Ok(())
    }
}

impl Iterator for Merged {
    type Item = Result<Message, FileError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        if !self.started {
            self.started = true;
            for i in 0..self.streams.len() {
                if let Err(error) = self.advance(i) {
                    self.failed = true;
                    return Some(Err(error));
                }
            }
        }
        if let Some(error) = self.error.take() {
            self.failed = true;
            return Some(Err(error));
        }
        let Reverse((_, i)) = self.order.pop()?;
        let message = self.heads[i].take()?;
        if let Err(error) = self.advance(i) {
            self.error = Some(error);
        }
        Some(Ok(message))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn bag() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bags/plain.bag")
    }

    fn budgets(merged: &Merged) -> Vec<u64> {
        merged.streams.iter().map(Messages::budget).collect()
    }

    #[test]
    fn merged_recordings_should_share_the_default_read_ahead() {
        let source = Source::open([bag(), bag()]).expect("opens");

        let merged = source.messages(&Topics::All, ..);

        assert_eq!(budgets(&merged), [READ_AHEAD / 2, READ_AHEAD / 2]);
    }

    #[test]
    fn merged_recordings_should_share_a_read_ahead_given() {
        let source = Source::open([bag(), bag(), bag()]).expect("opens");

        let merged = source.messages(&Topics::All, ..).read_ahead(30);

        assert_eq!(budgets(&merged), [10, 10, 10]);
    }
}
