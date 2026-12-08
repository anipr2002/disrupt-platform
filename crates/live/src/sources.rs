//! The one source the app has at a time, the renderers looking at it, and the panels'
//! processors it feeds.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use disrupt_engine::Engine;
use serde_json::Value as Json;

use crate::act::{Called, Parameter, Published, Stopped};
use crate::checks::BridgeChecks;
use crate::event_types::EventType;
use crate::events::{self, Event, EventBook, EventError};
use crate::export::{Export, ExportError, ExportState, Exports, Held};
use crate::files::{Compare, Files, Playback, PlaybackChange, PlayerStats};
use crate::launch::Launcher;
use crate::live::{Live, Protocol};
use crate::path;
use crate::problems::Problem;
use crate::processor::dispatch::Dispatch;
use crate::processor::{Answer, Asked, Context, Make, Message, PROCESSORS, Panel, Processor};
use crate::scripts::{self, ScriptMessage, ScriptOutput, Scripted};
use crate::source::{Board, Compared, Feed, Recorded, SourceView};

/// The name of the metadata record the app's own recordings say what they are of with
/// (`disrupt_recorder`'s `ABOUT`), whose `machine` is the machine's address.
const RECORDED_BY_THIS_APP: &str = "disrupt";

/// The recordings of the slot whose topics are behind `prefix`: the first's for none.
fn slot_of<'a>(recorded: &'a Recorded, prefix: &str) -> Vec<&'a disrupt_files::Recording> {
    recorded
        .files
        .placings()
        .filter(|(_, placing)| placing.prefix == prefix)
        .map(|(recording, _)| recording)
        .collect()
}

/// A recording's events, and what the data link needs to add the episodes of the
/// machine it was made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingEvents {
    /// Its events, by when they start.
    pub events: Vec<Event>,
    /// Whether events can be made here.
    pub kept: bool,
    /// The addresses of the machines the app's own recordings among the files were of.
    pub machines: Vec<String>,
    /// When the recordings start.
    pub start_ns: u64,
    /// When they end.
    pub end_ns: u64,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}

/// Why something asked of a source could not be done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    /// The address is not one this app can reach a source at.
    #[error("{0}")]
    Address(String),
    /// No source is open.
    #[error("no source is open")]
    NotConnected,
    /// The source offers no such topic now.
    #[error("the source offers no topic `{0}` now")]
    UnknownTopic(String),
    /// No processor has that name.
    #[error("no panel's processor is called `{0}`")]
    UnknownProcessor(String),
    /// The processor would not answer, for the reason given.
    #[error("{0}")]
    Refused(String),
    /// The files could not be opened.
    #[error("{0}")]
    Files(String),
    /// This kind of source cannot do that.
    #[error("{0}")]
    NotOffered(String),
    /// The source was asked and said no, or did not answer.
    #[error("{0}")]
    Source(String),
    /// Work meant for a thread of its own could not be given one.
    #[error("could not start work off the async threads: {0}")]
    Worker(String),
    /// An event could not be read, made, changed or deleted.
    #[error(transparent)]
    Event(#[from] EventError),
}

/// Which kind of source it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// foxglove_bridge, or anything else that serves the Foxglove WebSocket protocol.
    Foxglove,
    /// rosbridge, on ROS 1 or ROS 2.
    Rosbridge,
    /// Recordings, played back.
    Files,
}

impl Kind {
    /// Its name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Foxglove => "foxglove",
            Kind::Rosbridge => "rosbridge",
            Kind::Files => "files",
        }
    }

    /// The kind named so on the wire.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "foxglove" => Some(Kind::Foxglove),
            "rosbridge" => Some(Kind::Rosbridge),
            "files" => Some(Kind::Files),
            _ => None,
        }
    }
}

/// How the source stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// No source is open or asked for.
    #[default]
    Idle,
    /// Reaching it for the first time, or opening the files.
    Connecting,
    /// Connected, or the files open.
    Connected,
    /// Lost, and being reached for again.
    Reconnecting,
}

impl State {
    /// The state's name on the wire.
    pub fn name(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Reconnecting => "reconnecting",
        }
    }
}

/// What a live source's server said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSummary {
    /// Its name; foxglove_bridge on ROS 2 gives none.
    pub name: String,
    /// The version of the protocol it chose.
    pub protocol: &'static str,
    /// The ROS distribution, when it says.
    pub ros_distro: Option<String>,
    /// Which ROS it runs on, when known: 1 or 2.
    pub ros: Option<u8>,
    /// What it can do beyond sending messages.
    pub capabilities: Vec<String>,
}

/// How the source stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Which kind it is; `None` when idle.
    pub kind: Option<Kind>,
    /// Connected, or not.
    pub state: State,
    /// Its name, which its engine signals name as their source: a live source's address,
    /// as reached, or the files' paths; `None` when idle.
    pub name: Option<String>,
    /// For a live source, its address, as reached.
    pub url: Option<String>,
    /// For files, each file or URL, as opened.
    pub paths: Vec<String>,
    /// Why the last attempt failed, or why the connection was lost.
    pub problem: Option<String>,
    /// What a live source's server said about itself, once connected.
    pub server: Option<ServerSummary>,
    /// Since when it has stood so, in nanoseconds since 1970.
    pub since_ns: Option<i64>,
    /// How many topics it offers.
    pub topics: usize,
    /// How many problems it has.
    pub problems: usize,
    /// Counts every restart of the processors: a seek, another source, a connection
    /// made again.
    pub epoch: u64,
    /// For files, where playback is.
    pub playback: Option<Playback>,
    /// The recordings compared with the files open, in their slots; none otherwise.
    pub compared: Vec<Compared>,
    /// For a live source not connected: the attempts to reach it that failed since it
    /// was opened or lost, so a person can see it is still being tried.
    pub attempts: u32,
    /// For a live source not connected: when the next attempt starts, in nanoseconds
    /// since 1970; `None` while one is under way or when connected.
    pub retry_ns: Option<i64>,
}

