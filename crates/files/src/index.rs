//! What every format's index comes down to: blocks of messages (MCAP's chunks, a bag's
//! chunks, a run of MCAP messages outside any chunk), each with the time its messages
//! span and the channels it holds, and the channels themselves. A query reads only the
//! blocks that can hold what it asks for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::compression::Compression;
use crate::recording::Opened;
use crate::{Channel, ChannelSummary, ReadThrough, Summary, Topics};

/// A channel's number within one file: MCAP's channel id or a bag's connection id.
pub(crate) type Key = u32;

/// Where a block's bytes are and how they are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stored {
    /// `len` bytes at `offset`, stored as `compression`, `plain` bytes once decompressed.
    At {
        offset: u64,
        len: u64,
        plain: u64,
        compression: Compression,
    },
    /// A bag's chunk record at `pos`, whose own header says how it is stored. A bag's
    /// index gives only where each chunk starts, and reading every chunk's header to
    /// open the file would cost one read per chunk.
    BagChunk { pos: u64 },
    /// The messages of a ROS 2 bag in SQLite received from `from` to `to`, both included,
    /// thought to come to about `guess` bytes.
    Rows { from: u64, to: u64, guess: u64 },
}

/// A run of messages read and decompressed as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Block {
    pub(crate) stored: Stored,
    /// Where the block starts in the file. Messages with the same log time come back in
    /// the order the file holds them, and this orders blocks.
    pub(crate) order: u64,
    /// The log times of its earliest and latest messages.
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// The channels it holds messages on, or `None` when the index does not say.
    pub(crate) channels: Option<BTreeSet<Key>>,
}

impl Block {
    /// Whether the block can hold messages on any of `keys` (every channel when `None`).
    pub(crate) fn may_hold(&self, keys: Option<&BTreeSet<Key>>) -> bool {
        match (keys, &self.channels) {
            (None, _) | (_, None) => true,
            (Some(keys), Some(held)) => !keys.is_disjoint(held),
        }
    }

    /// How many bytes it decompresses to, when the index says, or a guess at it.
    pub(crate) fn plain(&self) -> Option<u64> {
        match self.stored {
            Stored::At { plain, .. } => Some(plain),
            Stored::Rows { guess, .. } => Some(guess),
            Stored::BagChunk { .. } => None,
        }
    }

    /// Whether the block can hold messages logged from `lo` to `hi`, both included.
    pub(crate) fn overlaps(&self, lo: u64, hi: u64) -> bool {
        self.start <= hi && self.end >= lo
    }
}

/// A file's channels and blocks.
#[derive(Debug, Default)]
pub(crate) struct Index {
    pub(crate) channels: BTreeMap<Key, Arc<Channel>>,
    pub(crate) blocks: Vec<Block>,
    /// Where each block's list of its messages' times is, by the block's `order`, for
    /// formats that keep one beside the block (an MCAP chunk's message indexes): `len`
    /// bytes at `offset`. A block not here has its times read from its messages.
    pub(crate) times: BTreeMap<u64, (u64, u64)>,
    /// The file's metadata records (MCAP's), in the order it holds them.
    pub(crate) metadata: Vec<Meta>,
}

/// A metadata record: where it is in the file, or the record itself when the file was
/// read through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Meta {
    /// The whole record, `len` bytes at `offset`, its opcode and length included.
    At { offset: u64, len: u64 },
    /// Read already.
    Held(crate::Metadata),
}

impl Index {
    /// The channels on `topics`, or `None` for every channel.
    pub(crate) fn keys(&self, topics: &Topics) -> Option<BTreeSet<Key>> {
        match topics {
            Topics::All => None,
            Topics::Only(_) => Some(
                self.channels
                    .iter()
                    .filter(|(_, channel)| topics.wants(&channel.topic))
                    .map(|(&key, _)| key)
                    .collect(),
            ),
        }
    }
}

/// What reading a file through finds: its index, and how many messages it holds on each
/// channel and over what time.
#[derive(Debug, Default)]
pub(crate) struct Tally {
    pub(crate) index: Index,
    counts: BTreeMap<Key, u64>,
    time: Option<(u64, u64)>,
}

