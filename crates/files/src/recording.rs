//! One recording file, opened by its index.

use std::ops::RangeBounds;
use std::path::Path;
use std::sync::Arc;

use crate::disk::Disk;
use crate::index::Index;
use crate::read::{Kind, Reader};
use crate::remote::Http;
use crate::{
    FileError, Format, Message, Messages, Metadata, Summary, Times, Topics, bag, db3, mcap, ulog,
};

/// What opening a file finds: its index, for reading, and its summary, for showing.
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) index: Index,
    pub(crate) summary: Summary,
}

/// One recording, opened. Holds the file open and its index in memory, but none of its
/// messages. Reads with positioned reads, so it can be shared between threads, each
/// reading its own range at once.
#[derive(Debug)]
pub struct Recording {
    /// Shared with the threads that read blocks ahead for [`Recording::messages`].
    reader: Arc<Reader>,
    summary: Summary,
}

impl Recording {
    /// Opens the recording at `path`, telling its format by the bytes it starts with.
    ///
    /// Reads only its index (an MCAP file's summary; a bag's header, connections and
    /// chunk information; a ROS 2 bag's tables of topics and definitions, and the first
    /// and last of its messages by time) when it has one that can be used. Otherwise,
    /// and always for a ULog file, which has none, it reads the whole file through and
    /// indexes it in memory, and [`Summary::read_through`] says so, why, and what it
    /// cost. Blocks.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, FileError> {
        Self::read(Disk::open(path.as_ref())?)
    }

    /// Opens the recording at `url` over HTTP, as [`Recording::open`] opens a file, by
    /// range requests through one cache of pages shared by every read of it, as `options`
    /// say ([`Http`]). Opening an MCAP file or a bag fetches its first page and its index;
    /// a ULog file is fetched whole. A ROS 2 bag in SQLite cannot be read this way.
    /// [`Recording::path`] then gives the URL. Blocks.
    pub fn open_url(url: &str, options: &Http) -> Result<Self, FileError> {
        Self::read(Disk::remote(url, options)?)
    }

    /// Opens the recording `disk` holds, telling its format by the bytes it starts with.
    fn read(disk: Disk) -> Result<Self, FileError> {
        let longest = [mcap::MAGIC, bag::MAGIC, db3::MAGIC, ulog::MAGIC]
            .map(<[u8]>::len)
            .into_iter()
            .max();
        let start = disk.read(0, disk.len().min(longest.unwrap_or(0) as u64))?;
        let (kind, opened) = if start.starts_with(mcap::MAGIC) {
            (Kind::Mcap, mcap::open(&disk)?)
        } else if start.starts_with(bag::MAGIC) {
            (Kind::Bag, bag::open(&disk)?)
        } else if start.starts_with(db3::MAGIC) && disk.is_remote() {
            return Err(FileError::Unsupported {
                path: disk.path().to_owned(),
                what: "a ROS 2 bag in SQLite over HTTP; SQLite reads files on this computer".into(),
            });
        } else if start.starts_with(db3::MAGIC) {
            let (opened, database) = db3::open(&disk)?;
            (Kind::Db3(database), opened)
        } else if start.starts_with(ulog::MAGIC) {
            let (opened, layouts) = ulog::open(&disk)?;
            (Kind::Ulog(layouts), opened)
        } else {
            return Err(FileError::Unrecognised {
                path: disk.path().to_owned(),
            });
        };
        Ok(Self {
            reader: Arc::new(Reader {
                disk,
                kind,
                index: opened.index,
            }),
            summary: opened.summary,
        })
    }

    /// The file, or the URL it is read from.
    pub fn path(&self) -> &Path {
        self.reader.disk.path()
    }

    /// What kind of file it is.
    pub fn format(&self) -> Format {
        self.reader.format()
    }

    /// What it holds, as its index says, or as reading it through found.
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The messages on `topics` logged within `range` (nanoseconds since the Unix epoch),
    /// in log-time order. Reads nothing until it is iterated; then reads and decompresses
    /// only the blocks that can hold such messages, several at once on rayon's threads
    /// and ahead of need, within a budget of memory ([`Messages`] says how). Iterating
    /// blocks. The messages keep the file open, not the recording, so they can outlive it
    /// and be moved to another thread.
    pub fn messages(&self, topics: &Topics, range: impl RangeBounds<u64>) -> Messages {
        Messages::new(self.reader.clone(), topics, range)
    }

    /// The last message on each of `topics` logged at or before `at`, one per topic, in
    /// order of topic. A topic with nothing logged by then is left out. This is what a
    /// seek shows at once, including data published once and latched. Reads back from
    /// `at` only as far as each topic's latest message. Blocks.
    pub fn latest(&self, topics: &Topics, at: u64) -> Result<Vec<Message>, FileError> {
        self.reader.latest(topics, at)
    }

    /// When every message on each topic was logged, in order, by topic, without decoding
    /// any: from an MCAP file's message indexes where it keeps them, reading none of its
    /// chunks, and otherwise from its blocks, decompressed but not decoded, several at
    /// once on rayon's threads. Holds eight bytes per message. Blocks.
    pub fn times(&self) -> Result<Times, FileError> {
        self.reader.times()
    }

    /// Its metadata records (an MCAP file's; other formats have none), in the order the
    /// file holds them. Reads each, a few bytes, unless opening read the file through.
    /// Blocks.
    pub fn metadata(&self) -> Result<Vec<Metadata>, FileError> {
        self.reader.metadata()
    }

    /// Its reader, for reading across several recordings at once.
    pub(crate) fn reader(&self) -> &Reader {
        &self.reader
    }
}
