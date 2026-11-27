//! Keeps the app connected to one machine at a time and feeds its numbers into the
//! engine, reconnecting by itself when the machine goes away and comes back.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::cloud::Clouds;
use disrupt_engine::{Engine, SignalId};
use tokio::task::{AbortHandle, JoinHandle, JoinSet};
use tokio::time::MissedTickBehavior;

use crate::MachineError;
use crate::access::{self, Access};
use crate::capture::{self, Watches};
use crate::client::{ApiKey, Client, Image, ResourceName};
use crate::command::{self, Command, Outcome};
use crate::drivers::{self, Asked, Pacing};
use crate::frames::{self, FrameSystem, FramesSeen};
use crate::health::{Health, HealthBook, HealthChange};
use crate::local::{self, LogBook, LogEntry, LogFilter};
use crate::motion::Plans;
use crate::obstacles::Stores;
use crate::pace::{self, Paced};
use crate::pictures::{KeptPicture, PictureBook, TakenPictures};
use crate::rover::{self, Choosing, GeoOrigins};
use crate::sample::{self, Clock, Sampling};
use crate::shell::{SHELL, Shell, TermSize};
use crate::teleop::{self, Stopped, TeleopEnded};
use crate::versions::{ConfigVersion, ConfigVersions, Source};
use crate::visuals::{self, Visuals};
use crate::watch::{self, Kind};

mod clouds;
mod segments;
pub use clouds::TakenCloud;
pub use segments::{SEGMENTS_PER_SECOND, TakenSegments};

/// The kind of resource a camera is.
const CAMERA: &str = "rdk:component:camera";
/// How often each component is read, at most.
pub const READS_PER_SECOND: f64 = 50.0;
/// How long a single call may take before the machine counts as not answering.
const CALL_TIMEOUT: Duration = Duration::from_secs(2);
/// How long to keep trying to reach a machine before trying again.
const DIAL_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest wait between attempts to reach a machine.
const MOST_PATIENCE: Duration = Duration::from_secs(5);
/// How often to check whether components were added or removed.
const RECHECK: Duration = Duration::from_secs(2);
/// How long a component that failed to answer is left alone before it is asked again.
const AFTER_A_FAILURE: Duration = Duration::from_secs(1);
/// How long a viam-server told to stop is waited for before another is started.
const STOP_PATIENCE: Duration = Duration::from_secs(10);
/// How long the address a machine is to be run on is given to show it is taken. A
/// port on this computer answers or refuses at once.
const PORT_PATIENCE: Duration = Duration::from_millis(300);
/// How long a command may run. Moves can take minutes; a machine that goes quiet is
/// noticed by its heartbeats long before this, and the command is given up then.
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// How often a component is stopped again while a command a stop overtook is still
/// running on it.
const RESTOP_EVERY: Duration = Duration::from_millis(50);
/// How long such a command is waited for before it is given up as stopped.
const STOPPED_PATIENCE: Duration = Duration::from_secs(5);

/// What a camera gave when asked for its pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// When they were taken, in nanoseconds since 1970 by this computer's clock: halfway
    /// between asking and hearing back, as for readings, since the machine's clock may
    /// not agree with this one.
    pub t_ns: i64,
    /// One picture from each of the camera's sensors, or from the one asked for.
    pub images: Vec<Image>,
}

/// Where the connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not connected to anything, and not trying.
    Idle,
    /// Trying to reach the machine for the first time.
    Connecting,
    /// Connected and reading.
    Connected,
    /// Was connected, lost the machine, and is trying to reach it again.
    Reconnecting,
}

/// Why a machine would not let this app in, when an API key is the trouble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProblem {
    /// The machine wants an API key and none was given.
    Needed,
    /// The machine refused the API key given.
    Refused,
}

impl KeyProblem {
    /// The key problem behind `error`, if it is one.
    fn of(error: &MachineError) -> Option<Self> {
        match error {
            MachineError::NeedsKey { .. } => Some(Self::Needed),
            MachineError::KeyRefused { .. } => Some(Self::Refused),
            _ => None,
        }
    }
}

/// One component or service on the connected machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Its kind, as `namespace:type:subtype`: `rdk:component:motor`.
    pub api: String,
    /// Its name in the machine's configuration.
    pub name: String,
    /// Whether this app reads numbers from it.
    pub plotted: bool,
    /// Why the last attempt to read it failed, while it keeps failing.
    pub problem: Option<String>,
    /// The model that drives it, such as `rdk:builtin:fake`, when the machine's
    /// configuration can be read: viam-server's API does not say (see `drivers.rs`).
    pub model: Option<String>,
}

/// What the connection is doing, for showing to a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Where the connection stands.
    pub state: State,
    /// The address being connected to. Every signal read from the machine has this
    /// as its source.
    pub address: Option<String>,
    /// What is on the machine, in order of kind and name. Empty until connected.
    pub resources: Vec<Resource>,
    /// Why the last attempt to connect failed, or why the connection was lost.
    pub problem: Option<String>,
    /// Whether viam-server will stop what this app set moving if the app goes quiet.
    /// False on a machine with sessions turned off.
    pub session: bool,
    /// The id of the API key presented, if any. The key itself is never shown.
    pub key_id: Option<String>,
    /// Set while the last attempt failed for want of a working API key, so a person
    /// can be asked for one.
    pub key_problem: Option<KeyProblem>,
    /// Set when this app started the machine's viam-server itself.
    pub run: Option<RunStatus>,
    /// Set when Disrupt's access service runs on the machine, serving its log and its
    /// configuration, which viam-server's API cannot (see [`Access`]).
    pub access: Option<Access>,
    /// Set when Disrupt's sampler runs on the machine, reading the components it names
    /// there and timing each reading by the machine's clock (see [`Sampling`]).
    pub sampling: Option<Sampling>,
    /// How each component, service and module stands, as viam-server last said while
    /// connected. A part that failed is here, with why, though it is not among
    /// `resources`. `None` until it has said, and from a viam-server too old to say.
    pub health: Option<Health>,
    /// How many parts have a frame, once the machine's frame system has been read (see
    /// [`Connector::frame_system`]). `None` until then.
    pub frames: Option<FramesSeen>,
}

/// A viam-server this app started from a configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStatus {
    /// The configuration file it was started from.
    pub config: PathBuf,
    /// False once it has stopped by itself.
    pub running: bool,
    /// How it ended, once it has: `exit status: 1`.
    pub exit: Option<String>,
}

impl Status {
    fn idle() -> Self {
        Self {
            state: State::Idle,
            address: None,
            resources: Vec::new(),
            problem: None,
            session: false,
            key_id: None,
            key_problem: None,
            run: None,
            access: None,
            sampling: None,
            health: None,
            frames: None,
        }
    }
}

struct Inner {
    /// Bumped by every connect and disconnect, so a task left over from an earlier
    /// connection can tell it is no longer wanted and change nothing.
    generation: u64,
    status: Status,
    client: Option<Client>,
    /// Signals this connection has fed, to mark a gap in when it stops.
    signals: HashSet<SignalId>,
    /// The last key given for each address, kept for as long as the app runs, so a
    /// machine connected to before can be connected to again by its address alone.
    keys: HashMap<String, ApiKey>,
    /// Bumped by every run started and stopped, like `generation` for connections.
    run_id: u64,
    /// Closing this stops the viam-server this app started.
    stopper: Option<tokio::process::ChildStdin>,
    /// Says when that viam-server has exited.
    exited: Option<tokio::sync::watch::Receiver<bool>>,
    /// The byte of the access service's log file to read from next; negative before
    /// the first read. Kept across reconnects, so no line is read twice.
    log_after: i64,
    /// What changed in the machine's health. Kept across reconnects, like the log.
    health: HealthBook,
    /// Components the machine's sampler reads, which this app's own readers leave alone.
    sampled: HashSet<String>,
    /// The machine's frame system, once read on this connection.
    frames: Option<Arc<FrameSystem>>,
    /// Counts the frame systems read that differed from the one before, on any
    /// connection, so a renderer can tell a new one from one it has.
    frames_revision: u64,
    /// What to add to a time by the machine's clock to put it on this computer's, as
    /// the machine's sampler measured it; `None` while no sampler runs there.
    machine_offset_ns: Option<i64>,
    /// Movement sensors and SLAM services that have said where they are on this
    /// machine, which can place a base (see `rover`).
    positioned: BTreeSet<String>,
    /// What the person chose places each base, by base: a source, or nothing. Kept for
    /// as long as this machine is connected to.
    base_chosen: HashMap<String, Option<String>>,
    /// A second connection to the machine, in the same session, for everything that
    /// can make it move or stop (commands, DoCommand, plans run, stops) and the
    /// heartbeats, so none of them waits behind pictures and point clouds on the
    /// first: over Wi-Fi a point cloud holds a connection for seconds. The first
    /// connection itself when a second could not be made.
    control: Option<Client>,
    /// How long viam-server waits for a heartbeat before it ends this app's session
    /// and stops what the app set moving, as it said on the last connection; `None`
    /// on a machine with sessions turned off.
    session_window: Option<Duration>,
}

struct Shared {
    engine: Arc<Engine>,
    /// Samples kept per signal read from a machine.
    capacity: usize,
    inner: Mutex<Inner>,
    /// Bumped whenever the client is set or dropped, so a running command learns that
    /// the connection it was sent on is gone.
    connection: tokio::sync::watch::Sender<u64>,
    /// The log of the viam-server this app started, if any. Apart from `inner`, as it is
    /// written to far more often, and shared with the tasks reading viam-server's
    /// output, which must not keep the rest alive.
    log: Arc<Mutex<LogBook>>,
    /// The pictures the cameras took recently. Apart from `inner`, as copying a picture
    /// in should not hold up everything else.
    pictures: Mutex<PictureBook>,
    /// The point clouds kept, apart for the same reason.
    clouds: Mutex<Clouds>,
    /// What vision services found in 3D, kept, and when each camera may next be asked.
    segments: Mutex<segments::SegmentBook>,
    /// Which cameras are wanted and shown live, and how each camera's loop is doing.
    watches: Watches,
    /// The number of the next [`Viewer`].
    viewers: std::sync::atomic::AtomicU64,
    /// Counts the stops asked for, so a command can tell whether one came after it
    /// was sent.
    stops: tokio::sync::watch::Sender<Stops>,
    /// The plans made, to show and to run.
    plans: Plans,
    /// How fast each machine's arms may go on a run.
    limits: crate::limit::Limits,
    /// What the world state stores hold, followed as it changes.
    visuals: Arc<Visuals>,
    /// Where each GPS's first fix was, the origin of its metres (see `rover`).
    origins: GeoOrigins,
    /// Wakes the frame system's keeper, to place the bases again at once.
    frames_wake: tokio::sync::Notify,
}

/// How many stops have been asked for: of the whole machine, and of each component.
#[derive(Default)]
pub(crate) struct Stops {
    all: u64,
    each: HashMap<String, u64>,
}

