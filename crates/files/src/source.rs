//! Several recordings opened as one source, their messages merged by log time; and
//! recordings compared, each placed on the first's clock with its topics apart.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::ops::{Bound, Range, RangeBounds};
use std::path::Path;
use std::sync::Arc;

use crate::{
    Channel, FileError, Message, Messages, Metadata, READ_AHEAD, Recording, Summary, Times, Topics,
};

/// Where a recording's messages appear among recordings compared, as Foxglove's
/// comparison mode puts each in a slot (A, B, …) on one timeline: its topics behind a
/// prefix (`//B` makes `/imu` `//B/imu`, which no ROS name can be, since ROS forbids `//`)
/// and its times moved by `shift_ns`, so its start lines up with the first's or wherever
/// it is slid to. A plain placing, the first recording's and every merged one's, changes
/// nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placing {
    /// Put before each of its topics.
    pub prefix: String,
    /// Added to each of its times, in nanoseconds.
    pub shift_ns: i64,
}

impl Placing {
    /// Whether it changes nothing.
    pub fn is_plain(&self) -> bool {
        self.prefix.is_empty() && self.shift_ns == 0
    }

    /// The source's name for one of the recording's topics.
    pub fn topic(&self, topic: &str) -> String {
        format!("{}{topic}", self.prefix)
    }

    /// The recording's own name for one of the source's topics, or `None` when it is not
    /// one of the recording's.
    pub fn own_topic<'a>(&self, topic: &'a str) -> Option<&'a str> {
        topic.strip_prefix(self.prefix.as_str())
    }

    /// The source's time for one of the recording's.
    pub fn time(&self, t: u64) -> u64 {
        t.saturating_add_signed(self.shift_ns)
    }

    /// The recording's own time for one of the source's.
    pub fn own_time(&self, t: u64) -> u64 {
        t.saturating_add_signed(self.shift_ns.saturating_neg())
    }
}

/// A recording's placing, and each of its channels as the source names it, by the
/// channel's address.
#[derive(Debug, Clone)]
struct Placed {
    placing: Placing,
    channels: Arc<HashMap<usize, Arc<Channel>>>,
}

impl Placed {
    fn of(recording: &Recording, placing: Placing) -> Self {
        let channels = if placing.prefix.is_empty() {
            HashMap::new()
        } else {
            recording
                .summary()
                .channels
                .iter()
                .map(|listed| {
                    let channel = &listed.channel;
                    let renamed = Channel {
                        topic: placing.topic(&channel.topic),
                        ..(**channel).clone()
                    };
                    (Arc::as_ptr(channel) as usize, Arc::new(renamed))
                })
                .collect()
        };
        Self {
            placing,
            channels: Arc::new(channels),
        }
    }

    fn channel(&self, channel: &Arc<Channel>) -> Arc<Channel> {
        self.channels
            .get(&(Arc::as_ptr(channel) as usize))
            .cloned()
            .unwrap_or_else(|| {
                if self.placing.prefix.is_empty() {
                    Arc::clone(channel)
                } else {
                    Arc::new(Channel {
                        topic: self.placing.topic(&channel.topic),
                        ..(**channel).clone()
                    })
                }
            })
    }

    fn message(&self, mut message: Message) -> Message {
        message.log_time = self.placing.time(message.log_time);
        message.publish_time = self.placing.time(message.publish_time);
        message.channel = self.channel(&message.channel);
        message
    }

    fn topics(&self, topics: &Topics) -> Topics {
        match topics {
            Topics::All => Topics::All,
            Topics::Only(only) => Topics::Only(
                only.iter()
                    .filter_map(|topic| self.placing.own_topic(topic))
                    .map(str::to_owned)
                    .collect(),
            ),
        }
    }

    fn range(&self, range: &impl RangeBounds<u64>) -> (Bound<u64>, Bound<u64>) {
        let own = |bound: Bound<&u64>| match bound {
            Bound::Included(&t) => Bound::Included(self.placing.own_time(t)),
            Bound::Excluded(&t) => Bound::Excluded(self.placing.own_time(t)),
            Bound::Unbounded => Bound::Unbounded,
        };
        (own(range.start_bound()), own(range.end_bound()))
    }

