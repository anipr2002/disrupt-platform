//! Reading messages through a file's index, the same for every format: the blocks a
//! query needs are read and decompressed one at a time and merged by log time, and the
//! latest message on each topic is found by reading back from a time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};
use std::ops::{Bound, RangeBounds};

use bytes::Bytes;

use crate::compression::{Undone, decompress};
use crate::disk::Disk;
use crate::index::{Block, Index, Key, Stored};
use crate::{FileError, Format, Message, Topics, bag, mcap};

/// A message as a format finds it in a block, before its channel is looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Raw {
    pub(crate) key: Key,
    pub(crate) log_time: u64,
    pub(crate) publish_time: u64,
    pub(crate) data: Bytes,
}

/// Something wrong inside a block's bytes, `at` bytes in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Damage {
    pub(crate) at: usize,
    pub(crate) what: String,
}

/// An open file and its index.
#[derive(Debug)]
pub(crate) struct Reader {
    pub(crate) disk: Disk,
    pub(crate) format: Format,
    pub(crate) index: Index,
}

/// What a file's compressed chunk at `offset` failed with, as an error.
pub(crate) fn undone(disk: &Disk, offset: u64, undone: Undone) -> FileError {
    match undone {
        Undone::Unsupported(compression) => FileError::Compression {
            path: disk.path().to_owned(),
            offset,
            compression,
        },
        Undone::Failed(what) => {
            disk.damaged(offset, format!("its chunk cannot be decompressed: {what}"))
        }
    }
}

impl Reader {
    /// A block's bytes, decompressed. Blocks.
    pub(crate) fn load(&self, block: &Block) -> Result<Bytes, FileError> {
        match &block.stored {
            Stored::At {
                offset,
                len,
                plain,
                compression,
            } => {
                let stored = self.disk.read(*offset, *len)?;
                decompress(compression, stored, *plain)
                    .map(Bytes::from)
                    .map_err(|e| undone(&self.disk, block.order, e))
            }
            Stored::BagChunk { pos } => bag::load_chunk(&self.disk, *pos),
        }
    }

    /// Calls `each` with every message in a block's bytes, in the order they are stored.
    pub(crate) fn walk(
        &self,
        block: &Block,
        plain: &Bytes,
        each: impl FnMut(Raw),
    ) -> Result<(), FileError> {
        match self.format {
            Format::Mcap => mcap::walk(plain, each),
            Format::Bag => bag::walk(plain, each),
        }
        .map_err(|damage| {
            self.disk.damaged(
                block.order,
                format!(
                    "{}, {} bytes into the messages of the block that starts here",
                    damage.what, damage.at
                ),
            )
        })
    }

    /// The message `raw` is, on its channel.
    fn message(&self, block: &Block, raw: Raw) -> Result<Message, FileError> {
        let channel = self.index.channels.get(&raw.key).ok_or_else(|| {
            self.disk.damaged(
                block.order,
                format!(
                    "the block that starts here holds a message on channel {}, which the file never describes",
                    raw.key
                ),
            )
        })?;
        Ok(Message {
            channel: channel.clone(),
            log_time: raw.log_time,
            publish_time: raw.publish_time,
            data: raw.data,
        })
    }

    /// The last message on each of `topics` logged at or before `at`, by topic. Of
    /// messages logged at the same time, the last in the file. Reads back from `at`
    /// only as far as each topic's latest message, and reads only blocks that hold one
    /// of `topics`. Blocks.
    pub(crate) fn latest(&self, topics: &Topics, at: u64) -> Result<Vec<Message>, FileError> {
        let wanted: BTreeMap<Key, &str> = self
            .index
            .channels
            .iter()
            .filter(|(_, channel)| topics.wants(&channel.topic))
            .map(|(&key, channel)| (key, channel.topic.as_str()))
            .collect();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let keys: BTreeSet<Key> = wanted.keys().copied().collect();
        let mut candidates: Vec<&Block> = self
            .index
            .blocks
            .iter()
            .filter(|block| block.start <= at && block.may_hold(Some(&keys)))
            .collect();
        // Newest first, so each topic's latest message is found before anything older.
        candidates.sort_by_key(|block| Reverse((block.end.min(at), block.order)));

        // Per topic: the latest message so far.
        let mut best: BTreeMap<&str, Found<'_>> = BTreeMap::new();
        for block in candidates {
            let reach = (block.end.min(at), block.order);
            let open = |topic: &&str| {
                best.get(topic)
                    .is_none_or(|found| (found.rank.0, found.rank.1) < reach)
            };
            let worth_reading = match &block.channels {
                None => wanted.values().any(open),
                Some(held) => held.iter().filter_map(|key| wanted.get(key)).any(open),
            };
            if !worth_reading {
                continue;
            }
            let plain = self.load(block)?;
            let mut place = 0;
            self.walk(block, &plain, |raw| {
                place += 1;
                if raw.log_time > at {
                    return;
                }
                let Some(topic) = wanted.get(&raw.key) else {
                    return;
                };
                let rank = (raw.log_time, block.order, place);
                if best.get(topic).is_none_or(|found| found.rank < rank) {
                    best.insert(topic, Found { rank, raw, block });
                }
            })?;
        }
        best.into_values()
            .map(|found| self.message(found.block, found.raw))
            .collect()
    }
}

/// The latest message found on a topic so far, and where.
struct Found<'a> {
    /// Its log time, its block's order in the file, and its place in its block.
    rank: (u64, u64, usize),
    raw: Raw,
    block: &'a Block,
}

