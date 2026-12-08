//! A recording's message indexes, kept as one object beside it at upload, so a reader
//! that wants every message's time (a timeline's first tracks) fetches one object
//! instead of a range per chunk. That pays where a reader cannot ask for many ranges in
//! one request, as with a presigned link to S3 or MinIO, which answer one range at a time:
//! about 1,300 requests for a 1 GB recording in MCAP's default chunks.
//!
//! The message index records are taken from the file as it arrives, by walking its
//! records ([`Walker`]): each record says how long it is, so a chunk is skipped unread
//! and only the indexes after it are kept. Nothing is read back from the bucket.
//!
//! The object is an extract of the file: the runs of bytes it holds, each where it was
//! in the file, in order. `disrupt-files` reads it (`remote.rs`, `Extract`) and serves
//! any range it holds from it. Its layout, all little-endian:
//!
//! ```text
//! "DIX1"            4 bytes
//! file length       u64: the file it was cut from, which a reader checks
//! runs              u32
//! per run           u64 offset in the file, u64 length
//! the runs' bytes   one after another, in the same order
//! ```

use mcap::records::op;

/// What the object starts with.
pub(crate) const MAGIC: &[u8; 4] = b"DIX1";
/// The most bytes of indexes kept for one recording; a file with more keeps none, and is
/// read by range as any other. About 6 TB of recording in MCAP's default chunks.
const MOST: u64 = 1 << 30;
/// A record's opcode and length.
const RECORD_HEAD: usize = 9;
/// MCAP's magic bytes, at the start of the file.
const FILE_MAGIC: usize = 8;

/// Where the walk is in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// In the magic bytes, this many left.
    Magic(usize),
    /// In a record's opcode and length, this many read into `head`.
    Head(usize),
    /// In a record not kept, this many bytes left.
    Skip(u64),
    /// In a message index record, this many bytes left.
    Take(u64),
}

/// Walks an MCAP file's records as its bytes arrive and keeps its message index records,
/// joined into runs where they sit side by side.
#[derive(Debug)]
pub(crate) struct Walker {
    state: State,
    head: [u8; RECORD_HEAD],
    /// How far into the file the walk is.
    at: u64,
    /// Where each run starts in the file, and its bytes.
    runs: Vec<(u64, Vec<u8>)>,
    /// Where the message index record being taken starts.
    taking: u64,
    kept: u64,
    /// Whether it kept more than [`MOST`] and gave up.
    full: bool,
}

impl Default for Walker {
    fn default() -> Self {
        Self {
            state: State::Magic(FILE_MAGIC),
            head: [0; RECORD_HEAD],
            at: 0,
            runs: Vec::new(),
            taking: 0,
            kept: 0,
            full: false,
        }
    }
}

