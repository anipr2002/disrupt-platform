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
        let blocks: Vec<&Block> = blocks
            .iter()
            .filter_map(|&i| self.index.blocks.get(i))
            .collect();
        let found: Vec<Vec<(Key, u64)>> = if self.disk.is_remote() {
            self.remote_times(&blocks)?
        } else {
            blocks
                .par_iter()
                .map(|block| self.block_times(block))
                .collect::<Result<_, _>>()?
        };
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

    /// Where `block`'s message indexes are, when the file keeps them: `len` bytes at
    /// `offset`.
    fn index_at(&self, block: &Block) -> Option<(u64, u64)> {
        match self.kind {
            Kind::Mcap => self.index.times.get(&block.order).copied(),
            _ => None,
        }
    }

    /// What [`Reader::block_times`] gives for each of `blocks` of a file read over HTTP:
    /// every message index wanted read exactly, as few requests as the server allows,
    /// rather than through pages, which would fetch nearly the whole file, since each
    /// chunk's indexes are less than a page from the next's. Blocks.
    fn remote_times(&self, blocks: &[&Block]) -> Result<Vec<Vec<(Key, u64)>>, FileError> {
        let wanted: Vec<(u64, u64)> = blocks.iter().filter_map(|b| self.index_at(b)).collect();
        let mut read = self.disk.read_many(&wanted)?.into_iter();
        let indexes: Vec<Option<Vec<u8>>> = blocks
            .iter()
            .map(|block| self.index_at(block).and_then(|_| read.next()))
            .collect();
        blocks
            .par_iter()
            .zip(indexes)
            .map(|(block, bytes)| match (self.index_at(block), bytes) {
                (Some((offset, _)), Some(bytes)) => self.index_times(block, offset, &bytes),
                _ => self.block_times(block),
            })
            .collect()
    }

    /// The channel and log time of every entry in `bytes`, the message indexes of
    /// `block`, read from `offset`.
    fn index_times(
        &self,
        block: &Block,
        offset: u64,
        bytes: &[u8],
    ) -> Result<Vec<(Key, u64)>, FileError> {
        let mut found = Vec::new();
        mcap::index_times(bytes, |key, time| found.push((key, time))).map_err(|damage| {
            self.disk.damaged(
                offset + damage.at as u64,
                format!(
                    "{}, in the message indexes of the chunk at byte {}",
                    damage.what, block.order
                ),
            )
        })?;
        Ok(found)
    }

    /// The channel and log time of every message in `block`, from its message indexes
    /// when the file keeps them, otherwise from its messages. Blocks.
    fn block_times(&self, block: &Block) -> Result<Vec<(Key, u64)>, FileError> {
        if let Some((offset, len)) = self.index_at(block) {
            let bytes = self.disk.read(offset, len)?;
            return self.index_times(block, offset, &bytes);
        }
        let mut found = Vec::new();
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
