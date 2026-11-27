//! Recording what happens on a connected machine, and playing it back.
//!
//! While a machine is connected, everything read from it is written to a file on its
//! own: its signals, its log, what agents asked to do and what came of it, the
//! commands and stops the operator sent, the pictures of every camera, at the rate the
//! machine connection kept them, each with what a vision service found in it
//! when one took it, its point clouds as the machine connection keeps them: thinned,
//! at most twice a second (see `disrupt_engine::cloud`), what vision services found
//! in 3D in them, kept the same way (the `segments` module), the machine's frame
//! system, so its scene can be shown as it was, each planned move of an arm with who
//! asked for it and what became of each run (the `moves` module), and what programs
//! drew with Viam's visualizer client and what the machine's world state stores held,
//! each change as it arrived (the `drawn` and `world_state` modules). Those recordings
//! take at most a set amount of room; the oldest are deleted to make more. A recording can be kept, which moves it
//! out of reach of that, and the operator can start and end a recording of their own,
//! which is always kept. See [`Recordings`].
//!
//! A stretch of a machine's time can be marked as an [`Episode`]: named, found again
//! from the list of recordings, and never deleted to make room. Episodes are kept
//! beside the recordings, not in them; the `episodes` module says why.
//!
//! A signal of the machine connected can be watched for going above or below a value
//! ([`Recordings::add_alert`]); each time it does, an episode is marked. The `alerts`
//! module says when.
//!
//! The recordings can be searched for where a signal went above or below a value
//! ([`Recordings::find`]); the `find` module says what counts as a stretch.
//!
//! Files are [MCAP](https://mcap.dev), the robotics standard, with JSON messages, so
//! they open in Foxglove and other tools as they are. What is in one is described in
//! the `format` module. A recording is played back through a [`Replay`]: its samples
//! go into an engine of their own, which answers the same queries as the live one.
//!
//! A file whose writing never finished, because the app was killed, has no index and
//! cannot be played back. Each one found when recording starts is mended: rewritten
//! with everything that can still be read from it.
//!
//! All file work happens on a thread of its own or in calls that say they block, never
//! on an async thread.

mod alerts;
mod cloud;
mod drawn;
mod episodes;
mod find;
mod format;
mod library;
mod moves;
mod recorder;
mod repair;
mod replay;
mod segments;
mod world_state;
mod writer;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::SystemTime;

use disrupt_agent::{BookedEpisode, Desk, EpisodeBook, EpisodeMark};
use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use disrupt_engine::cloud::Cloud;
use disrupt_machine::{
    Command, Connector, FrameSystem, Image, LogEntry, Plan, PlanEvent, Seen, Segments, State,
    VisualEvent, VisualsNow,
};

pub use alerts::{ALERT, Alert, MOST_ALERTS, QUIET_NS, Watching};
pub use drawn::{DrawnAt, DrawnTimeline};
pub use episodes::{Episode, LONGEST_NOTE, MOST_EPISODES, Mark, OPERATOR, OpenEpisode};
pub use find::{Found, RecordedSignal, Search, Side, Stretch, Wanted};
pub use library::Listing;
pub use moves::{RecordedPlan, RecordedRun};
pub use replay::{RecordedCloud, RecordedPicture, RecordedSegments, Replay};
pub use world_state::{WorldStateAt, WorldStateTimeline};

use alerts::Alerts;
use episodes::Episodes;
use format::CommandMessage;
use recorder::{Context, Note, Now};

/// What the recorder needs from the machine connection. [`Connector`] is the real
/// one; tests use their own.
pub trait Machine: Send + Sync + 'static {
    /// The address of the machine connected or being connected to, or `None` when
    /// there is none. Every signal read from it has this as its source.
    fn address(&self) -> Option<String>;
    /// The newest `limit` entries of the machine's log written from `t0_ns` to
    /// `t1_ns`, oldest first, and how many the stretch holds.
    fn logs(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize);
    /// The machine's frame system and its revision, once read; `None` for a machine
    /// whose parts have no frames, or one not read yet.
    fn frame_system(&self) -> Option<(u64, Arc<FrameSystem>)> {
        None
    }
    /// What became of the plans made on the machine connected, numbered after `after`,
    /// oldest first (see `Connector::plan_events`).
    fn plan_events(&self, _after: u64) -> Vec<PlanEvent> {
        Vec::new()
    }
    /// Plan `plan`, if it is still kept for the machine connected.
    fn planned(&self, _plan: u64) -> Option<Arc<Plan>> {
        None
    }
    /// Everything the machine's world state stores hold now, and the number of the
    /// last change to it (see `Connector::visuals`).
    fn visuals(&self) -> Option<VisualsNow> {
        None
    }
    /// The changes to what the stores hold numbered after `after`, oldest first.
    fn visual_events(&self, _after: u64) -> Vec<VisualEvent> {
        Vec::new()
    }
    /// Told whether a recording by hand is on, which records every camera, so the
    /// machine takes them all while it is, not only those shown (see
    /// `Connector::record_cameras`).
    fn record_cameras(&self, _recording: bool) {}
}

