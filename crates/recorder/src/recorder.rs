//! The thread that writes recordings. It owns the files; everything else talks to it
//! through [`Note`]s, so no file I/O runs on an async thread or holds up a renderer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use disrupt_agent::{CallState, Desk, JOURNAL_CAPACITY};
use disrupt_engine::cloud::Cloud;
use disrupt_engine::{Engine, SignalId};
use disrupt_machine::{Image, LOG_CAPACITY, Seen, Segments};

use crate::alerts::Alerts;
use crate::drawn::DrawnSoFar;
use crate::episodes::Episodes;
use crate::format::CommandMessage;
use crate::library::{self, AUTO, KEPT};
use crate::moves::MovesSoFar;
use crate::world_state::WorldStateSoFar;
use crate::writer::{About, FileWriter};
use crate::{Active, Alert, Machine, RecordError, Wanted};

/// How often new samples, calls and log entries are written.
const TICK: Duration = Duration::from_millis(250);
/// How often the recordings made on their own are trimmed to the size limit.
const PRUNE_EVERY: Duration = Duration::from_secs(60);
/// How long to wait before starting a recording again after writing one failed, so a
/// full disk is not tried four times a second.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// How often what has been written is put on disk: at most this much is lost if the
/// app is killed.
const FLUSH_EVERY: Duration = Duration::from_secs(5);
/// Samples taken from one signal at a time.
const BATCH: usize = 10_000;

/// A message to the recorder thread.
pub(crate) enum Note {
    Command {
        t_ns: i64,
        command: CommandMessage,
    },
    Stop {
        t_ns: i64,
    },
    Picture {
        t_ns: i64,
        camera: String,
        image: Image,
        /// What a vision service found in it, written beside it.
        seen: Option<Seen>,
    },
    Cloud {
        t_ns: i64,
        camera: String,
        cloud: Arc<Cloud>,
    },
    /// What a vision service found in 3D, as kept.
    Segments {
        t_ns: i64,
        camera: String,
        segments: Arc<Segments>,
    },
    /// A change to what programs have drawn.
    Drawn(disrupt_draw::Change),
    /// What programs draw, to start each recording from.
    Drawings(Arc<disrupt_draw::Drawings>),
    /// Start a recording by hand, called `name`. Answers with its file.
    Start {
        name: String,
        reply: Sender<Result<String, RecordError>>,
    },
    /// End the recording started by hand. Answers with its file, if there was one.
    End {
        reply: Sender<Result<Option<String>, RecordError>>,
    },
    /// Move a recording made on its own to the kept ones. Answers with its new file.
    Keep {
        path: PathBuf,
        reply: Sender<Result<String, RecordError>>,
    },
    /// Set an alert on a machine, watched from the samples that arrive from now on.
    /// Answers with the alert.
    Watch {
        machine: String,
        wanted: Wanted,
        reply: Sender<Result<Alert, RecordError>>,
    },
    /// Finish every file and end the thread.
    Finish,
}

/// What is being recorded, for anyone to read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) auto: Option<Active>,
    pub(crate) named: Option<Active>,
    pub(crate) problem: Option<String>,
}

/// What the thread reads from.
pub(crate) struct Context {
    pub(crate) folder: PathBuf,
    pub(crate) limit_bytes: u64,
    pub(crate) engine: Arc<Engine>,
    pub(crate) desk: Arc<Desk>,
    pub(crate) machine: Arc<dyn Machine>,
    pub(crate) episodes: Arc<Episodes>,
    pub(crate) alerts: Arc<Alerts>,
    /// What programs draw, once the recorder is told.
    pub(crate) drawings: Option<Arc<disrupt_draw::Drawings>>,
}

/// One file being written, and how far into each source it has got.
struct Session {
    writer: FileWriter,
    active: Active,
    /// The next sample to write, per signal.
    cursors: HashMap<SignalId, u64>,
    /// Agent calls already written.
    calls: HashSet<u64>,
    /// Log entries from this time on are still to be written.
    logs_from: i64,
    /// When the file was last put on disk.
    flushed_at: Instant,
    /// The revision of the machine's frame system this file has, if any.
    frames: Option<u64>,
    /// The plans this file has.
    moves: MovesSoFar,
    /// The drawings this file has.
    drawn: DrawnSoFar,
    /// What the world state stores held, as this file has it.
    world_state: WorldStateSoFar,
}