/// The messages of a file on some topics over some time, in log-time order, read block
/// by block as they are asked for. Of messages logged at the same time, those earlier in
/// the file come first. Each step may read and decompress a block, so iterating blocks.
///
/// An error ends the iteration: after one, nothing more is returned.
pub struct Messages<'a> {
    reader: &'a Reader,
    keys: Option<BTreeSet<Key>>,
    lo: u64,
    hi: u64,
    /// Blocks still to read, the earliest-starting last.
    pending: Vec<usize>,
    /// The messages of the blocks read and not yet returned, each block's in log-time
    /// order, and the order of each block in the file.
    queues: Vec<(VecDeque<Message>, u64)>,
    /// Queues emptied, to be used again.
    free: Vec<usize>,
    /// The front of each queue that holds any: its log time, its block's order, which.
    fronts: BinaryHeap<Reverse<(u64, u64, usize)>>,
    failed: bool,
}

impl<'a> Messages<'a> {
    pub(crate) fn new(reader: &'a Reader, topics: &Topics, range: impl RangeBounds<u64>) -> Self {
        let keys = reader.index.keys(topics);
        let span = span(range);
        let mut pending: Vec<usize> = match (&span, &keys) {
            (None, _) => Vec::new(),
            (_, Some(keys)) if keys.is_empty() => Vec::new(),
            (Some((lo, hi)), keys) => reader
                .index
                .blocks
                .iter()
                .enumerate()
                .filter(|(_, block)| block.overlaps(*lo, *hi) && block.may_hold(keys.as_ref()))
                .map(|(i, _)| i)
                .collect(),
        };
        let blocks = &reader.index.blocks;
        pending.sort_by_key(|&i| Reverse((blocks[i].start, blocks[i].order)));
        let (lo, hi) = span.unwrap_or((1, 0));
        Self {
            reader,
            keys,
            lo,
            hi,
            pending,
            queues: Vec::new(),
            free: Vec::new(),
            fronts: BinaryHeap::new(),
            failed: false,
        }
    }

    /// Reads block `i` and queues the messages in it that were asked for.
    fn read_block(&mut self, i: usize) -> Result<(), FileError> {
        let block = &self.reader.index.blocks[i];
        let plain = self.reader.load(block)?;
        let (lo, hi, keys) = (self.lo, self.hi, self.keys.as_ref());
        let mut found = Vec::new();
        self.reader.walk(block, &plain, |raw| {
            if (lo..=hi).contains(&raw.log_time) && keys.is_none_or(|keys| keys.contains(&raw.key))
            {
                found.push(raw);
            }
        })?;
        let mut messages = found
            .into_iter()
            .map(|raw| self.reader.message(block, raw))
            .collect::<Result<Vec<_>, _>>()?;
        // Stable, so messages logged at the same time keep the order the file has them in.
        messages.sort_by_key(|m| m.log_time);
        let Some(first) = messages.first().map(|m| m.log_time) else {
            return Ok(());
        };
        let queue = (VecDeque::from(messages), block.order);
        let slot = match self.free.pop() {
            Some(slot) => {
                self.queues[slot] = queue;
                slot
            }
            None => {
                self.queues.push(queue);
                self.queues.len() - 1
            }
        };
        self.fronts.push(Reverse((first, block.order, slot)));
        Ok(())
    }
}

impl Iterator for Messages<'_> {
    type Item = Result<Message, FileError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        // Every block that starts no later than the earliest message queued could hold
        // one earlier still, or one logged at the same time earlier in the file.
        while let Some(&next) = self.pending.last() {
            let start = self.reader.index.blocks[next].start;
            if self
                .fronts
                .peek()
                .is_some_and(|Reverse((earliest, _, _))| *earliest < start)
            {
                break;
            }
            self.pending.pop();
            if let Err(error) = self.read_block(next) {
                self.failed = true;
                return Some(Err(error));
            }
        }
        let Reverse((_, order, slot)) = self.fronts.pop()?;
        let queue = &mut self.queues[slot].0;
        let message = queue.pop_front()?;
        match queue.front() {
            Some(next) => self.fronts.push(Reverse((next.log_time, order, slot))),
            None => self.free.push(slot),
        }
        Some(Ok(message))
    }
}

/// The first and last log times in `range`, both included, or `None` when it holds none.
fn span(range: impl RangeBounds<u64>) -> Option<(u64, u64)> {
    let lo = match range.start_bound() {
        Bound::Included(&t) => t,
        Bound::Excluded(&t) => t.checked_add(1)?,
        Bound::Unbounded => 0,
    };
    let hi = match range.end_bound() {
        Bound::Included(&t) => t,
        Bound::Excluded(&t) => t.checked_sub(1)?,
        Bound::Unbounded => u64::MAX,
    };
    (lo <= hi).then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_should_include_both_ends_of_an_inclusive_range() {
        assert_eq!(span(3..=7), Some((3, 7)));
    }

    #[test]
    fn span_should_leave_out_the_end_of_a_half_open_range() {
        assert_eq!(span(3..7), Some((3, 6)));
    }

    #[test]
    fn span_should_cover_every_time_when_unbounded() {
        assert_eq!(span(..), Some((0, u64::MAX)));
    }

    #[test]
    fn span_should_leave_out_an_excluded_start() {
        assert_eq!(span((Bound::Excluded(3), Bound::Included(7))), Some((4, 7)));
    }

    #[test]
    fn span_should_be_none_for_an_empty_range() {
        let (lo, hi) = (7, 3);

        assert_eq!([span(5..5), span(lo..=hi), span(..0)], [None, None, None]);
    }

    #[test]
    fn span_should_be_none_after_the_last_time() {
        assert_eq!(span((Bound::Excluded(u64::MAX), Bound::Unbounded)), None);
    }
}