impl Machine for Connector {
    fn address(&self) -> Option<String> {
        let status = self.status();
        if status.state == State::Idle {
            None
        } else {
            status.address
        }
    }

    fn logs(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize) {
        Connector::logs(self, t0_ns, t1_ns, limit)
    }

    fn frame_system(&self) -> Option<(u64, Arc<FrameSystem>)> {
        Connector::frame_system(self)
    }

    fn plan_events(&self, after: u64) -> Vec<PlanEvent> {
        Connector::plan_events(self, after)
    }

    fn planned(&self, plan: u64) -> Option<Arc<Plan>> {
        Connector::planned(self, plan)
    }

    fn visuals(&self) -> Option<VisualsNow> {
        Some(Connector::visuals(self).now())
    }

    fn visual_events(&self, after: u64) -> Vec<VisualEvent> {
        Connector::visuals(self).events_after(after)
    }

    fn record_cameras(&self, recording: bool) {
        Connector::record_cameras(self, recording);
    }
}

/// Why something to do with recordings failed.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// A file could not be read or written.
    #[error("could not use {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// A file is not a recording this app can read, or could not be written as one.
    #[error("{path} is not a readable recording: {reason}")]
    Mcap {
        /// The file.
        path: PathBuf,
        /// What the MCAP library said.
        reason: String,
    },
    /// The file's writing never finished, and it could not be mended.
    #[error("{} was not finished: the app stopped while writing it", .path.display())]
    Unfinished {
        /// The file.
        path: PathBuf,
    },
    /// No recording goes by that name.
    #[error("there is no recording called {file}")]
    NoSuchRecording {
        /// The name asked for.
        file: String,
    },
    /// This app was started with recording turned off.
    #[error("recording is turned off")]
    Off,
    /// A recording was asked for with no machine connected.
    #[error("there is nothing to record: connect to a machine first")]
    NothingToRecord,
    /// A recording was started while one started by hand was still going.
    #[error("already recording {name}")]
    AlreadyRecording {
        /// The recording going.
        name: String,
    },
    /// The recorder has finished, as it does when the app ends.
    #[error("the recorder has stopped")]
    Stopped,
    /// An episode was marked with no machine connected and no recording open.
    #[error("an episode is marked on a machine: connect to one first")]
    NoMachine,
    /// An episode was marked over a stretch with no length.
    #[error("an episode must end after it begins")]
    EmptyEpisode,
    /// An episode was begun while another was still open.
    #[error("{name} is still open: end it first")]
    EpisodeOpen {
        /// The episode open.
        name: String,
    },
    /// An episode was ended when none had been begun.
    #[error("no episode has been begun")]
    NoOpenEpisode,
    /// No episode has that number.
    #[error("there is no episode {id}")]
    NoSuchEpisode {
        /// The number asked for.
        id: u64,
    },
    /// An episode's note is longer than [`LONGEST_NOTE`].
    #[error("a note is at most {LONGEST_NOTE} characters")]
    NoteTooLong,
    /// [`MOST_EPISODES`] are kept already.
    #[error("{MOST_EPISODES} episodes are kept already: delete some to mark more")]
    TooManyEpisodes,
    /// An alert was asked for with no signal, or a value that is not a number.
    #[error("an alert watches a named signal for going above or below a number")]
    NoAlert,
    /// [`MOST_ALERTS`] are set already.
    #[error("{MOST_ALERTS} alerts are set already: delete some to set more")]
    TooManyAlerts,
    /// No alert has this number.
    #[error("there is no alert {id}")]
    NoSuchAlert {
        /// The number asked for.
        id: u64,
    },
}