fn now_ns() -> i64 {
    library::nanos(SystemTime::now())
}

impl Session {
    /// Starts writing `path`, from now on: samples already stored are not written.
    fn start(
        ctx: &Context,
        path: &Path,
        machine: &str,
        name: &str,
        by_hand: bool,
    ) -> Result<Self, RecordError> {
        let started_ns = now_ns();
        let writer = FileWriter::create(
            path,
            &About {
                machine: machine.to_owned(),
                name: name.to_owned(),
                by_hand,
                started_ns,
            },
        )?;
        let cursors = ctx
            .engine
            .catalog()
            .into_iter()
            .filter(|meta| meta.source == machine)
            .filter_map(|meta| Some((meta.id, ctx.engine.appended(meta.id).ok()?)))
            .collect();
        let mut session = Self {
            active: Active {
                file: library::file_of(&ctx.folder, path),
                name: name.to_owned(),
                machine: machine.to_owned(),
                started_ns,
            },
            writer,
            cursors,
            calls: HashSet::new(),
            logs_from: started_ns,
            flushed_at: Instant::now(),
            frames: None,
            moves: MovesSoFar::from_now(ctx.machine.as_ref()),
            drawn: DrawnSoFar::default(),
            world_state: WorldStateSoFar::default(),
        };
        session.start_drawn(ctx, started_ns)?;
        session
            .world_state
            .start(&mut session.writer, started_ns, ctx.machine.as_ref())?;
        Ok(session)
    }

    /// Writes everything drawn now, at `t_ns`, when the recorder has been told what
    /// programs draw.
    fn start_drawn(&mut self, ctx: &Context, t_ns: i64) -> Result<(), RecordError> {
        match &ctx.drawings {
            Some(drawings) => self.drawn.start(&mut self.writer, t_ns, drawings),
            None => Ok(()),
        }
    }

    /// A new file at `path` carrying on exactly where this one stops, so nothing is
    /// written twice or missed. Returns the finished old file and the new session.
    fn carry_on(mut self, ctx: &Context, path: &Path) -> Result<(PathBuf, Self), RecordError> {
        // Caught up first, so the new file starts exactly where this one ends.
        self.catch_up(ctx)?;
        let started_ns = now_ns();
        let writer = FileWriter::create(
            path,
            &About {
                machine: self.active.machine.clone(),
                name: String::new(),
                by_hand: false,
                started_ns,
            },
        )?;
        let mut next = Self {
            active: Active {
                file: library::file_of(&ctx.folder, path),
                name: self.active.name.clone(),
                machine: self.active.machine.clone(),
                started_ns,
            },
            writer,
            cursors: self.cursors.clone(),
            calls: self.calls.clone(),
            logs_from: self.logs_from,
            flushed_at: Instant::now(),
            // Each file holds the frame system, so it can be played back on its own.
            frames: None,
            moves: self.moves.carried_on(),
            drawn: DrawnSoFar::default(),
            // Each file starts with all the stores hold, like the frame system.
            world_state: WorldStateSoFar::default(),
        };
        next.start_drawn(ctx, started_ns)?;
        next.world_state
            .start(&mut next.writer, started_ns, ctx.machine.as_ref())?;
        let old = self.close(ctx)?;
        Ok((old, next))
    }