impl Status {
    fn idle(epoch: u64) -> Self {
        Self {
            kind: None,
            state: State::Idle,
            name: None,
            url: None,
            paths: Vec::new(),
            problem: None,
            server: None,
            since_ns: None,
            topics: 0,
            problems: 0,
            epoch,
            playback: None,
            compared: Vec::new(),
            attempts: 0,
            retry_ns: None,
        }
    }
}

/// One topic as the topic list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TopicInfo {
    /// Its name.
    pub topic: String,
    /// Its schema's name, empty when the source gave none.
    pub schema: String,
    /// How its messages are written.
    pub encoding: String,
    /// How its schema is written.
    pub schema_encoding: String,
    /// Why it cannot be read, or `None` when it can.
    pub problem: Option<String>,
    /// Whether this app is taking its messages now: a live topic some panel shows.
    pub subscribed: bool,
    /// Messages a second: a live topic's while subscribed and arriving; a recorded
    /// topic's over the recording, when the files say how many it holds.
    pub rate_hz: Option<f64>,
    /// Messages received on this connection, or held in the files.
    pub messages: u64,
}

/// The source open now.
pub(crate) enum Current {
    Live(Live),
    Files(Files),
}

impl Current {
    fn wanted_changed(&self) {
        match self {
            Current::Live(live) => live.wanted_changed(),
            Current::Files(files) => files.wanted_changed(),
        }
    }

    fn close(self) {
        match self {
            Current::Live(live) => live.close(),
            Current::Files(files) => files.close(),
        }
    }
}

struct Hub {
    engine: Arc<Engine>,
    feed: Feed,
    current: Mutex<Option<Current>>,
    wants: Mutex<BTreeMap<Panel, BTreeSet<String>>>,
    next_viewer: AtomicU64,
    checks: Arc<BridgeChecks>,
    events: Arc<EventBook>,
    exports: Exports,
}

impl Hub {
    /// Says what every panel wants, together, to the source.
    fn wanted_changed(&self) {
        {
            // Held until the feed has it, so a view taken earlier on another thread
            // cannot be written over a later one, and the source always ends up with
            // what was wanted last.
            let wants = lock(&self.wants);
            let wanted: BTreeSet<String> = wants.values().flatten().cloned().collect();
            if wanted == self.feed.wanted() {
                return;
            }
            self.feed.set_wanted(wanted);
        }
        if let Some(current) = lock(&self.current).as_ref() {
            current.wanted_changed();
        }
    }
}

/// The one source the app has at a time, the renderers looking at it, and every panel's
/// processor (see [`crate::processor`]).
pub struct Sources {
    hub: Arc<Hub>,
    /// A bridge started on this computer, if one was.
    launcher: Arc<Launcher>,
}

impl Sources {
    /// No source yet; plotted numbers go into `engine`. Starts every processor in
    /// [`PROCESSORS`], each on a thread of its own. What bridges say about themselves is
    /// remembered only while it lasts.
    pub fn new(engine: Arc<Engine>) -> std::io::Result<Self> {
        Self::with_processors(engine, &[])
    }

    /// As [`Sources::new`], remembering what each bridge says about itself in `checks`,
    /// so that a bridge is asked once.
    pub fn remembering(engine: Arc<Engine>, checks: Arc<BridgeChecks>) -> std::io::Result<Self> {
        Self::build(engine, &[], checks, Arc::new(EventBook::off()))
    }

    /// As [`Sources::remembering`], keeping the events made for recordings in `events`.
    pub fn keeping(
        engine: Arc<Engine>,
        checks: Arc<BridgeChecks>,
        events: Arc<EventBook>,
    ) -> std::io::Result<Self> {
        Self::build(engine, &[], checks, events)
    }