impl Stops {
    /// The stops that apply to `component` so far. A change means it was told to stop.
    pub(crate) fn of(&self, component: &str) -> (u64, u64) {
        (self.all, self.each.get(component).copied().unwrap_or(0))
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `change` if `generation` is still the current connection, and says whether
    /// it was.
    fn update(&self, generation: u64, change: impl FnOnce(&mut Inner)) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        change(&mut inner);
        true
    }

    /// Sets or drops the client commands are sent through. Commands running on the
    /// old one are given up.
    fn set_client(&self, inner: &mut Inner, client: Option<Client>) {
        if client.is_none() {
            inner.control = None;
        }
        inner.client = client;
        self.connection.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Ends every signal of the current connection with a gap at `t_ns`.
    fn gap(&self, inner: &mut Inner, t_ns: i64) {
        for &id in &inner.signals {
            // Fails only if a newer sample already arrived, which leaves no gap to show.
            let _ = self.engine.append(id, &[t_ns], &[f64::NAN]);
        }
    }
}

/// Connects the app to at most one machine at a time and feeds every number it can
/// read from it into the engine, as signals whose source is the machine's address.
///
/// While connected it keeps a session alive, so viam-server stops anything the app
/// set moving if the app stops answering. It notices components being added and
/// removed. When the machine stops answering, every one of its signals gets a gap and
/// the connector keeps trying to reach it again until told to disconnect.
pub struct Connector {
    shared: Arc<Shared>,
    task: Mutex<Option<JoinHandle<()>>>,
    /// Earlier versions of the configuration files it runs machines from.
    versions: ConfigVersions,
}

impl Connector {
    /// A connector, not yet connected, that keeps `history` of every signal it reads.
    pub fn new(engine: Arc<Engine>, history: Duration) -> Self {
        // Truncation is fine: this is a sample count, not a measurement.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a positive count well inside usize"
        )]
        let capacity = (history.as_secs_f64() * READS_PER_SECOND).ceil().max(1.0) as usize;
        Self {
            shared: Arc::new(Shared {
                engine,
                capacity,
                inner: Mutex::new(Inner {
                    generation: 0,
                    status: Status::idle(),
                    client: None,
                    signals: HashSet::new(),
                    keys: HashMap::new(),
                    run_id: 0,
                    stopper: None,
                    exited: None,
                    log_after: -1,
                    health: HealthBook::default(),
                    sampled: HashSet::new(),
                    frames: None,
                    frames_revision: 0,
                    machine_offset_ns: None,
                    positioned: BTreeSet::new(),
                    base_chosen: HashMap::new(),
                    session_window: None,
                    control: None,
                }),
                connection: tokio::sync::watch::Sender::new(0),
                log: Arc::new(Mutex::new(LogBook::default())),
                pictures: Mutex::new(PictureBook::default()),
                clouds: Mutex::new(Clouds::default()),
                segments: Mutex::new(segments::SegmentBook::default()),
                watches: Watches::default(),
                viewers: std::sync::atomic::AtomicU64::new(1),
                stops: tokio::sync::watch::Sender::new(Stops::default()),
                plans: Plans::default(),
                limits: crate::limit::Limits::default(),
                visuals: Arc::new(Visuals::default()),
                origins: GeoOrigins::default(),
                frames_wake: tokio::sync::Notify::new(),
            }),
            task: Mutex::new(None),
            versions: ConfigVersions::off(),
        }
    }

    /// The same connector, keeping earlier versions of the configuration files it runs
    /// machines from in `versions` (see [`Connector::config_versions`]).
    #[must_use]
    pub fn with_versions(mut self, versions: ConfigVersions) -> Self {
        self.versions = versions;
        self
    }

    /// Starts connecting to the viam-server at `address` (`host:port`), dropping any
    /// current connection first, and presenting `key` if given or else the key last
    /// given for this address. Returns at once; [`Connector::status`] says how it goes.
    /// Must be called from inside a Tokio runtime.
    pub fn connect(&self, address: &str, key: Option<ApiKey>) {
        drop(self.stop_run());
        // A new machine's log, if its access service serves one, starts afresh.
        self.shared
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.shared.lock().log_after = -1;
        self.start_connection(address, key);
    }

    fn start_connection(&self, address: &str, key: Option<ApiKey>) {
        let address = address.trim().to_owned();
        self.drop_connection();
        let (generation, key) = {
            let mut inner = self.shared.lock();
            if let Some(key) = key {
                inner.keys.insert(address.clone(), key);
            }
            let key = inner.keys.get(&address).cloned();
            inner.generation += 1;
            inner.health.clear();
            inner.frames = None;
            // Another machine's sources, and what it was chosen to place, are its own.
            inner.positioned.clear();
            inner.base_chosen.clear();
            self.shared.origins.clear();
            // A new machine's stores are not the last one's, whatever their names.
            self.shared.visuals.clear(now_ns());
            inner.machine_offset_ns = None;
            self.shared.watches.clear();
            // A new machine's cameras are not the last one's, whatever their names.
            self.shared
                .pictures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            self.shared
                .clouds
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            self.shared
                .segments
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            inner.status = Status {
                state: State::Connecting,
                address: Some(address.clone()),
                key_id: key.as_ref().map(|k| k.id.clone()),
                run: inner.status.run.take(),
                ..Status::idle()
            };
            (inner.generation, key)
        };
        let task = tokio::spawn(keep_connected(
            Arc::clone(&self.shared),
            generation,
            address,
            key,
        ));
        let old = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(task);
        if let Some(old) = old {
            old.abort();
        }
    }

    /// Drops the current connection, if any, and ends its signals with a gap. Stops the
    /// machine's viam-server if this app started it.
    pub fn disconnect(&self) {
        drop(self.stop_run());
        self.drop_connection();
    }

    fn drop_connection(&self) {
        if let Some(task) = self
            .task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
        let mut inner = self.shared.lock();
        inner.generation += 1;
        inner.frames = None;
        self.shared.visuals.clear(now_ns());
        self.shared.gap(&mut inner, now_ns());
        inner.signals.clear();
        self.shared.set_client(&mut inner, None);
        let run = inner.status.run.take();
        inner.status = Status::idle();
        inner.status.run = run;
    }

    /// Tells the viam-server this app started, if any, to stop, and returns what says
    /// when it has.
    fn stop_run(&self) -> Option<tokio::sync::watch::Receiver<bool>> {
        let mut inner = self.shared.lock();
        inner.run_id += 1;
        inner.status.run = None;
        // Closing its input is the signal to stop; see `local::start`.
        inner.stopper = None;
        inner.exited.take()
    }

    /// Starts viam-server with the configuration file `config` and connects to it,
    /// dropping any machine connected now, and stopping the viam-server this app
    /// started before, if any. Its log can then be read with [`Connector::logs`] and its
    /// configuration changed with [`Connector::save_config`].
    ///
    /// viam-server is found by [`local::find_viam_server`]. It stops when it is
    /// disconnected from, and when this app ends, even without warning.
    pub async fn run(&self, config: &Path) -> Result<(), MachineError> {
        let program = local::find_viam_server().ok_or_else(|| MachineError::CannotRun {
            reason: "viam-server was not found. Install it, or set VIAM_SERVER to where it is"
                .to_owned(),
        })?;
        self.run_with(&program, config).await
    }

    /// [`Connector::run`] with the viam-server at `program`.
    pub async fn run_with(&self, program: &Path, config: &Path) -> Result<(), MachineError> {
        let text =
            tokio::fs::read_to_string(config)
                .await
                .map_err(|error| MachineError::BadConfig {
                    reason: format!("cannot read {}: {error}", config.display()),
                })?;
        let address = local::address_of(&text)?;
        // The file as it was before anything here changes it.
        self.keep_version(config, &text, Source::File).await;

        // The one before must have let go of its port before the next can have it.
        if let Some(mut exited) = self.stop_run() {
            let _ = tokio::time::timeout(STOP_PATIENCE, exited.wait_for(|done| *done)).await;
        }
        // Something else there would be what this app reached, not the machine.
        if crate::answers(&address, PORT_PATIENCE).await {
            return Err(MachineError::CannotRun {
                reason: format!(
                    "something else already answers at {address}; give this machine another port in network.bind_address"
                ),
            });
        }
        self.drop_connection();
        self.shared
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();

        let log = Arc::clone(&self.shared.log);
        let started = local::start(program, config, move |line| {
            log.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(local::parse_line(line));
        })?;
        let (exited_tx, exited) = tokio::sync::watch::channel(false);
        let run_id = {
            let mut inner = self.shared.lock();
            inner.run_id += 1;
            inner.stopper = Some(started.stop);
            inner.exited = Some(exited);
            inner.status.run = Some(RunStatus {
                config: config.to_owned(),
                running: true,
                exit: None,
            });
            inner.run_id
        };
        let shared = Arc::clone(&self.shared);
        let mut child = started.child;
        tokio::spawn(async move {
            let ended = child.wait().await;
            let _ = exited_tx.send(true);
            let mut inner = shared.lock();
            if inner.run_id != run_id {
                return;
            }
            if let Some(run) = inner.status.run.as_mut() {
                run.running = false;
                run.exit = Some(match ended {
                    Ok(status) => status.to_string(),
                    Err(error) => error.to_string(),
                });
            }
        });
        self.start_connection(&address, None);
        Ok(())
    }

    /// The newest `limit` entries the viam-server this app started wrote from `t0_ns`
    /// to `t1_ns`, oldest first, and how many it wrote then in all. Empty for a
    /// machine this app did not start.
    pub fn logs(&self, t0_ns: i64, t1_ns: i64, limit: usize) -> (Vec<LogEntry>, usize) {
        self.shared
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .window(t0_ns, t1_ns, limit)
    }

    /// As [`Connector::logs`], with only the entries `filter` lets through, and the
    /// total counting only those.
    pub fn logs_matching(
        &self,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
        filter: &LogFilter,
    ) -> (Vec<LogEntry>, usize) {
        self.shared
            .log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .matching(t0_ns, t1_ns, limit, filter)
    }

    /// The newest `limit` changes in the connected machine's health from `t0_ns` to
    /// `t1_ns`, oldest first, and how many there were then in all: each part or module
    /// failing or recovering, and each module restarted, since connecting.
    pub fn health_changes(
        &self,
        t0_ns: i64,
        t1_ns: i64,
        limit: usize,
    ) -> (Vec<HealthChange>, usize) {
        self.shared.lock().health.window(t0_ns, t1_ns, limit)
    }

    /// The configuration of the machine connected to, and what it says: the file of a
    /// viam-server this app started, or the one on the machine that its access service
    /// serves.
    pub async fn config(&self) -> Result<(PathBuf, String), MachineError> {
        let target = self.config_target()?;
        let (path, text) = match &target {
            ConfigTarget::Local(path) => (path.clone(), read_config(path).await?),
            ConfigTarget::Remote {
                client, service, ..
            } => {
                let (file, text) = access::read_config(client, service).await?;
                (PathBuf::from(file), text)
            }
        };
        // Changed by something else since it was last kept, if it differs.
        self.keep_version(&target.versions_key(), &text, Source::File)
            .await;
        Ok((path, text))
    }

    /// Where the configuration of the machine connected to is read and written.
    fn config_target(&self) -> Result<ConfigTarget, MachineError> {
        config_target_of(&self.shared.lock())
    }

    /// The kept versions of the configuration of the viam-server this app started,
    /// newest first, and whether versions are kept at all.
    pub async fn config_versions(&self) -> Result<(bool, Vec<ConfigVersion>), MachineError> {
        let path = self.config_target()?.versions_key();
        let versions = self.versions.clone();
        let listed = tokio::task::spawn_blocking(move || versions.list(&path))
            .await
            .map_err(|_| MachineError::Files {
                reason: "listing versions failed".to_owned(),
            })??;
        Ok((self.versions.is_on(), listed))
    }

    /// The text of the version kept at `t_ns` of the configuration of the viam-server
    /// this app started.
    pub async fn config_version(&self, t_ns: i64) -> Result<String, MachineError> {
        let path = self.config_target()?.versions_key();
        let versions = self.versions.clone();
        tokio::task::spawn_blocking(move || versions.read(&path, t_ns))
            .await
            .map_err(|_| MachineError::Files {
                reason: "reading a version failed".to_owned(),
            })?
    }

    /// Keeps `text` as a version of `config` unless it is the newest already. Losing a
    /// version must not stop a machine running or a file being saved, so trouble is
    /// only logged.
    async fn keep_version(&self, config: &Path, text: &str, source: Source) {
        if !self.versions.is_on() {
            return;
        }
        let (versions, config, text) = (self.versions.clone(), config.to_owned(), text.to_owned());
        let t_ns = now_ns();
        let kept =
            tokio::task::spawn_blocking(move || versions.keep(&config, &text, source, t_ns)).await;
        match kept {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => tracing::warn!(%error, "a version of the configuration was not kept"),
            Err(error) => tracing::warn!(%error, "keeping a version of the configuration failed"),
        }
    }

    /// Replaces the configuration of the machine connected to with `text`. viam-server
    /// notices the file change and applies it itself. A change of the address a
    /// viam-server this app started serves on needs a new one, so then it is started
    /// again. On a machine reached through its access service the file is written
    /// there, unless the service refuses changes.
    pub async fn save_config(&self, text: &str) -> Result<(), MachineError> {
        let address = local::address_of(text)?;
        let path = match self.config_target()? {
            ConfigTarget::Local(path) => path,
            remote @ ConfigTarget::Remote { .. } => return self.save_remote(&remote, text).await,
        };
        // What it held before, in case something else changed it since it was kept.
        if let Ok(before) = read_config(&path).await {
            self.keep_version(&path, &before, Source::File).await;
        }
        tokio::fs::write(&path, text)
            .await
            .map_err(|error| MachineError::BadConfig {
                reason: format!("cannot write {}: {error}", path.display()),
            })?;
        self.keep_version(&path, text, Source::Here).await;
        let (before, running) = {
            let inner = self.shared.lock();
            (
                inner.status.address.clone(),
                inner.status.run.as_ref().is_some_and(|r| r.running),
            )
        };
        if before.as_deref() != Some(address.as_str()) || !running {
            self.run(&path).await?;
        }
        Ok(())
    }

    /// Makes `changes` to the configuration of the machine connected to, as
    /// [`crate::change_config`] does, and saves it with [`Connector::save_config`]
    /// when `save` is set, so the versions before and after are kept. Gives the
    /// configuration before and after.
    ///
    /// With `base`, the text the changes were made against, a configuration that no
    /// longer says exactly that is refused ([`MachineError::ChangedElsewhere`]), so a
    /// change made meanwhile by someone else is never written over.
    pub async fn change_config(
        &self,
        changes: &[crate::ConfigChange],
        base: Option<&str>,
        save: bool,
    ) -> Result<(String, String), MachineError> {
        let (_, before) = self.config().await?;
        if base.is_some_and(|base| base != before) {
            return Err(MachineError::ChangedElsewhere);
        }
        let after = crate::change_config(&before, changes)?;
        if save && after != before {
            self.save_config(&after).await?;
        }
        Ok((before, after))
    }

    /// Writes `text` to the configuration file on the machine, through its access
    /// service, keeping what it held before and after.
    async fn save_remote(&self, target: &ConfigTarget, text: &str) -> Result<(), MachineError> {
        let ConfigTarget::Remote {
            client,
            service,
            edit_problem,
            ..
        } = target
        else {
            return Err(MachineError::NotRun);
        };
        if let Some(problem) = edit_problem {
            return Err(MachineError::BadConfig {
                reason: problem.clone(),
            });
        }
        let key = target.versions_key();
        if let Ok((_, before)) = access::read_config(client, service).await {
            self.keep_version(&key, &before, Source::File).await;
        }
        access::write_config(client, service, text).await?;
        self.keep_version(&key, text, Source::Here).await;
        Ok(())
    }

    /// The engine the machine's readings go into.
    pub(crate) fn engine(&self) -> &Arc<Engine> {
        &self.shared.engine
    }

    /// Follows the stops asked for: it changes whenever one is.
    pub(crate) fn stops(&self) -> tokio::sync::watch::Receiver<Stops> {
        self.shared.stops.subscribe()
    }

    /// What the connection is doing now.
    pub fn status(&self) -> Status {
        self.shared.lock().status.clone()
    }

    /// Bumped by every connect and disconnect, so what was made for one machine is
    /// not used on another.
    pub(crate) fn generation(&self) -> u64 {
        self.shared.lock().generation
    }

    /// The plans made on any connection, each kept with the one it was made on.
    pub(crate) fn plans_handle(&self) -> Plans {
        self.shared.plans.clone()
    }

    /// The speed limits kept for each machine, shared with the futures that run plans.
    pub(crate) fn limits_handle(&self) -> crate::limit::Limits {
        self.shared.limits.clone()
    }

    /// The client of the machine connected now, for calls made in other modules.
    pub(crate) fn client(&self) -> Option<Client> {
        self.shared.lock().client.clone()
    }

    /// What the connected machine's world state stores hold, followed as it changes,
    /// and every change to it (see `visuals.rs`).
    pub fn visuals(&self) -> &Arc<Visuals> {
        &self.shared.visuals
    }

    /// The connected machine's frame system, with its revision (see
    /// [`FramesSeen::revision`]), once it has been read. It is read when the machine is
    /// connected and again whenever a part may have moved its frame.
    pub fn frame_system(&self) -> Option<(u64, Arc<FrameSystem>)> {
        let inner = self.shared.lock();
        inner
            .frames
            .as_ref()
            .map(|system| (inner.frames_revision, Arc::clone(system)))
    }

    /// Says what places `base` in the scene: `Some(source)` for a movement sensor or
    /// SLAM service by name, or `Some(None)` for nothing, either kept for as long as this
    /// machine is connected to; `None` hands the choice back to the rules in `rover`.
    /// The frame system changes, with its revision, within moments.
    pub fn place_base(&self, base: &str, choice: Option<Option<String>>) {
        {
            let mut inner = self.shared.lock();
            match choice {
                Some(source) => {
                    inner.base_chosen.insert(base.to_owned(), source);
                }
                None => {
                    inner.base_chosen.remove(base);
                }
            }
        }
        self.shared.frames_wake.notify_one();
    }

    /// Stops every component on the connected machine that can move, including what
    /// commands already on their way would start (see [`Connector::command`]), and
    /// then ends every motion service's teleop, which viam-server's own stop leaves
    /// ready to move an arm again (see [`Stopped`]). It goes over a connection kept
    /// for stops and heartbeats, so a point cloud or picture on its way does not hold
    /// it up.
    ///
    /// Fails when the machine's own stop did; its motion services are told to end
    /// their teleop all the same. One that does not is no failure: it is in what
    /// this gives back.
    ///
    /// A machine that cannot be reached, being lost or not answering in time, fails
    /// with [`MachineError::OutOfReach`] at once, which says what viam-server stops by
    /// itself, and its motion services are not asked.
    pub async fn stop_all(&self) -> Result<Stopped, MachineError> {
        let (client, motion) = {
            let inner = self.shared.lock();
            let client = match inner.control.clone().or_else(|| inner.client.clone()) {
                Some(client) => client,
                None if inner.status.state == State::Reconnecting => {
                    return Err(out_of_reach(&inner));
                }
                None => return Err(MachineError::NotConnected),
            };
            (client, teleop::motion_services(&inner.status.resources))
        };
        self.shared.stops.send_modify(|stops| stops.all += 1);
        let stopped = client.stop_all().await;
        if let Err(MachineError::TimedOut { .. }) = stopped {
            // Nothing answers, so asking its motion services too would only make the
            // person wait longer to hear it.
            return Err(out_of_reach(&self.shared.lock()));
        }
        // After the machine's own stop, never before it: that comes first because it
        // is what stops things moving.
        let teleop = teleop::end(&client, motion).await;
        match stopped {
            Ok(()) => Ok(Stopped { teleop }),
            Err(error) => {
                for TeleopEnded { service, problem } in &teleop {
                    if let Some(problem) = problem {
                        tracing::warn!(service, problem, "a motion service did not end its teleop");
                    }
                }
                Err(error)
            }
        }
    }

    /// Tells the component called `component` on the connected machine to do
    /// `command`. The future finishes once it has: a command that moves something over
    /// a distance, such as [`Command::MotorGoFor`], finishes when the move does.
    ///
    /// Runs in the connector's session, so viam-server stops what it started if this
    /// app goes quiet. Gives up with [`MachineError::Lost`] if the connection is lost or
    /// dropped first. Sent over the connection kept for moves and stops, so a picture
    /// or point cloud on its way does not hold it up.
    ///
    /// A stop always wins. viam-server may handle a stop sent a moment after a command
    /// before the command itself, which would then start once the stop is done. So
    /// when [`Connector::stop_all`], or [`Command::Stop`] for this component, is asked
    /// for after this call and before the command ends, the component is stopped again
    /// until the command ends and once more after, and the command ends with
    /// [`MachineError::Stopped`]. Which stops count as later is settled by when this
    /// is called, not when the future is first polled, so a caller that runs the
    /// future on a task of its own keeps the order in which it was asked.
    pub fn command(
        &self,
        component: &str,
        command: &Command,
    ) -> impl Future<Output = Result<Outcome, MachineError>> + Send + 'static {
        self.command_confirmed(component, command, false)
    }

    /// [`Connector::command`], saying whether the person or operator has confirmed a
    /// command known to drop a robot (see [`drops`](crate::drops)). Unconfirmed, such a
    /// command is not sent, and ends with [`MachineError::NeedsConfirmation`] saying
    /// what it does.
    ///
    /// An arm is moved as its driver needs (see [`Pacing`]): an arm whose driver
    /// ignores the speed limit is sent its joints in small steps no faster than the
    /// machine's limit, which a stop ends before the next ([`Connector::move_limit`];
    /// `pace.rs`), and is not sent an end pose, which its driver would reach at any
    /// speed. An arm that only says where its joints are is sent no move at all
    /// ([`MachineError::ReadOnly`]).
    pub fn command_confirmed(
        &self,
        component: &str,
        command: &Command,
        confirmed: bool,
    ) -> impl Future<Output = Result<Outcome, MachineError>> + Send + 'static {
        let model = self.model_of(component);
        let limit = self.move_limit();
        let prepared = self
            .prepare(component, command.method())
            .and_then(|prepared| {
                command.check(component, &prepared.api)?;
                check_arm_move(component, &prepared.api, model.as_deref(), command)?;
                if *command == Command::Stop {
                    self.shared.stops.send_modify(|stops| {
                        *stops.each.entry(component.to_owned()).or_default() += 1;
                    });
                }
                Ok(prepared.placed(&self.shared))
            });
        let command = command.clone();
        async move {
            let prepared = prepared?;
            let long = prepared.client.clone().with_timeout(COMMAND_TIMEOUT);
            let api = prepared.api.clone();
            let component = prepared.component.clone();
            if !confirmed
                && let Command::SwitchSet { position } = command
                && let Some(says) =
                    switch_drops(&long, &component, &api, model.as_deref(), position).await?
            {
                return Err(MachineError::NeedsConfirmation {
                    says: says.to_owned(),
                });
            }
            let paced = drivers::is_arm(&api) && drivers::pacing(model.as_deref()) == Pacing::Paced;
            match command {
                Command::ArmJoints { positions } if paced => {
                    let limit = limit?;
                    let halted = prepared.halted();
                    prepared
                        .run(async move {
                            let from = long.arm_joints(&component).await?;
                            let paced = Paced::new(&[from, positions], limit);
                            pace::run(&paced, "MoveToJointPositions", halted, |step| {
                                long.arm_move_to(&component, step)
                            })
                            .await
                            .map(|()| Outcome::Done)
                        })
                        .await
                }
                command => {
                    prepared
                        .run(async move { command::send(&long, &api, &component, &command).await })
                        .await
                }
            }
        }
    }

    /// What `asked` would do to a robot, said before it is sent, when it is known to drop
    /// one ([`drops`](crate::drops)): `None` when it is not, or the component is not on
    /// the machine. For agents' calls, which are put to the operator with this.
    pub fn drops_if(
        &self,
        component: &str,
        asked: Asking,
    ) -> impl Future<Output = Option<&'static str>> + Send + 'static {
        let model = self.model_of(component);
        let found = {
            let inner = self.shared.lock();
            component_in(&inner, component).ok()
        };
        let component = component.to_owned();
        async move {
            let (client, api) = found?;
            match asked {
                Asking::Command(Command::SwitchSet { position }) => {
                    switch_drops(&client, &component, &api, model.as_deref(), position)
                        .await
                        .ok()
                        .flatten()
                }
                Asking::Command(_) => None,
                Asking::DoCommand(request) => {
                    drivers::drops(model.as_deref(), &api, Asked::DoCommand(&request))
                }
            }
        }
    }

    /// The model of `component`, when the machine's configuration says it.
    pub(crate) fn model_of(&self, component: &str) -> Option<String> {
        self.shared
            .lock()
            .status
            .resources
            .iter()
            .find(|r| r.name == component)
            .and_then(|r| r.model.clone())
    }

    /// Sends `request`, a JSON object, to the `DoCommand` method of the component called
    /// `component`, and gives back its JSON reply. What it means is up to the
    /// component's driver; viam-server only carries it. Placed among stops as
    /// [`Connector::command`] is, since a driver may move something in answer.
    pub fn do_command(
        &self,
        component: &str,
        request: &serde_json::Value,
    ) -> impl Future<Output = Result<serde_json::Value, MachineError>> + Send + 'static {
        self.do_command_confirmed(component, request, false)
    }

    /// [`Connector::do_command`], saying whether the person or operator has confirmed a
    /// request known to drop a robot (see [`drops`](crate::drops)). Unconfirmed, such a
    /// request is not sent, and ends with [`MachineError::NeedsConfirmation`].
    pub fn do_command_confirmed(
        &self,
        component: &str,
        request: &serde_json::Value,
        confirmed: bool,
    ) -> impl Future<Output = Result<serde_json::Value, MachineError>> + Send + 'static {
        let model = self.model_of(component);
        let prepared = self
            .prepare(component, command::DO_COMMAND)
            .and_then(|prepared| {
                let service = command::service_of(&prepared.api).ok_or_else(|| {
                    MachineError::InvalidCommand {
                        reason: format!(
                            "{component} is a {}, which this app cannot send DoCommand to",
                            prepared.api
                        ),
                    }
                })?;
                if !confirmed
                    && let Some(says) =
                        drivers::drops(model.as_deref(), &prepared.api, Asked::DoCommand(request))
                {
                    return Err(MachineError::NeedsConfirmation {
                        says: says.to_owned(),
                    });
                }
                let request = command::to_struct(request)?;
                Ok((prepared.placed(&self.shared), service, request))
            });
        async move {
            let (prepared, service, request) = prepared?;
            let long = prepared.client.clone().with_timeout(COMMAND_TIMEOUT);
            let component = prepared.component.clone();
            prepared
                .run(async move { command::do_command(&long, service, &component, request).await })
                .await
        }
    }

    /// The newest pictures from the camera called `component`: one from each of its
    /// sensors, or only from the sensor called `source` when one is named and the
    /// camera honours that, taken now rather than by the camera's loop. Not placed
    /// among stops, since looking moves nothing.
    pub fn images(
        &self,
        component: &str,
        source: Option<&str>,
    ) -> impl Future<Output = Result<Snapshot, MachineError>> + Send + 'static {
        let found = self.camera(component);
        let component = component.to_owned();
        let source = source.map(str::to_owned);
        async move { found?.take(&component, source.as_deref()).await }
    }

    /// The machine connected now, when `camera` is a camera on it.
    fn camera(&self, camera: &str) -> Result<Current, MachineError> {
        let inner = self.shared.lock();
        let (client, api) = component_in(&inner, camera)?;
        if api != CAMERA {
            return Err(MachineError::InvalidCommand {
                reason: format!("{camera} is a {api}, which has no pictures"),
            });
        }
        Ok(Current {
            client,
            resources: inner.status.resources.clone(),
            shared: Arc::clone(&self.shared),
            generation: inner.generation,
        })
    }

    /// The newest picture the camera called `camera` took after `after_ns`, or its
    /// newest at all when that is `None`, from the sensor called `source` when it has
    /// one, else its first: what a renderer showing the camera live asks for, giving
    /// the time of the picture it has. Waits for the camera's loop to take one, up to
    /// [`crate::LIVE_PATIENCE`]; fails at once when the loop's last try did.
    ///
    /// Asking says the camera is shown, so for a second its loop goes as fast as it
    /// answers, up to [`crate::SHOWN_PER_SECOND`], and through the vision service
    /// `through` when one is named, each picture then coming with what it found. Only
    /// a picture taken that way is given: through that service, or by the camera
    /// itself when none is named.
    ///
    /// A camera that nothing wanted until now (see the `capture` module) has only
    /// pictures from the last time something did, so then the picture given is one
    /// taken after every picture kept, not the newest kept.
    pub fn next_picture(
        &self,
        camera: &str,
        source: Option<&str>,
        after_ns: Option<i64>,
        through: Option<&str>,
    ) -> impl Future<Output = Result<KeptPicture, MachineError>> + Send + 'static {
        let checked = self.camera(camera).and_then(|current| match through {
            Some(service) => crate::vision::check_look(&current.resources, camera, service),
            None => Ok(()),
        });
        let mut after_ns = after_ns;
        if checked.is_ok() && !self.shared.watches.show(camera, through) {
            let kept = self
                .shared
                .pictures
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .newest_after(camera, source, None, through)
                .map(|picture| picture.t_ns);
            after_ns = after_ns.max(kept);
        }
        let mut events = self.shared.watches.events();
        let shared = Arc::clone(&self.shared);
        let camera = camera.to_owned();
        let source = source.map(str::to_owned);
        let through = through.map(str::to_owned);
        async move {
            checked?;
            let deadline = tokio::time::Instant::now() + capture::LIVE_PATIENCE;
            loop {
                events.borrow_and_update();
                let newest = shared
                    .pictures
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .newest_after(&camera, source.as_deref(), after_ns, through.as_deref());
                if let Some(picture) = newest {
                    return Ok(picture);
                }
                if let Some(problem) = shared.watches.problem(&camera) {
                    return Err(problem);
                }
                match tokio::time::timeout_at(deadline, events.changed()).await {
                    Ok(Ok(())) => {}
                    Ok(Err(_)) => return Err(MachineError::NotConnected),
                    Err(_) => {
                        return Err(MachineError::TimedOut {
                            what: format!("waiting for a picture from {camera}"),
                        });
                    }
                }
            }
        }
    }

    /// What the camera called `camera` reports of its lens: the intrinsics and
    /// distortion its configuration holds, which calibrating it writes. A camera that
    /// reports no intrinsics is given those its configuration holds, when this app can
    /// read the configuration (a machine it runs, or one with the access service).
    pub fn camera_lens(
        &self,
        camera: &str,
    ) -> impl Future<Output = Result<crate::CameraLens, MachineError>> + Send + 'static {
        let current = self.camera(camera);
        let target = config_target_of(&self.shared.lock()).ok();
        let camera = camera.to_owned();
        async move {
            let lens = current?.client.camera_lens(&camera).await?;
            if lens.intrinsics.is_some() {
                return Ok(lens);
            }
            let text = match &target {
                Some(target) => config_text(target).await,
                None => None,
            };
            Ok(match text {
                Some(text) => crate::lens::with_configured(lens, &text, &camera),
                None => lens,
            })
        }
    }

    /// The newest picture `camera` took at or before `at_ns` that is still kept, from
    /// the sensor called `source` when it has one, else its first. Pictures are kept as
    /// they are taken, by each camera's loop and by [`Connector::images`], up to
    /// [`crate::PICTURE_MEMORY`], and forgotten when another machine is connected to.
    pub fn picture_at(
        &self,
        camera: &str,
        source: Option<&str>,
        at_ns: i64,
    ) -> Option<KeptPicture> {
        self.shared
            .pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .at(camera, source, at_ns)
    }

    /// Every answer from a camera kept after the one numbered `seq`, in the order they
    /// were kept, for writing into a recording. Start from [`Connector::last_picture`].
    pub fn pictures_after(&self, seq: u64) -> Vec<TakenPictures> {
        self.shared
            .pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .after(seq)
    }

    /// The number of the newest answer from a camera kept so far; 0 before any.
    pub fn last_picture(&self) -> u64 {
        self.shared
            .pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_seq()
    }

    /// Changes whenever a picture is kept, or a camera fails or recovers.
    pub fn picture_events(&self) -> tokio::sync::watch::Receiver<u64> {
        self.shared.watches.events()
    }

    /// One more viewer of the machine's cameras, such as a renderer's connection, to say
    /// which cameras it has on screen (see [`Viewer::on_screen`]). What it says lasts
    /// until it is dropped.
    pub fn viewer(&self) -> Viewer {
        Viewer {
            id: self
                .shared
                .viewers
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            shared: Arc::clone(&self.shared),
        }
    }

    /// Whether every camera of the machine connected is taken whether or not anything
    /// shows it, as on a machine on this computer; false across a network, where a
    /// camera is taken only while something wants it, and before the machine is
    /// reached. So a moment with no picture of a camera can be explained.
    pub fn every_camera_taken(&self) -> bool {
        self.shared.watches.nearby()
    }

    /// Says whether a recording by hand is on. While one is, every camera of a machine
    /// reached over a network is taken, as one on this computer always is, so the
    /// recording holds them all; otherwise only those something shows are (see the
    /// `capture` module).
    pub fn record_cameras(&self, recording: bool) {
        self.shared.watches.set_recording(recording);
    }

    /// Opens a shell on the machine through its shell service called `service`, in a
    /// terminal of `size`. Answers once viam-server has started it. The shell ends by
    /// itself when the machine is lost or let go of.
    ///
    /// Not placed among stops: a stop moves nothing in a shell, and what runs there is
    /// the operator's own.
    pub fn open_shell(
        &self,
        service: &str,
        size: TermSize,
    ) -> impl Future<Output = Result<Shell, MachineError>> + Send + 'static {
        let found = {
            let inner = self.shared.lock();
            inner
                .client
                .clone()
                .ok_or(MachineError::NotConnected)
                .and_then(|client| {
                    let offered = inner
                        .status
                        .resources
                        .iter()
                        .any(|r| r.api == SHELL && r.name == service);
                    if offered {
                        // Subscribed under the lock, so a loss after this cannot be missed.
                        Ok((client, self.shared.connection.subscribe()))
                    } else {
                        Err(MachineError::InvalidCommand {
                            reason: format!("the machine has no shell service called {service}"),
                        })
                    }
                })
        };
        let service = service.to_owned();
        async move {
            let (client, connection) = found?;
            Shell::open(&client, &service, size, connection).await
        }
    }

    /// The client to tell `component` to move through, and its kind, taken now.
    /// `method` names the call in errors.
    ///
    /// The client is the connection kept for moves and stops, not the one pictures and
    /// point clouds travel on: over Wi-Fi a point cloud fills a connection for seconds,
    /// and a command behind it would wait as long.
    pub(crate) fn prepare(
        &self,
        component: &str,
        method: &'static str,
    ) -> Result<Prepared, MachineError> {
        let inner = self.shared.lock();
        let (data, api) = component_in(&inner, component)?;
        let client = inner.control.clone().unwrap_or(data);
        // Subscribed under the lock, so a loss after this point cannot be missed.
        let connection = self.shared.connection.subscribe();
        let mut stops = self.shared.stops.subscribe();
        let sent = stops.borrow_and_update().of(component);
        Ok(Prepared {
            client,
            api,
            component: component.to_owned(),
            method,
            connection,
            stops,
            sent,
        })
    }
}

