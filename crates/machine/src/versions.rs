//! Earlier versions of the configuration files this app runs machines from, to compare
//! with the file now and put back.
//!
//! A version is kept each time the text of a file differs from the newest kept: when
//! this app saves it (the operator on Configure, a tuning run, an agent), and when the
//! file is found changed, by an editor or anything else, as it is read. So the file as
//! it was before the first change made here is always among them.
//!
//! The versions of one file are kept in a folder of their own, named by a hash of the
//! file's path, one file per version: `<nanoseconds>-<here|file>.json`.

use std::path::{Path, PathBuf};

use crate::MachineError;

/// How many versions of one file are kept; the oldest go first.
pub const MOST_VERSIONS: usize = 200;

/// Where a version came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Saved by this app.
    Here,
    /// Found in the file: as it was when first run, or as something else changed it.
    File,
}

impl Source {
    fn word(self) -> &'static str {
        match self {
            Self::Here => "here",
            Self::File => "file",
        }
    }
}

/// One kept version of a configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigVersion {
    /// When it was kept, in nanoseconds since 1970 on this computer's clock. Names it.
    pub t_ns: i64,
    /// Where it came from.
    pub source: Source,
    /// Its length in bytes.
    pub bytes: u64,
}

/// The versions of every configuration file this app runs machines from, or none.
#[derive(Debug, Clone)]
pub struct ConfigVersions {
    folder: Option<PathBuf>,
}

impl ConfigVersions {
    /// Versions kept in `folder`, made when the first is kept.
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
        }
    }

    /// None kept: nothing is listed and keeping does nothing.
    pub fn off() -> Self {
        Self { folder: None }
    }

    /// Whether versions are kept at all.
    pub fn is_on(&self) -> bool {
        self.folder.is_some()
    }

    /// The folder holding the versions of `config`.
    fn of(&self, config: &Path) -> Option<PathBuf> {
        let folder = self.folder.as_deref()?;
        Some(folder.join(format!(
            "{:016x}",
            fnv1a(config.to_string_lossy().as_bytes())
        )))
    }

    /// Keeps `text` as a version of `config`, taken at `t_ns`, unless it is the same as
    /// the newest kept. Returns whether it was kept. Reads and writes files.
    pub fn keep(
        &self,
        config: &Path,
        text: &str,
        source: Source,
        t_ns: i64,
    ) -> Result<bool, MachineError> {
        let Some(folder) = self.of(config) else {
            return Ok(false);
        };
        let kept = self.list(config)?;
        if let Some(newest) = kept.first()
            && self.read(config, newest.t_ns)? == text
        {
            return Ok(false);
        }
        std::fs::create_dir_all(&folder).map_err(|error| files("make", &folder, &error))?;
        // Says which file these are versions of, for a person looking in the folder.
        let named = folder.join("config-path");
        if !named.exists() {
            std::fs::write(&named, config.to_string_lossy().as_bytes())
                .map_err(|error| files("write", &named, &error))?;
        }
        // Later than the newest, even if the clock says otherwise, so the order holds.
        let t_ns = kept
            .first()
            .map_or(t_ns, |newest| t_ns.max(newest.t_ns + 1));
        let file = folder.join(format!("{t_ns}-{}.json", source.word()));
        std::fs::write(&file, text).map_err(|error| files("write", &file, &error))?;
        for old in kept.iter().skip(MOST_VERSIONS - 1) {
            if let Some(path) = self.path_of(config, old) {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(true)
    }

    /// The versions of `config`, newest first.
    pub fn list(&self, config: &Path) -> Result<Vec<ConfigVersion>, MachineError> {
        let Some(folder) = self.of(config) else {
            return Ok(Vec::new());
        };
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(files("read", &folder, &error)),
        };
        let mut versions: Vec<ConfigVersion> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name();
                let (t_ns, source) = parse_name(name.to_str()?)?;
                let bytes = entry.metadata().ok()?.len();
                Some(ConfigVersion {
                    t_ns,
                    source,
                    bytes,
                })
            })
            .collect();
        versions.sort_by_key(|version| std::cmp::Reverse(version.t_ns));
        Ok(versions)
    }

    /// The text of the version of `config` kept at `t_ns`.
    pub fn read(&self, config: &Path, t_ns: i64) -> Result<String, MachineError> {
        let version = self
            .list(config)?
            .into_iter()
            .find(|version| version.t_ns == t_ns)
            .ok_or(MachineError::NoSuchVersion { t_ns })?;
        let path = self
            .path_of(config, &version)
            .ok_or(MachineError::NoSuchVersion { t_ns })?;
        std::fs::read_to_string(&path).map_err(|error| files("read", &path, &error))
    }

    fn path_of(&self, config: &Path, version: &ConfigVersion) -> Option<PathBuf> {
        Some(
            self.of(config)?
                .join(format!("{}-{}.json", version.t_ns, version.source.word())),
        )
    }
}