impl RecordError {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }

    pub(crate) fn mcap(path: &Path, error: mcap::McapError) -> Self {
        Self::Mcap {
            path: path.to_owned(),
            reason: error.to_string(),
        }
    }
}

/// A recording being written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Active {
    /// Its name to [`Recordings`], as in [`Listing::file`].
    pub file: String,
    /// The name the operator gave it, or empty for one made on its own.
    pub name: String,
    /// The address of the machine recorded.
    pub machine: String,
    /// When it started, nanoseconds since 1970.
    pub started_ns: i64,
}

/// What is being recorded now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Where recordings are kept, or `None` when recording is turned off.
    pub folder: Option<PathBuf>,
    /// The recording made on its own while a machine is connected.
    pub auto: Option<Active>,
    /// The recording the operator started, until they end it.
    pub named: Option<Active>,
    /// Why the last recording stopped early, such as a full disk.
    pub problem: Option<String>,
    /// The episode begun and not yet ended.
    pub episode: Option<OpenEpisode>,
}

struct Running {
    folder: PathBuf,
    episodes: Arc<Episodes>,
    alerts: Arc<Alerts>,
    notes: Sender<Note>,
    now: Arc<Mutex<Now>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// The recordings of this app: the one being written, the folder they are kept in,
/// and opening them again.
pub struct Recordings {
    running: Option<Running>,
}

impl Recordings {
    /// Recording turned off: nothing is written and there is nothing to open.
    pub fn off() -> Self {
        Self { running: None }
    }

    /// Starts recording into `folder`, which is created if missing, keeping recordings
    /// made on their own to `limit_bytes` in all. Mends any recording left unfinished
    /// by an earlier run first. Blocks while it does.
    pub fn start(
        folder: &Path,
        limit_bytes: u64,
        engine: Arc<Engine>,
        desk: Arc<Desk>,
        machine: Arc<dyn Machine>,
    ) -> Result<Self, RecordError> {
        library::prepare(folder)?;
        for path in library::unfinished(folder) {
            match repair::mend(&path) {
                Ok(mended) => tracing::info!(
                    path = %path.display(),
                    messages = mended.messages,
                    cut_short = mended.cut_short,
                    "mended a recording left unfinished"
                ),
                Err(error) => tracing::warn!(%error, "could not mend a recording"),
            }
        }
        let episodes = Arc::new(Episodes::load(folder));
        let alerts = Arc::new(Alerts::load(folder));
        if let Err(error) = library::prune(folder, limit_bytes, &[], &|path| episodes.marks(path)) {
            tracing::warn!(%error, "could not make room for recordings");
        }
        let (notes, inbox) = mpsc::channel();
        let now = Arc::new(Mutex::new(Now::default()));
        let context = Context {
            folder: folder.to_owned(),
            limit_bytes,
            engine,
            desk,
            machine,
            episodes: Arc::clone(&episodes),
            alerts: Arc::clone(&alerts),
            drawings: None,
        };
        let shared = Arc::clone(&now);
        let thread = std::thread::Builder::new()
            .name("recorder".to_owned())
            .spawn(move || recorder::run(context, &inbox, shared))
            .map_err(|e| RecordError::io(folder, e))?;
        Ok(Self {
            running: Some(Running {
                folder: folder.to_owned(),
                episodes,
                alerts,
                notes,
                now,
                thread: Mutex::new(Some(thread)),
            }),
        })
    }

    fn running(&self) -> Result<&Running, RecordError> {
        self.running.as_ref().ok_or(RecordError::Off)
    }

    /// What is being recorded now.
    pub fn status(&self) -> Status {
        match &self.running {
            None => Status {
                folder: None,
                auto: None,
                named: None,
                problem: None,
                episode: None,
            },
            Some(running) => {
                let now = running
                    .now
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                Status {
                    folder: Some(running.folder.clone()),
                    auto: now.auto,
                    named: now.named,
                    problem: now.problem,
                    episode: running.episodes.open(),
                }
            }
        }
    }