/// One viewer of the machine's cameras, such as a renderer's connection, which says
/// which of them it has on screen. Over a network a camera is taken only while
/// something wants it, and one on screen is wanted though it is not shown live: a panel
/// showing the picture of a moment a second ago needs that picture to have been taken.
/// What it said is forgotten when it is dropped.
pub struct Viewer {
    id: u64,
    shared: Arc<Shared>,
}

impl Viewer {
    /// Says this viewer has exactly `cameras` on screen now, by name, of whichever
    /// machine is connected.
    pub fn on_screen(&self, cameras: impl IntoIterator<Item = String>) {
        self.shared
            .watches
            .on_screen(self.id, cameras.into_iter().collect());
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.shared.watches.forget_viewer(self.id);
    }
}

/// The machine connected now, for calls made in other parts of this crate, which
/// cannot reach the connector's own state: its client, what is on it, and the
/// pictures kept of it.
#[derive(Clone)]
pub(crate) struct Current {
    pub(crate) client: Client,
    pub(crate) resources: Vec<Resource>,
    shared: Arc<Shared>,
    generation: u64,
}

impl Connector {
    /// The machine connected now. Fails when there is none.
    pub(crate) fn current(&self) -> Result<Current, MachineError> {
        let inner = self.shared.lock();
        let client = inner.client.clone().ok_or(MachineError::NotConnected)?;
        Ok(Current {
            client,
            resources: inner.status.resources.clone(),
            shared: Arc::clone(&self.shared),
            generation: inner.generation,
        })
    }
}