/// The time and source in a version's file name, or `None` for another file.
fn parse_name(name: &str) -> Option<(i64, Source)> {
    let (t_ns, source) = name.strip_suffix(".json")?.split_once('-')?;
    let source = match source {
        "here" => Source::Here,
        "file" => Source::File,
        _ => return None,
    };
    Some((t_ns.parse().ok()?, source))
}

/// FNV-1a, 64 bits: a stable name for a path's folder, the same on every run.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn files(doing: &str, path: &Path, error: &std::io::Error) -> MachineError {
    MachineError::Files {
        reason: format!("cannot {doing} {}: {error}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "/robots/arm.json";

    fn versions() -> (tempfile::TempDir, ConfigVersions) {
        let dir = tempfile::tempdir().expect("temporary folder");
        let versions = ConfigVersions::at(dir.path());
        (dir, versions)
    }

    fn config() -> &'static Path {
        Path::new(CONFIG)
    }

    #[test]
    fn list_should_be_empty_before_anything_is_kept() {
        let (_dir, versions) = versions();

        assert_eq!(versions.list(config()).expect("listed"), Vec::new());
    }

    #[test]
    fn keep_should_list_versions_newest_first_with_where_they_came_from() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{}", Source::File, 10)
            .expect("kept");
        versions
            .keep(config(), "{ }", Source::Here, 20)
            .expect("kept");

        let listed = versions.list(config()).expect("listed");

        assert_eq!(
            listed,
            [
                ConfigVersion {
                    t_ns: 20,
                    source: Source::Here,
                    bytes: 3
                },
                ConfigVersion {
                    t_ns: 10,
                    source: Source::File,
                    bytes: 2
                },
            ]
        );
    }

    #[test]
    fn keep_should_pass_over_text_the_same_as_the_newest() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{}", Source::File, 10)
            .expect("kept");

        let kept = versions
            .keep(config(), "{}", Source::Here, 20)
            .expect("asked");

        assert!(!kept);
        assert_eq!(versions.list(config()).expect("listed").len(), 1);
    }

    #[test]
    fn keep_should_keep_text_the_same_as_an_older_version() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{}", Source::File, 10)
            .expect("kept");
        versions
            .keep(config(), "{ }", Source::Here, 20)
            .expect("kept");

        // Put back: the same as the first, but a change from the newest.
        assert!(
            versions
                .keep(config(), "{}", Source::Here, 30)
                .expect("kept")
        );
    }

    #[test]
    fn keep_should_stay_in_order_when_the_clock_goes_back() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{}", Source::File, 100)
            .expect("kept");

        versions
            .keep(config(), "{ }", Source::Here, 50)
            .expect("kept");

        let listed = versions.list(config()).expect("listed");
        assert_eq!(listed[0].t_ns, 101);
        assert_eq!(versions.read(config(), 101).expect("read"), "{ }");
    }

    #[test]
    fn read_should_give_back_the_text_kept() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{\n  \"components\": []\n}\n", Source::File, 10)
            .expect("kept");

        assert_eq!(
            versions.read(config(), 10).expect("read"),
            "{\n  \"components\": []\n}\n"
        );
    }

    #[test]
    fn read_should_refuse_a_version_never_kept() {
        let (_dir, versions) = versions();

        assert_eq!(
            versions.read(config(), 10),
            Err(MachineError::NoSuchVersion { t_ns: 10 })
        );
    }

    #[test]
    fn versions_of_one_file_should_not_be_listed_for_another() {
        let (_dir, versions) = versions();
        versions
            .keep(config(), "{}", Source::File, 10)
            .expect("kept");

        assert_eq!(
            versions
                .list(Path::new("/robots/base.json"))
                .expect("listed"),
            Vec::new()
        );
    }

    #[test]
    fn keep_should_let_the_oldest_go_beyond_the_limit() {
        let (_dir, versions) = versions();
        for n in 0..=MOST_VERSIONS {
            versions
                .keep(config(), &n.to_string(), Source::Here, n as i64)
                .expect("kept");
        }

        let listed = versions.list(config()).expect("listed");

        assert_eq!(listed.len(), MOST_VERSIONS);
        assert_eq!(listed.last().map(|v| v.t_ns), Some(1));
    }

    #[test]
    fn keep_should_do_nothing_when_versions_are_off() {
        let versions = ConfigVersions::off();

        assert!(
            !versions
                .keep(config(), "{}", Source::Here, 1)
                .expect("asked")
        );
        assert_eq!(versions.list(config()).expect("listed"), Vec::new());
    }
}