    /// Writes what happened since the last time.
    fn catch_up(&mut self, ctx: &Context) -> Result<(), RecordError> {
        let now = now_ns();
        for meta in ctx.engine.catalog() {
            if meta.source != self.active.machine {
                continue;
            }
            // A signal that appeared after the recording started is written from its
            // first sample.
            let cursor = self.cursors.entry(meta.id).or_insert(0);
            while let Ok(drained) = ctx.engine.samples_after(meta.id, *cursor, BATCH) {
                if drained.missed > 0 {
                    tracing::warn!(
                        signal = meta.name,
                        missed = drained.missed,
                        "recorder fell behind"
                    );
                }
                for sample in &drained.samples {
                    self.writer
                        .sample(&meta.name, &meta.unit, &meta.source, *sample)?;
                }
                *cursor = drained.next;
                if drained.samples.len() < BATCH {
                    break;
                }
            }
        }

        let (calls, _) = ctx
            .desk
            .calls(self.active.started_ns, now, JOURNAL_CAPACITY);
        for call in calls {
            let ended = !matches!(call.state, CallState::Asking | CallState::Running);
            if ended && self.calls.insert(call.id) {
                self.writer.call(&call)?;
            }
        }

        let (entries, _) = ctx.machine.logs(self.logs_from, now, LOG_CAPACITY);
        for entry in &entries {
            self.writer.log(entry)?;
        }
        if let Some(last) = entries.last() {
            self.logs_from = last.t_ns.saturating_add(1);
        }

        self.moves
            .catch_up(&mut self.writer, ctx.machine.as_ref())?;
        self.drawn.flush(&mut self.writer, now_ns())?;
        self.world_state
            .catch_up(&mut self.writer, ctx.machine.as_ref(), now_ns())?;

        if let Some((revision, system)) = ctx.machine.frame_system()
            && self.frames != Some(revision)
        {
            self.writer.frames(now, &system)?;
            self.frames = Some(revision);
        }
        if self.flushed_at.elapsed() >= FLUSH_EVERY {
            self.writer.flush()?;
            self.flushed_at = Instant::now();
        }
        Ok(())
    }

    /// Writes what is left, including calls still under way as they stand, and closes
    /// the file.
    fn finish(mut self, ctx: &Context) -> Result<PathBuf, RecordError> {
        self.catch_up(ctx)?;
        self.close(ctx)
    }

    /// Writes the calls still under way, as they stand, and closes the file without
    /// reading anything newer.
    fn close(mut self, ctx: &Context) -> Result<PathBuf, RecordError> {
        // Points held back go in, at their own times, so the file ends with them.
        self.drawn.flush(&mut self.writer, i64::MAX)?;
        let (calls, _) = ctx
            .desk
            .calls(self.active.started_ns, now_ns(), JOURNAL_CAPACITY);
        for call in calls {
            if self.calls.insert(call.id) {
                self.writer.call(&call)?;
            }
        }
        self.writer.finish()
    }

    fn write_note(&mut self, note: &Note) -> Result<(), RecordError> {
        match note {
            Note::Command { t_ns, command } => self.writer.command(*t_ns, command),
            Note::Stop { t_ns } => self.writer.stop(*t_ns),
            Note::Picture {
                t_ns,
                camera,
                image,
                seen,
            } => {
                self.writer.picture(camera, *t_ns, image)?;
                match seen {
                    Some(seen) => self.writer.seen(camera, *t_ns, image, seen),
                    None => Ok(()),
                }
            }
            Note::Cloud {
                t_ns,
                camera,
                cloud,
            } => self.writer.cloud(camera, *t_ns, cloud),
            Note::Segments {
                t_ns,
                camera,
                segments,
            } => self.writer.segments(camera, *t_ns, segments),
            Note::Drawn(change) => self.drawn.change(&mut self.writer, change),
            _ => Ok(()),
        }
    }
}

/// The recorder's state between ticks.
struct Recorder {
    ctx: Context,
    now: Arc<Mutex<Now>>,
    auto: Option<Session>,
    named: Option<Session>,
    problem: Option<String>,
    failed_at: Option<Instant>,
    pruned_at: Instant,
    /// Whether the machine was last told a recording by hand is on.
    told_recording: bool,
}

impl Recorder {
    fn fail(&mut self, error: &RecordError) {
        tracing::warn!(%error, "recording stopped");
        self.problem = Some(error.to_string());
        self.failed_at = Some(Instant::now());
    }