    /// As [`Sources::new`], with `extra` processors besides those in [`PROCESSORS`].
    pub fn with_processors(
        engine: Arc<Engine>,
        extra: &[(&'static str, Make)],
    ) -> std::io::Result<Self> {
        Self::build(
            engine,
            extra,
            Arc::new(BridgeChecks::off()),
            Arc::new(EventBook::off()),
        )
    }

    fn build(
        engine: Arc<Engine>,
        extra: &[(&'static str, Make)],
        checks: Arc<BridgeChecks>,
        events: Arc<EventBook>,
    ) -> std::io::Result<Self> {
        let board = Arc::new(Board::default());
        let context = Context {
            engine: Arc::clone(&engine),
            source: SourceView::new(Arc::clone(&board)),
        };
        let processors: Vec<(&'static str, Arc<dyn Processor>)> = PROCESSORS
            .iter()
            .chain(extra)
            .map(|(name, make)| (*name, make(&context)))
            .collect();
        let dispatch = Arc::new(Dispatch::start(processors)?);
        Ok(Self {
            hub: Arc::new(Hub {
                engine,
                feed: Feed { board, dispatch },
                current: Mutex::new(None),
                wants: Mutex::new(BTreeMap::new()),
                next_viewer: AtomicU64::new(1),
                checks,
                events,
                exports: Exports::default(),
            }),
            launcher: Arc::new(Launcher::default()),
        })
    }

    /// The ROS bridge started on this computer, to connect to (see [`crate::launch`]).
    pub fn launcher(&self) -> &Arc<Launcher> {
        &self.launcher
    }

    /// The source as processors see it.
    pub fn view(&self) -> SourceView {
        SourceView::new(Arc::clone(&self.hub.feed.board))
    }

    /// The engine plotted numbers go into.
    pub fn engine(&self) -> &Arc<Engine> {
        &self.hub.engine
    }

    /// Connects to the live source at `url` over `protocol`, letting go of any other
    /// first; returns at once, with the connection still being made. Asking again for
    /// the source connected now changes nothing. Must be called within a tokio runtime.
    pub fn connect(&self, protocol: Protocol, url: &str) -> Result<Status, LiveError> {
        let url = protocol.normalise(url)?;
        {
            let mut current = lock(&self.hub.current);
            let same = matches!(
                current.as_ref(),
                Some(Current::Live(live)) if live.protocol() == protocol && live.url() == url
            );
            if !same {
                if let Some(old) = current.take() {
                    old.close();
                }
                self.hub.feed.open(Some(url.clone()), None, Vec::new());
                *current = Some(Current::Live(Live::start(
                    protocol,
                    url,
                    self.hub.feed.clone(),
                    Arc::clone(&self.hub.checks),
                )));
            }
        }
        Ok(self.status())
    }

    /// Opens recordings (files on this computer, or MCAP files and bags at `http://` or
    /// `https://` URLs) as one source, merged by log time, letting go of any other source
    /// first, and starts at their beginning, paused. Opening reads only each file's
    /// index where it has one, on a blocking thread.
    pub async fn open_files(&self, paths: Vec<String>) -> Result<Status, LiveError> {
        self.compare_files(paths, Vec::new()).await
    }

    /// Opens recordings as [`Sources::open_files`] does, with each of `others` compared
    /// with them, as Foxglove's comparison mode does: in a slot of its own (B, C, …), its
    /// topics behind `//B`, placed to start with the first and slid by its offset
    /// (`Status::compared` says where). Opening the same ones again with another offset
    /// slides them.
    pub async fn compare_files(
        &self,
        paths: Vec<String>,
        others: Vec<Compare>,
    ) -> Result<Status, LiveError> {
        if paths.is_empty() {
            return Err(LiveError::Files("Choose at least one file to open".into()));
        }
        let opening = paths.clone();
        let recorded =
            tokio::task::spawn_blocking(move || crate::files::open_compared(&opening, &others))
                .await
                .map_err(|error| LiveError::Worker(error.to_string()))?
                .map_err(LiveError::Files)?;
        {
            let mut current = lock(&self.hub.current);
            if let Some(old) = current.take() {
                old.close();
            }
            let files = Files::start(paths, recorded, self.hub.feed.clone())
                .map_err(|error| LiveError::Worker(error.to_string()))?;
            *current = Some(Current::Files(files));
        }
        Ok(self.status())
    }

    /// Lets go of the source, if one is open.
    pub fn close(&self) {
        if let Some(old) = lock(&self.hub.current).take() {
            old.close();
            self.hub.feed.open(None, None, Vec::new());
        }
    }

    /// How the source stands.
    pub fn status(&self) -> Status {
        let epoch = self.hub.feed.epoch();
        let mut status = match lock(&self.hub.current).as_ref() {
            Some(Current::Live(live)) => live.status(epoch),
            Some(Current::Files(files)) => files.status(epoch),
            None => return Status::idle(epoch),
        };
        status.problems = self.problems().len();
        status
    }

    /// Every topic the source offers, by name, and the topics user scripts write.
    pub fn topics(&self) -> Vec<TopicInfo> {
        let mut topics = match lock(&self.hub.current).as_ref() {
            Some(Current::Live(live)) => live.topics(),
            Some(Current::Files(files)) => files.topics(),
            None => Vec::new(),
        };
        let wanted = self.hub.feed.wanted();
        let scripted: Vec<TopicInfo> = self.hub.feed.with_scripts(|scripts, offered| {
            scripts
                .iter()
                .filter(|(name, _)| !offered.contains_key(*name))
                .map(|(name, scripted)| TopicInfo {
                    topic: name.to_string(),
                    schema: scripted.topic.schema.clone(),
                    encoding: scripted.topic.encoding.clone(),
                    schema_encoding: scripted.topic.schema_encoding.clone(),
                    problem: scripted.topic.decoder.as_ref().err().cloned(),
                    subscribed: wanted.contains(&**name),
                    rate_hz: None,
                    messages: scripted.messages.load(Ordering::Relaxed),
                })
                .collect()
        });
        topics.retain(|topic| !scripted.iter().any(|s| s.topic == topic.topic));
        topics.extend(scripted);
        topics.sort_by(|a, b| a.topic.cmp(&b.topic));
        topics
    }

    /// What the app knows is wrong: the source's own problems, then the panels'.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = match lock(&self.hub.current).as_ref() {
            Some(Current::Live(live)) => live.problems(),
            Some(Current::Files(files)) => files.problems(),
            None => return Vec::new(),
        };
        out.extend(self.hub.feed.dispatch.problems());
        out
    }

    /// Checks `text` as a path to plot against the source's topics.
    pub fn check(&self, text: &str) -> path::PathCheck {
        let topics = self.view().topics();
        let references: Vec<_> = topics.iter().map(|topic| topic.reference()).collect();
        path::check(text, &references)
    }

    /// The recordings open, their paths, and what the first's events are kept by.
    fn recording(&self) -> Result<(Arc<Recorded>, Vec<String>, String), LiveError> {
        match lock(&self.hub.current).as_ref() {
            Some(Current::Files(files)) => {
                let recorded = Arc::clone(files.recorded());
                let paths = files.paths().to_vec();
                let key = events::recording_key(&slot_of(&recorded, ""));
                Ok((recorded, paths, key))
            }
            Some(Current::Live(_)) => Err(LiveError::NotOffered(
                "A live source has no events: they are kept with a recording".into(),
            )),
            None => Err(LiveError::NotConnected),
        }
    }

    /// The events of the recordings open: those they carry in their metadata records,
    /// then those made here, each by when it starts; a recording compared's in its slot,
    /// on the first's clock. And the machines the first's own recordings say they were
    /// made of, with its time, for the episodes marked on them. Reads the files' metadata
    /// records and the events files, so blocks.
    pub fn events(&self) -> Result<RecordingEvents, LiveError> {
        let (recorded, _paths, key) = self.recording()?;
        let read = |group: &[&disrupt_files::Recording]| {
            let mut records = Vec::new();
            for recording in group {
                records.extend(
                    recording
                        .metadata()
                        .map_err(|error| LiveError::Files(error.to_string()))?,
                );
            }
            Ok::<_, LiveError>(records)
        };
        let first = slot_of(&recorded, "");
        let records = read(&first)?;
        let mut all = events::in_metadata(&records);
        all.extend(self.hub.events.kept(&key)?);
        for compared in &recorded.compared {
            let group = slot_of(&recorded, &compared.prefix);
            let place = |event: Event| event.placed(&compared.slot, compared.shift_ns);
            all.extend(events::in_metadata(&read(&group)?).into_iter().map(place));
            let kept = self.hub.events.kept(&events::recording_key(&group))?;
            all.extend(kept.into_iter().map(place));
        }
        all.sort_by_key(|event| (event.start_ns, event.end_ns));
        let machines = records
            .iter()
            .filter(|record| record.name == RECORDED_BY_THIS_APP)
            .filter_map(|record| record.metadata.get("machine").cloned())
            .collect::<BTreeSet<String>>()
            .into_iter()
            .collect();
        let times = first.iter().filter_map(|r| r.summary().time.as_ref());
        let start_ns = times.clone().map(|t| *t.start()).min().unwrap_or(0);
        let end_ns = times.map(|t| *t.end()).max().unwrap_or(0);
        Ok(RecordingEvents {
            events: all,
            kept: self.hub.events.keeps(),
            machines,
            start_ns,
            end_ns,
        })
    }

    /// Makes an event of the recordings open (`id` none), or changes the one made here
    /// with `id`. Blocks.
    pub fn save_event(
        &self,
        id: Option<&str>,
        start_ns: u64,
        end_ns: u64,
        metadata: BTreeMap<String, String>,
    ) -> Result<Event, LiveError> {
        let (recorded, paths, key) = self.recording()?;
        let (start, end) = recorded
            .time
            .as_ref()
            .map_or((0, 0), |time| (*time.start(), *time.end()));
        let about = events::About {
            files: paths
                .iter()
                .map(|path| path.rsplit('/').next().unwrap_or(path).to_owned())
                .collect(),
            start_ns: start,
            end_ns: end,
        };
        Ok(self
            .hub
            .events
            .save(&key, &about, id, start_ns, end_ns, metadata)?)
    }

    /// The event types kept on this computer, for every recording. Blocks.
    pub fn event_types(&self) -> Result<Vec<EventType>, LiveError> {
        Ok(self.hub.events.types()?)
    }

    /// Makes an event type (`was` none) or changes the one named `was`, and gives every
    /// type. Blocks.
    pub fn save_event_type(
        &self,
        was: Option<&str>,
        changed: EventType,
    ) -> Result<Vec<EventType>, LiveError> {
        Ok(self.hub.events.save_type(was, changed)?)
    }

    /// Lets go of the event type named `name`, and gives every type left. Blocks.
    pub fn delete_event_type(&self, name: &str) -> Result<Vec<EventType>, LiveError> {
        Ok(self.hub.events.delete_type(name)?)
    }

    /// Deletes the event made here with `id`. Blocks.
    pub fn delete_event(&self, id: &str) -> Result<(), LiveError> {
        let (_recorded, _paths, key) = self.recording()?;
        Ok(self.hub.events.delete(&key, id)?)
    }

    /// Starts writing a stretch of the recordings open to a new MCAP file, as `export`
    /// asks (see [`crate::export`]), on a thread of its own, and returns at once. Only
    /// the first recording's topics, records and events are written, not those of a
    /// recording compared with it: a copy is of one recording, and the second's topics
    /// are named behind `//B` only while they are compared. Refused while another
    /// export is being written.
    pub fn export(&self, export: Export) -> Result<ExportState, LiveError> {
        let (recorded, _paths, key) = self.recording()?;
        let events = Arc::clone(&self.hub.events);
        self.hub
            .exports
            .start(export.path.clone(), move |progress| {
                let read = |e: &dyn std::fmt::Display| ExportError::Read(e.to_string());
                let first = slot_of(&recorded, "");
                let channels = first
                    .iter()
                    .flat_map(|r| r.summary().channels.iter())
                    .map(|listed| Arc::clone(&listed.channel))
                    .collect();
                let mut records = Vec::new();
                for recording in &first {
                    records.extend(recording.metadata().map_err(|e| read(&e))?);
                }
                let held = Held {
                    source: &recorded.files,
                    channels,
                    records,
                    kept: events.kept(&key).map_err(|e| read(&e))?,
                    originals: first.iter().map(|r| r.path().to_owned()).collect(),
                };
                crate::export::write(&held, &export, progress)
            })
            .map_err(|error| LiveError::Refused(error.to_string()))
    }

    /// How the export under way, or the last one, stands.
    pub fn export_state(&self) -> ExportState {
        self.hub.exports.state()
    }

    /// Cancels the export under way, if one is, and waits until it has stopped and left
    /// nothing at its destination. Blocks.
    pub fn cancel_export(&self) -> ExportState {
        self.hub.exports.cancel()
    }

    /// Moves playback of the files open: plays, pauses, seeks, changes speed, loops.
    pub fn playback(&self, change: PlaybackChange) -> Result<Playback, LiveError> {
        match lock(&self.hub.current).as_ref() {
            Some(Current::Files(files)) => Ok(files.change(change)),
            Some(Current::Live(_)) => Err(LiveError::NotOffered(
                "A live source cannot be played back".into(),
            )),
            None => Err(LiveError::NotConnected),
        }
    }

    /// Pauses playback of the files open and steps it to `at_ns`: every wanted message
    /// logged up to then is handed to the processors, with no restart when it is
    /// forward, and this returns once each has taken them, or `None` after `timeout`.
    /// For drawing what the files show at exact moments, a frame at a time (video
    /// export). Blocks.
    pub fn step(&self, at_ns: u64, timeout: Duration) -> Result<Option<Playback>, LiveError> {
        let stepper = match lock(&self.hub.current).as_ref() {
            Some(Current::Files(files)) => files.stepper(),
            Some(Current::Live(_)) => {
                return Err(LiveError::NotOffered(
                    "A live source cannot be stepped through".into(),
                ));
            }
            None => return Err(LiveError::NotConnected),
        };
        Ok(stepper.step(at_ns, timeout))
    }

    /// How far playback of the files open has gone and how far behind its clock it
    /// ran; `None` unless files are open. For measuring.
    pub fn player_stats(&self) -> Option<PlayerStats> {
        match lock(&self.hub.current).as_ref() {
            Some(Current::Files(files)) => Some(files.stats()),
            _ => None,
        }
    }

    fn live(&self) -> Result<Live, LiveError> {
        match lock(&self.hub.current).as_ref() {
            Some(Current::Live(live)) => Ok(live.clone()),
            Some(Current::Files(_)) => Err(LiveError::NotOffered(
                "Files cannot be published to; connect to a live source".into(),
            )),
            None => Err(LiveError::NotConnected),
        }
    }

    /// Says this app will publish on `topic`, with messages of the type `schema` names
    /// (such as `geometry_msgs/msg/Twist`), encoded as the source requires. A topic
    /// advertised already is advertised once.
    pub async fn advertise(&self, topic: &str, schema: &str) -> Result<Published, LiveError> {
        self.live()?.advertise(topic, schema).await
    }

    /// Publishes one message, written as JSON with the type's field names, on `topic`,
    /// advertising it first as `schema` if it is not advertised yet.
    pub async fn publish(
        &self,
        topic: &str,
        schema: Option<&str>,
        message: &Json,
    ) -> Result<Published, LiveError> {
        self.live()?.publish(topic, schema, message).await
    }

    /// Stops publishing on `topic`.
    pub async fn unadvertise(&self, topic: &str) -> Result<(), LiveError> {
        self.live()?.unadvertise(topic).await
    }

    /// The services the source answers, by name, with their types.
    pub async fn services(&self) -> Result<Vec<(String, String)>, LiveError> {
        self.live()?.services().await
    }

    /// Calls `service` with a request written as JSON with its field names, and gives
    /// its answer as JSON.
    pub async fn call(&self, service: &str, request: &Json) -> Result<Called, LiveError> {
        self.live()?.call(service, request).await
    }

    /// The parameters named, or every parameter for no names.
    pub async fn parameters(&self, names: &[String]) -> Result<Vec<Parameter>, LiveError> {
        self.live()?.parameters(names).await
    }

    /// Sets parameters, and gives them as the source then has them.
    pub async fn set_parameters(
        &self,
        parameters: &[Parameter],
    ) -> Result<Vec<Parameter>, LiveError> {
        self.live()?.set_parameters(parameters).await
    }

    /// Stops everything this app publishes, at once: publishes a zero message on each
    /// topic it advertised as a velocity (`Twist`, `TwistStamped`), then unadvertises
    /// every topic. Says what it did and what it could not do. It cannot stop anything
    /// another program publishes.
    pub async fn stop(&self) -> Stopped {
        match self.live() {
            Ok(live) => live.stop().await,
            Err(_) => Stopped::default(),
        }
    }

    /// Asks the ROS 2 foxglove_bridge connected to again how many messages it keeps per
    /// topic, and remembers what it says in place of what it said before. While it
    /// answers, the bridge sends nothing to anyone for about a second, which is why it is
    /// otherwise asked only the first time it is connected to.
    pub async fn check_bridge(&self) -> Result<(), LiveError> {
        self.live()?.check_bridge().await
    }

    /// A renderer's own say in what is taken from the source, taken back when dropped.
    pub fn viewer(&self) -> Viewer {
        Viewer {
            id: self.hub.next_viewer.fetch_add(1, Ordering::Relaxed),
            hub: Arc::clone(&self.hub),
        }
    }
}

impl Drop for Sources {
    fn drop(&mut self) {
        if let Some(current) = lock(&self.hub.current).take() {
            current.close();
        }
    }
}

/// What one renderer's panels want of the source. Dropping it takes all of that back.
pub struct Viewer {
    id: u64,
    hub: Arc<Hub>,
}

impl Viewer {
    fn panel(&self, id: &str) -> Panel {
        Panel {
            viewer: self.id,
            id: Arc::from(id),
        }
    }

    /// Replaces the topics panel `panel` wants. Wanting none forgets the panel: every
    /// processor is told it has gone.
    pub fn want(&self, panel: &str, topics: Vec<String>) {
        let panel = self.panel(panel);
        let forget = {
            let mut wants = lock(&self.hub.wants);
            if topics.is_empty() {
                wants.remove(&panel);
                true
            } else {
                wants.insert(panel.clone(), topics.into_iter().collect());
                false
            }
        };
        if forget {
            self.hub.feed.dispatch.forget(&panel);
        }
        self.hub.wanted_changed();
    }

    /// Replaces the output topics this renderer's user scripts write
    /// ([`crate::scripts`]); none takes them all back. Answers each in turn: taken, or
    /// why not (a topic the source offers itself, or another renderer's script writes).
    /// An output said again as it was keeps its topic, so panels reading it carry on.
    pub fn set_scripts(&self, outputs: &[ScriptOutput]) -> Vec<Result<(), String>> {
        let viewer = self.id;
        self.hub.feed.with_scripts(|scripts, offered| {
            scripts.retain(|name, scripted| {
                scripted.viewer != viewer || outputs.iter().any(|o| *o.topic == **name)
            });
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            outputs
                .iter()
                .map(|output| {
                    if let Some(why) = scripts::malformed(output) {
                        return Err(why);
                    }
                    if !seen.insert(&output.topic) {
                        return Err(format!("Output \"{}\" must be unique", output.topic));
                    }
                    if offered.contains_key(output.topic.as_str()) {
                        return Err(format!(
                            "Output topic \"{}\" is already present in the data source",
                            output.topic
                        ));
                    }
                    match scripts.get(output.topic.as_str()) {
                        Some(scripted) if scripted.viewer != viewer => Err(format!(
                            "Output \"{}\" is written by a script in another window",
                            output.topic
                        )),
                        Some(scripted) if scripted.same(output) => Ok(()),
                        _ => {
                            scripts.insert(
                                Arc::from(output.topic.as_str()),
                                Scripted::new(viewer, output),
                            );
                            Ok(())
                        }
                    }
                })
                .collect()
        })
    }

    /// Hands what this renderer's scripts returned to every processor, as messages of
    /// their output topics, if the processors have not started over since `epoch` (the
    /// epoch their inputs were sent in). Gives how many were handed on; a message for a
    /// topic this renderer's scripts do not write, or that no panel wants, is not.
    pub fn script_messages(&self, epoch: u64, messages: Vec<ScriptMessage>) -> usize {
        if messages.is_empty() || epoch != self.hub.feed.epoch() {
            return 0;
        }
        let viewer = self.id;
        let wanted = self.hub.feed.wanted();
        let received_ns = now_ns();
        let batch: Vec<Message> = self.hub.feed.with_scripts(|scripts, offered| {
            messages
                .into_iter()
                .filter_map(|message| {
                    let scripted = scripts.get(message.topic.as_str())?;
                    if scripted.viewer != viewer
                        || offered.contains_key(message.topic.as_str())
                        || !wanted.contains(&message.topic)
                    {
                        return None;
                    }
                    let data = serde_json::to_vec(&message.message).ok()?;
                    scripted.messages.fetch_add(1, Ordering::Relaxed);
                    Some(Message {
                        topic: Arc::clone(&scripted.topic),
                        log_time: message.log_time,
                        received_ns,
                        data: bytes::Bytes::from(data),
                    })
                })
                .collect()
        });
        let handed = batch.len();
        self.hub.feed.deliver(&batch);
        handed
    }

    /// Asks `processor` for panel `panel`, on a blocking thread. Gives the source's epoch
    /// as it was when asked, with the answer.
    pub async fn ask(
        &self,
        panel: &str,
        processor: &str,
        body: Json,
    ) -> Result<(u64, Answer), LiveError> {
        let panel = self.panel(panel);
        let wants = lock(&self.hub.wants)
            .get(&panel)
            .cloned()
            .unwrap_or_default();
        let epoch = self.hub.feed.epoch();
        let hub = Arc::clone(&self.hub);
        let name = processor.to_string();
        let answered = tokio::task::spawn_blocking(move || {
            hub.feed.dispatch.ask(
                &name,
                &Asked {
                    panel: &panel,
                    body: &body,
                    wants: &wants,
                },
            )
        })
        .await
        .map_err(|error| LiveError::Worker(error.to_string()))?;
        match answered {
            None => Err(LiveError::UnknownProcessor(processor.to_string())),
            Some(Err(why)) => Err(LiveError::Refused(why)),
            Some(Ok(answer)) => Ok((epoch, answer)),
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let gone: Vec<Panel> = {
            let mut wants = lock(&self.hub.wants);
            let gone: Vec<Panel> = wants
                .keys()
                .filter(|panel| panel.viewer == self.id)
                .cloned()
                .collect();
            for panel in &gone {
                wants.remove(panel);
            }
            gone
        };
        for panel in &gone {
            self.hub.feed.dispatch.forget(panel);
        }
        let viewer = self.id;
        self.hub
            .feed
            .with_scripts(|scripts, _| scripts.retain(|_, scripted| scripted.viewer != viewer));
        self.hub.wanted_changed();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::*;

    /// A processor that keeps every message it is given, by topic and log time.
    #[derive(Default)]
    struct Spy(Mutex<Vec<(String, u64, Vec<u8>)>>);

    static SEEN: std::sync::OnceLock<Arc<Spy>> = std::sync::OnceLock::new();

    impl Processor for Spy {
        fn take(&self, messages: &[Message]) {
            lock(&self.0).extend(
                messages
                    .iter()
                    .map(|m| (m.topic.name.to_string(), m.log_time, m.data.to_vec())),
            );
        }

        fn ask(&self, _: &Asked<'_>) -> Result<Answer, String> {
            Ok(Answer::Json(Json::Null))
        }
    }

    fn spy(_: &Context) -> Arc<dyn Processor> {
        Arc::clone(SEEN.get_or_init(Arc::default)) as Arc<dyn Processor>
    }

    fn sources() -> Sources {
        Sources::with_processors(Arc::new(Engine::new(100)), &[("spy", spy)]).expect("starts")
    }

    fn output(topic: &str, schema_name: &str) -> ScriptOutput {
        ScriptOutput {
            topic: topic.to_owned(),
            schema_name: schema_name.to_owned(),
            schema: Some(r#"{"type":"object","properties":{"data":{"type":"number"}}}"#.into()),
        }
    }

    fn returned(topic: &str, log_time: u64, data: f64) -> ScriptMessage {
        ScriptMessage {
            topic: topic.to_owned(),
            log_time,
            message: json!({ "data": data }),
        }
    }

    /// Waits a while for the spy to have been given a message of `topic` at `log_time`.
    fn seen(topic: &str, log_time: u64) -> Option<Vec<u8>> {
        seen_within(topic, log_time, Duration::from_secs(2))
    }

    fn seen_within(topic: &str, log_time: u64, within: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            let found = SEEN.get().and_then(|spy| {
                lock(&spy.0)
                    .iter()
                    .find(|(t, at, _)| t == topic && *at == log_time)
                    .map(|(_, _, data)| data.clone())
            });
            if found.is_some() {
                return found;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[test]
    fn script_output_should_be_listed_as_a_topic_of_its_schema() {
        let sources = sources();
        let viewer = sources.viewer();

        let taken = viewer.set_scripts(&[output("/listed", "doubled")]);

        assert_eq!(taken, vec![Ok(())]);
        let listed = sources.topics();
        let topic = listed
            .iter()
            .find(|t| t.topic == "/listed")
            .expect("listed");
        assert_eq!(
            (
                topic.schema.as_str(),
                topic.encoding.as_str(),
                topic.problem.as_deref()
            ),
            ("doubled", "json", None)
        );
        assert!(sources.view().topic("/listed").is_some_and(|t| t.scripted));
    }

    #[test]
    fn script_output_said_again_as_it_was_should_keep_its_topic() {
        let sources = sources();
        let viewer = sources.viewer();
        viewer.set_scripts(&[output("/kept", "doubled")]);
        let before = sources.view().topic("/kept").expect("there");

        viewer.set_scripts(&[output("/kept", "doubled")]);
        let same = sources.view().topic("/kept").expect("there");
        viewer.set_scripts(&[output("/kept", "tripled")]);
        let changed = sources.view().topic("/kept").expect("there");

        assert!(Arc::ptr_eq(&before, &same));
        assert!(!Arc::ptr_eq(&before, &changed));
        assert_eq!(changed.schema, "tripled");
    }

    #[test]
    fn script_output_should_be_refused_when_written_twice_or_by_another_window() {
        let sources = sources();
        let one = sources.viewer();
        let other = sources.viewer();
        one.set_scripts(&[output("/mine", "a")]);

        let twice = one.set_scripts(&[output("/mine", "a"), output("/mine", "a")]);
        let theirs = other.set_scripts(&[output("/mine", "a")]);

        assert_eq!(
            twice[1].as_ref().err().map(String::as_str),
            Some("Output \"/mine\" must be unique")
        );
        assert!(
            theirs[0]
                .as_ref()
                .is_err_and(|why| why.contains("another window"))
        );
    }

    #[tokio::test]
    async fn export_should_write_the_first_recordings_topics_and_events_and_not_one_compared() {
        let folder = tempfile::tempdir().expect("a folder");
        let first = folder.path().join("a.mcap");
        let second = folder.path().join("b.mcap");
        crate::testing::write_mcap(&first, "/a", (0..10).map(|i| (i * 100, i as f64)));
        crate::testing::write_mcap(&second, "/b", (0..10).map(|i| (i * 100, i as f64)));
        let sources = Sources::keeping(
            Arc::new(Engine::new(100)),
            Arc::new(BridgeChecks::off()),
            Arc::new(EventBook::at(&folder.path().join("events"))),
        )
        .expect("starts");
        sources
            .compare_files(
                vec![first.display().to_string()],
                vec![Compare {
                    paths: vec![second.display().to_string()],
                    offset_ns: 0,
                }],
            )
            .await
            .expect("opens");
        let name = BTreeMap::from([("name".to_owned(), "slip".to_owned())]);
        sources.save_event(None, 300, 400, name).expect("made");
        let to = folder.path().join("copy.mcap");

        sources
            .export(Export {
                path: to.clone(),
                range: 200..=500,
                topics: None,
                replace: false,
            })
            .expect("started");
        let deadline = Instant::now() + Duration::from_secs(10);
        let state = loop {
            let state = sources.export_state();
            if !matches!(state, ExportState::Writing { .. }) || Instant::now() > deadline {
                break state;
            }
            std::thread::sleep(Duration::from_millis(5));
        };

        let copy = disrupt_files::Source::open([&to]).expect("the copy opens");
        let records = copy.metadata().expect("records");
        assert_eq!(
            (
                matches!(state, ExportState::Done(ref done) if done.messages == 4 && done.events == 1),
                copy.summary().topics(),
                events::in_metadata(&records)
                    .into_iter()
                    .map(|e| (e.start_ns, e.end_ns))
                    .collect::<Vec<_>>(),
            ),
            (true, BTreeSet::from(["/a"]), vec![(300, 400)])
        );
    }

    #[tokio::test]
    async fn script_output_should_be_refused_when_the_source_offers_its_topic() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("v.mcap");
        crate::testing::write_mcap(&file, "/v", [(1, 1.0)]);
        let sources = sources();
        sources
            .open_files(vec![file.display().to_string()])
            .await
            .expect("opens");

        let taken = sources.viewer().set_scripts(&[output("/v", "doubled")]);

        assert_eq!(
            taken,
            vec![Err(
                "Output topic \"/v\" is already present in the data source".to_owned()
            )]
        );
    }

    #[test]
    fn scripts_should_go_with_their_window() {
        let sources = sources();
        let viewer = sources.viewer();
        viewer.set_scripts(&[output("/gone", "a")]);

        drop(viewer);

        assert!(sources.view().topic("/gone").is_none());
        assert!(!sources.topics().iter().any(|t| t.topic == "/gone"));
    }

    #[test]
    fn script_messages_should_reach_every_processor_while_a_panel_wants_the_topic() {
        let sources = sources();
        let viewer = sources.viewer();
        viewer.set_scripts(&[output("/delivered", "doubled")]);
        viewer.want("plot", vec!["/delivered".into()]);
        let epoch = sources.status().epoch;

        let handed = viewer.script_messages(epoch, vec![returned("/delivered", 42, 8.0)]);

        assert_eq!(handed, 1);
        assert_eq!(
            seen("/delivered", 42).as_deref(),
            Some(&br#"{"data":8.0}"#[..])
        );
        let listed = sources.topics();
        let topic = listed
            .iter()
            .find(|t| t.topic == "/delivered")
            .expect("listed");
        assert!(topic.subscribed);
        assert_eq!(topic.messages, 1);
    }

    #[test]
    fn script_messages_should_be_dropped_after_the_processors_started_over() {
        let sources = sources();
        let viewer = sources.viewer();
        viewer.set_scripts(&[output("/stale", "doubled")]);
        viewer.want("plot", vec!["/stale".into()]);
        let epoch = sources.status().epoch;

        let handed = viewer.script_messages(epoch + 1, vec![returned("/stale", 7, 1.0)]);

        assert_eq!(handed, 0);
        assert_eq!(seen_within("/stale", 7, Duration::from_millis(200)), None);
    }

    #[test]
    fn script_messages_should_not_be_handed_on_unwanted_or_for_another_windows_topic() {
        let sources = sources();
        let one = sources.viewer();
        let other = sources.viewer();
        one.set_scripts(&[output("/unwanted", "a"), output("/theirs", "a")]);
        other.want("plot", vec!["/theirs".into()]);
        let epoch = sources.status().epoch;

        let handed = other.script_messages(
            epoch,
            vec![returned("/unwanted", 1, 1.0), returned("/theirs", 2, 2.0)],
        );

        assert_eq!(handed, 0);
    }
}
