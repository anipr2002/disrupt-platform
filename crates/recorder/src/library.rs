//! The folder recordings are kept in.
//!
//! ```text
//! <folder>/auto/   recorded on their own while a machine is connected; the oldest
//!                  are deleted once they take more room than the limit
//! <folder>/kept/   started by hand, or kept afterwards; never deleted by the app
//! <folder>/episodes.json   the stretches marked as episodes; see the `episodes` module
//! ```
//!
//! A recording is named to the outside by its path inside the folder, such as
//! `auto/2026-11-16T23-14-37Z bench-8080.mcap`, and nothing else is accepted, so a
//! renderer can never reach a file outside the folder.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::replay::read_index;
use crate::{Episode, RecordError};

pub(crate) const AUTO: &str = "auto";
pub(crate) const KEPT: &str = "kept";
const EXTENSION: &str = "mcap";

/// One recording in the folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    /// How to name it to [`crate::Recordings`]: its path inside the folder.
    pub file: String,
    /// Its name: the file's name without the extension.
    pub name: String,
    /// False for a recording the app may delete to make room.
    pub kept: bool,
    /// The address of the machine recorded, when the file says.
    pub machine: Option<String>,
    /// When the first thing in it happened. Unknown while it is being written.
    pub t0_ns: Option<i64>,
    /// When the last thing in it happened. Unknown while it is being written.
    pub t1_ns: Option<i64>,
    /// Its size on disk.
    pub bytes: u64,
    /// True while it is being written.
    pub writing: bool,
    /// Why it cannot be played back, when it cannot.
    pub problem: Option<String>,
    /// The episodes with any part in it, oldest first.
    pub episodes: Vec<Episode>,
}

/// Creates the folder and its two parts if they are missing.
pub(crate) fn prepare(folder: &Path) -> Result<(), RecordError> {
    for part in [AUTO, KEPT] {
        let path = folder.join(part);
        std::fs::create_dir_all(&path).map_err(|e| RecordError::io(&path, e))?;
    }
    Ok(())
}

/// The recording called `file` inside `folder`, if that is a name of one.
pub(crate) fn resolve(folder: &Path, file: &str) -> Result<PathBuf, RecordError> {
    let relative = Path::new(file);
    let mut parts = relative.components();
    let fits = matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(Component::Normal(part)), Some(Component::Normal(_)), None)
            if part == AUTO || part == KEPT
    ) && relative.extension().is_some_and(|e| e == EXTENSION);
    if !fits {
        return Err(RecordError::NoSuchRecording {
            file: file.to_owned(),
        });
    }
    let path = folder.join(relative);
    if !path.is_file() {
        return Err(RecordError::NoSuchRecording {
            file: file.to_owned(),
        });
    }
    Ok(path)
}

/// The name a recording at `path` inside `folder` goes by.
pub(crate) fn file_of(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// `text` made safe as a file name on Linux and macOS: no slashes, no colons (Finder
/// shows them as slashes), no leading dot, and not empty.
pub(crate) fn file_name_from(text: &str) -> String {
    let cleaned: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '\0' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim().to_owned();
    if cleaned.is_empty() {
        "recording".to_owned()
    } else {
        cleaned.chars().take(120).collect()
    }
}

/// A path in `dir` for a new recording called `name`, adding ` 2`, ` 3`… to the name
/// if a file of that name is already there.
pub(crate) fn new_path(dir: &Path, name: &str) -> PathBuf {
    let base = file_name_from(name);
    let mut path = dir.join(format!("{base}.{EXTENSION}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} {n}.{EXTENSION}"));
        n += 1;
    }
    path
}

/// The name of a recording made on its own: when it started and of what.
pub(crate) fn auto_name(started: SystemTime, machine: &str) -> String {
    let when = humantime::format_rfc3339_seconds(started)
        .to_string()
        .replace(':', "-");
    format!("{when} {machine}")
}