    fn writing(&self) -> Vec<PathBuf> {
        [&self.auto, &self.named]
            .into_iter()
            .flatten()
            .map(|session| session.writer.path().to_owned())
            .collect()
    }

    fn prune(&mut self) {
        self.pruned_at = Instant::now();
        let writing = self.writing();
        let episodes = &self.ctx.episodes;
        if let Err(error) =
            library::prune(&self.ctx.folder, self.ctx.limit_bytes, &writing, &|path| {
                episodes.marks(path)
            })
        {
            tracing::warn!(%error, "could not make room for recordings");
        }
    }

    /// Ends the episode left open, unless it is of `machine`: an episode is of one
    /// machine, and ends when that machine is no longer the one connected.
    fn end_episode_unless_of(&mut self, machine: Option<&String>) {
        let open = self.ctx.episodes.open();
        if open.is_some_and(|open| Some(&open.machine) != machine)
            && let Err(error) = self.ctx.episodes.end(now_ns())
        {
            tracing::warn!(%error, "could not keep the episode left open");
        }
    }

    /// Has the alerts look at what arrived, and marks an episode for each stretch one
    /// saw end. With no machine, or another, the stretches under way end.
    fn watch(&mut self, machine: Option<&str>) {
        for mark in self.ctx.alerts.observe(&self.ctx.engine, machine) {
            if let Err(error) = self.ctx.episodes.mark_by(mark) {
                tracing::warn!(%error, "could not mark the episode an alert found");
            }
        }
    }

    fn close_auto(&mut self) {
        if let Some(session) = self.auto.take() {
            if let Err(error) = session.finish(&self.ctx) {
                self.fail(&error);
            }
            self.prune();
        }
    }

    fn close_named(&mut self) -> Result<Option<String>, RecordError> {
        match self.named.take() {
            Some(session) => {
                let path = session.finish(&self.ctx)?;
                Ok(Some(library::file_of(&self.ctx.folder, &path)))
            }
            None => Ok(None),
        }
    }

    /// Starts, ends or carries on recording as the machine connection changes, then
    /// writes what happened since the last tick.
    fn tick(&mut self) {
        let machine = self.ctx.machine.address();
        self.end_episode_unless_of(machine.as_ref());
        if self
            .auto
            .as_ref()
            .is_some_and(|s| Some(&s.active.machine) != machine.as_ref())
        {
            self.close_auto();
        }
        if self
            .named
            .as_ref()
            .is_some_and(|s| Some(&s.active.machine) != machine.as_ref())
            && let Err(error) = self.close_named()
        {
            self.fail(&error);
        }
        let may_start = self.failed_at.is_none_or(|at| at.elapsed() >= RETRY_AFTER);
        if self.auto.is_none()
            && may_start
            && let Some(machine) = &machine
        {
            let started = SystemTime::now();
            let path = library::new_path(
                &self.ctx.folder.join(AUTO),
                &library::auto_name(started, machine),
            );
            match Session::start(&self.ctx, &path, machine, "", false) {
                Ok(session) => {
                    self.auto = Some(session);
                    self.problem = None;
                }
                Err(error) => self.fail(&error),
            }
        }
        for which in [true, false] {
            let session = if which {
                &mut self.auto
            } else {
                &mut self.named
            };
            if let Some(s) = session
                && let Err(error) = s.catch_up(&self.ctx)
            {
                *session = None;
                self.fail(&error);
            }
        }
        self.watch(machine.as_deref());
        if self.pruned_at.elapsed() >= PRUNE_EVERY {
            self.prune();
        }
    }

