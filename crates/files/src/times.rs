//! When every message of a recording was logged, by topic, without decoding any: what a
//! timeline draws as each topic's track.
//!
//! An MCAP file keeps a list of its messages' times beside each chunk (its message
//! indexes), so those lists are read and the chunks are not: for a file whose messages
//! are large, such as pictures, that reads a small share of it. Other formats, and MCAP
//! chunks written without message indexes, have their blocks read and their messages'
//! headers walked, decompressing but not decoding. Either way the blocks are read on
//! rayon's threads, several at once.

use std::collections::BTreeMap;

use rayon::prelude::*;

use crate::index::{Block, Key};
use crate::read::{Kind, Reader};
use crate::{FileError, mcap};

/// The log times of every message on each topic, in nanoseconds since the Unix epoch,
/// in order, by topic. A topic with no messages has none listed.
pub type Times = BTreeMap<String, Vec<u64>>;

impl Reader {
    /// The log times of every message, by topic, in order. Blocks.
    pub(crate) fn times(&self) -> Result<Times, FileError> {
        self.times_of(&(0..self.index.blocks.len()).collect::<Vec<_>>())
    }

    /// The log times of every message in the blocks at `blocks` (places in the index),
    /// by topic, in order. Blocks.
    pub(crate) fn times_of(&self, blocks: &[usize]) -> Result<Times, FileError> {
        let found: Vec<Vec<(Key, u64)>> = blocks
            .par_iter()
            .filter_map(|&i| self.index.blocks.get(i))
            .map(|block| self.block_times(block))
            .collect::<Result<_, _>>()?;
        let mut by_key: BTreeMap<Key, Vec<u64>> = BTreeMap::new();
        for (key, time) in found.into_iter().flatten() {
            by_key.entry(key).or_default().push(time);
        }
        let mut times = Times::new();
        for (key, list) in by_key {
            // Every key a block names is one the file describes, or the walk said so.
            if let Some(channel) = self.index.channels.get(&key) {
                times.entry(channel.topic.clone()).or_default().extend(list);
            }
        }
        times
            .values_mut()
            .par_bridge()
            .for_each(|list| list.sort_unstable());
        Ok(times)
    }

    /// The channel and log time of every message in `block`, from its message indexes
    /// when the file keeps them, otherwise from its messages. Blocks.
    fn block_times(&self, block: &Block) -> Result<Vec<(Key, u64)>, FileError> {
        let mut found = Vec::new();
        if let (Kind::Mcap, Some(&(offset, len))) = (&self.kind, self.index.times.get(&block.order))
        {
            let bytes = self.disk.read(offset, len)?;
            mcap::index_times(&bytes, |key, time| found.push((key, time))).map_err(|damage| {
                self.disk.damaged(
                    offset + damage.at as u64,
                    format!(
                        "{}, in the message indexes of the chunk at byte {}",
                        damage.what, block.order
                    ),
                )
            })?;
            return Ok(found);
        }
        let plain = self.load(block, None)?;
        self.walk(block, &plain, |raw| found.push((raw.key, raw.log_time)))?;
        Ok(found)
    }
}

/// Adds `more` to `times`, keeping each topic's times in order.
pub(crate) fn merge(times: &mut Times, more: Times) {
    for (topic, list) in more {
        match times.get_mut(&topic) {
            None => {
                times.insert(topic, list);
            }
            Some(kept) => {
                kept.extend(list);
                kept.sort_unstable();
            }
        }
    }
}