    fn times(&self, times: Times) -> Times {
        if self.placing.is_plain() {
            return times;
        }
        times
            .into_iter()
            .map(|(topic, list)| {
                (
                    self.placing.topic(&topic),
                    list.into_iter().map(|t| self.placing.time(t)).collect(),
                )
            })
            .collect()
    }
}

/// Recordings opened as one, as when a robot's day is split across files, or a bag and
/// an MCAP file were recorded side by side. Their messages are merged into one stream in
/// log-time order.
#[derive(Debug)]
pub struct Source {
    recordings: Vec<Recording>,
    /// Each recording's placing, in the same order.
    placed: Vec<Placed>,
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

    /// Recordings compared: each group (several files of one run, merged) placed as
    /// its [`Placing`] says, the first group usually plainly.
    pub fn compared(groups: Vec<(Vec<Recording>, Placing)>) -> Self {
        let mut recordings = Vec::new();
        let mut placed = Vec::new();
        for (group, placing) in groups {
            for recording in group {
                placed.push(Placed::of(&recording, placing.clone()));
                recordings.push(recording);
            }
        }
        Self { recordings, placed }
    }

    /// The recordings, in the order given.
    pub fn recordings(&self) -> &[Recording] {
        &self.recordings
    }

    /// Each recording with its placing, in the order given.
    pub fn placings(&self) -> impl Iterator<Item = (&Recording, &Placing)> {
        self.recordings
            .iter()
            .zip(self.placed.iter().map(|placed| &placed.placing))
    }

    /// What the recordings hold between them: every channel of each, in the order the
    /// recordings were given; the time from the earliest message to the latest; how many
    /// messages in all, when each recording says; and every recording that had to be
    /// read through.
    pub fn summary(&self) -> Summary {
        let summaries: Vec<&Summary> = self.recordings.iter().map(Recording::summary).collect();
        let placed = || summaries.iter().zip(&self.placed);
        let start = placed()
            .filter_map(|(s, p)| s.time.as_ref().map(|t| p.placing.time(*t.start())))
            .min();
        let end = placed()
            .filter_map(|(s, p)| s.time.as_ref().map(|t| p.placing.time(*t.end())))
            .max();
        Summary {
            channels: placed()
                .flat_map(|(s, p)| {
                    s.channels.iter().map(move |listed| crate::ChannelSummary {
                        channel: p.channel(&listed.channel),
                        ..listed.clone()
                    })
                })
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
                .zip(&self.placed)
                .map(|(recording, placed)| {
                    if placed.placing.is_plain() {
                        (recording.messages(topics, range.clone()), None)
                    } else {
                        (
                            recording.messages(&placed.topics(topics), placed.range(&range)),
                            Some(placed.clone()),
                        )
                    }
                })
                .collect(),
        )
    }