impl Current {
    /// Asks `camera` for its newest pictures, from the sensor called `source` when one
    /// is named, times them and keeps them.
    pub(crate) async fn take(
        &self,
        camera: &str,
        source: Option<&str>,
    ) -> Result<Snapshot, MachineError> {
        let snapshot = self.ask(camera, source).await?;
        self.keep(|book| book.add(camera, snapshot.t_ns, &snapshot.images));
        Ok(snapshot)
    }

    /// As [`Current::take`], without keeping them.
    pub(crate) async fn ask(
        &self,
        camera: &str,
        source: Option<&str>,
    ) -> Result<Snapshot, MachineError> {
        let asked = now_ns();
        let (images, captured) = self.client.images_at(camera, source).await?;
        let answered = now_ns();
        if images.is_empty() {
            return Err(MachineError::Protocol {
                what: format!("{camera} sent no pictures"),
            });
        }
        let offset = self.shared.lock().machine_offset_ns.unwrap_or(0);
        let t_ns = capture::taken_at(asked, answered, captured, offset);
        Ok(Snapshot { t_ns, images })
    }

    /// Keeps a picture a vision service took, with what it found, as
    /// [`Current::take`] keeps a camera's own.
    pub(crate) fn keep_seen(&self, camera: &str, t_ns: i64, image: &Image, seen: &crate::Seen) {
        self.keep(|book| book.add_seen(camera, t_ns, image, seen));
    }