impl Tally {
    /// Counts a message on channel `key` logged at `log_time`.
    pub(crate) fn message(&mut self, key: Key, log_time: u64) {
        *self.counts.entry(key).or_default() += 1;
        self.time = Some(self.time.map_or((log_time, log_time), |(start, end)| {
            (start.min(log_time), end.max(log_time))
        }));
    }

    /// The file as read through, with exact counts.
    pub(crate) fn opened(self, read_through: Option<ReadThrough>) -> Opened {
        let summary = Summary {
            channels: self
                .index
                .channels
                .iter()
                .map(|(key, channel)| ChannelSummary {
                    channel: channel.clone(),
                    message_count: Some(self.counts.get(key).copied().unwrap_or(0)),
                    unreadable: None,
                })
                .collect(),
            time: self.time.map(|(start, end)| start..=end),
            message_count: Some(self.counts.values().sum()),
            read_through: read_through.into_iter().collect(),
        };
        Opened {
            index: self.index,
            summary,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(start: u64, end: u64, channels: Option<&[Key]>) -> Block {
        Block {
            stored: Stored::BagChunk { pos: 0 },
            order: 0,
            start,
            end,
            channels: channels.map(|c| c.iter().copied().collect()),
        }
    }

    fn channel(topic: &str) -> Arc<Channel> {
        Arc::new(Channel {
            topic: topic.to_owned(),
            message_encoding: "ros1".to_owned(),
            schema: None,
            metadata: BTreeMap::new(),
        })
    }

    fn keys(keys: &[Key]) -> BTreeSet<Key> {
        keys.iter().copied().collect()
    }

    #[test]
    fn a_block_should_hold_a_channel_it_lists() {
        assert!(block(0, 1, Some(&[1, 2])).may_hold(Some(&keys(&[2, 5]))));
    }

    #[test]
    fn a_block_should_not_hold_channels_it_does_not_list() {
        assert!(!block(0, 1, Some(&[1, 2])).may_hold(Some(&keys(&[3]))));
    }

    #[test]
    fn a_block_that_lists_no_channels_should_be_taken_to_hold_any() {
        assert!(block(0, 1, None).may_hold(Some(&keys(&[3]))));
    }

    #[test]
    fn every_channel_should_be_held_by_any_block() {
        assert!(block(0, 1, Some(&[1])).may_hold(None));
    }

    #[test]
    fn a_block_should_overlap_a_range_that_touches_either_end() {
        let b = block(10, 20, None);

        assert_eq!(
            [b.overlaps(0, 10), b.overlaps(20, 30), b.overlaps(12, 15)],
            [true, true, true]
        );
    }

    #[test]
    fn a_block_should_not_overlap_a_range_before_or_after_it() {
        let b = block(10, 20, None);

        assert_eq!([b.overlaps(0, 9), b.overlaps(21, 30)], [false, false]);
    }

    #[test]
    fn keys_should_be_the_channels_on_the_topics_asked_for() {
        let index = Index {
            channels: BTreeMap::from([(1, channel("/a")), (2, channel("/b")), (3, channel("/a"))]),
            ..Index::default()
        };

        assert_eq!(index.keys(&Topics::only(["/a"])), Some(keys(&[1, 3])));
    }

    #[test]
    fn a_tally_should_count_messages_per_channel_and_span_their_times() {
        let mut tally = Tally::default();
        tally.index.channels =
            BTreeMap::from([(1, channel("/a")), (2, channel("/b")), (3, channel("/c"))]);
        tally.message(1, 30);
        tally.message(2, 10);
        tally.message(1, 20);

        let summary = tally.opened(None).summary;

        assert_eq!(
            (
                summary
                    .channels
                    .iter()
                    .map(|c| c.message_count)
                    .collect::<Vec<_>>(),
                summary.time,
                summary.message_count
            ),
            (vec![Some(2), Some(1), Some(0)], Some(10..=30), Some(3))
        );
    }

    #[test]
    fn an_empty_tally_should_span_no_time() {
        let summary = Tally::default().opened(None).summary;

        assert_eq!((summary.time, summary.message_count), (None, Some(0)));
    }

    #[test]
    fn keys_should_be_none_for_every_topic() {
        let index = Index {
            channels: BTreeMap::from([(1, channel("/a"))]),
            ..Index::default()
        };

        assert_eq!(index.keys(&Topics::All), None);
    }
}
