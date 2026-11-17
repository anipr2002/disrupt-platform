//! Episodes: stretches of a machine's time the operator named, to come back to, to
//! compare, and later to make datasets from.
//!
//! They are kept beside the recordings, in `<folder>/episodes.json`, not inside them.
//! A finished MCAP file cannot be added to without rewriting all of it, and an episode
//! is marked as often while a recording is played back as while it is made. An episode
//! belongs to a machine and a stretch of time, not to a file, so every recording of
//! that machine that holds part of the stretch shows it, and keeping a recording moves
//! nothing.
//!
//! ```json
//! {"next_id": 3, "episodes": [
//!   {"id": 1, "machine": "bench:8080", "name": "Episode 1",
//!    "t0_ns": 1763400000000000000, "t1_ns": 1763400004200000000}
//! ]}
//! ```
//!
//! Times are nanoseconds since 1970 on this computer's clock, as samples are. The file
//! is small, held whole in memory, and written whole each time something changes.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use crate::RecordError;
use crate::replay::read_index;

const FILE: &str = "episodes.json";
/// Where a file that could not be read is moved, so it is not written over.
const UNREADABLE: &str = "episodes.unreadable.json";
/// The longest name kept, in characters.
const LONGEST_NAME: usize = 120;

/// A stretch of a machine's time the operator named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    /// Its number, never given to another, even after it is deleted.
    pub id: u64,
    /// The address of the machine it happened on.
    pub machine: String,
    /// What the operator called it, or `Episode <id>`.
    pub name: String,
    /// When it began, nanoseconds since 1970.
    pub t0_ns: i64,
    /// When it ended.
    pub t1_ns: i64,
}

/// An episode begun and not yet ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEpisode {
    /// The number it will have.
    pub id: u64,
    /// The address of the machine it is happening on.
    pub machine: String,
    /// What it will be called.
    pub name: String,
    /// When it began, nanoseconds since 1970.
    pub started_ns: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct Journal {
    /// The number the next episode gets.
    next_id: u64,
    episodes: Vec<Episode>,
}

#[derive(Default)]
struct State {
    journal: Journal,
    open: Option<OpenEpisode>,
}

/// The episodes of every machine recorded into one folder.
pub(crate) struct Episodes {
    path: PathBuf,
    state: Mutex<State>,
}

/// The name an episode gets: what was typed, trimmed and kept to a line of sensible
/// length, or `Episode <id>` when nothing was.
fn name_for(typed: &str, id: u64) -> String {
    let cleaned: String = typed
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LONGEST_NAME)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        format!("Episode {id}")
    } else {
        cleaned.to_owned()
    }
}

