//! Reading messages through a file's index, the same for every format: the blocks a
//! query needs are read and decompressed, several at once on rayon's threads, and merged
//! by log time; the latest message on each topic is found by reading back from a time.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};
use std::ops::{Bound, RangeBounds};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use bytes::Bytes;

use crate::compression::{Undone, decompress};
use crate::disk::Disk;
use crate::index::{Block, Index, Key, Meta, Stored};
use crate::{FileError, Format, Message, Metadata, Topics, bag, db3, mcap, ulog};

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
    pub(crate) kind: Kind,
    pub(crate) index: Index,
}

/// What kind of file is read, with what reading it needs beyond its index.
#[derive(Debug)]
pub(crate) enum Kind {
    Mcap,
    Bag,
    /// A ROS 2 bag, read through its database.
    Db3(db3::Database),
    /// A ULog file, its samples read by their subscriptions' layouts.
    Ulog(ulog::Layouts),
}

impl Reader {
    /// What kind of file it is.
    pub(crate) fn format(&self) -> Format {
        match self.kind {
            Kind::Mcap => Format::Mcap,
            Kind::Bag => Format::Bag,
            Kind::Db3(_) => Format::Db3,
            Kind::Ulog(_) => Format::Ulog,
        }
    }

    /// The file's metadata records, in the order it holds them, each read where the
    /// summary says it is unless reading the file through found it already. Blocks.
    pub(crate) fn metadata(&self) -> Result<Vec<Metadata>, FileError> {
        self.index
            .metadata
            .iter()
            .map(|meta| match meta {
                Meta::Held(record) => Ok(record.clone()),
                &Meta::At { offset, len } => mcap::metadata_at(&self.disk, offset, len),
            })
            .collect()
    }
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
    /// A block's bytes, decompressed. A block that can be read for some channels only (a
    /// ROS 2 bag's) holds those of `keys` (every channel when `None`); others hold all
    /// their channels. Blocks.
    pub(crate) fn load(
        &self,
        block: &Block,
        keys: Option<&BTreeSet<Key>>,
    ) -> Result<Bytes, FileError> {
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
            Stored::Rows { from, to, .. } => match &self.kind {
                Kind::Db3(database) => db3::load(database, &self.disk, *from, *to, keys),
                // Only a ROS 2 bag's index has rows, and its reader has its database.
                _ => Err(self
                    .disk
                    .damaged(block.order, "rows of a database in a file that is not one")),
            },
        }
    }

    /// Calls `each` with every message in a block's bytes, in the order they are stored.
    pub(crate) fn walk(
        &self,
        block: &Block,
        plain: &Bytes,
        each: impl FnMut(Raw),
    ) -> Result<(), FileError> {
        match &self.kind {
            Kind::Mcap => mcap::walk(plain, each),
            Kind::Bag => bag::walk(plain, each),
            Kind::Db3(_) => db3::walk(plain, each),
            Kind::Ulog(layouts) => ulog::walk(layouts, plain, each),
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
        if let Kind::Db3(database) = &self.kind {
            return self.latest_in(database, &wanted, at);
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
            let plain = self.load(block, Some(&keys))?;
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

    /// The last message on each topic of `wanted` logged at or before `at`, by topic, in
    /// a ROS 2 bag, asking its database for each channel's. Blocks.
    fn latest_in(
        &self,
        database: &db3::Database,
        wanted: &BTreeMap<Key, &str>,
        at: u64,
    ) -> Result<Vec<Message>, FileError> {
        let mut best: BTreeMap<&str, (u64, i64, Message)> = BTreeMap::new();
        for (key, channel) in &self.index.channels {
            let Some(&topic) = wanted.get(key) else {
                continue;
            };
            let Some(found) = db3::latest(database, &self.disk, *key, at)? else {
                continue;
            };
            if best
                .get(topic)
                .is_none_or(|(time, id, _)| (*time, *id) < (found.time, found.id))
            {
                let message = Message {
                    channel: channel.clone(),
                    log_time: found.time,
                    publish_time: found.time,
                    data: found.data,
                };
                best.insert(topic, (found.time, found.id, message));
            }
        }
        Ok(best.into_values().map(|(_, _, message)| message).collect())
    }
}

/// The latest message found on a topic so far, and where.
struct Found<'a> {
    /// Its log time, its block's order in the file, and its place in its block.
    rank: (u64, u64, usize),
    raw: Raw,
    block: &'a Block,
}

/// How many bytes of decompressed blocks a read may hold ahead of the messages it has
/// returned, unless told otherwise ([`Messages::read_ahead`]): enough for a few ordinary
/// chunks a core (MCAP writers close a chunk at a megabyte or a few, rosbag at 768 KB).
/// Measured on an 8-core laptop reading a topic over a whole 3 GB file, 16, 32 and
/// 64 MiB were equally quick and the process peaked at about 80, 90 and 145 MB; with
/// 4 MiB it took three times as long.
pub const READ_AHEAD: u64 = 32 << 20;

/// What a bag's chunk is taken to hold before it is read, since a bag's index gives no
/// sizes: rosbag closes a chunk once it holds 768 KB. Once read, its real size counts.
const UNREAD_BAG_CHUNK: u64 = 1 << 20;

/// Which messages a read wants, shared with the threads that read its blocks.
#[derive(Debug)]
struct Want {
    keys: Option<BTreeSet<Key>>,
    lo: u64,
    hi: u64,
}

impl Want {
    fn wants(&self, raw: &Raw) -> bool {
        (self.lo..=self.hi).contains(&raw.log_time)
            && self
                .keys
                .as_ref()
                .is_none_or(|keys| keys.contains(&raw.key))
    }
}

/// A block read: the messages wanted from it, in log-time order, and how many bytes it
/// decompressed to, which those messages keep alive.
#[derive(Debug)]
struct Loaded {
    messages: Vec<Message>,
    plain: u64,
}

/// Reads block `i` and keeps the messages `want` asks for, in log-time order. Blocks.
fn load(reader: &Reader, want: &Want, i: usize) -> Result<Loaded, FileError> {
    let block = &reader.index.blocks[i];
    let plain = reader.load(block, want.keys.as_ref())?;
    let mut found = Vec::new();
    reader.walk(block, &plain, |raw| {
        if want.wants(&raw) {
            found.push(raw);
        }
    })?;
    let mut messages = found
        .into_iter()
        .map(|raw| reader.message(block, raw))
        .collect::<Result<Vec<_>, _>>()?;
    // Stable, so messages logged at the same time keep the order the file has them in.
    messages.sort_by_key(|m| m.log_time);
    Ok(Loaded {
        messages,
        plain: u64::try_from(plain.len()).unwrap_or(u64::MAX),
    })
}

/// A block handed to another thread to read before it is needed.
struct Ahead {
    block: usize,
    /// What it counts against the budget until it is read: its decompressed size, or a
    /// guess at it.
    cost: u64,
    /// Set by whichever comes first: the thread that reads the block, or the reader of
    /// messages taking it back because no thread had begun it.
    claimed: Arc<AtomicBool>,
    done: Receiver<Result<Loaded, FileError>>,
}

impl Ahead {
    /// Starts reading block `i` on rayon's pool: the one this is called in, or the
    /// global one.
    fn start(reader: &Arc<Reader>, want: &Arc<Want>, i: usize, cost: u64) -> Self {
        let claimed = Arc::new(AtomicBool::new(false));
        let (send, done) = mpsc::sync_channel(1);
        let (reader, want, task) = (reader.clone(), want.clone(), claimed.clone());
        rayon::spawn_fifo(move || {
            if task.swap(true, Ordering::AcqRel) {
                return;
            }
            // Nothing receives when the messages were dropped before the block was read,
            // and then nothing wants it.
            let _ = send.send(load(&reader, &want, i));
        });
        Self {
            block: i,
            cost,
            claimed,
            done,
        }
    }

    /// The block, read. Reads it here if no thread has begun it, rather than wait for one
    /// to come free: so a read never waits on work queued behind it, even from inside a
    /// pool whose threads are all busy. Blocks.
    fn take(self, reader: &Reader, want: &Want) -> Result<Loaded, FileError> {
        if !self.claimed.swap(true, Ordering::AcqRel) {
            return load(reader, want, self.block);
        }
        // The thread that began it always sends, unless it panicked and a pool that does
        // not abort on panics let it go; then it is read again here.
        self.done
            .recv()
            .unwrap_or_else(|_| load(reader, want, self.block))
    }

    /// Makes sure no thread begins the block.
    fn cancel(&self) {
        self.claimed.store(true, Ordering::Release);
    }
}

/// The messages of one block not yet returned, in log-time order.
struct Queue {
    messages: VecDeque<Message>,
    /// The bytes its block decompressed to, held until its last message is returned.
    cost: u64,
}

/// The messages of a file on some topics over some time, in log-time order. Of messages
/// logged at the same time, those earlier in the file come first.
///
/// Reads nothing until it is first asked for a message. Then it reads the blocks the
/// messages are in, decompressing them on rayon's thread pool (the one it is used in, or
/// the global one), several at once and ahead of need, in the order they will be wanted.
/// Each step waits for the block it needs, so iterating blocks; a block no thread has
/// begun by then is read on the calling thread instead of waited for.
///
/// What it holds is bounded by its read-ahead ([`READ_AHEAD`] unless set by
/// [`Messages::read_ahead`]): the decompressed bytes of blocks read ahead and of blocks
/// whose messages are not all returned yet stay under it. Two things go over it, as they
/// must: one block is always read however large it is, and blocks that overlap in time
/// are all held until the messages between them are returned. While a block is being
/// decompressed, its compressed bytes are held too, one block per thread at most.
///
/// An error ends the iteration, in its place: every message before the block that failed
/// is returned first, and nothing after. Blocks read ahead past it are dropped.
pub struct Messages {
    reader: Arc<Reader>,
    want: Arc<Want>,
    /// Blocks not yet begun, the earliest-starting last.
    pending: Vec<usize>,
    /// Blocks handed to other threads, in the order they will be needed: each before
    /// every block still in `pending`.
    ahead: VecDeque<Ahead>,
    /// The decompressed bytes of the blocks in `ahead` and in `queues`, as far as known.
    held: u64,
    /// How far `held` may grow by reading ahead.
    budget: u64,
    started: bool,
    /// The messages of the blocks read and not yet returned.
    queues: Vec<Queue>,
    /// Queues emptied, to be used again.
    free: Vec<usize>,
    /// The front of each queue that holds any: its log time, its block's order, which.
    fronts: BinaryHeap<Reverse<(u64, u64, usize)>>,
    failed: bool,
}

impl Messages {
    pub(crate) fn new(reader: Arc<Reader>, topics: &Topics, range: impl RangeBounds<u64>) -> Self {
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
            want: Arc::new(Want { keys, lo, hi }),
            reader,
            pending,
            ahead: VecDeque::new(),
            held: 0,
            budget: READ_AHEAD,
            started: false,
            queues: Vec::new(),
            free: Vec::new(),
            fronts: BinaryHeap::new(),
            failed: false,
        }
    }

    /// Reads ahead by at most `bytes` of decompressed blocks instead of [`READ_AHEAD`].
    /// Zero reads one block at a time, on the calling thread, only when it is needed.
    /// Takes effect from the next block read.
    #[must_use]
    pub fn read_ahead(mut self, bytes: u64) -> Self {
        self.budget = bytes;
        self
    }

    /// How far it may read ahead.
    #[cfg(test)]
    pub(crate) fn budget(&self) -> u64 {
        self.budget
    }

    /// What block `i` counts against the budget before it is read.
    fn cost(&self, i: usize) -> u64 {
        self.reader.index.blocks[i]
            .plain()
            .unwrap_or(UNREAD_BAG_CHUNK)
    }

    /// Hands blocks to other threads, in the order they will be needed, while the budget
    /// allows. When nothing is held, one block is begun whatever its size.
    fn read_ahead_more(&mut self) {
        if self.budget == 0 {
            return;
        }
        while let Some(&i) = self.pending.last() {
            let cost = self.cost(i);
            if self.held > 0 && self.held.saturating_add(cost) > self.budget {
                break;
            }
            self.pending.pop();
            self.ahead
                .push_back(Ahead::start(&self.reader, &self.want, i, cost));
            self.held = self.held.saturating_add(cost);
        }
    }

    /// The block to read next, if any is left.
    fn upcoming(&self) -> Option<usize> {
        self.ahead
            .front()
            .map(|ahead| ahead.block)
            .or_else(|| self.pending.last().copied())
    }

    /// Reads the next block, waiting for it if it was read ahead, and queues the messages
    /// in it that were asked for. Blocks.
    fn read_upcoming(&mut self) -> Result<(), FileError> {
        let (i, cost, loaded) = match self.ahead.pop_front() {
            Some(ahead) => (
                ahead.block,
                ahead.cost,
                ahead.take(&self.reader, &self.want),
            ),
            None => {
                let Some(i) = self.pending.pop() else {
                    return Ok(());
                };
                let cost = self.cost(i);
                self.held = self.held.saturating_add(cost);
                (i, cost, load(&self.reader, &self.want, i))
            }
        };
        let Loaded { messages, plain } = loaded?;
        // Now that it is read, what it really holds counts instead of what it was taken to.
        self.held = self.held.saturating_sub(cost);
        let order = self.reader.index.blocks[i].order;
        if let Some(first) = messages.first().map(|m| m.log_time) {
            self.held = self.held.saturating_add(plain);
            let queue = Queue {
                messages: VecDeque::from(messages),
                cost: plain,
            };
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
            self.fronts.push(Reverse((first, order, slot)));
        }
        self.read_ahead_more();
        Ok(())
    }

    /// Ends the iteration after an error, so no thread reads further.
    fn fail(&mut self, error: FileError) -> Option<Result<Message, FileError>> {
        self.failed = true;
        for ahead in self.ahead.drain(..) {
            ahead.cancel();
        }
        self.pending.clear();
        Some(Err(error))
    }
}

