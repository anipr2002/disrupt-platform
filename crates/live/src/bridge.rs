//! One connection to a server of the Foxglove WebSocket protocol, kept up on a task of its
//! own and reached for again when it drops, and everything known about it: its topics,
//! each one's rate and latest message, what is plotted from them, and its problems.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use disrupt_decode::Decoder;
use disrupt_engine::{Engine, SignalId};
use disrupt_foxglove_ws::protocol::Unreadable;
use disrupt_foxglove_ws::{
    Channel, ChannelId, Client, Event, Level as ServerLevel, Message, Options, Status as Said,
    SubscriptionId, connect,
};
use tokio::sync::{Notify, mpsc};

use crate::path::{self, PathCheck, TopicRef};
use crate::plot::{Job, Plotted, Plotter};
use crate::problems::{Book, Kind, Level, Problem};
use crate::qos;
use crate::rate::Rate;
use crate::summary::{Opened, summarise};

/// Samples each plotted path keeps: ten minutes of a 1 kHz topic.
pub const PLOT_CAPACITY: usize = 600_000;
/// The longest a request for a newer message waits for one.
pub const LATEST_WAIT: Duration = Duration::from_secs(1);
/// The port a bridge's address means when it names none: foxglove_bridge's.
pub const DEFAULT_PORT: u16 = 8765;
/// How long reaching a server may take before it is tried again.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The first wait before reaching for a lost server again, doubled each time it fails.
const FIRST_WAIT: Duration = Duration::from_millis(250);
/// The longest wait before reaching for it again.
const MOST_WAIT: Duration = Duration::from_secs(5);

/// Why something asked of a live source could not be done.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LiveError {
    /// The address is not one this app can reach a bridge at.
    #[error("{0}")]
    Address(String),
    /// No bridge is connected.
    #[error("no bridge is connected")]
    NotConnected,
    /// The bridge offers no such topic now.
    #[error("the bridge offers no topic `{0}` now")]
    UnknownTopic(String),
    /// Work meant for a thread of its own could not be given one.
    #[error("could not start work off the async threads: {0}")]
    Worker(String),
}

/// `text`, typed as a bridge's address, as this app reaches it: `ws://host:port`, with
/// `ws://` added when it is left out and foxglove_bridge's port when none is given.
pub fn normalise_url(text: &str) -> Result<String, LiveError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(LiveError::Address(
            "Type the bridge's address, as ws://localhost:8765".into(),
        ));
    }
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("ws".to_string(), text),
    };
    match scheme.as_str() {
        "ws" => {}
        "wss" => {
            return Err(LiveError::Address(
                "This app reaches bridges over ws:// only, not wss:// yet".into(),
            ));
        }
        _ => {
            return Err(LiveError::Address(format!(
                "A bridge's address starts with ws://, as ws://localhost:8765, not {scheme}://"
            )));
        }
    }
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], rest[at..].trim_end_matches('/')),
        None => (rest, ""),
    };
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let Some((host, after)) = after.split_once(']') else {
            return Err(LiveError::Address(format!(
                "`{authority}` is not an address"
            )));
        };
        (format!("[{host}]"), after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() || host == "[]" {
        return Err(LiveError::Address(format!(
            "`{text}` names no computer; write one, as ws://localhost:8765"
        )));
    }
    let port = match port {
        None => DEFAULT_PORT,
        Some(port) => port.parse::<u16>().map_err(|_| {
            LiveError::Address(format!("`{port}` is not a port; ports go up to 65535"))
        })?,
    };
    Ok(format!("ws://{host}:{port}{path}"))
}

/// The port of an address [`normalise_url`] made.
pub fn port_of(url: &str) -> Option<u16> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next()?;
    let port = match authority.rfind(']') {
        Some(end) => authority[end + 1..].strip_prefix(':')?,
        None => authority.rsplit_once(':')?.1,
    };
    port.parse().ok()
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
        })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the connection stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// No bridge is connected or asked for.
    #[default]
    Idle,
    /// Reaching it for the first time.
    Connecting,
    /// Connected.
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

/// What the server said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSummary {
    /// Its name; foxglove_bridge on ROS 2 gives none.
    pub name: String,
    /// The version of the protocol it chose.
    pub protocol: &'static str,
    /// The ROS distribution, when it says.
    pub ros_distro: Option<String>,
    /// What it can do beyond sending messages.
    pub capabilities: Vec<String>,
}