impl Episodes {
    /// Reads the episodes kept in `folder`. A file that cannot be read is moved aside,
    /// so the episodes marked from now on do not write over it. Blocks.
    pub(crate) fn load(folder: &Path) -> Self {
        let path = folder.join(FILE);
        let mut journal = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Journal>(&bytes) {
                Ok(journal) => journal,
                Err(error) => {
                    let aside = folder.join(UNREADABLE);
                    tracing::warn!(
                        path = %path.display(),
                        aside = %aside.display(),
                        %error,
                        "the episodes could not be read and were moved aside"
                    );
                    let _ = std::fs::rename(&path, &aside);
                    Journal::default()
                }
            },
            Err(_) => Journal::default(),
        };
        // Never a number already used, whatever the file says.
        let used = journal.episodes.iter().map(|e| e.id).max().unwrap_or(0);
        journal.next_id = journal.next_id.max(used + 1);
        Self {
            path,
            state: Mutex::new(State {
                journal,
                open: None,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the journal to disk: to a file beside it first, then moved into place,
    /// so a crash half way leaves the old one whole.
    fn save(&self, journal: &Journal) -> Result<(), RecordError> {
        let text = serde_json::to_vec_pretty(journal).map_err(|e| {
            RecordError::io(
                &self.path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            )
        })?;
        let draft = self.path.with_extension("json.tmp");
        std::fs::write(&draft, text).map_err(|e| RecordError::io(&draft, e))?;
        std::fs::rename(&draft, &self.path).map_err(|e| RecordError::io(&self.path, e))
    }

    /// The episodes of `machine` with any part in `[t0_ns, t1_ns]`, oldest first.
    pub(crate) fn within(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> Vec<Episode> {
        let mut found: Vec<Episode> = self
            .state()
            .journal
            .episodes
            .iter()
            .filter(|e| e.machine == machine && e.t0_ns <= t1_ns && e.t1_ns >= t0_ns)
            .cloned()
            .collect();
        found.sort_by_key(|e| (e.t0_ns, e.id));
        found
    }

    /// Whether any episode of `machine` has a part in `[t0_ns, t1_ns]`.
    pub(crate) fn holds(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> bool {
        self.state()
            .journal
            .episodes
            .iter()
            .any(|e| e.machine == machine && e.t0_ns <= t1_ns && e.t1_ns >= t0_ns)
    }

    /// Whether the recording at `path` holds any part of an episode. Reads the end of
    /// the file, so it blocks.
    pub(crate) fn marks(&self, path: &Path) -> bool {
        if self.state().journal.episodes.is_empty() {
            return false;
        }
        let Ok(Some(index)) = read_index(path) else {
            return false;
        };
        match (index.about.get("machine"), index.span()) {
            (Some(machine), Some((t0_ns, t1_ns))) => self.holds(machine, t0_ns, t1_ns),
            _ => false,
        }
    }

    /// The episode begun and not yet ended, if there is one.
    pub(crate) fn open(&self) -> Option<OpenEpisode> {
        self.state().open.clone()
    }

    /// Marks `[t0_ns, t1_ns]` on `machine` as an episode called `name`, or
    /// `Episode <id>` when the name is empty. Blocks while the file is written.
    pub(crate) fn mark(
        &self,
        machine: &str,
        name: &str,
        t0_ns: i64,
        t1_ns: i64,
    ) -> Result<Episode, RecordError> {
        if t1_ns <= t0_ns {
            return Err(RecordError::EmptyEpisode);
        }
        let mut state = self.state();
        let id = state.journal.next_id;
        let episode = Episode {
            id,
            machine: machine.to_owned(),
            name: name_for(name, id),
            t0_ns,
            t1_ns,
        };
        state.journal.next_id = id + 1;
        state.journal.episodes.push(episode.clone());
        if let Err(error) = self.save(&state.journal) {
            // Not kept in memory either, or it would vanish at the next launch.
            state.journal.episodes.pop();
            return Err(error);
        }
        Ok(episode)
    }

    /// Begins an episode on `machine` at `now_ns`, to be ended later. Its number is
    /// taken now, so the name it shows while open is the one it keeps.
    pub(crate) fn begin(
        &self,
        machine: &str,
        name: &str,
        now_ns: i64,
    ) -> Result<OpenEpisode, RecordError> {
        let mut state = self.state();
        if let Some(open) = &state.open {
            return Err(RecordError::EpisodeOpen {
                name: open.name.clone(),
            });
        }
        let id = state.journal.next_id;
        state.journal.next_id = id + 1;
        let open = OpenEpisode {
            id,
            machine: machine.to_owned(),
            name: name_for(name, id),
            started_ns: now_ns,
        };
        state.open = Some(open.clone());
        Ok(open)
    }

    /// Ends the episode begun, at `now_ns`, and keeps it. Blocks while the file is
    /// written. If that fails the episode stays open, to be ended again.
    pub(crate) fn end(&self, now_ns: i64) -> Result<Episode, RecordError> {
        let mut state = self.state();
        let Some(open) = state.open.clone() else {
            return Err(RecordError::NoOpenEpisode);
        };
        let episode = Episode {
            id: open.id,
            machine: open.machine,
            name: open.name,
            t0_ns: open.started_ns,
            // A clock set back while it ran must not leave it ending before it began.
            t1_ns: now_ns.max(open.started_ns.saturating_add(1)),
        };
        state.journal.episodes.push(episode.clone());
        if let Err(error) = self.save(&state.journal) {
            state.journal.episodes.pop();
            return Err(error);
        }
        state.open = None;
        Ok(episode)
    }

    /// Gives episode `id` another name. Blocks while the file is written.
    pub(crate) fn rename(&self, id: u64, name: &str) -> Result<Episode, RecordError> {
        let mut state = self.state();
        let Some(at) = state.journal.episodes.iter().position(|e| e.id == id) else {
            return Err(RecordError::NoSuchEpisode { id });
        };
        let before = std::mem::replace(&mut state.journal.episodes[at].name, name_for(name, id));
        if let Err(error) = self.save(&state.journal) {
            state.journal.episodes[at].name = before;
            return Err(error);
        }
        Ok(state.journal.episodes[at].clone())
    }

    /// Forgets episode `id`. What was recorded over it stays. Blocks while the file is
    /// written.
    pub(crate) fn delete(&self, id: u64) -> Result<(), RecordError> {
        let mut state = self.state();
        let Some(at) = state.journal.episodes.iter().position(|e| e.id == id) else {
            return Err(RecordError::NoSuchEpisode { id });
        };
        let removed = state.journal.episodes.remove(at);
        if let Err(error) = self.save(&state.journal) {
            state.journal.episodes.insert(at, removed);
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BENCH: &str = "bench:8080";

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("temporary folder")
    }

    #[test]
    fn mark_should_name_an_unnamed_episode_by_its_number() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());

        let first = episodes.mark(BENCH, "  ", 10, 20).expect("marked");
        let second = episodes.mark(BENCH, "", 30, 40).expect("marked");

        assert_eq!(
            (first.name.as_str(), second.name.as_str()),
            ("Episode 1", "Episode 2")
        );
    }

    #[test]
    fn mark_should_keep_the_name_typed_without_the_space_around_it() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());

        let episode = episodes
            .mark(BENCH, " stall at 40 rpm\n", 10, 20)
            .expect("marked");

        assert_eq!(episode.name, "stall at 40 rpm");
    }

    #[test]
    fn mark_should_refuse_a_stretch_of_no_time() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());

        assert!(matches!(
            episodes.mark(BENCH, "", 20, 20),
            Err(RecordError::EmptyEpisode)
        ));
    }