    /// Changes the pictures kept, unless the machine changed since, and wakes whatever
    /// waits for one.
    fn keep(&self, change: impl FnOnce(&mut PictureBook)) {
        if self.shared.lock().generation != self.generation {
            return;
        }
        change(
            &mut self
                .shared
                .pictures
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.shared.watches.bump();
    }

    /// `camera`'s sensors, as it last answered with all of them.
    pub(crate) fn sensors(&self, camera: &str) -> Option<Vec<String>> {
        self.shared
            .pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sensors(camera)
            .map(<[String]>::to_vec)
    }

    /// Which cameras are shown, and how each camera's loop is doing.
    pub(crate) fn watches(&self) -> &Watches {
        &self.shared.watches
    }
}

/// The client, and the kind of the component called `component`.
fn component_in(inner: &Inner, component: &str) -> Result<(Client, String), MachineError> {
    let client = inner.client.clone().ok_or(MachineError::NotConnected)?;
    let api = inner
        .status
        .resources
        .iter()
        .find(|r| r.name == component && r.api.contains(":component:"))
        .map(|r| r.api.clone())
        .ok_or_else(|| MachineError::InvalidCommand {
            reason: format!("{component} is not on the machine"),
        })?;
    Ok((client, api))
}

/// What is asked of a component, to find whether it drops a robot.
#[derive(Debug, Clone)]
pub enum Asking {
    /// One of the commands this app sends.
    Command(Command),
    /// A DoCommand, with its request.
    DoCommand(serde_json::Value),
}

/// Refuses a move of an arm that only says where its joints are, and an end pose for an
/// arm this app paces, which its driver would reach at whatever speed it likes.
fn check_arm_move(
    component: &str,
    api: &str,
    model: Option<&str>,
    command: &Command,
) -> Result<(), MachineError> {
    if !drivers::is_arm(api)
        || !matches!(command, Command::ArmJoints { .. } | Command::ArmPose { .. })
    {
        return Ok(());
    }
    if drivers::read_only(model) {
        return Err(MachineError::ReadOnly {
            component: component.to_owned(),
        });
    }
    if matches!(command, Command::ArmPose { .. }) && drivers::pacing(model) == Pacing::Paced {
        return Err(MachineError::InvalidCommand {
            reason: format!(
                "{component}'s driver ignores the speed limit, so its end is moved only by a plan, which this app paces; move it by its joints, or plan the move in the Scene"
            ),
        });
    }
    Ok(())
}

/// What setting the switch `component` to `position` does to a robot, when its model
/// has positions known to drop one: read from the switch's own labels.
async fn switch_drops(
    client: &Client,
    component: &str,
    api: &str,
    model: Option<&str>,
    position: u32,
) -> Result<Option<&'static str>, MachineError> {
    if !drivers::has_dropping_positions(model) {
        return Ok(None);
    }
    let labels = client.switch_labels(component).await?;
    let label = usize::try_from(position)
        .ok()
        .and_then(|i| labels.get(i))
        .map_or("", String::as_str);
    Ok(drivers::drops(model, api, Asked::SwitchTo(label)))
}

/// A call checked and placed among stops, ready to send.
pub(crate) struct Prepared {
    pub(crate) client: Client,
    api: String,
    component: String,
    /// The call's method, such as `GoFor`, for errors.
    method: &'static str,
    connection: tokio::sync::watch::Receiver<u64>,
    stops: tokio::sync::watch::Receiver<Stops>,
    /// The stops that applied to the component when the call was asked for.
    sent: (u64, u64),
}

impl Prepared {
    /// Whether a stop has overtaken the call since it was placed: for a call that
    /// sends many requests, to send no more once one has.
    pub(crate) fn halted(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let stops = self.stops.clone();
        let component = self.component.clone();
        let sent = self.sent;
        move || stops.borrow().of(&component) != sent
    }

    /// Takes the call's place among stops again, after a stop the call itself asked
    /// for has been counted, so that stop does not count as overtaking it.
    fn placed(mut self, shared: &Shared) -> Self {
        self.stops = shared.stops.subscribe();
        self.sent = self.stops.borrow_and_update().of(&self.component);
        self
    }