    fn handle(&mut self, note: Note) {
        match note {
            Note::Start { name, reply } => {
                let _ = reply.send(self.start_named(&name));
            }
            Note::End { reply } => {
                let _ = reply.send(self.close_named());
            }
            Note::Keep { path, reply } => {
                let _ = reply.send(self.keep(&path));
            }
            Note::Watch {
                machine,
                wanted,
                reply,
            } => {
                let set = self.ctx.alerts.add(&machine, &wanted);
                // Looked at once now, so the alert starts from the samples after this
                // answer, not from the next tick.
                let connected = self.ctx.machine.address();
                self.watch(connected.as_deref());
                let _ = reply.send(set);
            }
            Note::Drawings(drawings) => {
                let now = now_ns();
                self.ctx.drawings = Some(drawings);
                for which in [true, false] {
                    let session = if which {
                        &mut self.auto
                    } else {
                        &mut self.named
                    };
                    if let Some(s) = session
                        && let Err(error) = s.start_drawn(&self.ctx, now)
                    {
                        *session = None;
                        self.fail(&error);
                    }
                }
            }
            Note::Finish => {}
            note => {
                for which in [true, false] {
                    let session = if which {
                        &mut self.auto
                    } else {
                        &mut self.named
                    };
                    if let Some(s) = session
                        && let Err(error) = s.write_note(&note)
                    {
                        *session = None;
                        self.fail(&error);
                    }
                }
            }
        }
    }

    fn start_named(&mut self, name: &str) -> Result<String, RecordError> {
        if let Some(session) = &self.named {
            return Err(RecordError::AlreadyRecording {
                name: session.active.name.clone(),
            });
        }
        let machine = self
            .ctx
            .machine
            .address()
            .ok_or(RecordError::NothingToRecord)?;
        let name = library::file_name_from(name);
        let path = library::new_path(&self.ctx.folder.join(KEPT), &name);
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(name);
        let session = Session::start(&self.ctx, &path, &machine, &name, true)?;
        let file = session.active.file.clone();
        self.named = Some(session);
        Ok(file)
    }

    /// Keeps the recording at `path`. The one being written now is finished first, and
    /// a new one carries on from that moment, so keeping never loses a sample.
    fn keep(&mut self, path: &Path) -> Result<String, RecordError> {
        let current = self.auto.as_ref().is_some_and(|s| s.writer.path() == path);
        let finished = if current {
            let Some(session) = self.auto.take() else {
                return Err(RecordError::Stopped);
            };
            let next_path = library::new_path(
                &self.ctx.folder.join(AUTO),
                &library::auto_name(SystemTime::now(), &session.active.machine),
            );
            let (old, next) = session.carry_on(&self.ctx, &next_path)?;
            self.auto = Some(next);
            old
        } else {
            path.to_owned()
        };
        let kept = library::keep(&self.ctx.folder, &finished)?;
        Ok(library::file_of(&self.ctx.folder, &kept))
    }

    fn publish(&mut self) {
        // A recording by hand records every camera, so the machine is told to take them
        // all for as long as one is on, however it ends.
        let recording = self.named.is_some();
        if recording != self.told_recording {
            self.told_recording = recording;
            self.ctx.machine.record_cameras(recording);
        }
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        *now = Now {
            auto: self.auto.as_ref().map(|s| s.active.clone()),
            named: self.named.as_ref().map(|s| s.active.clone()),
            problem: self.problem.clone(),
        };
    }
}

/// Runs the recorder until told to finish, or until every sender is gone.
pub(crate) fn run(ctx: Context, notes: &Receiver<Note>, now: Arc<Mutex<Now>>) {
    let mut recorder = Recorder {
        ctx,
        now,
        auto: None,
        named: None,
        problem: None,
        failed_at: None,
        pruned_at: Instant::now(),
        told_recording: false,
    };
    let mut next_tick = Instant::now();
    loop {
        match notes.recv_timeout(next_tick.saturating_duration_since(Instant::now())) {
            Ok(Note::Finish) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(note) => recorder.handle(note),
            Err(RecvTimeoutError::Timeout) => {}
        }
        // Checked after every note too, so a camera sending pictures faster than the
        // tick cannot hold the samples back.
        if Instant::now() >= next_tick {
            recorder.tick();
            next_tick = Instant::now() + TICK;
        }
        recorder.publish();
    }
    recorder.end_episode_unless_of(None);
    recorder.watch(None);
    recorder.close_auto();
    if let Err(error) = recorder.close_named() {
        recorder.fail(&error);
    }
    recorder.publish();
}