    #[test]
    fn episodes_should_still_be_there_after_the_app_starts_again() {
        let folder = folder();
        let marked = Episodes::load(folder.path())
            .mark(BENCH, "grasp", 10, 20)
            .expect("marked");

        let again = Episodes::load(folder.path());

        assert_eq!(again.within(BENCH, 0, 100), vec![marked]);
    }

    #[test]
    fn a_number_should_not_be_given_again_after_its_episode_is_deleted() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let first = episodes.mark(BENCH, "", 10, 20).expect("marked");
        episodes.delete(first.id).expect("deleted");

        let again = Episodes::load(folder.path());
        let second = again.mark(BENCH, "", 30, 40).expect("marked");

        assert_eq!(second.id, first.id + 1);
    }

    #[test]
    fn within_should_give_those_with_any_part_in_the_stretch_oldest_first() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        episodes.mark(BENCH, "late", 50, 60).expect("marked");
        episodes.mark(BENCH, "early", 10, 20).expect("marked");
        episodes.mark(BENCH, "after", 80, 90).expect("marked");

        let names: Vec<String> = episodes
            .within(BENCH, 20, 50)
            .into_iter()
            .map(|e| e.name)
            .collect();

        assert_eq!(names, vec!["early", "late"]);
    }

    #[test]
    fn within_should_leave_out_another_machines_episodes() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        episodes.mark("other:8080", "", 10, 20).expect("marked");

        assert!(episodes.within(BENCH, 0, 100).is_empty());
        assert!(!episodes.holds(BENCH, 0, 100));
    }

    #[test]
    fn end_should_keep_the_episode_from_when_it_began_to_when_it_ended() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let open = episodes.begin(BENCH, "", 100).expect("begun");

        let episode = episodes.end(250).expect("ended");

        assert_eq!(
            (
                episode.id,
                episode.name.as_str(),
                episode.t0_ns,
                episode.t1_ns
            ),
            (open.id, "Episode 1", 100, 250)
        );
        assert_eq!(episodes.open(), None);
        assert_eq!(
            Episodes::load(folder.path()).within(BENCH, 0, 300),
            vec![episode]
        );
    }

    #[test]
    fn begin_should_refuse_a_second_episode_while_one_is_open() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        episodes.begin(BENCH, "grasp", 100).expect("begun");

        assert!(matches!(
            episodes.begin(BENCH, "", 200),
            Err(RecordError::EpisodeOpen { name }) if name == "grasp"
        ));
    }

    #[test]
    fn end_should_refuse_when_no_episode_was_begun() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());

        assert!(matches!(episodes.end(100), Err(RecordError::NoOpenEpisode)));
    }

    #[test]
    fn an_episode_marked_while_one_is_open_should_not_take_its_number() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let open = episodes.begin(BENCH, "", 100).expect("begun");

        let marked = episodes.mark(BENCH, "", 10, 20).expect("marked");
        let ended = episodes.end(200).expect("ended");

        assert_eq!((open.id, marked.id, ended.id), (1, 2, 1));
    }

    #[test]
    fn rename_should_change_the_name_and_keep_it() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let episode = episodes.mark(BENCH, "", 10, 20).expect("marked");

        let renamed = episodes.rename(episode.id, "overshoot").expect("renamed");

        assert_eq!(renamed.name, "overshoot");
        assert_eq!(
            Episodes::load(folder.path()).within(BENCH, 0, 100)[0].name,
            "overshoot"
        );
    }

    #[test]
    fn rename_to_nothing_should_go_back_to_the_number() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let episode = episodes.mark(BENCH, "overshoot", 10, 20).expect("marked");

        assert_eq!(
            episodes.rename(episode.id, "").expect("renamed").name,
            "Episode 1"
        );
    }

    #[test]
    fn rename_and_delete_should_refuse_an_episode_that_is_not_there() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());

        assert!(matches!(
            episodes.rename(7, "x"),
            Err(RecordError::NoSuchEpisode { id: 7 })
        ));
        assert!(matches!(
            episodes.delete(7),
            Err(RecordError::NoSuchEpisode { id: 7 })
        ));
    }

    #[test]
    fn delete_should_forget_the_episode() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        let episode = episodes.mark(BENCH, "", 10, 20).expect("marked");

        episodes.delete(episode.id).expect("deleted");

        assert!(
            Episodes::load(folder.path())
                .within(BENCH, 0, 100)
                .is_empty()
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_should_be_moved_aside_not_written_over() {
        let folder = folder();
        std::fs::write(folder.path().join(FILE), b"{ not json").expect("written");

        let episodes = Episodes::load(folder.path());
        episodes.mark(BENCH, "", 10, 20).expect("marked");

        assert_eq!(
            std::fs::read(folder.path().join(UNREADABLE)).expect("moved aside"),
            b"{ not json"
        );
    }

    #[test]
    fn mark_should_keep_nothing_when_the_file_cannot_be_written() {
        let folder = folder();
        let episodes = Episodes::load(folder.path());
        // A folder where the file should go, so writing it fails.
        std::fs::create_dir(folder.path().join(FILE)).expect("made");

        let outcome = episodes.mark(BENCH, "", 10, 20);

        assert!(matches!(outcome, Err(RecordError::Io { .. })));
        assert!(episodes.within(BENCH, 0, 100).is_empty());
    }
}
