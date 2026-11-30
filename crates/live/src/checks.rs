//! What each ROS 2 foxglove_bridge said about how many messages it keeps per topic,
//! remembered so that it is asked once (`docs/learnings.md`, 2026-11-30).
//!
//! Asking is not free: while foxglove_bridge on Jazzy answers its `get_parameters`
//! service, it sends nothing to any of its clients for about a second. So the answer is
//! kept, by the address connected to and the bridge nodes found there, and a later
//! connection to the same bridge shows it at once without asking. The person asks again
//! when they choose ("Check again" in Problems), which replaces what is kept.
//!
//! Kept as one small JSON file, `bridges.json`, in a folder of the app's data folder. A
//! file that cannot be read is ignored, as if nothing were kept, and written over the
//! next time something is.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::sources::lock;

/// The file kept in the folder given.
pub const FILE: &str = "bridges.json";

/// What one bridge said, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    /// The address connected to, as reached (`ws://host:port`).
    pub url: String,
    /// The foxglove_bridge nodes found there, by name, sorted; which one was reached is
    /// not always known.
    pub nodes: Vec<String>,
    /// What to warn about, or `None` when it keeps enough.
    pub warning: Option<String>,
    /// When it was asked, in nanoseconds since 1970.
    pub checked_ns: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    bridges: Vec<Checked>,
}

/// What each bridge said, by address, kept in a file or only while the app runs.
#[derive(Debug, Default)]
pub struct BridgeChecks {
    file: Option<PathBuf>,
    kept: Mutex<Vec<Checked>>,
}

/// Why what a bridge said could not be kept.
#[derive(Debug, thiserror::Error)]
#[error("could not keep what the bridge said in {path}: {source}")]
pub struct KeepError {
    path: PathBuf,
    source: std::io::Error,
}

impl BridgeChecks {
    /// Kept in `folder` (made when first written), starting from what it holds; a file
    /// that cannot be read is ignored.
    pub fn at(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let kept = std::fs::read(&file)
            .ok()
            .and_then(|bytes| match serde_json::from_slice::<Kept>(&bytes) {
                Ok(kept) => Some(kept.bridges),
                Err(error) => {
                    tracing::warn!(path = %file.display(), %error, "ignoring what was kept about bridges");
                    None
                }
            })
            .unwrap_or_default();
        Self {
            file: Some(file),
            kept: Mutex::new(kept),
        }
    }

    /// Kept only while the app runs.
    pub fn off() -> Self {
        Self::default()
    }

    /// What the bridge at `url` said last, if it was asked.
    pub fn recall(&self, url: &str) -> Option<Checked> {
        lock(&self.kept)
            .iter()
            .find(|checked| checked.url == url)
            .cloned()
    }

    /// Keeps what a bridge said, in place of what its address said before. Writes the
    /// file, so call it off the async threads.
    pub fn remember(&self, checked: Checked) -> Result<(), KeepError> {
        let mut kept = lock(&self.kept);
        kept.retain(|old| old.url != checked.url);
        kept.push(checked);
        self.write(&kept)
    }

    /// Forgets what the bridge at `url` said, as when no bridge answers there now.
    pub fn forget(&self, url: &str) -> Result<(), KeepError> {
        let mut kept = lock(&self.kept);
        let before = kept.len();
        kept.retain(|old| old.url != url);
        if kept.len() == before {
            return Ok(());
        }
        self.write(&kept)
    }

    fn write(&self, kept: &[Checked]) -> Result<(), KeepError> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let failed = |source| KeepError {
            path: file.clone(),
            source,
        };
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        let text = serde_json::to_vec_pretty(&Kept {
            bridges: kept.to_vec(),
        })
        .map_err(|error| failed(std::io::Error::other(error)))?;
        // Written whole beside it, then put in its place, so a file is never half written.
        let fresh = file.with_extension("json.new");
        std::fs::write(&fresh, text).map_err(failed)?;
        std::fs::rename(&fresh, file).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(url: &str, nodes: &[&str], warning: Option<&str>, at: i64) -> Checked {
        Checked {
            url: url.into(),
            nodes: nodes.iter().map(|node| node.to_string()).collect(),
            warning: warning.map(Into::into),
            checked_ns: at,
        }
    }

    #[test]
    fn remember_should_be_read_back_from_the_folder_by_a_later_run() {
        let folder = tempfile::tempdir().expect("a folder");
        let said = checked(
            "ws://robot:8765",
            &["foxglove_bridge"],
            Some("keeps one"),
            7,
        );
        BridgeChecks::at(folder.path())
            .remember(said.clone())
            .expect("kept");

        let later = BridgeChecks::at(folder.path());

        assert_eq!(later.recall("ws://robot:8765"), Some(said));
    }

    #[test]
    fn recall_should_give_only_the_address_asked_about() {
        let checks = BridgeChecks::off();
        checks
            .remember(checked("ws://a:8765", &["foxglove_bridge"], None, 1))
            .expect("kept");

        assert_eq!(checks.recall("ws://b:8765"), None);
        assert_eq!(checks.recall("ws://a:8766"), None);
        assert!(checks.recall("ws://a:8765").is_some());
    }

    #[test]
    fn remember_should_replace_what_the_same_address_said_before() {
        let folder = tempfile::tempdir().expect("a folder");
        let checks = BridgeChecks::at(folder.path());
        checks
            .remember(checked("ws://a:8765", &["one"], Some("keeps one"), 1))
            .expect("kept");
        checks
            .remember(checked("ws://b:8765", &["two"], None, 2))
            .expect("kept");

        checks
            .remember(checked("ws://a:8765", &["one"], None, 3))
            .expect("kept");

        let later = BridgeChecks::at(folder.path());
        assert_eq!(
            later.recall("ws://a:8765"),
            Some(checked("ws://a:8765", &["one"], None, 3))
        );
        assert!(later.recall("ws://b:8765").is_some());
    }

    #[test]
    fn file_that_cannot_be_read_should_be_ignored_and_written_over() {
        let folder = tempfile::tempdir().expect("a folder");
        std::fs::write(folder.path().join(FILE), b"{\"bridges\": [ not json").expect("written");

        let checks = BridgeChecks::at(folder.path());
        assert_eq!(checks.recall("ws://a:8765"), None);
        checks
            .remember(checked("ws://a:8765", &["one"], None, 1))
            .expect("kept");

        assert!(
            BridgeChecks::at(folder.path())
                .recall("ws://a:8765")
                .is_some()
        );
    }

    #[test]
    fn remember_should_make_the_folder_when_there_is_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let inside = folder.path().join("data").join("bridge-checks");

        BridgeChecks::at(&inside)
            .remember(checked("ws://a:8765", &["one"], None, 1))
            .expect("kept");

        assert!(inside.join(FILE).is_file());
    }

    #[test]
    fn forget_should_take_the_address_out_of_the_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let checks = BridgeChecks::at(folder.path());
        checks
            .remember(checked("ws://a:8765", &["one"], Some("keeps one"), 1))
            .expect("kept");

        checks.forget("ws://a:8765").expect("forgotten");

        assert_eq!(BridgeChecks::at(folder.path()).recall("ws://a:8765"), None);
    }

    #[test]
    fn off_should_remember_while_it_lasts_and_write_nothing() {
        let checks = BridgeChecks::off();

        checks
            .remember(checked("ws://a:8765", &["one"], None, 1))
            .expect("kept");

        assert!(checks.recall("ws://a:8765").is_some());
    }
}
