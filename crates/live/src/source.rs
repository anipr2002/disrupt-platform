//! The source as processors see it, whichever kind it is, and how a source hands them
//! its messages.
//!
//! [`SourceView`] is what a processor holds: the source's name (what its engine signals
//! name as their source), its topics, its epoch, the topics panels want, and for files
//! the recording itself, to read a whole range at once. It always shows the source open
//! now, so a processor made once serves every source the app opens.
//!
//! A source holds a [`Feed`]: it publishes its topics there, hands every message of a
//! wanted topic to the processors through it, and restarts them through it.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;

use crate::graph::{Graph, GraphHold, GraphState};
use crate::processor::dispatch::Dispatch;
use crate::processor::{Message, Restart, Why};
use crate::scripts::Scripted;
use crate::topic::Topic;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Recordings open as the source: what a processor needs to read a whole range at once,
/// as Foxglove's Plot does for a file.
#[derive(Debug)]
pub struct Recorded {
    /// The files, merged into one by log time.
    pub files: disrupt_files::Source,
    /// The log times of the first and last messages, when there are any.
    pub time: Option<RangeInclusive<u64>>,
    /// How many messages each topic holds, when the files say.
    pub counts: BTreeMap<String, u64>,
    /// The recordings compared with the first, in their slots (see [`Compared`]).
    pub compared: Vec<Compared>,
}

/// A recording compared with the first, as Foxglove's comparison mode puts each in a slot
/// (A, B, …) on one timeline: its topics behind a prefix of its own and its times moved
/// onto the first's clock (`disrupt_files::Placing`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// Its slot's letter: `B`, then `C`.
    pub slot: String,
    /// What its topics are named behind here: `//B` makes its `/imu` `//B/imu`.
    pub prefix: String,
    /// Its files, as asked for.
    pub paths: Vec<String>,
    /// How far it is slid from starting with the first, in nanoseconds.
    pub offset_ns: i64,
    /// What is added to its own times: the first's start less its own, and the offset.
    pub shift_ns: i64,
    /// Its own first message's log time, before it is moved.
    pub start_ns: u64,
    /// Its own last message's.
    pub end_ns: u64,
}

#[derive(Default)]
struct Inner {
    name: Option<String>,
    topics: BTreeMap<Arc<str>, Arc<Topic>>,
    recording: Option<Arc<Recorded>>,
    wanted: BTreeSet<String>,
    /// Counts each source opened, so work begun for one is not finished for the next.
    generation: u64,
    /// The connection to a Foxglove WebSocket server that offers `assets`, for the files
    /// it holds, such as the meshes a robot's URDF names.
    assets: Option<disrupt_foxglove_ws::Client>,
    /// The live source's connection graph, for Topic Graph (`crate::graph`).
    graph: GraphHold,
    /// User scripts' output topics, by name (`crate::scripts`). They belong to the
    /// renderers whose scripts write them, so outlast a source opened.
    scripts: BTreeMap<Arc<str>, Scripted>,
}

/// What every processor sees of the source open now.
#[derive(Default)]
pub(crate) struct Board {
    inner: Mutex<Inner>,
    epoch: AtomicU64,
    /// Told when a panel first asks for the connection graph, so a live source starts
    /// following it.
    graph_asked: tokio::sync::Notify,
}

/// The source open now, as a processor sees it. Cheap to clone.
#[derive(Clone, Default)]
pub struct SourceView {
    board: Arc<Board>,
}

impl SourceView {
    pub(crate) fn new(board: Arc<Board>) -> Self {
        Self { board }
    }

    /// The source's name, which its engine signals name as their source: a live
    /// connection's address, or the paths of the files open. `None` while none is open.
    pub fn name(&self) -> Option<String> {
        lock(&self.board.inner).name.clone()
    }

    /// Every topic it offers, by name, with user scripts' output topics among them; a
    /// topic the source offers itself is the source's.
    pub fn topics(&self) -> Vec<Arc<Topic>> {
        let inner = lock(&self.board.inner);
        let mut all = inner.topics.clone();
        for (name, scripted) in &inner.scripts {
            all.entry(Arc::clone(name))
                .or_insert_with(|| Arc::clone(&scripted.topic));
        }
        all.into_values().collect()
    }

    /// The topic called `name`, if it offers one or a user script writes it.
    pub fn topic(&self, name: &str) -> Option<Arc<Topic>> {
        let inner = lock(&self.board.inner);
        inner
            .topics
            .get(name)
            .or_else(|| inner.scripts.get(name).map(|scripted| &scripted.topic))
            .cloned()
    }

    /// The user scripts' output topics some panel wants now, by name.
    pub fn scripted_wanted(&self) -> Vec<String> {
        let inner = lock(&self.board.inner);
        inner
            .scripts
            .keys()
            .filter(|name| inner.wanted.contains(&***name) && !inner.topics.contains_key(*name))
            .map(|name| name.to_string())
            .collect()
    }

    /// The topics some panel wants now.
    pub fn wanted(&self) -> BTreeSet<String> {
        lock(&self.board.inner).wanted.clone()
    }

    /// Counts every restart of the processors: a seek, another source, a connection made
    /// again.
    pub fn epoch(&self) -> u64 {
        self.board.epoch.load(Ordering::Acquire)
    }

    /// The recordings open, when the source is files.
    pub fn recording(&self) -> Option<Arc<Recorded>> {
        lock(&self.board.inner).recording.clone()
    }

    /// Counts the sources opened; it changes when another is opened or this one closes.
    pub fn generation(&self) -> u64 {
        lock(&self.board.inner).generation
    }