    /// Waits for `call`, giving up if the machine is lost, and making sure a stop asked
    /// for after the call was placed wins over it.
    pub(crate) async fn run<T>(
        self,
        call: impl Future<Output = Result<T, MachineError>>,
    ) -> Result<T, MachineError> {
        let Self {
            client,
            api,
            component,
            method,
            mut connection,
            mut stops,
            sent,
        } = self;
        let stopped = || MachineError::Stopped {
            method: method.to_owned(),
        };
        let lost = || MachineError::Lost {
            method: method.to_owned(),
        };
        tokio::pin!(call);
        if !command::can_move(&api) {
            // Nothing to stop: a stop cannot undo a switch set or a button pushed, so
            // it is left to finish, unless the machine is lost first.
            return tokio::select! {
                outcome = &mut call => outcome,
                _ = connection.changed() => Err(lost()),
            };
        }
        // Set once a stop has overtaken this call: when to stop waiting for it.
        let mut give_up: Option<tokio::time::Instant> = None;
        let mut listening = true;
        let mut restop = tokio::time::interval(RESTOP_EVERY);
        restop.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                outcome = &mut call => {
                    if give_up.is_none() && stops.borrow().of(&component) == sent {
                        return outcome;
                    }
                    // The call may have reached the machine after the stop did.
                    stop_one(&client, &api, &component).await;
                    return Err(stopped());
                }
                _ = connection.changed() => return Err(lost()),
                changed = stops.changed(), if listening && give_up.is_none() => {
                    if changed.is_err() {
                        listening = false;
                    } else if stops.borrow_and_update().of(&component) != sent {
                        give_up = Some(tokio::time::Instant::now() + STOPPED_PATIENCE);
                        restop.reset();
                    }
                }
                _ = restop.tick(), if give_up.is_some() => {
                    stop_one(&client, &api, &component).await;
                    if give_up.is_some_and(|at| tokio::time::Instant::now() >= at) {
                        return Err(stopped());
                    }
                }
            }
        }
    }
}

/// Why a stop did not reach the machine connected to, for one lost or not answering.
fn out_of_reach(inner: &Inner) -> MachineError {
    MachineError::OutOfReach {
        address: inner.status.address.clone().unwrap_or_default(),
        session_ms: inner
            .session_window
            .map(|window| u64::try_from(window.as_millis()).unwrap_or(u64::MAX)),
    }
}

/// Stops `component` once, for a command a stop overtook. A failure is only logged:
/// the stop that was asked for has already been sent, and this is the second try.
async fn stop_one(client: &Client, api: &str, component: &str) {
    if let Err(error) = command::send(client, api, component, &Command::Stop).await {
        tracing::warn!(component, %error, "could not stop again after a stop overtook a command");
    }
}

impl Drop for Connector {
    fn drop(&mut self) {
        // The tasks still running hold the shared state, so the viam-server this app
        // started is told to stop here rather than when that state goes.
        drop(self.stop_run());
        if let Some(task) = self
            .task
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            task.abort();
        }
    }
}

/// Connects, reads until the connection is lost, and tries again, for as long as
/// `generation` is the current connection.
async fn keep_connected(
    shared: Arc<Shared>,
    generation: u64,
    address: String,
    key: Option<ApiKey>,
) {
    let mut wait = Duration::from_millis(250);
    let mut session = String::new();
    loop {
        let (problem, was_connected) =
            connected(&shared, generation, &address, key.as_ref(), &mut session).await;
        let still_wanted = shared.update(generation, |inner| {
            shared.gap(inner, now_ns());
            shared.set_client(inner, None);
            inner.status.problem = Some(problem.to_string());
            inner.status.key_problem = KeyProblem::of(&problem);
            // How the parts stood is not known while the machine cannot be asked.
            inner.status.health = None;
            if was_connected || inner.status.state == State::Reconnecting {
                inner.status.state = State::Reconnecting;
            }
        });
        if !still_wanted {
            return;
        }
        if was_connected {
            wait = Duration::from_millis(250);
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(MOST_PATIENCE);
    }
}

/// Connects to `address` and reads from it until something goes wrong. Returns what
/// went wrong, and whether it got as far as connecting.
async fn connected(
    shared: &Arc<Shared>,
    generation: u64,
    address: &str,
    key: Option<&ApiKey>,
    session: &mut String,
) -> (MachineError, bool) {
    // Both at once, so the second costs no time on a link with a long round trip.
    let (client, control) = tokio::join!(
        Client::connect(address, key, DIAL_TIMEOUT),
        Client::connect(address, key, DIAL_TIMEOUT)
    );
    let mut client = match client {
        Ok(client) => client.with_timeout(CALL_TIMEOUT),
        Err(error) => return (error, false),
    };
    // A machine may have sessions turned off. It can still be watched, but nothing
    // will stop on its own if this app goes quiet, and the status says so.
    let window = match client.start_session(session).await {
        Ok(window) => {
            *session = client.session().unwrap_or_default().to_owned();
            Some(window)
        }
        Err(_) => None,
    };
    let control = control.map_or_else(
        |_| client.clone(),
        |control| control.with_timeout(CALL_TIMEOUT).in_session_of(&client),
    );
    let mut resources = match client.resource_names().await {
        Ok(resources) => resources,
        Err(error) => return (error, false),
    };
    // Before the machine is said to be connected and its cameras' loops start, so
    // none waits needlessly for a viewer and nothing reads it unsettled.
    let nearby = on_this_computer(address).await;
    let wanted = shared.update(generation, |inner| {
        shared.watches.set_nearby(nearby);
        shared.set_client(inner, Some(client.clone()));
        inner.control = Some(control.clone());
        inner.status.state = State::Connected;
        inner.status.problem = None;
        inner.status.key_problem = None;
        inner.status.session = window.is_some();
        inner.session_window = window;
        inner.status.resources = described(&resources, &inner.status.resources);
        // Found again on this connection, if it is still there.
        inner.status.sampling = None;
        inner.sampled.clear();
    });
    if !wanted {
        return (MachineError::NotConnected, false);
    }

    // Dropping this set, when this function returns, stops every reader.
    let mut readers = JoinSet::new();
    let mut reading: HashMap<ResourceName, AbortHandle> = HashMap::new();
    let start_readers = |resources: &[ResourceName],
                         readers: &mut JoinSet<()>,
                         reading: &mut HashMap<ResourceName, AbortHandle>| {
        reading.retain(|name, handle| {
            let keep = resources.contains(name);
            if !keep {
                handle.abort();
            }
            keep
        });
        for resource in resources {
            if reading.contains_key(resource) {
                continue;
            }
            if resource.api == CAMERA {
                let current = Current {
                    client: client.clone(),
                    resources: Vec::new(),
                    shared: Arc::clone(shared),
                    generation,
                };
                let handle =
                    readers.spawn(capture::capture_forever(current, resource.name.clone()));
                reading.insert(resource.clone(), handle);
            } else if let Some(kind) = Kind::of(resource) {
                let handle = readers.spawn(read_forever(
                    Arc::clone(shared),
                    generation,
                    client.clone(),
                    resource.clone(),
                    kind,
                    address.to_owned(),
                ));
                reading.insert(resource.clone(), handle);
            }
        }
    };
    start_readers(&resources, &mut readers, &mut reading);

    let heartbeats = async {
        let Some(window) = window else {
            return std::future::pending::<MachineError>().await;
        };
        // Five beats a window, as Viam's own clients do, so one late reply is not fatal.
        let mut beat = tokio::time::interval((window / 5).max(Duration::from_millis(20)));
        beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
        // A beat may take as long as viam-server waits for one, not only as long as
        // other calls may: a machine given a longer window for a lossy radio, whose
        // stalls outlast a call's limit, is not counted as lost before viam-server
        // itself gives the session up.
        let beating = control.clone().with_timeout(window.max(CALL_TIMEOUT));
        loop {
            beat.tick().await;
            if let Err(error) = beating.heartbeat().await {
                return error;
            }
        }
    };
    refresh_health(shared, generation, &client).await;
    let rechecks = async {
        let mut check = tokio::time::interval(RECHECK);
        check.set_missed_tick_behavior(MissedTickBehavior::Delay);
        check.tick().await;
        loop {
            check.tick().await;
            refresh_health(shared, generation, &client).await;
            match client.resource_names().await {
                Ok(now) if now != resources => {
                    resources = now;
                    start_readers(&resources, &mut readers, &mut reading);
                    shared.update(generation, |inner| {
                        inner.status.resources = described(&resources, &inner.status.resources);
                    });
                }
                Ok(_) => {}
                // With no session, this is the only sign the machine has gone.
                Err(error) if window.is_none() => return error,
                Err(_) => {}
            }
        }
    };
    let lost = tokio::select! {
        error = heartbeats => error,
        error = rechecks => error,
        never = serve_access(shared, generation, &client) => match never {},
        never = serve_sampler(shared, generation, &client, address) => match never {},
        never = keep_frames(shared, generation, &client) => match never {},
        never = visuals::follow(Arc::clone(&shared.visuals), client.clone(), || {
            let inner = shared.lock();
            Stores::of(&inner.status.resources, inner.status.health.as_ref())
        }) => match never {},
    };
    (lost, true)
}

/// Whether `address` (`host:port`) is on this computer: every address its host
/// stands for is a loopback one. A machine reached any other way, even through one of
/// this computer's own network addresses, is taken to be across a network, and one
/// whose host cannot be looked up too.
async fn on_this_computer(address: &str) -> bool {
    match tokio::net::lookup_host(address).await {
        Ok(found) => all_loopback(found.map(|at| at.ip())),
        Err(_) => false,
    }
}

/// Whether there is at least one of `addresses`, and every one is a loopback address.
fn all_loopback(addresses: impl IntoIterator<Item = std::net::IpAddr>) -> bool {
    let mut any = false;
    for address in addresses {
        if !address.is_loopback() {
            return false;
        }
        any = true;
    }
    any
}

/// Asks the machine how each part stands and keeps the answer in the status, with what
/// changed since it was last asked. A failed ask keeps the last answer.
async fn refresh_health(shared: &Shared, generation: u64, client: &Client) {
    if let Ok(health) = client.health().await {
        shared.update(generation, |inner| {
            let health = inner.health.observe(health, now_ns());
            inner.status.health = Some(health);
        });
    }
}

/// How often the connection looks for parts that may have moved their frames.
const FRAMES_EVERY: Duration = Duration::from_secs(1);

/// Keeps the machine's frame system, reading it when connected and again whenever a
/// part may have moved its frame (see [`frames::parts_key`]), with what the machine's
/// configuration says of its bases when it can be read. A failed read is tried again a
/// little later; the last one read is kept meanwhile. Each round, and at once when the
/// person chooses, it decides again what places each base (see `rover`), so a movement
/// sensor that has just said where it is places its base within a second.
async fn keep_frames(
    shared: &Shared,
    generation: u64,
    client: &Client,
) -> std::convert::Infallible {
    let mut read_for = None;
    let mut read: Option<FrameSystem> = None;
    let mut configured = Vec::new();
    // Whether the configuration could be read for the parts read: it may only become
    // readable once the access service is found.
    let mut config_read = false;
    loop {
        let (key, resources, target) = {
            let inner = shared.lock();
            let resources: Vec<ResourceName> = inner
                .status
                .resources
                .iter()
                .map(|r| ResourceName {
                    api: r.api.clone(),
                    name: r.name.clone(),
                })
                .collect();
            (
                frames::parts_key(&inner.status),
                resources,
                config_target_of(&inner).ok(),
            )
        };
        let parts_changed = read_for != Some(key);
        if parts_changed {
            match client.frame_system(&resources).await {
                Ok(system) => {
                    read_for = Some(key);
                    read = Some(system);
                    config_read = false;
                }
                Err(error) => tracing::debug!(%error, "could not read the frame system"),
            }
        }
        if read_for == Some(key) && !config_read {
            let text = match target {
                Some(target) => config_text(&target).await,
                None => None,
            };
            config_read = text.is_some();
            configured = text
                .as_deref()
                .map(rover::configured_pairs)
                .unwrap_or_default();
            // Each component's model: viam-server's API does not say.
            let models = text.as_deref().map(drivers::models_in).unwrap_or_default();
            let models = &models;
            shared.update(generation, |inner| {
                for resource in &mut inner.status.resources {
                    resource.model = models
                        .iter()
                        .find(|(name, _)| *name == resource.name)
                        .map(|(_, model)| model.clone());
                }
            });
        }
        if let Some(read) = &read {
            let mut system = read.clone();
            shared.update(generation, |inner| {
                let choosing = Choosing {
                    sources: inner
                        .positioned
                        .iter()
                        .filter(|name| resources.iter().any(|r| &r.name == *name))
                        .cloned()
                        .collect(),
                    configured: configured.clone(),
                    chosen: inner.base_chosen.clone(),
                };
                let bases = rover::place_bases(&mut system, &resources, &choosing);
                if inner.frames.as_deref() != Some(&system) {
                    inner.frames_revision += 1;
                    inner.frames = Some(Arc::new(system));
                }
                inner.status.frames = inner.frames.as_ref().map(|system| FramesSeen {
                    frames: system.frames.len(),
                    revision: inner.frames_revision,
                    bases,
                    sources: choosing.sources.into_iter().collect(),
                });
            });
        }
        tokio::select! {
            () = tokio::time::sleep(FRAMES_EVERY) => {}
            () = shared.frames_wake.notified() => {}
        }
    }
}

/// The text of the configuration at `target`, if it can be read.
async fn config_text(target: &ConfigTarget) -> Option<String> {
    match target {
        ConfigTarget::Local(path) => read_config(path).await.ok(),
        ConfigTarget::Remote {
            client, service, ..
        } => access::read_config(client, service)
            .await
            .ok()
            .map(|(_, text)| text),
    }
}

/// How often the access service's log is read for new lines.
const LOG_EVERY: Duration = Duration::from_secs(1);

/// Finds Disrupt's access service among the machine's generic services, says what it
/// serves in the status, and reads its log into the log book as it grows, for as long
/// as the connection lasts. A failed read is tried again on the next round.
async fn serve_access(
    shared: &Arc<Shared>,
    generation: u64,
    client: &Client,
) -> std::convert::Infallible {
    let mut tried: HashSet<String> = HashSet::new();
    let mut found: Option<Access> = None;
    let mut round = tokio::time::interval(LOG_EVERY);
    round.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        round.tick().await;
        if found.is_none() {
            let services: Vec<String> = shared
                .lock()
                .status
                .resources
                .iter()
                .filter(|r| r.api == access::GENERIC_SERVICE && !tried.contains(&r.name))
                .map(|r| r.name.clone())
                .collect();
            for service in services {
                tried.insert(service.clone());
                if let Some(said) = access::hello(client, &service).await {
                    shared.update(generation, |inner| inner.status.access = Some(said.clone()));
                    found = Some(said);
                    break;
                }
            }
        }
        let Some(serving) = found.as_ref().filter(|a| a.has_log()) else {
            continue;
        };
        let after = shared.lock().log_after;
        if let Ok((lines, next)) = access::read_log(client, &serving.service, after).await {
            // Kept only while this is still the machine connected to.
            shared.update(generation, |inner| {
                let mut book = shared.log.lock().unwrap_or_else(PoisonError::into_inner);
                for line in lines.lines() {
                    book.add(local::parse_line(line));
                }
                inner.log_after = next;
            });
        }
    }
}

