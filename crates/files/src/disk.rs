//! The file a recording is read from: on this computer, by positioned reads, which need
//! no cursor and so can be made from any thread at once, or over HTTP, by range requests
//! through one cache of pages ([`crate::remote`]). Either is read through from one place
//! to its end in large steps.

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::FileError;
use crate::remote::{Http, Remote};

/// Reading a file through goes in large steps, so the disk sees few, long reads.
const THROUGH_BUFFER: usize = 1 << 20;

/// An open file and what it was opened as.
#[derive(Debug)]
pub(crate) struct Disk {
    source: Source,
    /// The file, or for a remote one its URL.
    path: PathBuf,
    len: u64,
}

/// Where a file's bytes come from.
#[derive(Debug)]
enum Source {
    File(File),
    /// Boxed, since it holds its cache and client and a file holds a handle.
    Remote(Box<Remote>),
}

impl Disk {
    /// Opens `path` for reading. Blocks.
    pub(crate) fn open(path: &Path) -> Result<Self, FileError> {
        let io = |source| FileError::Io {
            path: path.to_owned(),
            source,
        };
        let file = File::open(path).map_err(io)?;
        let len = file.metadata().map_err(io)?.len();
        Ok(Self {
            source: Source::File(file),
            path: path.to_owned(),
            len,
        })
    }

    /// Opens the file at `url` over HTTP, as `options` say. Blocks.
    pub(crate) fn remote(url: &str, options: &Http) -> Result<Self, FileError> {
        let remote = Remote::open(url, options)?;
        Ok(Self {
            len: remote.len(),
            path: PathBuf::from(url),
            source: Source::Remote(Box::new(remote)),
        })
    }

    /// Whether the file is read over HTTP.
    pub(crate) fn is_remote(&self) -> bool {
        matches!(self.source, Source::Remote(_))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// The file's length when it was opened.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    pub(crate) fn io(&self, source: std::io::Error) -> FileError {
        FileError::Io {
            path: self.path.clone(),
            source,
        }
    }

    pub(crate) fn damaged(&self, offset: u64, what: impl Into<String>) -> FileError {
        FileError::Damaged {
            path: self.path.clone(),
            offset,
            what: what.into(),
        }
    }

    /// Reads `len` bytes at `offset`. Blocks. A range past the end of the file means the
    /// index that gave it is wrong, so it is damage, not an I/O error.
    pub(crate) fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, FileError> {
        let in_file = offset.checked_add(len).is_some_and(|end| end <= self.len);
        let size = usize::try_from(len)
            .ok()
            .filter(|_| in_file)
            .ok_or_else(|| {
                self.damaged(
                    offset,
                    format!("{len} bytes are said to be here, past the end of the file"),
                )
            })?;
        match &self.source {
            Source::File(_) => {
                let mut buf = vec![0; size];
                self.read_into(offset, &mut buf)?;
                Ok(buf)
            }
            Source::Remote(remote) => remote.read(offset, len),
        }
    }

    /// Reads each of `wanted`, `len` bytes at `offset`, answering in the order asked.
    /// Over HTTP, reads exactly those bytes, many in one request where the server allows
    /// ([`Remote::read_ranges`]), rather than the pages that hold them; on this computer,
    /// reads each in turn. Blocks.
    /// A file over HTTP whose URL names an extract of its message indexes serves what
    /// the extract holds from it.
    pub(crate) fn read_many(&self, wanted: &[(u64, u64)]) -> Result<Vec<Vec<u8>>, FileError> {
        self.ranges(wanted, true)
    }

    /// Reads each of `wanted`, as [`Disk::read_many`] says, from a file's extract only
    /// when `extract`: what opening a file reads is never in one, and fetching the
    /// extract then would make opening wait for it.
    fn ranges(&self, wanted: &[(u64, u64)], extract: bool) -> Result<Vec<Vec<u8>>, FileError> {
        for &(offset, len) in wanted {
            if !offset.checked_add(len).is_some_and(|end| end <= self.len) {
                return Err(self.damaged(
                    offset,
                    format!("{len} bytes are said to be here, past the end of the file"),
                ));
            }
        }
        match &self.source {
            Source::File(_) => wanted
                .iter()
                .map(|&(offset, len)| self.read(offset, len))
                .collect(),
            Source::Remote(remote) => remote.read_ranges(wanted, extract),
        }
    }

    /// Reads `len` bytes at `offset`, as [`Disk::read_many`] reads each of several: over
    /// HTTP, exactly those bytes, not the pages that hold them. For what is read once,
    /// such as an index at the end of a file. Blocks.
    pub(crate) fn read_exactly(&self, offset: u64, len: u64) -> Result<Vec<u8>, FileError> {
        Ok(self
            .ranges(&[(offset, len)], false)?
            .into_iter()
            .next()
            .unwrap_or_default())
    }