/// How a live source stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// Connected, or not.
    pub state: State,
    /// Its address, as reached; `None` when idle.
    pub url: Option<String>,
    /// Why the last attempt failed, or why the connection was lost.
    pub problem: Option<String>,
    /// What the server said about itself, once connected.
    pub server: Option<ServerSummary>,
    /// Since when it has stood so, in nanoseconds since 1970.
    pub since_ns: Option<i64>,
    /// How many topics it offers.
    pub topics: usize,
    /// How many problems it has.
    pub problems: usize,
}

/// One topic as the topic list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct TopicInfo {
    /// Its name.
    pub topic: String,
    /// Its schema's name, empty when the server gave none.
    pub schema: String,
    /// How its messages are written.
    pub encoding: String,
    /// How its schema is written.
    pub schema_encoding: String,
    /// Why it cannot be read, or `None` when it can.
    pub problem: Option<String>,
    /// Whether this app is taking its messages now.
    pub subscribed: bool,
    /// Messages a second, while subscribed and arriving.
    pub rate_hz: Option<f64>,
    /// Messages received on this connection.
    pub messages: u64,
}

/// A topic's latest message, as Raw Messages shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Latest {
    /// The topic.
    pub topic: String,
    /// Which message it is: later messages have larger numbers. `None` before any.
    pub seq: Option<u64>,
    /// When the server logged it, in nanoseconds.
    pub log_time_ns: Option<u64>,
    /// When this app received it, in nanoseconds since 1970.
    pub received_ns: Option<i64>,
    /// How many bytes it was.
    pub bytes: Option<usize>,
    /// The message, cut down for the screen (see [`crate::summary`]); `None` when no
    /// message newer than the one asked after arrived in time, or it would not decode.
    pub message: Option<serde_json::Value>,
    /// Why it would not decode.
    pub problem: Option<String>,
}

/// Whether a path asked to be plotted is, and where its numbers go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlotStatus {
    /// The path, as typed.
    pub path: String,
    /// The engine signal its numbers go to, once it is plotted.
    pub signal: Option<SignalId>,
    /// Why it is not plotted.
    pub problem: Option<String>,
}

/// What one renderer shows: the topics in its Raw Messages panels, the paths it plots,
/// and whether its topic list is open, which shows every topic's rate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wants {
    /// Topics whose latest messages it shows.
    pub topics: Vec<String>,
    /// Paths it plots.
    pub paths: Vec<String>,
    /// Every topic, for their rates.
    pub all: bool,
}

type WantsBook = Arc<Mutex<HashMap<u64, Wants>>>;

/// The one live source this app has at a time, and the renderers looking at it.
pub struct Bridges {
    hub: Arc<Hub>,
}

struct Hub {
    engine: Arc<Engine>,
    current: Mutex<Option<Bridge>>,
    wants: WantsBook,
    next_viewer: AtomicU64,
}

impl Bridges {
    /// No bridge yet; what is plotted goes into `engine`.
    pub fn new(engine: Arc<Engine>) -> Self {
        Self {
            hub: Arc::new(Hub {
                engine,
                current: Mutex::new(None),
                wants: Arc::new(Mutex::new(HashMap::new())),
                next_viewer: AtomicU64::new(1),
            }),
        }
    }

    fn current(&self) -> Option<Arc<Shared>> {
        lock(&self.hub.current)
            .as_ref()
            .map(|bridge| Arc::clone(&bridge.shared))
    }

    /// Connects to the bridge at `url`, letting go of any other first; returns at once,
    /// with the connection still being made. Asking again for the bridge connected now
    /// changes nothing. Must be called within a tokio runtime.
    pub fn connect(&self, url: &str) -> Result<Status, LiveError> {
        let url = normalise_url(url)?;
        {
            let mut current = lock(&self.hub.current);
            if current
                .as_ref()
                .is_none_or(|bridge| bridge.shared.url != url)
            {
                if let Some(old) = current.take() {
                    old.close();
                }
                *current = Some(Bridge::start(
                    url,
                    Arc::clone(&self.hub.engine),
                    Arc::clone(&self.hub.wants),
                )?);
            }
        }
        Ok(self.status())
    }

    /// Lets go of the bridge, if one is connected.
    pub fn disconnect(&self) {
        if let Some(bridge) = lock(&self.hub.current).take() {
            bridge.close();
        }
    }

    /// How the bridge stands.
    pub fn status(&self) -> Status {
        match self.current() {
            Some(shared) => shared.status(),
            None => Status {
                state: State::Idle,
                url: None,
                problem: None,
                server: None,
                since_ns: None,
                topics: 0,
                problems: 0,
            },
        }
    }

    /// Every topic the bridge offers, by name.
    pub fn topics(&self) -> Vec<TopicInfo> {
        self.current()
            .map(|shared| shared.topics())
            .unwrap_or_default()
    }