/// The recordings in one part of the folder, with their sizes and when each was last
/// written, oldest first.
fn files_in(dir: &Path) -> Result<Vec<(PathBuf, u64, SystemTime)>, RecordError> {
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| RecordError::io(dir, e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != EXTENSION) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        files.push((
            path,
            meta.len(),
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        ));
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    Ok(files)
}

/// Every recording in `folder`, newest first. `writing` are the files being written
/// now, whose index does not exist yet.
pub(crate) fn list(folder: &Path, writing: &[PathBuf]) -> Result<Vec<Listing>, RecordError> {
    let mut all = Vec::new();
    for (part, kept) in [(AUTO, false), (KEPT, true)] {
        for (path, bytes, modified) in files_in(&folder.join(part))? {
            let name = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut listing = Listing {
                file: file_of(folder, &path),
                name,
                kept,
                machine: None,
                t0_ns: None,
                t1_ns: None,
                bytes,
                writing: writing.contains(&path),
                problem: None,
                episodes: Vec::new(),
            };
            if !listing.writing {
                match read_index(&path) {
                    Ok(Some(index)) => {
                        listing.machine = index.about.get("machine").cloned();
                        if let Some((t0, t1)) = index.span() {
                            listing.t0_ns = Some(t0);
                            listing.t1_ns = Some(t1);
                        }
                    }
                    Ok(None) => {
                        listing.problem = Some(RecordError::Unfinished { path }.to_string());
                    }
                    Err(error) => listing.problem = Some(error.to_string()),
                }
            }
            all.push((modified, listing));
        }
    }
    all.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    Ok(all.into_iter().map(|(_, listing)| listing).collect())
}

/// Deletes the oldest recordings made on their own until they take at most `limit`
/// bytes, sparing those in `writing` and those `marked` says hold an episode, which
/// still count towards the room taken. Returns how many were deleted.
pub(crate) fn prune(
    folder: &Path,
    limit: u64,
    writing: &[PathBuf],
    marked: &dyn Fn(&Path) -> bool,
) -> Result<usize, RecordError> {
    let files = files_in(&folder.join(AUTO))?;
    let mut total: u64 = files.iter().map(|(_, bytes, _)| bytes).sum();
    let mut deleted = 0;
    for (path, bytes, _) in files {
        if total <= limit {
            break;
        }
        if writing.contains(&path) || marked(&path) {
            continue;
        }
        std::fs::remove_file(&path).map_err(|e| RecordError::io(&path, e))?;
        total = total.saturating_sub(bytes);
        deleted += 1;
    }
    Ok(deleted)
}

/// Moves a recording made on its own into the kept part, so it is never deleted.
pub(crate) fn keep(folder: &Path, path: &Path) -> Result<PathBuf, RecordError> {
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let target = new_path(&folder.join(KEPT), &name);
    std::fs::rename(path, &target).map_err(|e| RecordError::io(path, e))?;
    Ok(target)
}

/// The recordings in `folder` with no index, which writing never finished.
pub(crate) fn unfinished(folder: &Path) -> Vec<PathBuf> {
    [AUTO, KEPT]
        .iter()
        .filter_map(|part| files_in(&folder.join(part)).ok())
        .flatten()
        .filter(|(path, _, _)| matches!(read_index(path), Ok(None) | Err(_)))
        .map(|(path, _, _)| path)
        .collect()
}