/// How often the machine's sampler is asked for what it has read.
const SAMPLES_EVERY: Duration = Duration::from_millis(50);
/// How many failed asks in a row mean the sampler has gone, as when its configuration
/// is taken out.
const SAMPLER_GONE_AFTER: u32 = 20;
/// How often the machine's sampler is asked again what it reads, in case its
/// configuration changed.
const SAMPLER_ASKED_EVERY: Duration = Duration::from_secs(2);
/// The most samples kept of one signal the sampler reads: 16 bytes each, so 32 MB.
const MOST_SAMPLED: usize = 2_000_000;

/// Finds Disrupt's sampler among the machine's generic services, and while it is there
/// fetches what it has read and puts it in the engine, by this computer's clock, under
/// the names this app's own readers use. Those readers leave its components alone.
async fn serve_sampler(
    shared: &Arc<Shared>,
    generation: u64,
    client: &Client,
    address: &str,
) -> std::convert::Infallible {
    let mut tried: HashSet<String> = HashSet::new();
    let mut found: Option<Sampling> = None;
    let mut next: u64 = 0;
    let mut failures: u32 = 0;
    let mut clock = Clock::default();
    let mut ids: HashMap<String, SignalId> = HashMap::new();
    let mut newest: HashMap<SignalId, i64> = HashMap::new();
    let mut round = tokio::time::interval(SAMPLES_EVERY);
    round.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut looked_at = tokio::time::Instant::now() - LOG_EVERY;
    loop {
        round.tick().await;
        let Some(sampling) = found.as_mut() else {
            if looked_at.elapsed() < LOG_EVERY {
                continue;
            }
            looked_at = tokio::time::Instant::now();
            let services: Vec<String> = shared
                .lock()
                .status
                .resources
                .iter()
                .filter(|r| r.api == access::GENERIC_SERVICE && !tried.contains(&r.name))
                .map(|r| r.name.clone())
                .collect();
            for service in services {
                tried.insert(service.clone());
                if let Some(said) = sample::hello(client, &service).await {
                    shared.update(generation, |inner| {
                        inner.sampled = said.components.iter().cloned().collect();
                        inner.status.sampling = Some(said.clone());
                    });
                    found = Some(said);
                    // From what it reads next, not what it kept before: those times
                    // are older than what this app has already read itself.
                    next = START_FROM_NOW;
                    failures = 0;
                    break;
                }
            }
            continue;
        };
        let sent_ns = now_ns();
        let asked = next;
        let batch = match sample::samples(client, &sampling.service, next).await {
            Ok(batch) => batch,
            Err(_) => {
                failures += 1;
                if failures >= SAMPLER_GONE_AFTER {
                    // Gone, or no longer a sampler: this app reads its components again.
                    tried.remove(&sampling.service);
                    found = None;
                    shared.update(generation, |inner| {
                        inner.sampled.clear();
                        inner.status.sampling = None;
                    });
                }
                continue;
            }
        };
        failures = 0;
        clock.observe(sent_ns, now_ns(), batch.now_ns);
        let offset = clock.offset_ns().unwrap_or(0);
        shared.update(generation, |inner| inner.machine_offset_ns = Some(offset));
        next = batch.next;
        // viam-server builds it afresh when its configuration changes, and what it
        // reads may change with it. It then numbers from the start again; and if it
        // was quick enough for that to go unseen, asking now and then still notices.
        let restarted = asked != START_FROM_NOW && batch.next < asked;
        if restarted || looked_at.elapsed() >= SAMPLER_ASKED_EVERY {
            looked_at = tokio::time::Instant::now();
            if let Some(said) = sample::hello(client, &sampling.service).await
                && (said.components != sampling.components || said.rate_hz != sampling.rate_hz)
            {
                *sampling = Sampling {
                    dropped: sampling.dropped,
                    ..said
                };
                shared.update(generation, |inner| {
                    inner.sampled = sampling.components.iter().cloned().collect();
                    inner.status.sampling = Some(sampling.clone());
                });
            }
        }
        sampling.dropped += batch.dropped;
        let capacity = sampled_capacity(shared.capacity, sampling.rate_hz);
        for series in &batch.series {
            let unit = unit_for(shared, &series.name, &series.unit);
            let id = *ids.entry(series.name.clone()).or_insert_with(|| {
                let id = shared.engine.signal(address, &series.name, &unit, capacity);
                // A signal this app read itself before keeps far fewer samples.
                let _ = shared.engine.reserve(id, capacity);
                shared.update(generation, |inner| {
                    inner.signals.insert(id);
                });
                id
            });
            let floor = newest
                .get(&id)
                .copied()
                .or_else(|| shared.engine.latest_of(id))
                .unwrap_or(i64::MIN);
            // On this computer's clock. A sample earlier than one already kept, as
            // the offset is refined, is left out rather than moved.
            let (times, values): (Vec<i64>, Vec<f64>) = series
                .times_ns
                .iter()
                .zip(&series.values)
                .map(|(t, v)| (t.saturating_add(offset), *v))
                .filter(|(t, _)| *t >= floor)
                .unzip();
            if let Some(&last) = times.last() {
                newest.insert(id, last);
                let _ = shared.engine.append(id, &times, &values);
            }
        }
        let dropped = sampling.dropped;
        let problems = batch.problems.clone();
        shared.update(generation, |inner| {
            if let Some(shown) = inner.status.sampling.as_mut() {
                shown.dropped = dropped;
            }
            for resource in &mut inner.status.resources {
                if inner.sampled.contains(&resource.name) {
                    resource.problem = problems
                        .iter()
                        .find(|(component, _)| *component == resource.name)
                        .map(|(_, why)| why.clone());
                }
            }
        });
    }
}

/// Asked as `after`, makes the sampler answer with nothing but the number of its
/// newest sample: past any it will reach, and exact as a JSON number.
const START_FROM_NOW: u64 = 1 << 52;

/// How many samples of a signal read `rate_hz` times a second keep as much history as
/// `capacity` samples read by this app's own readers.
fn sampled_capacity(capacity: usize, rate_hz: u32) -> usize {
    let seconds = capacity as f64 / READS_PER_SECOND;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive count, capped well below usize::MAX"
    )]
    let wanted = (seconds * f64::from(rate_hz)).ceil() as usize;
    wanted.clamp(capacity, MOST_SAMPLED)
}