    /// Whether the source can give files it holds: a Foxglove WebSocket server offering
    /// `assets`, as foxglove_bridge does for `package://` meshes.
    pub fn offers_assets(&self) -> bool {
        lock(&self.board.inner).assets.is_some()
    }

    /// The source's connection graph as last heard, for Topic Graph. Asking is what makes
    /// a live source follow it ([`crate::graph`]), so it is asked of a panel's processor
    /// each time the panel looks.
    pub fn graph(&self) -> GraphState {
        let mut inner = lock(&self.board.inner);
        let first = !inner.graph.wanted();
        inner.graph.asked = Some(std::time::Instant::now());
        let state = inner.graph.state.clone();
        drop(inner);
        if first {
            self.board.graph_asked.notify_one();
        }
        state
    }

    /// Fetches a file the source holds, such as `package://robot/meshes/base.stl`, by the
    /// server's `fetchAsset`. Awaited within the tokio runtime; a processor answering on
    /// its blocking thread can wait on it with `Handle::current().block_on`.
    pub async fn fetch_asset(&self, uri: &str) -> Result<Bytes, String> {
        let client = lock(&self.board.inner)
            .assets
            .clone()
            .ok_or("The source does not give files (it does not offer `assets`)")?;
        client.fetch_asset(uri).await.map_err(|e| e.to_string())
    }
}

/// How a source reaches the processors.
#[derive(Clone)]
pub(crate) struct Feed {
    pub board: Arc<Board>,
    pub dispatch: Arc<Dispatch>,
}

impl Feed {
    /// Takes up a new source called `name`, with the topics it offers so far, and
    /// restarts the processors for it.
    pub(crate) fn open(
        &self,
        name: Option<String>,
        recording: Option<Arc<Recorded>>,
        topics: Vec<Arc<Topic>>,
    ) {
        {
            let mut inner = lock(&self.board.inner);
            inner.name = name;
            inner.topics = topics
                .into_iter()
                .map(|topic| (Arc::clone(&topic.name), topic))
                .collect();
            inner.recording = recording;
            inner.generation += 1;
            inner.assets = None;
            inner.graph = GraphHold::default();
        }
        self.dispatch.clear_problems();
        self.restart(Why::Opened, None);
    }

    /// The source's topics from now on.
    pub(crate) fn set_topics(&self, topics: impl IntoIterator<Item = Arc<Topic>>) {
        lock(&self.board.inner).topics = topics
            .into_iter()
            .map(|topic| (Arc::clone(&topic.name), topic))
            .collect();
    }

    /// The topics some panel wants now.
    pub(crate) fn wanted(&self) -> BTreeSet<String> {
        lock(&self.board.inner).wanted.clone()
    }

    /// The connection files are fetched through from now on, if it offers them.
    pub(crate) fn set_assets(&self, client: Option<disrupt_foxglove_ws::Client>) {
        lock(&self.board.inner).assets = client;
    }

    /// A new connection: the graph is heard again from nothing, whoever asked for it.
    pub(crate) fn graph_connected(&self) {
        let mut inner = lock(&self.board.inner);
        inner.graph.state = GraphState::Waiting;
    }

    /// Whether a panel asked for the graph lately.
    pub(crate) fn graph_wanted(&self) -> bool {
        lock(&self.board.inner).graph.wanted()
    }

    /// Waits until a panel asks for the graph; at once if one asked lately.
    pub(crate) async fn graph_asked(&self) {
        loop {
            let asked = self.board.graph_asked.notified();
            if self.graph_wanted() {
                return;
            }
            asked.await;
        }
    }

    /// Takes in a change to the graph a Foxglove WebSocket server sent.
    pub(crate) fn apply_graph(
        &self,
        update: &disrupt_foxglove_ws::protocol::ConnectionGraphUpdate,
    ) {
        lock(&self.board.inner).graph.apply(update);
    }

    /// The graph from now on, as rosapi gave it.
    pub(crate) fn set_graph(&self, graph: Graph) {
        lock(&self.board.inner).graph.set(graph);
    }

    /// The source cannot give its graph, for the reason said.
    pub(crate) fn no_graph(&self, why: String) {
        lock(&self.board.inner).graph.state = GraphState::None(why);
    }

    pub(crate) fn set_wanted(&self, wanted: BTreeSet<String>) {
        lock(&self.board.inner).wanted = wanted;
    }

    /// Runs `f` on the user scripts' output topics and the source's own topics.
    pub(crate) fn with_scripts<T>(
        &self,
        f: impl FnOnce(&mut BTreeMap<Arc<str>, Scripted>, &BTreeMap<Arc<str>, Arc<Topic>>) -> T,
    ) -> T {
        let mut inner = lock(&self.board.inner);
        let inner = &mut *inner;
        f(&mut inner.scripts, &inner.topics)
    }

    /// Hands messages, in order, to every processor.
    pub(crate) fn deliver(&self, messages: &[Message]) {
        self.dispatch.deliver(messages);
    }

    /// Waits, at most `timeout`, until every processor has taken all it was handed;
    /// false if the wait ran out.
    pub(crate) fn settle(&self, timeout: std::time::Duration) -> bool {
        self.dispatch.settle(timeout)
    }

    /// Restarts every processor, and returns the epoch from now on.
    pub(crate) fn restart(&self, why: Why, at_ns: Option<u64>) -> u64 {
        let epoch = self.board.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.dispatch.restart(&Restart { why, at_ns, epoch });
        epoch
    }

    pub(crate) fn epoch(&self) -> u64 {
        self.board.epoch.load(Ordering::Acquire)
    }
}
