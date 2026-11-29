//! One recording file, opened by its index.

use std::ops::RangeBounds;
use std::path::Path;

use crate::disk::Disk;
use crate::index::Index;
use crate::read::Reader;
use crate::{FileError, Format, Message, Messages, Summary, Topics, bag, mcap};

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
    reader: Reader,
    summary: Summary,
}

impl Recording {
    /// Opens the recording at `path`, telling its format by the bytes it starts with.
    ///
    /// Reads only its index (an MCAP file's summary; a bag's header, connections and
    /// chunk information) when it has one that can be used. Otherwise it reads the whole
    /// file through and indexes it in memory, and [`Summary::read_through`] says so, why,
    /// and what it cost. Blocks.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, FileError> {
        let disk = Disk::open(path.as_ref())?;
        let start = disk.read(0, disk.len().min(bag::MAGIC.len() as u64))?;
        let (format, opened) = if start.starts_with(mcap::MAGIC) {
            (Format::Mcap, mcap::open(&disk)?)
        } else if start.starts_with(bag::MAGIC) {
            (Format::Bag, bag::open(&disk)?)
        } else {
            return Err(FileError::Unrecognised {
                path: path.as_ref().to_owned(),
            });
        };
        Ok(Self {
            reader: Reader {
                disk,
                format,
                index: opened.index,
            },
            summary: opened.summary,
        })
    }

    /// The file.
    pub fn path(&self) -> &Path {
        self.reader.disk.path()
    }

    /// What kind of file it is.
    pub fn format(&self) -> Format {
        self.reader.format
    }

    /// What it holds, as its index says, or as reading it through found.
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The messages on `topics` logged within `range` (nanoseconds since the Unix epoch),
    /// in log-time order. Reads nothing until it is iterated; then reads and decompresses
    /// only the blocks that can hold such messages, one at a time, so iterating blocks.
    pub fn messages(&self, topics: &Topics, range: impl RangeBounds<u64>) -> Messages<'_> {
        Messages::new(&self.reader, topics, range)
    }

    /// The last message on each of `topics` logged at or before `at`, one per topic, in
    /// order of topic. A topic with nothing logged by then is left out. This is what a
    /// seek shows at once, including data published once and latched. Reads back from
    /// `at` only as far as each topic's latest message. Blocks.
    pub fn latest(&self, topics: &Topics, at: u64) -> Result<Vec<Message>, FileError> {
        self.reader.latest(topics, at)
    }
}