impl Drop for Messages {
    fn drop(&mut self) {
        for ahead in &self.ahead {
            ahead.cancel();
        }
    }
}

impl Iterator for Messages {
    type Item = Result<Message, FileError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        if !self.started {
            self.started = true;
            self.read_ahead_more();
        }
        // Every block that starts no later than the earliest message queued could hold
        // one earlier still, or one logged at the same time earlier in the file.
        while let Some(next) = self.upcoming() {
            let start = self.reader.index.blocks[next].start;
            if self
                .fronts
                .peek()
                .is_some_and(|Reverse((earliest, _, _))| *earliest < start)
            {
                break;
            }
            if let Err(error) = self.read_upcoming() {
                return self.fail(error);
            }
        }
        let Reverse((_, order, slot)) = self.fronts.pop()?;
        let queue = &mut self.queues[slot];
        let message = queue.messages.pop_front()?;
        match queue.messages.front() {
            Some(next) => self.fronts.push(Reverse((next.log_time, order, slot))),
            None => {
                self.held = self.held.saturating_sub(queue.cost);
                self.free.push(slot);
                self.read_ahead_more();
            }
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
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::Recording;

    /// A recording of `count` messages of 1,000 bytes on one topic, one a nanosecond, in
    /// zstd chunks of about `chunk` bytes.
    fn written(count: u64, chunk: u64) -> (tempfile::TempDir, Recording) {
        written_with(count, chunk, ::mcap::WriteOptions::new(), |_| 0)
    }

    /// A recording as [`written`], the first half on `/blob` and the rest on `/second`,
    /// with no message indexes, so the file does not say which chunks hold which topic.
    fn written_in_halves(count: u64, chunk: u64) -> (tempfile::TempDir, Recording) {
        let options = ::mcap::WriteOptions::new().emit_message_indexes(false);
        written_with(count, chunk, options, |i| usize::from(i >= count / 2))
    }

    fn written_with(
        count: u64,
        chunk: u64,
        options: ::mcap::WriteOptions,
        topic: impl Fn(u64) -> usize,
    ) -> (tempfile::TempDir, Recording) {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("blocks.mcap");
        let file = std::io::BufWriter::new(std::fs::File::create(&path).expect("created"));
        let mut writer = ::mcap::Writer::with_options(
            file,
            options
                .chunk_size(Some(chunk))
                .compression(Some(::mcap::Compression::Zstd)),
        )
        .expect("writer");
        let schema = writer
            .add_schema("Blob", "jsonschema", b"{}")
            .expect("schema");
        let channels = ["/blob", "/second"].map(|name| {
            writer
                .add_channel(schema, name, "json", &BTreeMap::new())
                .expect("channel")
        });
        for i in 0..count {
            let header = ::mcap::records::MessageHeader {
                channel_id: channels[topic(i)],
                sequence: 0,
                log_time: i,
                publish_time: i,
            };
            writer
                .write_to_known_channel(&header, &[i as u8; 1_000])
                .expect("written");
        }
        writer.finish().expect("finished");
        let recording = Recording::open(&path).expect("opens");
        (folder, recording)
    }

    fn one_thread() -> rayon::ThreadPool {
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("a pool")
    }

    fn log_times(messages: impl Iterator<Item = Result<Message, FileError>>) -> Vec<u64> {
        messages.map(|m| m.expect("reads").log_time).collect()
    }

    #[test]
    fn reading_ahead_should_hold_no_more_than_its_budget() {
        let (_folder, recording) = written(200, 4_096);
        let mut messages = recording.messages(&Topics::All, ..).read_ahead(20_000);
        let mut over = Vec::new();

        while let Some(message) = messages.next() {
            message.expect("reads");
            if messages.held > 20_000 {
                over.push(messages.held);
            }
        }

        assert_eq!(over, Vec::<u64>::new());
    }

    /// Whether, after every message, the blocks begun fill the budget: no block is left
    /// to begin, or the next would not fit.
    fn keeps_budget_full(mut messages: Messages, budget: u64) -> Vec<(u64, u64)> {
        messages = messages.read_ahead(budget);
        let mut short = Vec::new();
        while let Some(message) = messages.next() {
            message.expect("reads");
            if let Some(&next) = messages.pending.last()
                && messages.held + messages.cost(next) <= budget
            {
                short.push((messages.held, messages.cost(next)));
            }
        }
        short
    }

    #[test]
    fn reading_ahead_should_keep_its_budget_full() {
        let (_folder, recording) = written(200, 4_096);

        let short = keeps_budget_full(recording.messages(&Topics::All, ..), 20_000);

        assert_eq!(short, Vec::new());
    }

    #[test]
    fn reading_ahead_should_keep_its_budget_full_past_blocks_that_hold_nothing_wanted() {
        let (_folder, recording) = written_in_halves(200, 4_096);

        let short = keeps_budget_full(recording.messages(&Topics::only(["/second"]), ..), 20_000);

        assert_eq!(short, Vec::new());
    }

    #[test]
    fn reading_ahead_should_keep_its_budget_full_as_bag_chunks_turn_out_smaller() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bags/plain.bag");
        let recording = Recording::open(&path).expect("opens");

        let short = keeps_budget_full(recording.messages(&Topics::All, ..), 3 << 20);

        assert_eq!(short, Vec::new());
    }