impl Walker {
    /// Walks the next bytes of the file.
    pub(crate) fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let used = match self.state {
                State::Magic(left) => {
                    let used = left.min(bytes.len());
                    self.state = if used == left {
                        State::Head(0)
                    } else {
                        State::Magic(left - used)
                    };
                    used
                }
                State::Head(have) => {
                    let used = (RECORD_HEAD - have).min(bytes.len());
                    self.head[have..have + used].copy_from_slice(&bytes[..used]);
                    if have + used == RECORD_HEAD {
                        let len = self.head[1..].try_into().map_or(0, u64::from_le_bytes);
                        if self.head[0] == op::MESSAGE_INDEX {
                            let start = self.at + used as u64 - RECORD_HEAD as u64;
                            let head = self.head;
                            self.taking = start;
                            self.keep(start, &head);
                            self.state = State::Take(len);
                        } else {
                            self.state = State::Skip(len);
                        }
                        if len == 0 {
                            self.state = State::Head(0);
                        }
                    } else {
                        self.state = State::Head(have + used);
                    }
                    used
                }
                State::Skip(left) | State::Take(left) => {
                    let used = usize::try_from(left).map_or(bytes.len(), |l| l.min(bytes.len()));
                    if matches!(self.state, State::Take(_)) {
                        let start = self.at;
                        self.keep(start, &bytes[..used]);
                    }
                    let left = left - used as u64;
                    self.state = match (self.state, left) {
                        (_, 0) => State::Head(0),
                        (State::Take(_), left) => State::Take(left),
                        (_, left) => State::Skip(left),
                    };
                    used
                }
            };
            self.at += used as u64;
            bytes = &bytes[used..];
        }
    }

    /// Keeps `bytes`, which were at `start` in the file.
    fn keep(&mut self, start: u64, bytes: &[u8]) {
        if self.full {
            return;
        }
        self.kept += bytes.len() as u64;
        if self.kept > MOST {
            self.full = true;
            self.runs = Vec::new();
            return;
        }
        match self.runs.last_mut() {
            Some((at, run)) if *at + run.len() as u64 == start => run.extend_from_slice(bytes),
            _ => self.runs.push((start, bytes.to_vec())),
        }
    }

    /// The extract of a file `len` bytes long, or `None` when it has no message indexes
    /// or too many to keep.
    pub(crate) fn finish(self, len: u64) -> Option<Vec<u8>> {
        if self.full || self.runs.is_empty() {
            return None;
        }
        let mut runs = self.runs;
        // A record the file ends inside of was not a message index after all.
        if matches!(self.state, State::Take(left) if left > 0)
            && let Some((at, run)) = runs.last_mut()
        {
            run.truncate(usize::try_from(self.taking - *at).unwrap_or(0));
            if run.is_empty() {
                runs.pop();
            }
        }
        if runs.is_empty() {
            return None;
        }
        let count = u32::try_from(runs.len()).ok()?;
        let body: usize = runs.iter().map(|(_, bytes)| bytes.len()).sum();
        let mut out = Vec::with_capacity(16 + runs.len() * 16 + body);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for (at, bytes) in &runs {
            out.extend_from_slice(&at.to_le_bytes());
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        }
        for (_, bytes) in &runs {
            out.extend_from_slice(bytes);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "tests")]

    use super::*;
    use crate::index::tests::mcap_file;

    /// The runs an extract holds, as (offset, bytes).
    fn runs(extract: &[u8]) -> (u64, Vec<(u64, Vec<u8>)>) {
        assert_eq!(&extract[..4], MAGIC);
        let u64_at = |at: usize| u64::from_le_bytes(extract[at..at + 8].try_into().expect("8"));
        let len = u64_at(4);
        let count = u32::from_le_bytes(extract[12..16].try_into().expect("4")) as usize;
        let mut body = 16 + count * 16;
        let mut out = Vec::new();
        for i in 0..count {
            let (offset, n) = (u64_at(16 + i * 16), u64_at(24 + i * 16) as usize);
            out.push((offset, extract[body..body + n].to_vec()));
            body += n;
        }
        assert_eq!(body, extract.len());
        (len, out)
    }

    fn walked(bytes: &[u8], piece: usize) -> Option<Vec<u8>> {
        let mut walker = Walker::default();
        for part in bytes.chunks(piece) {
            walker.feed(part);
        }
        walker.finish(bytes.len() as u64)
    }

    #[test]
    fn every_chunks_message_indexes_should_be_kept_where_the_file_has_them() {
        let bytes = mcap_file(10, 4096);
        let index = crate::index::tests::index_of_file(&bytes);

        let (len, runs) = runs(&walked(&bytes, 1 << 16).expect("an extract"));

        assert_eq!(len, bytes.len() as u64);
        assert_eq!(runs.len(), index.chunks.len());
        for (chunk, (offset, run)) in index.chunks.iter().zip(&runs) {
            let first = *chunk.message_indexes.values().min().expect("indexes");
            assert_eq!(*offset, first);
            assert_eq!(run.len() as u64, chunk.message_index_length);
            assert_eq!(&bytes[first as usize..][..run.len()], &run[..]);
        }
    }

    #[test]
    fn the_extract_should_not_depend_on_how_the_file_arrived() {
        let bytes = mcap_file(3, 2048);

        let whole = walked(&bytes, bytes.len());

        for piece in [1, 7, 9, 4096] {
            assert_eq!(walked(&bytes, piece), whole, "pieces of {piece}");
        }
    }

    #[test]
    fn a_file_without_message_indexes_should_have_no_extract() {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut writer = mcap::Writer::with_options(
            &mut out,
            mcap::WriteOptions::new().emit_message_indexes(false),
        )
        .expect("writer");
        let channel = writer
            .add_channel(0, "/x", "json", &Default::default())
            .expect("channel");
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: 1,
                    publish_time: 1,
                },
                b"{}",
            )
            .expect("written");
        writer.finish().expect("finished");
        drop(writer);

        assert_eq!(walked(&out.into_inner(), 100), None);
    }

    #[test]
    fn a_run_the_file_ends_inside_of_should_be_left_out() {
        let mut walker = Walker::default();
        walker.feed(&[0; FILE_MAGIC]);
        // A message index record that says it is longer than what follows.
        walker.feed(&[op::MESSAGE_INDEX]);
        walker.feed(&100u64.to_le_bytes());
        walker.feed(&[1, 2, 3]);

        assert_eq!(walker.finish(20), None);
    }

    #[test]
    fn a_record_the_file_ends_inside_of_should_leave_those_before_it() {
        let mut walker = Walker::default();
        walker.feed(&[0; FILE_MAGIC]);
        let mut whole = vec![op::MESSAGE_INDEX];
        whole.extend_from_slice(&2u64.to_le_bytes());
        whole.extend_from_slice(&[7, 7]);
        walker.feed(&whole);
        walker.feed(&[op::MESSAGE_INDEX]);
        walker.feed(&100u64.to_le_bytes());
        walker.feed(&[1, 2, 3]);

        let (_, kept) = runs(&walker.finish(31).expect("an extract"));

        assert_eq!(kept, [(FILE_MAGIC as u64, whole)]);
    }
}