    /// What the app knows is wrong.
    pub fn problems(&self) -> Vec<Problem> {
        self.current()
            .map(|shared| shared.problems())
            .unwrap_or_default()
    }

    /// The latest message on `topic`, cut down for the screen with the arrays in
    /// `opened` shown further. Given `after`, the number of a message already shown, it
    /// waits up to `wait` (at most [`LATEST_WAIT`]) for a newer one, and says there is
    /// none if none comes. Decoding happens off the async threads.
    pub async fn latest(
        &self,
        topic: &str,
        after: Option<u64>,
        opened: Vec<Opened>,
        wait: Duration,
    ) -> Result<Latest, LiveError> {
        let shared = self.current().ok_or(LiveError::NotConnected)?;
        shared.latest(topic, after, opened, wait).await
    }

    /// Checks `text` as a path to plot against the bridge's topics, with suggestions for
    /// what can come next.
    pub fn check(&self, text: &str) -> PathCheck {
        match self.current() {
            Some(shared) => shared.check(text),
            None => path::check(text, &[]),
        }
    }

    /// A renderer's own say in what is subscribed and plotted, taken back when dropped.
    pub fn viewer(&self) -> Viewer {
        Viewer {
            id: self.hub.next_viewer.fetch_add(1, Ordering::Relaxed),
            hub: Arc::clone(&self.hub),
        }
    }
}

/// What one renderer wants of the bridge. Dropping it takes all of that back.
pub struct Viewer {
    id: u64,
    hub: Arc<Hub>,
}

impl Viewer {
    /// Replaces everything this renderer wants, and says how each path it plots stands.
    pub fn want(&self, wants: Wants) -> Vec<PlotStatus> {
        lock(&self.hub.wants).insert(self.id, wants);
        if let Some(bridge) = lock(&self.hub.current).as_ref() {
            bridge.shared.replan();
            bridge.shared.wake();
        }
        self.plots()
    }