    /// Fills `buf` with the bytes at `offset`, which the caller has checked are in the
    /// file. Blocks.
    fn read_into(&self, offset: u64, buf: &mut [u8]) -> Result<(), FileError> {
        match &self.source {
            Source::File(file) => read_exact_at(file, buf, offset).map_err(|e| self.io(e)),
            Source::Remote(remote) => {
                buf.copy_from_slice(&remote.read(offset, buf.len() as u64)?);
                Ok(())
            }
        }
    }

    /// A reader of the file from `offset` to its end, one step at a time. Reads nothing
    /// until it is asked for bytes.
    pub(crate) fn through(&self, offset: u64) -> Result<Through<'_>, FileError> {
        Ok(Through {
            disk: self,
            window: Vec::new(),
            window_at: offset,
            pos: offset,
        })
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, offset)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
        }
    }
    Ok(())
}

/// Reads a file from one place to its end, in order, a window of [`THROUGH_BUFFER`]
/// bytes at a time.
pub(crate) struct Through<'a> {
    disk: &'a Disk,
    window: Vec<u8>,
    /// Where in the file the window starts.
    window_at: u64,
    pos: u64,
}

impl Through<'_> {
    /// Where the next byte will come from.
    pub(crate) fn pos(&self) -> u64 {
        self.pos
    }

    /// How many bytes are left.
    pub(crate) fn left(&self) -> u64 {
        self.disk.len.saturating_sub(self.pos)
    }

    /// The next `len` bytes, or `None`, reading nothing, when fewer are left: the file
    /// was cut off there. Blocks.
    pub(crate) fn take(&mut self, len: u64) -> Result<Option<Vec<u8>>, FileError> {
        let Some(size) = usize::try_from(len).ok().filter(|_| len <= self.left()) else {
            return Ok(None);
        };
        // What the window holds from here on.
        let from = usize::try_from(self.pos.saturating_sub(self.window_at))
            .unwrap_or(usize::MAX)
            .min(self.window.len());
        let held = self.window.len() - from;
        // What is as long as a window takes what the window holds and reads the rest
        // straight into place, so no byte is read twice or copied through the window.
        if size >= THROUGH_BUFFER && held < size {
            let mut bytes = vec![0; size];
            bytes[..held].copy_from_slice(&self.window[from..]);
            self.disk
                .read_into(self.pos + held as u64, &mut bytes[held..])?;
            self.pos += len;
            return Ok(Some(bytes));
        }
        if held < size {
            // Keep what the window holds, at its front, and read only what follows it.
            // The window keeps its allocation from one step to the next, so its pages are
            // not handed back and faulted in again each time.
            self.window.copy_within(from.., 0);
            let want =
                usize::try_from((THROUGH_BUFFER as u64).min(self.left())).unwrap_or(THROUGH_BUFFER);
            self.window.resize(want, 0);
            self.disk
                .read_into(self.pos + held as u64, &mut self.window[held..])?;
            self.window_at = self.pos;
        }
        let from = (self.pos - self.window_at) as usize;
        let bytes = self.window[from..from + size].to_vec();
        self.pos += len;
        Ok(Some(bytes))
    }

    /// A little-endian `u32`, or `None` when fewer than four bytes are left.
    pub(crate) fn u32(&mut self) -> Result<Option<u32>, FileError> {
        Ok(self
            .take(4)?
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes))
    }

    /// Skips `len` bytes, or returns `false`, skipping nothing, when fewer are left.
    pub(crate) fn skip(&mut self, len: u64) -> bool {
        if len > self.left() {
            return false;
        }
        self.pos += len;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn disk_of(bytes: &[u8]) -> (tempfile::NamedTempFile, Disk) {
        let mut file = tempfile::NamedTempFile::new().expect("temporary file");
        file.write_all(bytes).expect("written");
        let disk = Disk::open(file.path()).expect("opens");
        (file, disk)
    }

    #[test]
    fn read_should_return_the_bytes_at_an_offset() {
        let (_file, disk) = disk_of(b"0123456789");

        assert_eq!(disk.read(3, 4).expect("read"), b"3456");
    }

    #[test]
    fn read_should_call_a_range_past_the_end_damage() {
        let (_file, disk) = disk_of(b"0123456789");

        let error = disk.read(8, 3).expect_err("past the end");

        assert!(
            matches!(error, FileError::Damaged { offset: 8, .. }),
            "{error:?}"
        );
    }

    #[test]
    fn read_should_call_a_range_that_overflows_damage() {
        let (_file, disk) = disk_of(b"0123456789");

        let error = disk.read(u64::MAX, 2).expect_err("overflows");

        assert!(matches!(error, FileError::Damaged { .. }), "{error:?}");
    }

    #[test]
    fn open_should_say_which_file_could_not_be_read() {
        let error = Disk::open(Path::new("/no/such/recording.mcap")).expect_err("missing");

        assert!(
            matches!(&error, FileError::Io { path, .. } if path == Path::new("/no/such/recording.mcap")),
            "{error:?}"
        );
    }

    #[test]
    fn through_should_read_in_order_from_where_it_starts() {
        let (_file, disk) = disk_of(b"0123456789");
        let mut through = disk.through(2).expect("reader");

        let first = through.take(3).expect("read");
        let skipped = through.skip(2);
        let second = through.take(2).expect("read");

        assert_eq!(
            (first.as_deref(), skipped, second.as_deref(), through.pos()),
            (Some(&b"234"[..]), true, Some(&b"78"[..]), 9)
        );
    }

    #[test]
    fn through_should_take_nothing_when_fewer_bytes_are_left() {
        let (_file, disk) = disk_of(b"0123456789");
        let mut through = disk.through(8).expect("reader");

        let taken = through.take(3).expect("no error");

        assert_eq!((taken, through.pos(), through.left()), (None, 8, 2));
    }

    #[test]
    fn through_should_skip_nothing_when_fewer_bytes_are_left() {
        let (_file, disk) = disk_of(b"0123456789");
        let mut through = disk.through(8).expect("reader");

        let skipped = through.skip(3);

        assert_eq!((skipped, through.pos()), (false, 8));
    }

    #[test]
    fn through_should_say_which_file_shrank_under_it() {
        let (file, disk) = disk_of(b"0123456789");
        let mut through = disk.through(0).expect("reader");
        std::fs::write(file.path(), b"01").expect("shrunk");

        let error = through.take(5).expect_err("shrank");

        assert!(
            matches!(&error, FileError::Io { path, .. } if path == file.path()),
            "{error:?}"
        );
    }

    #[test]
    fn read_should_say_which_file_could_not_be_read() {
        let folder = tempfile::tempdir().expect("folder");
        let disk = Disk::open(folder.path()).expect("a folder opens");

        let error = disk.read(0, disk.len().min(1)).expect_err("not a file");

        assert!(
            matches!(&error, FileError::Io { path, .. } if path == folder.path()),
            "{error:?}"
        );
    }

    #[test]
    fn through_should_read_across_the_end_of_its_window() {
        let bytes: Vec<u8> = (0..THROUGH_BUFFER + 100).map(|i| (i % 251) as u8).collect();
        let (_file, disk) = disk_of(&bytes);
        let mut through = disk.through(0).expect("reader");
        through.skip(THROUGH_BUFFER as u64 - 10);

        let taken = through.take(20).expect("read");

        assert_eq!(
            taken.as_deref(),
            Some(&bytes[THROUGH_BUFFER - 10..THROUGH_BUFFER + 10])
        );
    }

    #[test]
    fn through_should_take_what_is_as_long_as_a_window_whole() {
        let bytes: Vec<u8> = (0..THROUGH_BUFFER * 2 + 7)
            .map(|i| (i % 253) as u8)
            .collect();
        let (_file, disk) = disk_of(&bytes);
        let mut through = disk.through(5).expect("reader");

        let taken = through.take(THROUGH_BUFFER as u64 + 1).expect("read");

        assert_eq!(
            (taken.as_deref(), through.pos()),
            (
                Some(&bytes[5..THROUGH_BUFFER + 6]),
                THROUGH_BUFFER as u64 + 6
            )
        );
    }

    #[test]
    fn through_should_take_what_its_window_holds_then_read_the_rest() {
        let bytes: Vec<u8> = (0..THROUGH_BUFFER * 2 + 7)
            .map(|i| (i % 249) as u8)
            .collect();
        let (_file, disk) = disk_of(&bytes);
        let mut through = disk.through(0).expect("reader");
        through.take(4).expect("read");

        let taken = through.take(THROUGH_BUFFER as u64 + 10).expect("read");

        assert_eq!(taken.as_deref(), Some(&bytes[4..THROUGH_BUFFER + 14]));
    }

    #[test]
    fn through_should_read_little_endian_u32s() {
        let (_file, disk) = disk_of(&[1, 2, 0, 0, 9]);
        let mut through = disk.through(0).expect("reader");

        assert_eq!(
            (
                through.u32().expect("read"),
                through.u32().expect("no error")
            ),
            (Some(0x0201), None)
        );
    }
}
