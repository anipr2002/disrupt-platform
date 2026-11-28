//! The file on disk: positioned reads for indexed access, which need no cursor and so can
//! be made from any thread at once, and a buffered sequential reader for reading a file
//! through.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::FileError;

/// Reading a file through goes in large steps, so the disk sees few, long reads.
const THROUGH_BUFFER: usize = 1 << 20;

/// An open file and what it was opened as.
#[derive(Debug)]
pub(crate) struct Disk {
    file: File,
    path: PathBuf,
    len: u64,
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
            file,
            path: path.to_owned(),
            len,
        })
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
        let mut buf = vec![0; size];
        read_exact_at(&self.file, &mut buf, offset).map_err(|e| self.io(e))?;
        Ok(buf)
    }

    /// A reader of the file from `offset` to its end, one step at a time. Blocks.
    pub(crate) fn through(&self, offset: u64) -> Result<Through<'_>, FileError> {
        // A handle of its own: the positioned reads elsewhere never move a cursor, so the
        // cursor this one shares with them is its alone.
        let mut file = self.file.try_clone().map_err(|e| self.io(e))?;
        file.seek(SeekFrom::Start(offset)).map_err(|e| self.io(e))?;
        Ok(Through {
            disk: self,
            reader: BufReader::with_capacity(THROUGH_BUFFER, file),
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

/// Reads a file from one place to its end, in order.
pub(crate) struct Through<'a> {
    disk: &'a Disk,
    reader: BufReader<File>,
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
        let mut buf = vec![0; size];
        self.reader
            .read_exact(&mut buf)
            .map_err(|e| self.disk.io(e))?;
        self.pos += len;
        Ok(Some(buf))
    }

    /// A little-endian `u32`, or `None` when fewer than four bytes are left.
    pub(crate) fn u32(&mut self) -> Result<Option<u32>, FileError> {
        Ok(self
            .take(4)?
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes))
    }

    /// Skips `len` bytes, or returns `false`, skipping nothing, when fewer are left.
    /// Blocks.
    pub(crate) fn skip(&mut self, len: u64) -> Result<bool, FileError> {
        let Some(step) = i64::try_from(len).ok().filter(|_| len <= self.left()) else {
            return Ok(false);
        };
        // Within a file seeking forward never fails, even past its end; the length was
        // checked against the file's above.
        self.reader
            .seek_relative(step)
            .map_err(|e| self.disk.io(e))?;
        self.pos += len;
        Ok(true)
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
        let skipped = through.skip(2).expect("skipped");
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

        let skipped = through.skip(3).expect("no error");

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