    /// The last message on each of `topics` logged at or before `at`, across every
    /// recording, one per topic, in order of topic. Of messages logged at the same time,
    /// the one in the recording given last. Blocks.
    pub fn latest(&self, topics: &Topics, at: u64) -> Result<Vec<Message>, FileError> {
        let mut latest: BTreeMap<String, Message> = BTreeMap::new();
        for (recording, placed) in self.recordings.iter().zip(&self.placed) {
            let found = if placed.placing.is_plain() {
                recording.latest(topics, at)?
            } else {
                recording
                    .latest(&placed.topics(topics), placed.placing.own_time(at))?
                    .into_iter()
                    .map(|message| placed.message(message))
                    .collect()
            };
            for message in found {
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
    /// Every recording's metadata records ([`Recording::metadata`]), the recordings in
    /// the order given. Blocks.
    pub fn metadata(&self) -> Result<Vec<Metadata>, FileError> {
        let mut all = Vec::new();
        for recording in &self.recordings {
            all.extend(recording.metadata()?);
        }
        Ok(all)
    }

    /// When every message on each topic was logged, across every recording, in order, by
    /// topic, without decoding any ([`Recording::times`]). Blocks.
    pub fn times(&self) -> Result<Times, FileError> {
        let mut times = Times::new();
        for (recording, placed) in self.recordings.iter().zip(&self.placed) {
            crate::times::merge(&mut times, placed.times(recording.times()?));
        }
        Ok(times)
    }

    /// When every message on each topic was logged, as [`Source::times`] says, handed to
    /// `each` a part at a time so they need not all be held at once: each topic's times
    /// in a part are in order, and every time handed over comes at or after every time
    /// of its topic handed over before. Blocks are read `batch` at a time
    /// ([`TIMES_BATCH`] is a good number), in order of their earliest message, across
    /// cores; times a later block could still
    /// come before are held back until it is read, so a file whose blocks overlap in time
    /// costs only what they overlap by. `each` returns false to stop. Blocks.
    pub fn times_in_order(
        &self,
        batch: usize,
        mut each: impl FnMut(Times) -> bool,
    ) -> Result<(), FileError> {
        let batch = batch.max(1);
        let mut blocks: Vec<(u64, usize, usize)> = self
            .recordings
            .iter()
            .zip(&self.placed)
            .enumerate()
            .flat_map(|(r, (recording, placed))| {
                recording
                    .reader()
                    .index
                    .blocks
                    .iter()
                    .enumerate()
                    .map(move |(b, block)| (placed.placing.time(block.start), r, b))
            })
            .collect();
        blocks.sort_unstable();
        let mut held = Times::new();
        for (at, part) in blocks.chunks(batch).enumerate() {
            for (r, recording) in self.recordings.iter().enumerate() {
                let mine: Vec<usize> = part
                    .iter()
                    .filter(|(_, of, _)| *of == r)
                    .map(|&(_, _, b)| b)
                    .collect();
                if !mine.is_empty() {
                    let found = self.placed[r].times(recording.reader().times_of(&mine)?);
                    crate::times::merge(&mut held, found);
                }
            }
            // Nothing yet to read starts before this.
            let bound = blocks
                .get((at + 1) * batch)
                .map_or(u64::MAX, |&(start, _, _)| start);
            let mut ready = Times::new();
            for (topic, list) in &mut held {
                let cut = list.partition_point(|&t| t < bound);
                if cut > 0 {
                    ready.insert(topic.clone(), list.drain(..cut).collect());
                }
            }
            held.retain(|_, list| !list.is_empty());
            if !ready.is_empty() && !each(ready) {
                return Ok(());
            }
        }
        if !held.is_empty() {
            each(held);
        }
        Ok(())
    }

    /// When every message of `topics` logged in `range` was, by topic, in order, reading
    /// only the blocks that can hold them. Blocks.
    pub fn times_between(&self, topics: &Topics, range: Range<u64>) -> Result<Times, FileError> {
        let mut times = Times::new();
        for (recording, placed) in self.recordings.iter().zip(&self.placed) {
            let reader = recording.reader();
            let own = placed.topics(topics);
            let range = placed.placing.own_time(range.start)..placed.placing.own_time(range.end);
            let keys = reader.index.keys(&own);
            let blocks: Vec<usize> = reader
                .index
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, b)| b.start < range.end && b.end >= range.start)
                .filter(|(_, b)| b.may_hold(keys.as_ref()))
                .map(|(i, _)| i)
                .collect();
            let mut found = reader.times_of(&blocks)?;
            found.retain(|topic, list| {
                list.retain(|t| range.contains(t));
                own.wants(topic) && !list.is_empty()
            });
            crate::times::merge(&mut times, placed.times(found));
        }
        Ok(times)
    }
}

/// How many blocks [`Source::times_in_order`] is best told to read at once: enough to keep
/// every core busy, few enough that what is held back stays small.
pub const TIMES_BATCH: usize = 64;

impl From<Vec<Recording>> for Source {
    fn from(recordings: Vec<Recording>) -> Self {
        let placed = recordings
            .iter()
            .map(|recording| Placed::of(recording, Placing::default()))
            .collect();
        Self { recordings, placed }
    }
}

/// The messages of several recordings merged into log-time order, read as they are asked
/// for, so iterating blocks. Each recording reads ahead as [`Messages`] does, within an
/// equal share of one budget ([`READ_AHEAD`] unless set by [`Merged::read_ahead`]).
///
/// An error from any recording ends the iteration: after one, nothing more is returned.
pub struct Merged {
    streams: Vec<Messages>,
    /// How each stream's messages are placed, for recordings compared.
    placed: Vec<Option<Placed>>,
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
    fn new(streams: Vec<(Messages, Option<Placed>)>) -> Self {
        let heads = streams.iter().map(|_| None).collect();
        let (streams, placed) = streams.into_iter().unzip();
        Self {
            streams,
            placed,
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
            let message = match &self.placed[i] {
                Some(placed) => placed.message(message),
                None => message,
            };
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