    #[test]
    fn a_bag_should_be_read_ahead_by_a_guess_at_the_size_of_its_chunks() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bags/plain.bag");
        let recording = Recording::open(&path).expect("opens");
        let mut messages = recording
            .messages(&Topics::All, ..)
            .read_ahead(3 * UNREAD_BAG_CHUNK);

        messages.read_ahead_more();

        assert_eq!(messages.ahead.len(), 3);
    }

    #[test]
    fn a_ros_2_bag_should_be_read_ahead_by_a_guess_at_the_size_of_its_spans() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("spans.db3");
        db3::write_test_bag(&path, 5_000, 2_000);
        let recording = Recording::open(&path).expect("opens");
        let guess = recording.messages(&Topics::All, ..).cost(0);
        let mut messages = recording.messages(&Topics::All, ..).read_ahead(3 * guess);

        messages.read_ahead_more();

        assert_eq!(messages.ahead.len(), 3);
    }

    #[test]
    fn one_block_should_be_begun_ahead_whatever_its_size_when_nothing_is_held() {
        let (_folder, recording) = written(200, 4_096);
        let mut messages = recording.messages(&Topics::All, ..).read_ahead(1);

        messages.read_ahead_more();

        assert_eq!(messages.ahead.len(), 1);
    }

    #[test]
    fn no_read_ahead_should_begin_no_block_on_another_thread() {
        let (_folder, recording) = written(200, 4_096);
        let mut messages = recording.messages(&Topics::All, ..).read_ahead(0);
        let mut most_ahead = 0;

        while let Some(message) = messages.next() {
            message.expect("reads");
            most_ahead = most_ahead.max(messages.ahead.len());
        }

        assert_eq!(most_ahead, 0);
    }

    #[test]
    fn a_block_larger_than_the_budget_should_still_be_read() {
        let (_folder, recording) = written(200, 4_096);

        let read = log_times(recording.messages(&Topics::All, ..).read_ahead(1));

        assert_eq!(read, (0..200).collect::<Vec<_>>());
    }

    #[test]
    fn nothing_should_be_held_once_every_message_is_returned() {
        let (_folder, recording) = written(200, 4_096);
        let mut messages = recording.messages(&Topics::All, ..);

        while messages.next().is_some() {}

        assert_eq!(messages.held, 0);
    }

    #[test]
    fn a_bag_chunk_should_count_what_it_decompressed_to_once_read() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bags/plain.bag");
        let recording = Recording::open(&path).expect("opens");
        let mut messages = recording.messages(&Topics::All, ..).read_ahead(0);
        let first = messages.upcoming().expect("a block");

        messages.read_upcoming().expect("reads");

        let Stored::BagChunk { pos } = messages.reader.index.blocks[first].stored else {
            panic!("a bag chunk");
        };
        let plain = bag::load_chunk(&messages.reader.disk, pos).expect("reads");
        assert_eq!(messages.held, plain.len() as u64);
    }

    #[test]
    fn a_thread_should_not_begin_a_block_cancelled_before_it_came_to_it() {
        let (_folder, recording) = written(20, 4_096);
        let messages = recording.messages(&Topics::All, ..);

        // The pool's one thread is busy with this closure, so it comes to the block only
        // after the closure ends, by when the block is cancelled.
        let ahead = one_thread().install(|| {
            let ahead = Ahead::start(&messages.reader, &messages.want, 0, 1);
            ahead.cancel();
            ahead
        });

        assert!(ahead.done.recv().is_err(), "the block was read");
    }

    #[test]
    fn dropping_the_messages_should_cancel_every_block_not_yet_begun() {
        let (_folder, recording) = written(200, 4_096);

        let claims = one_thread().install(|| {
            let mut messages = recording.messages(&Topics::All, ..).read_ahead(20_000);
            messages.next();
            let claims: Vec<_> = messages.ahead.iter().map(|a| a.claimed.clone()).collect();
            drop(messages);
            claims
        });

        assert!(
            !claims.is_empty() && claims.iter().all(|c| c.load(Ordering::Acquire)),
            "{claims:?}"
        );
    }

    #[test]
    fn an_error_should_cancel_every_block_read_ahead() {
        let (_folder, recording) = written(200, 4_096);
        let mut bytes = std::fs::read(recording.path()).expect("read");
        let stored = recording.messages(&Topics::All, ..).reader.index.blocks[3]
            .stored
            .clone();
        let Stored::At { offset, len, .. } = stored else {
            panic!("an MCAP chunk");
        };
        let (offset, len) = (offset as usize, len as usize);
        bytes[offset..offset + len].fill(0xff);
        std::fs::write(recording.path(), bytes).expect("damaged");

        // Read while the messages are still there, since dropping them cancels too.
        let cancelled = one_thread().install(|| {
            let mut messages = recording.messages(&Topics::All, ..).read_ahead(20_000);
            loop {
                let claims: Vec<_> = messages.ahead.iter().map(|a| a.claimed.clone()).collect();
                match messages.next() {
                    Some(Ok(_)) => {}
                    Some(Err(_)) => {
                        break claims
                            .iter()
                            .map(|c| c.load(Ordering::Acquire))
                            .collect::<Vec<_>>();
                    }
                    None => panic!("the damage was not found"),
                }
            }
        });

        assert!(
            cancelled.len() > 1 && cancelled.iter().all(|&c| c),
            "{cancelled:?}"
        );
    }

    #[test]
    fn a_read_from_the_only_thread_of_a_pool_should_read_the_blocks_itself() {
        let (folder, recording) = written(200, 4_096);
        let (send, read) = mpsc::channel();

        // On another thread, so a read that waits on itself fails the test, not hangs it.
        std::thread::spawn(move || {
            let _folder = folder;
            let count = one_thread().install(|| recording.messages(&Topics::All, ..).count());
            send.send(count)
        });

        assert_eq!(read.recv_timeout(Duration::from_secs(60)), Ok(200));
    }

    #[test]
    fn messages_should_be_able_to_move_to_another_thread() {
        fn sendable<T: Send>(_: &T) {}
        let (_folder, recording) = written(1, 4_096);

        sendable(&recording.messages(&Topics::All, ..));
    }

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