/// The unit of the sampled signal `name`: the sampler's, or, for a reading it leaves
/// to this app, the one this app gives that reading when it reads it itself.
fn unit_for(shared: &Shared, name: &str, unit: &str) -> String {
    if !unit.is_empty() {
        return unit.to_owned();
    }
    let Some((component, reading)) = name.split_once('/') else {
        return String::new();
    };
    let inner = shared.lock();
    inner
        .status
        .resources
        .iter()
        .find(|r| r.name == component)
        .and_then(|r| {
            watch::Kind::of(&ResourceName {
                api: r.api.clone(),
                name: r.name.clone(),
            })
        })
        .map(|kind| watch::reading_unit(kind, reading).to_owned())
        .unwrap_or_default()
}

/// `resources` as shown to a person: components first, keeping any problem already
/// known for one that is still there.
fn described(resources: &[ResourceName], before: &[Resource]) -> Vec<Resource> {
    let mut described: Vec<Resource> = resources
        .iter()
        .map(|resource| Resource {
            api: resource.api.clone(),
            name: resource.name.clone(),
            plotted: Kind::of(resource).is_some(),
            problem: before
                .iter()
                .find(|b| b.api == resource.api && b.name == resource.name)
                .and_then(|b| b.problem.clone()),
            model: before
                .iter()
                .find(|b| b.api == resource.api && b.name == resource.name)
                .and_then(|b| b.model.clone()),
        })
        .collect();
    described.sort_by(|a, b| {
        let component = |r: &Resource| !r.api.contains(":component:");
        (component(a), &a.api, &a.name).cmp(&(component(b), &b.api, &b.name))
    });
    described
}

/// Reads one component as often as [`READS_PER_SECOND`] allows, until stopped.
async fn read_forever(
    shared: Arc<Shared>,
    generation: u64,
    client: Client,
    resource: ResourceName,
    kind: Kind,
    source: String,
) {
    let mut ids: HashMap<String, SignalId> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs_f64(1.0 / READS_PER_SECOND));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut failing = false;
    let mut newest_ns = i64::MIN;
    loop {
        tick.tick().await;
        // The machine's sampler reads it faster, and times each reading better.
        if shared.lock().sampled.contains(&resource.name) {
            continue;
        }
        let asked_ns = now_ns();
        let result = watch::read(&client, kind, &resource.name, &shared.origins).await;
        // Halfway between asking and hearing back is the best guess at when the value
        // was true. The machine's own clock is not available through this API.
        let t_ns = (asked_ns + (now_ns() - asked_ns) / 2).max(newest_ns);
        newest_ns = t_ns;
        match result {
            Ok(values) => {
                for value in values {
                    let id = *ids.entry(value.name).or_insert_with_key(|name| {
                        let id = shared.engine.signal(
                            &source,
                            &format!("{}/{name}", resource.name),
                            value.unit,
                            shared.capacity,
                        );
                        shared.update(generation, |inner| {
                            inner.signals.insert(id);
                            // It says where it is, so it can place a base.
                            if name == "pose/x" {
                                inner.positioned.insert(resource.name.clone());
                            }
                        });
                        id
                    });
                    // Fails only for a sample older than the newest, which is dropped.
                    let _ = shared.engine.append(id, &[t_ns], &[value.value]);
                }
                if failing {
                    failing = false;
                    set_problem(&shared, generation, &resource, None);
                }
            }
            Err(error) => {
                if !failing {
                    failing = true;
                    for &id in ids.values() {
                        let _ = shared.engine.append(id, &[t_ns], &[f64::NAN]);
                    }
                    set_problem(&shared, generation, &resource, Some(error.to_string()));
                }
                tokio::time::sleep(AFTER_A_FAILURE).await;
            }
        }
    }
}

fn set_problem(shared: &Shared, generation: u64, resource: &ResourceName, problem: Option<String>) {
    shared.update(generation, |inner| {
        if let Some(shown) = inner
            .status
            .resources
            .iter_mut()
            .find(|r| r.api == resource.api && r.name == resource.name)
        {
            shown.problem = problem;
        }
    });
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_nanos()).ok())
        .unwrap_or(0)
}

/// Where the configuration of the machine connected to lives.
enum ConfigTarget {
    /// A file on this computer, of a viam-server this app started.
    Local(PathBuf),
    /// A file on the machine, served by its access service.
    Remote {
        /// Boxed: a client is many times the size of a path.
        client: Box<Client>,
        service: String,
        /// Its path on the machine.
        file: String,
        /// The machine's address, which tells its file apart from another's.
        address: String,
        /// Why it may not be changed, if it may not.
        edit_problem: Option<String>,
    },
}

impl ConfigTarget {
    /// What its versions are kept under: the file's path here, else the machine's
    /// address followed by the file's path there.
    fn versions_key(&self) -> PathBuf {
        match self {
            Self::Local(path) => path.clone(),
            Self::Remote { file, address, .. } => PathBuf::from(format!("{address}{file}")),
        }
    }
}

/// Where the configuration of the machine `inner` is connected to is read and written.
fn config_target_of(inner: &Inner) -> Result<ConfigTarget, MachineError> {
    if let Some(run) = &inner.status.run {
        return Ok(ConfigTarget::Local(run.config.clone()));
    }
    match (&inner.status.access, &inner.client, &inner.status.address) {
        (Some(serving), Some(client), Some(address)) if serving.has_config() => {
            Ok(ConfigTarget::Remote {
                client: Box::new(client.clone()),
                service: serving.service.clone(),
                file: serving.config_file.clone().unwrap_or_default(),
                address: address.clone(),
                edit_problem: (!serving.editable).then(|| {
                    serving.edit_problem.clone().unwrap_or_else(|| {
                        "the access service will not change this configuration".to_owned()
                    })
                }),
            })
        }
        _ => Err(MachineError::NotRun),
    }
}

/// The text of the configuration file at `path`.
async fn read_config(path: &Path) -> Result<String, MachineError> {
    tokio::fs::read_to_string(path)
        .await
        .map_err(|error| MachineError::BadConfig {
            reason: format!("cannot read {}: {error}", path.display()),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(api: &str, name: &str) -> ResourceName {
        ResourceName {
            api: api.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_machine_at_loopback_addresses_should_be_on_this_computer() {
        let addresses = ["127.0.0.1", "::1"].map(|a| a.parse().expect("an address"));

        assert!(all_loopback(addresses));
    }

    #[test]
    fn a_machine_at_any_other_address_should_be_across_a_network() {
        let addresses = ["127.0.0.1", "192.168.1.42"].map(|a| a.parse().expect("an address"));

        assert!(!all_loopback(addresses));
    }

    #[test]
    fn a_machine_at_no_address_should_be_across_a_network() {
        assert!(!all_loopback([]));
    }

    #[tokio::test]
    async fn localhost_should_be_on_this_computer() {
        assert!(on_this_computer("localhost:8080").await);
    }

    #[test]
    fn described_should_put_components_before_services() {
        let shown = described(
            &[
                name("rdk:service:motion", "builtin"),
                name("rdk:component:motor", "left"),
            ],
            &[],
        );

        let names: Vec<&str> = shown.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["left", "builtin"]);
    }

    #[test]
    fn described_should_order_components_by_kind_then_name() {
        let shown = described(
            &[
                name("rdk:component:sensor", "a"),
                name("rdk:component:motor", "b"),
                name("rdk:component:motor", "a"),
            ],
            &[],
        );

        let names: Vec<(&str, &str)> = shown
            .iter()
            .map(|r| (r.api.as_str(), r.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("rdk:component:motor", "a"),
                ("rdk:component:motor", "b"),
                ("rdk:component:sensor", "a")
            ]
        );
    }

    #[test]
    fn described_should_say_which_resources_are_plotted() {
        let shown = described(
            &[
                name("rdk:component:camera", "cam"),
                name("rdk:component:motor", "m"),
            ],
            &[],
        );

        let plotted: Vec<bool> = shown.iter().map(|r| r.plotted).collect();
        assert_eq!(plotted, [false, true]);
    }

    #[test]
    fn described_should_keep_a_known_problem() {
        let before = [Resource {
            api: "rdk:component:motor".to_owned(),
            name: "m".to_owned(),
            plotted: true,
            problem: Some("driver fault".to_owned()),
            model: Some("rdk:builtin:fake".to_owned()),
        }];

        let shown = described(&[name("rdk:component:motor", "m")], &before);

        assert_eq!(shown[0].problem.as_deref(), Some("driver fault"));
    }

    #[test]
    fn described_should_keep_the_model_the_configuration_gave() {
        let before = [Resource {
            api: "rdk:component:arm".to_owned(),
            name: "left-arm".to_owned(),
            plotted: true,
            problem: None,
            model: Some("erh:viam-unitree:g1-left-arm".to_owned()),
        }];

        let shown = described(&[name("rdk:component:arm", "left-arm")], &before);

        assert_eq!(
            shown[0].model.as_deref(),
            Some("erh:viam-unitree:g1-left-arm")
        );
    }

    #[test]
    fn check_arm_move_should_refuse_any_move_of_a_read_only_arm() {
        let joints = Command::ArmJoints {
            positions: vec![0.0; 15],
        };
        assert_eq!(
            check_arm_move(
                "body",
                "rdk:component:arm",
                Some("erh:viam-unitree:g1-body"),
                &joints
            ),
            Err(MachineError::ReadOnly {
                component: "body".to_owned()
            })
        );
        assert_eq!(
            check_arm_move(
                "body",
                "rdk:component:arm",
                Some("erh:viam-unitree:g1-body"),
                &Command::Stop
            ),
            Ok(())
        );
    }

    #[test]
    fn check_arm_move_should_refuse_an_end_pose_for_a_paced_arm_and_take_joints() {
        let pose = Command::ArmPose {
            pose: crate::Pose {
                x: 1.0,
                y: 0.0,
                z: 0.0,
                o_x: 0.0,
                o_y: 0.0,
                o_z: 1.0,
                theta: 0.0,
            },
        };
        let joints = Command::ArmJoints {
            positions: vec![0.0; 7],
        };
        let g1 = Some("erh:viam-unitree:g1-left-arm");
        assert!(check_arm_move("left-arm", "rdk:component:arm", g1, &pose).is_err());
        assert_eq!(
            check_arm_move("left-arm", "rdk:component:arm", g1, &joints),
            Ok(())
        );
        assert_eq!(
            check_arm_move(
                "arm",
                "rdk:component:arm",
                Some("viam:universal-robots:ur5e"),
                &pose
            ),
            Ok(())
        );
        assert_eq!(
            check_arm_move("arm", "rdk:component:arm", None, &pose),
            Ok(())
        );
    }

    #[test]
    fn new_should_size_history_from_the_read_rate() {
        let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(10));

        assert_eq!(connector.shared.capacity, 500);
    }

    #[test]
    fn status_should_be_idle_before_connecting() {
        let connector = Connector::new(Arc::new(Engine::new(1)), Duration::from_secs(1));

        assert_eq!(connector.status(), Status::idle());
    }
}