    /// How each path this renderer plots stands.
    pub fn plots(&self) -> Vec<PlotStatus> {
        let paths = lock(&self.hub.wants)
            .get(&self.id)
            .map(|wants| wants.paths.clone())
            .unwrap_or_default();
        let current = lock(&self.hub.current)
            .as_ref()
            .map(|bridge| Arc::clone(&bridge.shared));
        match current {
            Some(shared) => shared.plot_statuses(&paths),
            None => paths
                .into_iter()
                .map(|path| PlotStatus {
                    path,
                    signal: None,
                    problem: Some("No bridge is connected".into()),
                })
                .collect(),
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        lock(&self.hub.wants).remove(&self.id);
        if let Some(bridge) = lock(&self.hub.current).as_ref() {
            bridge.shared.wake();
        }
    }
}

/// A bridge being connected to, and the task that keeps it connected.
struct Bridge {
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Bridge {
    fn start(url: String, engine: Arc<Engine>, wants: WantsBook) -> Result<Self, LiveError> {
        let plotter =
            Plotter::start(Arc::clone(&engine)).map_err(|e| LiveError::Worker(e.to_string()))?;
        let shared = Arc::new(Shared {
            url,
            engine,
            wants,
            inner: Mutex::new(Inner {
                state: State::Connecting,
                since_ns: Some(now_ns()),
                ..Inner::default()
            }),
            arrived: Notify::new(),
            dirty: AtomicBool::new(true),
            wake: Notify::new(),
            plotter,
            seq: AtomicU64::new(0),
            epoch: Instant::now(),
        });
        let task = tokio::spawn(run(Arc::clone(&shared)));
        Ok(Self { shared, task })
    }

    /// Closes the connection politely, so the server lets go of its subscriptions, and
    /// ends the task.
    fn close(self) {
        let client = lock(&self.shared.inner).client.take();
        if let (Some(client), Ok(runtime)) = (client, tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move { client.close().await });
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The latest message of a topic, kept as it arrived.
#[derive(Debug, Clone)]
struct Kept {
    seq: u64,
    log_time: u64,
    received_ns: i64,
    data: Bytes,
}

#[derive(Debug)]
struct Topic {
    name: Arc<str>,
    channel: Option<Arc<Channel>>,
    schema: String,
    schema_encoding: String,
    decoder: Result<Decoder, String>,
    rate: Rate,
    messages: u64,
    latest: Option<Kept>,
    failures: u64,
    last_failure: Option<String>,
    failed_seq: Option<u64>,
    duplicates: BTreeSet<ChannelId>,
}

impl Topic {
    fn of(channel: &Arc<Channel>) -> Self {
        let (schema, schema_encoding, decoder) = match &channel.schema {
            Some(schema) => (
                schema.name.clone(),
                schema.encoding.clone(),
                Decoder::new(
                    &channel.encoding,
                    &schema.name,
                    &schema.encoding,
                    &schema.data,
                )
                .map_err(|error| error.to_string()),
            ),
            // JSON describes itself.
            None if channel.encoding == "json" => (
                String::new(),
                String::new(),
                Decoder::new("json", "", "", b"").map_err(|error| error.to_string()),
            ),
            None => (
                String::new(),
                String::new(),
                Err("the server gave no schema for it".to_string()),
            ),
        };
        Self {
            name: Arc::from(channel.topic.as_str()),
            channel: Some(Arc::clone(channel)),
            schema,
            schema_encoding,
            decoder,
            rate: Rate::default(),
            messages: 0,
            latest: None,
            failures: 0,
            last_failure: None,
            failed_seq: None,
            duplicates: BTreeSet::new(),
        }
    }

    fn unreadable(unreadable: &Unreadable) -> Self {
        Self {
            name: Arc::from(unreadable.topic.as_str()),
            channel: None,
            schema: String::new(),
            schema_encoding: String::new(),
            decoder: Err(unreadable.reason.clone()),
            rate: Rate::default(),
            messages: 0,
            latest: None,
            failures: 0,
            last_failure: None,
            failed_seq: None,
            duplicates: BTreeSet::new(),
        }
    }

    fn encoding(&self) -> &str {
        self.channel
            .as_ref()
            .map_or("", |channel| channel.encoding.as_str())
    }

    fn reference(&self) -> TopicRef<'_> {
        TopicRef {
            name: &self.name,
            schema: &self.schema,
            encoding: self.encoding(),
            decoder: self.decoder.as_ref().map_err(String::as_str),
        }
    }
}

/// A path asked to be plotted: the channel it was made for and how it is read, or why
/// it is not plotted.
type PlotEntry = Result<(ChannelId, Arc<Plotted>), String>;

#[derive(Debug, Default)]
struct Inner {
    state: State,
    problem: Option<String>,
    since_ns: Option<i64>,
    server: Option<ServerSummary>,
    client: Option<Client>,
    topics: BTreeMap<Arc<str>, Topic>,
    channels: HashMap<ChannelId, Arc<str>>,
    subscribed: HashMap<ChannelId, SubscriptionId>,
    book: Book,
    plots: HashMap<String, PlotEntry>,
    plotted_topics: HashSet<Arc<str>>,
}

struct Shared {
    url: String,
    engine: Arc<Engine>,
    wants: WantsBook,
    inner: Mutex<Inner>,
    /// Told whenever a message arrives, for those waiting for a newer one.
    arrived: Notify,
    /// Set when what is wanted or offered changed, so subscriptions are looked at again.
    dirty: AtomicBool,
    wake: Notify,
    plotter: Plotter,
    seq: AtomicU64,
    /// Arrival times for rates are counted from here, on a clock that never steps.
    epoch: Instant,
}

async fn run(shared: Arc<Shared>) {
    let mut wait = FIRST_WAIT;
    // Until it has been reached once, it is still being connected to, not reconnected.
    let mut reached_once = false;
    loop {
        {
            let mut inner = lock(&shared.inner);
            inner.state = if reached_once {
                State::Reconnecting
            } else {
                State::Connecting
            };
        }
        let reached =
            tokio::time::timeout(CONNECT_TIMEOUT, connect(&shared.url, Options::default()))
                .await
                .unwrap_or_else(|_| {
                    Err(disrupt_foxglove_ws::ClientError::Closed(Some(format!(
                        "no answer within {} s",
                        CONNECT_TIMEOUT.as_secs()
                    ))))
                });
        match reached {
            Ok((client, events)) => {
                wait = FIRST_WAIT;
                reached_once = true;
                shared.connected(&client);
                let why = shared.serve(&client, events).await;
                shared.lost(why);
            }
            Err(error) => shared.failed(error.to_string()),
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(MOST_WAIT);
    }
}

/// Ends a task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Shared {
    fn wake(&self) {
        self.dirty.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    fn mono_ns(&self) -> i64 {
        i64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(i64::MAX)
    }

    fn connected(&self, client: &Client) {
        let info = client.server_info();
        let now = now_ns();
        let mut inner = lock(&self.inner);
        inner.state = State::Connected;
        inner.problem = None;
        inner.since_ns = Some(now);
        inner.server = Some(ServerSummary {
            name: info.name.clone(),
            protocol: client.subprotocol().name(),
            ros_distro: info.metadata.get("ROS_DISTRO").cloned(),
            capabilities: info.capabilities.clone(),
        });
        inner.client = Some(client.clone());
        inner.book.back(now);
        // What the last connection offered is offered again, under new ids.
        inner.topics.clear();
        inner.channels.clear();
        inner.subscribed.clear();
        drop(inner);
        self.wake();
    }

    /// Reaching the server failed; the stretch without it, if it was lost, goes on.
    fn failed(&self, why: String) {
        lock(&self.inner).problem = Some(why);
    }

    fn lost(&self, why: String) {
        let now = now_ns();
        let mut inner = lock(&self.inner);
        inner.state = State::Reconnecting;
        inner.since_ns = Some(now);
        inner.client = None;
        inner.book.lost(now, why.clone());
        inner.problem = Some(why);
        for topic in inner.topics.values_mut() {
            topic.rate.clear();
        }
    }

    async fn serve(self: &Arc<Self>, client: &Client, mut events: mpsc::Receiver<Event>) -> String {
        let checking = {
            let shared = Arc::clone(self);
            let client = client.clone();
            let port = port_of(&self.url);
            tokio::spawn(async move {
                let warning = qos::check(&client, port).await;
                lock(&shared.inner).book.keeps_one(warning);
            })
        };
        let _checking = AbortOnDrop(checking);
        loop {
            if self.dirty.swap(false, Ordering::AcqRel) {
                self.resubscribe(client).await;
            }
            tokio::select! {
                event = events.recv() => match event {
                    None => return "the connection ended".into(),
                    Some(Event::Closed(why)) => {
                        return why.unwrap_or_else(|| "the connection ended".into());
                    }
                    Some(event) => self.take(event),
                },
                () = self.wake.notified() => {}
            }
        }
    }

    fn take(&self, event: Event) {
        match event {
            Event::Message(message) => self.message(message),
            Event::Advertised {
                channels,
                unreadable,
            } => {
                let mut inner = lock(&self.inner);
                for channel in &channels {
                    advertise(&mut inner, channel);
                }
                for channel in &unreadable {
                    inner
                        .topics
                        .entry(Arc::from(channel.topic.as_str()))
                        .or_insert_with(|| Topic::unreadable(channel));
                }
                drop(inner);
                self.wake();
            }
            Event::Unadvertised(ids) => {
                let mut inner = lock(&self.inner);
                for id in ids {
                    inner.subscribed.remove(&id);
                    if let Some(name) = inner.channels.remove(&id) {
                        let gone = inner
                            .topics
                            .get(&name)
                            .and_then(|topic| topic.channel.as_ref())
                            .is_some_and(|channel| channel.id == id);
                        if gone {
                            inner.topics.remove(&name);
                        }
                    }
                    for topic in inner.topics.values_mut() {
                        topic.duplicates.remove(&id);
                    }
                }
                drop(inner);
                self.wake();
            }
            Event::Status(status) => lock(&self.inner).book.status(status, now_ns()),
            Event::StatusRemoved(ids) => lock(&self.inner).book.remove_statuses(&ids),
            Event::HeldBack { from_ns, waited } => lock(&self.inner)
                .book
                .held_back(i64::try_from(from_ns).unwrap_or(i64::MAX), waited),
            Event::Problem(text) => lock(&self.inner).book.status(
                Said {
                    level: ServerLevel::Warning,
                    message: format!("The server sent something this app could not read: {text}"),
                    id: None,
                },
                now_ns(),
            ),
            Event::ServerInfo(_) => {
                // A new session: the server forgot our subscriptions, and will advertise
                // its channels again.
                let mut inner = lock(&self.inner);
                inner.subscribed.clear();
                drop(inner);
                self.wake();
            }
            _ => {}
        }
    }

    fn message(&self, message: Message) {
        let received_ns = now_ns();
        let arrived = self.mono_ns();
        let seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let mut inner = lock(&self.inner);
        let Some(name) = inner.channels.get(&message.channel.id).cloned() else {
            return;
        };
        let plotted = inner.plotted_topics.contains(&name);
        let Some(topic) = inner.topics.get_mut(&name) else {
            return;
        };
        topic.messages += 1;
        topic.rate.push(arrived);
        topic.latest = Some(Kept {
            seq,
            log_time: message.log_time,
            received_ns,
            data: message.data.clone(),
        });
        drop(inner);
        if plotted {
            self.plotter.push(Job {
                topic: name,
                log_time: message.log_time,
                data: message.data,
            });
        }
        self.arrived.notify_waiters();
    }

    /// Subscribes to what is wanted and nothing else.
    async fn resubscribe(&self, client: &Client) {
        self.replan();
        let wants: Vec<Wants> = lock(&self.wants).values().cloned().collect();
        let all = wants.iter().any(|wants| wants.all);
        let (subscribe, unsubscribe) = {
            let mut inner = lock(&self.inner);
            let mut wanted: HashSet<&str> = wants
                .iter()
                .flat_map(|wants| wants.topics.iter().map(String::as_str))
                .collect();
            wanted.extend(inner.plotted_topics.iter().map(|topic| &**topic));
            let desired: HashSet<ChannelId> = inner
                .topics
                .values()
                .filter(|topic| topic.decoder.is_ok() && (all || wanted.contains(&*topic.name)))
                .filter_map(|topic| topic.channel.as_ref().map(|channel| channel.id))
                .collect();
            let subscribe: Vec<ChannelId> = desired
                .iter()
                .filter(|id| !inner.subscribed.contains_key(id))
                .copied()
                .collect();
            let gone: Vec<ChannelId> = inner
                .subscribed
                .keys()
                .filter(|id| !desired.contains(id))
                .copied()
                .collect();
            let mut unsubscribe = Vec::with_capacity(gone.len());
            for id in gone {
                if let Some(subscription) = inner.subscribed.remove(&id) {
                    unsubscribe.push(subscription);
                }
                if let Some(name) = inner.channels.get(&id).cloned()
                    && let Some(topic) = inner.topics.get_mut(&name)
                {
                    topic.rate.clear();
                }
            }
            (subscribe, unsubscribe)
        };
        if !unsubscribe.is_empty()
            && let Err(error) = client.unsubscribe(&unsubscribe).await
        {
            tracing::debug!(%error, "could not unsubscribe");
        }
        if !subscribe.is_empty() {
            let since = self.mono_ns();
            match client.subscribe(&subscribe).await {
                Ok(subscriptions) => {
                    let mut inner = lock(&self.inner);
                    for (channel, subscription) in subscribe.into_iter().zip(subscriptions) {
                        inner.subscribed.insert(channel, subscription);
                        if let Some(name) = inner.channels.get(&channel).cloned()
                            && let Some(topic) = inner.topics.get_mut(&name)
                        {
                            topic.rate.subscribed(since);
                        }
                    }
                }
                Err(error) => tracing::debug!(%error, "could not subscribe"),
            }
        }
    }

    /// Plans every path wanted that is not planned for its topic's channel now.
    fn replan(&self) {
        let wanted: BTreeSet<String> = lock(&self.wants)
            .values()
            .flat_map(|wants| wants.paths.iter().cloned())
            .collect();
        let mut inner = lock(&self.inner);
        let inner = &mut *inner;
        inner.plots.retain(|path, _| wanted.contains(path));
        let channel_of = |topics: &BTreeMap<Arc<str>, Topic>, name: &str| {
            topics
                .get(name)
                .and_then(|topic| topic.channel.as_ref().map(|channel| channel.id))
        };
        for text in wanted {
            let current = match inner.plots.get(&text) {
                Some(Ok((channel, plotted))) => {
                    channel_of(&inner.topics, &plotted.topic) == Some(*channel)
                }
                _ => false,
            };
            if current {
                continue;
            }
            let references: Vec<TopicRef<'_>> =
                inner.topics.values().map(Topic::reference).collect();
            let entry = path::plan(&text, &references).and_then(|plan| {
                let channel = channel_of(&inner.topics, &plan.topic)
                    .ok_or_else(|| format!("`{}` cannot be subscribed to", plan.topic))?;
                let signal = self.engine.signal(&self.url, &text, "", PLOT_CAPACITY);
                let topic = Arc::from(plan.topic.as_str());
                // Planned again after a reconnection, it carries on after what it has.
                let since = self.engine.latest_of(signal);
                Ok((
                    channel,
                    Arc::new(Plotted::new(
                        text.clone(),
                        topic,
                        signal,
                        plan.read,
                        plan.series,
                        since,
                    )),
                ))
            });
            inner.plots.insert(text, entry);
        }
        let plotted: Vec<Arc<Plotted>> = inner
            .plots
            .values()
            .filter_map(|entry| entry.as_ref().ok().map(|(_, plotted)| Arc::clone(plotted)))
            .collect();
        inner.plotted_topics = plotted
            .iter()
            .map(|plotted| Arc::clone(&plotted.topic))
            .collect();
        self.plotter.set(plotted);
    }

    fn plot_statuses(&self, paths: &[String]) -> Vec<PlotStatus> {
        let inner = lock(&self.inner);
        paths
            .iter()
            .map(|path| match inner.plots.get(path) {
                Some(Ok((_, plotted))) => PlotStatus {
                    path: path.clone(),
                    signal: Some(plotted.signal),
                    problem: None,
                },
                Some(Err(why)) => PlotStatus {
                    path: path.clone(),
                    signal: None,
                    problem: Some(why.clone()),
                },
                None => PlotStatus {
                    path: path.clone(),
                    signal: None,
                    problem: Some("Not read yet".into()),
                },
            })
            .collect()
    }

    fn status(&self) -> Status {
        let problems = self.problems().len();
        let inner = lock(&self.inner);
        Status {
            state: inner.state,
            url: Some(self.url.clone()),
            problem: inner.problem.clone(),
            server: inner.server.clone(),
            since_ns: inner.since_ns,
            topics: inner.topics.len(),
            problems,
        }
    }

    fn topics(&self) -> Vec<TopicInfo> {
        let now = self.mono_ns();
        let inner = lock(&self.inner);
        inner
            .topics
            .values()
            .map(|topic| {
                let subscribed = topic
                    .channel
                    .as_ref()
                    .is_some_and(|channel| inner.subscribed.contains_key(&channel.id));
                TopicInfo {
                    topic: topic.name.to_string(),
                    schema: topic.schema.clone(),
                    encoding: topic.encoding().to_string(),
                    schema_encoding: topic.schema_encoding.clone(),
                    problem: topic.decoder.as_ref().err().cloned(),
                    subscribed,
                    rate_hz: if subscribed {
                        topic.rate.per_second(now)
                    } else {
                        None
                    },
                    messages: topic.messages,
                }
            })
            .collect()
    }

    fn problems(&self) -> Vec<Problem> {
        let inner = lock(&self.inner);
        let mut out = inner.book.problems();
        for topic in inner.topics.values() {
            if let Err(why) = &topic.decoder {
                out.push(Problem {
                    level: Level::Warning,
                    kind: Kind::Unreadable,
                    topic: Some(topic.name.to_string()),
                    message: format!("`{}` cannot be read: {why}", topic.name),
                    count: None,
                    from_ns: None,
                    until_ns: None,
                });
            }
            if !topic.duplicates.is_empty() {
                out.push(Problem {
                    level: Level::Warning,
                    kind: Kind::Duplicate,
                    topic: Some(topic.name.to_string()),
                    message: format!(
                        "`{}` is offered on {} channels; only the first is read",
                        topic.name,
                        topic.duplicates.len() + 1
                    ),
                    count: None,
                    from_ns: None,
                    until_ns: None,
                });
            }
            if topic.failures > 0 {
                out.push(Problem {
                    level: Level::Error,
                    kind: Kind::Decoding,
                    topic: Some(topic.name.to_string()),
                    message: format!(
                        "{} {} on `{}` could not be decoded: {}",
                        topic.failures,
                        if topic.failures == 1 {
                            "message"
                        } else {
                            "messages"
                        },
                        topic.name,
                        topic.last_failure.as_deref().unwrap_or("no reason given"),
                    ),
                    count: Some(topic.failures),
                    from_ns: None,
                    until_ns: None,
                });
            }
        }
        let mut plotted: Vec<&Arc<Plotted>> = inner
            .plots
            .values()
            .filter_map(|entry| entry.as_ref().ok().map(|(_, plotted)| plotted))
            .collect();
        plotted.sort_by(|a, b| a.text.cmp(&b.text));
        for path in plotted {
            out.extend(path.problems());
        }
        out
    }

    fn check(&self, text: &str) -> PathCheck {
        let inner = lock(&self.inner);
        let references: Vec<TopicRef<'_>> = inner.topics.values().map(Topic::reference).collect();
        path::check(text, &references)
    }

    async fn latest(
        &self,
        topic: &str,
        after: Option<u64>,
        opened: Vec<Opened>,
        wait: Duration,
    ) -> Result<Latest, LiveError> {
        let deadline = tokio::time::Instant::now() + wait.min(LATEST_WAIT);
        let (kept, decoder) = loop {
            let arrived = self.arrived.notified();
            tokio::pin!(arrived);
            arrived.as_mut().enable();
            {
                let inner = lock(&self.inner);
                let found = inner
                    .topics
                    .get(topic)
                    .ok_or_else(|| LiveError::UnknownTopic(topic.to_string()))?;
                if let Some(kept) = &found.latest
                    && after.is_none_or(|after| kept.seq > after)
                {
                    break (kept.clone(), found.decoder.clone());
                }
                if let Err(why) = &found.decoder {
                    return Ok(Latest {
                        topic: topic.to_string(),
                        seq: None,
                        log_time_ns: None,
                        received_ns: None,
                        bytes: None,
                        message: None,
                        problem: Some(format!("`{topic}` cannot be read: {why}")),
                    });
                }
            }
            if tokio::time::timeout_at(deadline, arrived).await.is_err() {
                return Ok(Latest {
                    topic: topic.to_string(),
                    seq: after,
                    log_time_ns: None,
                    received_ns: None,
                    bytes: None,
                    message: None,
                    problem: None,
                });
            }
        };
        let decoder = match decoder {
            Ok(decoder) => decoder,
            Err(why) => {
                return Ok(Latest {
                    topic: topic.to_string(),
                    seq: Some(kept.seq),
                    log_time_ns: Some(kept.log_time),
                    received_ns: Some(kept.received_ns),
                    bytes: Some(kept.data.len()),
                    message: None,
                    problem: Some(format!("`{topic}` cannot be read: {why}")),
                });
            }
        };
        let data = kept.data.clone();
        let decoded = tokio::task::spawn_blocking(move || {
            decoder
                .decode(&data)
                .map(|value| summarise(&value, &opened))
                .map_err(|error| error.to_string())
        })
        .await
        .map_err(|error| LiveError::Worker(error.to_string()))?;
        let (message, problem) = match decoded {
            Ok(message) => (Some(message), None),
            Err(why) => {
                let mut inner = lock(&self.inner);
                if let Some(found) = inner.topics.get_mut(topic)
                    && found.failed_seq != Some(kept.seq)
                {
                    found.failed_seq = Some(kept.seq);
                    found.failures += 1;
                    found.last_failure = Some(why.clone());
                }
                (None, Some(why))
            }
        };
        Ok(Latest {
            topic: topic.to_string(),
            seq: Some(kept.seq),
            log_time_ns: Some(kept.log_time),
            received_ns: Some(kept.received_ns),
            bytes: Some(kept.data.len()),
            message,
            problem,
        })
    }
}

/// Takes in one channel the server offers.
fn advertise(inner: &mut Inner, channel: &Arc<Channel>) {
    let name: Arc<str> = Arc::from(channel.topic.as_str());
    if let Some(existing) = inner.topics.get_mut(&name)
        && let Some(first) = &existing.channel
        && first.id != channel.id
        && inner.channels.contains_key(&first.id)
    {
        existing.duplicates.insert(channel.id);
        return;
    }
    let mut topic = Topic::of(channel);
    // The same channel described again keeps what it has received.
    if let Some(before) = inner.topics.remove(&name)
        && before
            .channel
            .as_ref()
            .is_some_and(|before| before.id == channel.id)
    {
        topic.rate = before.rate;
        topic.messages = before.messages;
        topic.latest = before.latest;
    }
    inner.channels.insert(channel.id, Arc::clone(&name));
    inner.topics.insert(name, topic);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_url_should_add_the_scheme_and_foxglove_bridges_port() {
        assert_eq!(
            normalise_url("localhost").as_deref(),
            Ok("ws://localhost:8765")
        );
        assert_eq!(
            normalise_url(" robot.local:9000 ").as_deref(),
            Ok("ws://robot.local:9000")
        );
        assert_eq!(
            normalise_url("WS://10.0.0.2:8765/").as_deref(),
            Ok("ws://10.0.0.2:8765")
        );
    }

    #[test]
    fn normalise_url_should_keep_a_path_and_an_ipv6_address() {
        assert_eq!(
            normalise_url("ws://[::1]/bridge").as_deref(),
            Ok("ws://[::1]:8765/bridge")
        );
        assert_eq!(normalise_url("[::1]:9").as_deref(), Ok("ws://[::1]:9"));
    }

    #[test]
    fn normalise_url_should_refuse_what_it_cannot_reach_saying_why() {
        let refused = |text: &str| match normalise_url(text) {
            Err(LiveError::Address(why)) => why,
            other => panic!("{text}: {other:?}"),
        };

        assert!(refused("").contains("Type the bridge's address"));
        assert!(refused("wss://robot:8765").contains("not wss://"));
        assert!(refused("http://robot:8765").contains("not http://"));
        assert!(refused("ws://robot:99999").contains("not a port"));
        assert!(refused("ws://:8765").contains("names no computer"));
        assert!(refused("ws://[::1").contains("not an address"));
    }

    #[test]
    fn port_of_should_read_the_port_of_an_address() {
        assert_eq!(port_of("ws://localhost:18765"), Some(18765));
        assert_eq!(port_of("ws://[::1]:9/x"), Some(9));
        assert_eq!(port_of("ws://localhost"), None);
    }

    #[test]
    fn state_names_should_be_those_on_the_wire() {
        let names: Vec<&str> = [
            State::Idle,
            State::Connecting,
            State::Connected,
            State::Reconnecting,
        ]
        .iter()
        .map(|state| state.name())
        .collect();

        assert_eq!(names, ["idle", "connecting", "connected", "reconnecting"]);
    }
}