    /// Every recording, newest first. Reads the end of each file, so it blocks.
    pub fn list(&self) -> Result<Vec<Listing>, RecordError> {
        let running = self.running()?;
        let status = self.status();
        let active: Vec<Active> = [status.auto, status.named].into_iter().flatten().collect();
        let writing: Vec<PathBuf> = active
            .iter()
            .map(|active| running.folder.join(&active.file))
            .collect();
        let mut listed = library::list(&running.folder, &writing)?;
        // A file being written has no index to say when it started, but the recorder
        // knows.
        let now_ns = library::nanos(SystemTime::now());
        for listing in &mut listed {
            if let Some(active) = active.iter().find(|a| a.file == listing.file) {
                listing.t0_ns = Some(active.started_ns);
                listing.machine = Some(active.machine.clone());
            }
            // One being written runs up to now.
            if let (Some(machine), Some(t0_ns)) = (&listing.machine, listing.t0_ns) {
                let t1_ns = listing.t1_ns.unwrap_or(now_ns);
                listing.episodes = running.episodes.within(machine, t0_ns, t1_ns);
            }
        }
        Ok(listed)
    }

    /// The episodes of `machine` with any part in `[t0_ns, t1_ns]`, oldest first.
    /// None when recording is turned off.
    pub fn episodes(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> Vec<Episode> {
        self.running
            .as_ref()
            .map(|running| running.episodes.within(machine, t0_ns, t1_ns))
            .unwrap_or_default()
    }

    /// Marks `[t0_ns, t1_ns]` on `machine` as an episode called `name`, or
    /// `Episode <id>` when the name is empty. A recording made on its own that holds
    /// any of it is no longer deleted to make room. Blocks while it is written down.
    pub fn mark_episode(
        &self,
        machine: &str,
        name: &str,
        t0_ns: i64,
        t1_ns: i64,
    ) -> Result<Episode, RecordError> {
        self.running()?.episodes.mark(machine, name, t0_ns, t1_ns)
    }

    /// Begins an episode now on the machine being recorded, to be ended with
    /// [`Recordings::end_episode`]. It ends by itself when that machine disconnects or
    /// the app closes.
    pub fn begin_episode(&self, name: &str) -> Result<OpenEpisode, RecordError> {
        let running = self.running()?;
        let machine = self
            .status()
            .auto
            .map(|active| active.machine)
            .ok_or(RecordError::NoMachine)?;
        running
            .episodes
            .begin(&machine, name, library::nanos(SystemTime::now()))
    }

    /// Ends the episode begun, now, and keeps it. Blocks while it is written down.
    pub fn end_episode(&self) -> Result<Episode, RecordError> {
        self.running()?
            .episodes
            .end(library::nanos(SystemTime::now()))
    }

    /// Gives episode `id` another name; an empty one puts back `Episode <id>`. Blocks
    /// while it is written down.
    pub fn rename_episode(&self, id: u64, name: &str) -> Result<Episode, RecordError> {
        self.running()?.episodes.rename(id, name)
    }

    /// Marks `mark` as an episode, with its note and who marked it. Blocks while it is
    /// written down.
    pub fn mark_episode_by(&self, mark: Mark) -> Result<Episode, RecordError> {
        self.running()?.episodes.mark_by(mark)
    }

    /// Gives episode `id` the note `note`; an empty one takes its note away. Blocks
    /// while it is written down.
    pub fn note_episode(&self, id: u64, note: &str) -> Result<Episode, RecordError> {
        self.running()?.episodes.note(id, note)
    }

    /// Forgets episode `id`. What was recorded over it stays, and may again be deleted
    /// to make room. Blocks while it is written down.
    pub fn delete_episode(&self, id: u64) -> Result<(), RecordError> {
        self.running()?.episodes.delete(id)
    }

    /// Asks the recorder something and waits for its answer.
    fn ask<T>(
        &self,
        note: impl FnOnce(Sender<Result<T, RecordError>>) -> Note,
    ) -> Result<T, RecordError> {
        let running = self.running()?;
        let (reply, answer) = mpsc::channel();
        running
            .notes
            .send(note(reply))
            .map_err(|_| RecordError::Stopped)?;
        answer.recv().map_err(|_| RecordError::Stopped)?
    }

    /// Starts a recording called `name` of the machine connected, kept until the
    /// operator deletes it. Returns its file. Blocks until the file is created.
    pub fn record(&self, name: &str) -> Result<String, RecordError> {
        let name = name.to_owned();
        self.ask(|reply| Note::Start { name, reply })
    }

    /// Ends the recording started by [`Recordings::record`], and returns its file, or
    /// `None` when none was going. Blocks until the file is finished.
    pub fn end(&self) -> Result<Option<String>, RecordError> {
        self.ask(|reply| Note::End { reply })
    }

    /// Keeps the recording `file`, made on its own, so it is never deleted to make
    /// room. Keeping the one being written finishes it, and a new one carries on from
    /// that moment. Returns its new file. Blocks while it moves.
    pub fn keep(&self, file: &str) -> Result<String, RecordError> {
        let running = self.running()?;
        if !file.starts_with(&format!("{}/", library::AUTO)) {
            return Err(RecordError::NoSuchRecording {
                file: file.to_owned(),
            });
        }
        let path = library::resolve(&running.folder, file)?;
        self.ask(|reply| Note::Keep { path, reply })
    }

    /// Opens the recording `file` to play it back. Reads all of it but its pictures,
    /// so it blocks, for about as long as reading the file from disk.
    pub fn open(&self, file: &str) -> Result<Replay, RecordError> {
        let running = self.running()?;
        let path = library::resolve(&running.folder, file)?;
        Replay::open(&path)
    }

    /// The stretches during which a signal was above or below a value, in every
    /// finished recording, at most `limit` of each. Reads through each recording that
    /// holds the signal, so it blocks for about as long as reading those from disk.
    pub fn find(&self, wanted: &Wanted, limit: usize) -> Result<Search, RecordError> {
        let running = self.running()?;
        let listed = self.list()?;
        Ok(find::search(&running.folder, &listed, wanted, limit))
    }

    /// The alerts set on `machine`, oldest first, each with whether its signal is past
    /// the value now. None while recording is turned off.
    pub fn alerts(&self, machine: &str) -> Vec<Watching> {
        self.running
            .as_ref()
            .map_or_else(Vec::new, |running| running.alerts.of(machine))
    }

    /// Watches a signal of `machine` for going above or below a value, from the
    /// samples that arrive after this returns, and marks an episode each time it does.
    /// Blocks while the alert is written down.
    pub fn add_alert(&self, machine: &str, wanted: &Wanted) -> Result<Alert, RecordError> {
        let (machine, wanted) = (machine.to_owned(), wanted.clone());
        self.ask(|reply| Note::Watch {
            machine,
            wanted,
            reply,
        })
    }

    /// Deletes an alert. Blocks while that is written down.
    pub fn delete_alert(&self, id: u64) -> Result<(), RecordError> {
        self.running()?.alerts.delete(id)
    }

    /// Every signal the finished recordings hold, by name. Reads the end of each
    /// file, so it blocks.
    pub fn recorded_signals(&self) -> Result<Vec<RecordedSignal>, RecordError> {
        let running = self.running()?;
        let listed = self.list()?;
        Ok(find::signals(&running.folder, &listed))
    }

    /// Notes that the operator sent `command` to `component`.
    pub fn command(&self, component: &str, command: &Command) {
        self.note(Note::Command {
            t_ns: library::nanos(SystemTime::now()),
            command: CommandMessage {
                component: component.to_owned(),
                method: command.method().to_owned(),
                detail: format!("{command:?}"),
            },
        });
    }

    /// Notes that the operator ran `plan`: the arm handed every step of it.
    pub fn ran_plan(&self, plan: &Plan) {
        self.note(Note::Command {
            t_ns: library::nanos(SystemTime::now()),
            command: CommandMessage {
                component: plan.component.clone(),
                method: "MoveThroughJointPositions".to_owned(),
                detail: format!("plan {}: {:?}", plan.plan, plan.steps),
            },
        });
    }

    /// Notes that the operator sent `command`, a JSON object, to `component`'s
    /// DoCommand.
    pub fn do_command(&self, component: &str, command: &serde_json::Value) {
        self.note(Note::Command {
            t_ns: library::nanos(SystemTime::now()),
            command: CommandMessage {
                component: component.to_owned(),
                method: "DoCommand".to_owned(),
                detail: command.to_string(),
            },
        });
    }

    /// Notes that the operator pressed Stop.
    pub fn stop(&self) {
        self.note(Note::Stop {
            t_ns: library::nanos(SystemTime::now()),
        });
    }

    /// Notes a picture `camera` took at `t_ns`, shown to the operator.
    pub fn picture(&self, camera: &str, t_ns: i64, image: &Image) {
        self.note(Note::Picture {
            t_ns,
            camera: camera.to_owned(),
            image: image.clone(),
            seen: None,
        });
    }

    /// Notes a picture a vision service took from `camera` at `t_ns`, shown to the
    /// operator, with what the service found in it. Played back, the two are given
    /// together ([`Replay::picture`]).
    pub fn seen_picture(&self, camera: &str, t_ns: i64, image: &Image, seen: &Seen) {
        self.note(Note::Picture {
            t_ns,
            camera: camera.to_owned(),
            image: image.clone(),
            seen: Some(seen.clone()),
        });
    }

    /// Records what programs draw in `drawings` from now on, each change as it is made,
    /// and everything drawn at the start of each recording. Call it once.
    pub fn watch_drawings(&self, drawings: &Arc<Drawings>) {
        let Some(running) = &self.running else {
            return;
        };
        // Watched first, so no change falls between the two; one told twice is written
        // once.
        let notes = Mutex::new(running.notes.clone());
        drawings.watch(move |change| {
            let _ = notes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(Note::Drawn(change));
        });
        self.note(Note::Drawings(Arc::clone(drawings)));
    }

    /// Notes a point cloud `camera` took at `t_ns`, as kept to look back at.
    pub fn cloud(&self, camera: &str, t_ns: i64, cloud: &Arc<Cloud>) {
        self.note(Note::Cloud {
            t_ns,
            camera: camera.to_owned(),
            cloud: Arc::clone(cloud),
        });
    }

    /// Notes what a vision service found in 3D in `camera`'s view at `t_ns`, as kept
    /// to look back at.
    pub fn segments(&self, camera: &str, t_ns: i64, segments: &Arc<Segments>) {
        self.note(Note::Segments {
            t_ns,
            camera: camera.to_owned(),
            segments: Arc::clone(segments),
        });
    }

    fn note(&self, note: Note) {
        if let Some(running) = &self.running {
            // Fails only once the recorder has finished, when there is nothing to do.
            let _ = running.notes.send(note);
        }
    }

    /// Finishes every file being written and stops recording. Call it before the app
    /// ends, or recordings are left to be mended next time. Blocks until done; calling
    /// it again does nothing.
    pub fn finish(&self) {
        let Some(running) = &self.running else {
            return;
        };
        let _ = running.notes.send(Note::Finish);
        let thread = running
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// Agents mark episodes and look them up here, as the operator does.
impl EpisodeBook for Recordings {
    fn mark(&self, mark: EpisodeMark) -> Result<BookedEpisode, String> {
        self.mark_episode_by(Mark {
            machine: mark.machine,
            name: mark.name,
            note: mark.note,
            by: mark.by,
            t0_ns: mark.t0_ns,
            t1_ns: mark.t1_ns,
        })
        .map(booked)
        .map_err(|e| e.to_string())
    }

    fn within(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> Vec<BookedEpisode> {
        self.episodes(machine, t0_ns, t1_ns)
            .into_iter()
            .map(booked)
            .collect()
    }
}

fn booked(episode: Episode) -> BookedEpisode {
    BookedEpisode {
        id: episode.id,
        name: episode.name,
        note: episode.note,
        by: episode.by,
        t0_ns: episode.t0_ns,
        t1_ns: episode.t1_ns,
    }
}

impl Drop for Recordings {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::{About, FileWriter};

    struct Nothing;

    impl Machine for Nothing {
        fn address(&self) -> Option<String> {
            None
        }

        fn logs(&self, _: i64, _: i64, _: usize) -> (Vec<LogEntry>, usize) {
            (Vec::new(), 0)
        }
    }

    #[test]
    fn start_should_mend_a_recording_left_unfinished() {
        let folder = tempfile::tempdir().expect("temporary folder");
        library::prepare(folder.path()).expect("prepared");
        let mut writer = FileWriter::create(
            &folder.path().join("auto/killed.mcap"),
            &About {
                machine: "bench:8080".to_owned(),
                name: String::new(),
                by_hand: false,
                started_ns: 0,
            },
        )
        .expect("created");
        writer.stop(100).expect("written");
        writer.flush().expect("flushed");
        // Left unfinished, as when the app is killed.
        std::mem::forget(writer);

        let recordings = Recordings::start(
            folder.path(),
            u64::MAX,
            Arc::new(Engine::new(1)),
            Arc::new(Desk::default()),
            Arc::new(Nothing),
        )
        .expect("starts");

        let listed = recordings.list().expect("listed");
        assert_eq!(
            (listed[0].problem.as_deref(), listed[0].t0_ns),
            (None, Some(100))
        );
    }
}