/// A time as nanoseconds since 1970.
pub(crate) fn nanos(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_nanos()
        .try_into()
        .unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_should_refuse_a_path_out_of_the_folder() {
        let folder = tempfile::tempdir().expect("temporary folder");

        assert!(matches!(
            resolve(folder.path(), "auto/../../secret.mcap"),
            Err(RecordError::NoSuchRecording { .. })
        ));
    }

    #[test]
    fn resolve_should_refuse_a_file_outside_the_two_parts() {
        let folder = tempfile::tempdir().expect("temporary folder");
        std::fs::write(folder.path().join("loose.mcap"), b"").expect("written");

        assert!(resolve(folder.path(), "loose.mcap").is_err());
    }

    #[test]
    fn resolve_should_find_a_recording_in_a_part() {
        let folder = tempfile::tempdir().expect("temporary folder");
        prepare(folder.path()).expect("prepared");
        std::fs::write(folder.path().join("kept/run.mcap"), b"").expect("written");

        assert_eq!(
            resolve(folder.path(), "kept/run.mcap").ok(),
            Some(folder.path().join("kept/run.mcap"))
        );
    }

    #[test]
    fn file_name_from_should_replace_slashes_and_colons() {
        assert_eq!(file_name_from("arm/test: 3"), "arm-test- 3");
    }

    #[test]
    fn file_name_from_should_not_start_a_hidden_file() {
        assert_eq!(file_name_from("..hidden"), "hidden");
    }

    #[test]
    fn file_name_from_should_name_an_empty_name() {
        assert_eq!(file_name_from("  "), "recording");
    }

    #[test]
    fn new_path_should_number_a_name_already_taken() {
        let folder = tempfile::tempdir().expect("temporary folder");
        std::fs::write(folder.path().join("run.mcap"), b"").expect("written");

        assert_eq!(
            new_path(folder.path(), "run"),
            folder.path().join("run 2.mcap")
        );
    }

    #[test]
    fn auto_name_should_say_when_and_which_machine_without_colons() {
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(1_763_335_277);

        assert_eq!(
            auto_name(started, "bench-8080"),
            "2025-11-16T23-21-17Z bench-8080"
        );
    }

    #[test]
    fn prune_should_delete_the_oldest_until_under_the_limit() {
        let folder = tempfile::tempdir().expect("temporary folder");
        prepare(folder.path()).expect("prepared");
        let auto = folder.path().join(AUTO);
        for (name, age) in [("old", 30), ("mid", 20), ("new", 10)] {
            let path = auto.join(format!("{name}.mcap"));
            std::fs::write(&path, [0; 100]).expect("written");
            let file = std::fs::File::options()
                .write(true)
                .open(&path)
                .expect("opened");
            file.set_modified(SystemTime::now() - Duration::from_secs(age))
                .expect("dated");
        }

        prune(folder.path(), 200, &[], &|_| false).expect("pruned");

        let left: Vec<String> = files_in(&auto)
            .expect("listed")
            .into_iter()
            .map(|(p, _, _)| p.file_stem().expect("named").to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, vec!["mid", "new"]);
    }

    #[test]
    fn prune_should_spare_the_recording_being_written() {
        let folder = tempfile::tempdir().expect("temporary folder");
        prepare(folder.path()).expect("prepared");
        let path = folder.path().join(AUTO).join("now.mcap");
        std::fs::write(&path, [0; 100]).expect("written");

        prune(folder.path(), 0, std::slice::from_ref(&path), &|_| false).expect("pruned");

        assert!(path.exists());
    }

    #[test]
    fn prune_should_never_delete_a_kept_recording() {
        let folder = tempfile::tempdir().expect("temporary folder");
        prepare(folder.path()).expect("prepared");
        let path = folder.path().join(KEPT).join("mine.mcap");
        std::fs::write(&path, [0; 100]).expect("written");

        prune(folder.path(), 0, &[], &|_| false).expect("pruned");

        assert!(path.exists());
    }

    #[test]
    fn prune_should_spare_a_recording_that_holds_an_episode() {
        let folder = tempfile::tempdir().expect("temporary folder");
        prepare(folder.path()).expect("prepared");
        let auto = folder.path().join(AUTO);
        let marked = auto.join("marked.mcap");
        let plain = auto.join("plain.mcap");
        std::fs::write(&marked, [0; 100]).expect("written");
        std::fs::write(&plain, [0; 100]).expect("written");

        let deleted = prune(folder.path(), 0, &[], &|path| path == marked).expect("pruned");

        assert_eq!((deleted, marked.exists(), plain.exists()), (1, true, false));
    }
}
