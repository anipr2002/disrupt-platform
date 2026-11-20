//! What the machine's world state stores publish, followed as it changes: the shapes
//! modules put there for Viam's own 3D view, which the Scene draws and a recording
//! keeps.
//!
//! Each store is followed on its own. Its stream of changes (`StreamTransformChanges`)
//! is opened first, then what it holds is read once (`ListUUIDs`, `GetTransform`), and
//! each change is applied as it arrives: an addition, a removal, or an update, which
//! may carry the whole transform or only the fields its mask names. A store that
//! cannot stream (one that refuses the call, or sends nothing within the call limit)
//! is asked what it holds twice a second instead, as the Scene did before, and asked
//! to stream again every half minute. While streaming, the store is asked for its ids
//! every five seconds: a store that does not answer is named silent, and ids that
//! differ from those held (a change the store dropped, as viam-server's own fake does
//! when its queue is full) bring a full read.
//!
//! What a store last said it held is kept while it is silent, and while viam-server
//! says it has failed, and each store's state is kept beside it, so the Scene can name
//! the store and say since when. A store taken off the machine takes its things away.
//!
//! Every change is written down with its time and a number ([`VisualEvent`]), the
//! newest [`MOST_VISUAL_EVENTS`] kept, so the recorder writes each one as it happened
//! and a renderer asks only for what changed since the number it last saw.
//!
//! The planner does not read from here: it asks the stores itself as a plan is asked
//! for (`obstacles.rs`), so a plan is made against what they hold at that moment.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::task::{AbortHandle, JoinSet};

use crate::MachineError;
use crate::client::Client;
use crate::obstacles::{Obstacle, Stores};
use crate::proto::viam::common::v1 as common;

/// How often a store that cannot stream is asked what it holds.
pub const POLL_EVERY: Duration = Duration::from_millis(500);
/// How often a streaming store is asked for its ids, to find it silent or a change
/// it dropped.
pub const CHECK_EVERY: Duration = Duration::from_secs(5);
/// How long a store that could not stream is polled before it is asked to stream
/// again.
const STREAM_AGAIN_AFTER: Duration = Duration::from_secs(30);
/// How often the machine's list of stores is looked at.
const STORES_EVERY: Duration = Duration::from_secs(1);
/// The longest wait before opening a store's stream again after it ended.
const MOST_PATIENCE: Duration = Duration::from_secs(5);
/// How many changes are kept, the newest. A recorder reads them four times a second,
/// so it falls behind only if more than this many arrive in a quarter of a second,
/// and then writes everything held again.
pub const MOST_VISUAL_EVENTS: usize = 16_384;

const STREAM: &str =
    "/viam.service.worldstatestore.v1.WorldStateStoreService/StreamTransformChanges";
const LIST_UUIDS: &str = "/viam.service.worldstatestore.v1.WorldStateStoreService/ListUUIDs";

#[derive(Clone, PartialEq, prost::Message)]
struct StreamRequest {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, optional, tag = "99")]
    extra: Option<prost_types::Struct>,
}

/// One change a store streams.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct ChangeMessage {
    /// 1 added, 2 removed, 3 updated; 0 for the empty reply viam-server sends first.
    #[prost(int32, tag = "1")]
    pub change_type: i32,
    #[prost(message, optional, tag = "2")]
    pub transform: Option<common::Transform>,
    /// For an update, the fields it changed; none means the whole transform is given.
    #[prost(message, optional, tag = "3")]
    pub updated_fields: Option<prost_types::FieldMask>,
}

const ADDED: i32 = 1;
const REMOVED: i32 = 2;
const UPDATED: i32 = 3;

#[derive(Clone, PartialEq, prost::Message)]
struct ListUuidsRequest {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, optional, tag = "99")]
    extra: Option<prost_types::Struct>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct ListUuidsResponse {
    #[prost(bytes = "vec", repeated, tag = "1")]
    uuids: Vec<Vec<u8>>,
}

/// How a store is being followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Following {
    /// Its changes arrive as they are made.
    Streaming,
    /// It cannot stream its changes, so what it holds is asked for twice a second.
    Polling {
        /// Why it cannot stream, as the call failed.
        why: String,
    },
    /// It did not answer. What it last said it held is kept.
    Silent {
        /// How the call failed.
        reason: String,
    },
    /// viam-server says it has failed. What it last said it held is kept.
    Failed {
        /// viam-server's reason.
        reason: String,
    },
}

/// One store, and how it is being followed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreState {
    /// The store's name.
    pub store: String,
    /// How it is followed.
    #[serde(flatten)]
    pub following: Following,
    /// Since when, in nanoseconds since 1970. Sent as text, as JSON numbers cannot
    /// hold it exactly.
    #[serde(serialize_with = "as_text", deserialize_with = "from_text")]
    pub since_ns: i64,
}

fn as_text<S: serde::Serializer>(n: &i64, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&n.to_string())
}

fn from_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<i64, D::Error> {
    let text = String::deserialize(from)?;
    text.parse().map_err(serde::de::Error::custom)
}

/// One change to what the stores hold, or to how one is followed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum VisualChange {
    /// A thing added or changed, as it now is.
    Set {
        /// The thing.
        obstacle: Box<Obstacle>,
    },
    /// A thing the store took away.
    Removed {
        /// The store.
        store: String,
        /// The thing's id, as [`Obstacle::uuid`].
        uuid: String,
    },
    /// How a store is followed changed.
    Store {
        /// The store, as it is followed now.
        state: StoreState,
    },
    /// A store is no longer on the machine, and nothing it held is shown.
    Gone {
        /// The store.
        store: String,
    },
}

/// One change, numbered.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualEvent {
    /// Counts up from 1 with every change.
    pub seq: u64,
    /// When it arrived, in nanoseconds since 1970.
    pub t_ns: i64,
    /// What changed.
    pub what: VisualChange,
}

/// Everything the stores hold, at one revision.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VisualsNow {
    /// The number of the last change: the same number is the same everything.
    pub revision: u64,
    /// Every thing held, by store, then name, then id.
    pub obstacles: Vec<Obstacle>,
    /// Every store followed, by name.
    pub stores: Vec<StoreState>,
}

/// What one store holds, as it gave it, and how it is followed.
#[derive(Default)]
struct Held {
    transforms: BTreeMap<Vec<u8>, common::Transform>,
    /// The things, as shown, by id.
    shown: BTreeMap<Vec<u8>, Obstacle>,
    state: Option<StoreState>,
}

#[derive(Default)]
struct Book {
    stores: BTreeMap<String, Held>,
    events: VecDeque<VisualEvent>,
    seq: u64,
}

impl Book {
    fn record(&mut self, t_ns: i64, what: VisualChange) {
        self.seq += 1;
        self.events.push_back(VisualEvent {
            seq: self.seq,
            t_ns,
            what,
        });
        while self.events.len() > MOST_VISUAL_EVENTS {
            self.events.pop_front();
        }
    }

    /// Shows `transform`, held by `store`, as it now is; says so if that changed.
    fn show(&mut self, store: &str, uuid: Vec<u8>, t_ns: i64) {
        let held = self.stores.entry(store.to_owned()).or_default();
        let Some(transform) = held.transforms.get(&uuid) else {
            return;
        };
        let obstacle = Obstacle::of(store, transform);
        if held.shown.get(&uuid) == Some(&obstacle) {
            return;
        }
        held.shown.insert(uuid, obstacle.clone());
        self.record(
            t_ns,
            VisualChange::Set {
                obstacle: Box::new(obstacle),
            },
        );
    }

    fn remove(&mut self, store: &str, uuid: &[u8], t_ns: i64) {
        let Some(held) = self.stores.get_mut(store) else {
            return;
        };
        held.transforms.remove(uuid);
        if let Some(gone) = held.shown.remove(uuid) {
            self.record(
                t_ns,
                VisualChange::Removed {
                    store: store.to_owned(),
                    uuid: gone.uuid,
                },
            );
        }
    }
}

/// What an update needs to be applied.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    Done,
    /// The thing with this id must be read whole: the update named a thing not held,
    /// or a field not understood.
    Fetch(Vec<u8>),
}

/// What every world state store holds, as followed, and every change to it.
#[derive(Default)]
pub struct Visuals {
    book: Mutex<Book>,
}

impl Visuals {
    fn lock(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Everything the stores hold now.
    pub fn now(&self) -> VisualsNow {
        let book = self.lock();
        let mut obstacles: Vec<Obstacle> = book
            .stores
            .values()
            .flat_map(|held| held.shown.values().cloned())
            .collect();
        obstacles
            .sort_by(|a, b| (&a.service, &a.name, &a.uuid).cmp(&(&b.service, &b.name, &b.uuid)));
        VisualsNow {
            revision: book.seq,
            obstacles,
            stores: book
                .stores
                .values()
                .filter_map(|held| held.state.clone())
                .collect(),
        }
    }

    /// The number of the last change, and how every store is followed, by name:
    /// what a renderer that has everything else at that number needs.
    pub fn stores(&self) -> (u64, Vec<StoreState>) {
        let book = self.lock();
        let stores = book
            .stores
            .values()
            .filter_map(|held| held.state.clone())
            .collect();
        (book.seq, stores)
    }

    /// The number of the last change.
    pub fn revision(&self) -> u64 {
        self.lock().seq
    }

    /// The changes numbered after `after`, oldest first. When the first is numbered
    /// beyond `after + 1`, older ones were let go of before they were read.
    pub fn events_after(&self, after: u64) -> Vec<VisualEvent> {
        let book = self.lock();
        let start = book.events.partition_point(|e| e.seq <= after);
        book.events.range(start..).cloned().collect()
    }

    /// Takes `transforms` as all `store` holds now, saying what changed.
    pub(crate) fn replace(&self, store: &str, transforms: Vec<common::Transform>, t_ns: i64) {
        let mut book = self.lock();
        let now: BTreeMap<Vec<u8>, common::Transform> = transforms
            .into_iter()
            .map(|t| (t.uuid.clone(), t))
            .collect();
        let gone: Vec<Vec<u8>> = book
            .stores
            .get(store)
            .map(|held| {
                held.transforms
                    .keys()
                    .filter(|uuid| !now.contains_key(*uuid))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for uuid in gone {
            book.remove(store, &uuid, t_ns);
        }
        let uuids: Vec<Vec<u8>> = now.keys().cloned().collect();
        book.stores.entry(store.to_owned()).or_default().transforms = now;
        for uuid in uuids {
            book.show(store, uuid, t_ns);
        }
    }

    /// Takes `transform` whole, as `store` holds it now.
    pub(crate) fn set(&self, store: &str, transform: common::Transform, t_ns: i64) {
        let mut book = self.lock();
        let uuid = transform.uuid.clone();
        book.stores
            .entry(store.to_owned())
            .or_default()
            .transforms
            .insert(uuid.clone(), transform);
        book.show(store, uuid, t_ns);
    }

    /// Applies one change `store` streamed.
    pub(crate) fn apply(&self, store: &str, change: ChangeMessage, t_ns: i64) -> Applied {
        let Some(transform) = change.transform else {
            return Applied::Done;
        };
        match change.change_type {
            ADDED => self.set(store, transform, t_ns),
            REMOVED => self.lock().remove(store, &transform.uuid, t_ns),
            UPDATED => {
                let paths = change.updated_fields.map(|m| m.paths).unwrap_or_default();
                let mut book = self.lock();
                let uuid = transform.uuid.clone();
                let Some(old) = book
                    .stores
                    .get_mut(store)
                    .and_then(|held| held.transforms.get_mut(&uuid))
                else {
                    return Applied::Fetch(uuid);
                };
                if paths.is_empty() {
                    *old = transform;
                } else if !paths.iter().all(|path| merge(old, &transform, path)) {
                    return Applied::Fetch(uuid);
                }
                book.show(store, uuid, t_ns);
            }
            // A kind of change this app does not know of.
            _ => {}
        }
        Applied::Done
    }

    /// The ids `store` holds, as followed.
    pub(crate) fn uuids(&self, store: &str) -> BTreeSet<Vec<u8>> {
        self.lock()
            .stores
            .get(store)
            .map(|held| held.transforms.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Says `store` is followed as `following`, from `t_ns`, unless it already was.
    pub(crate) fn follow_as(&self, store: &str, following: Following, t_ns: i64) {
        let mut book = self.lock();
        let held = book.stores.entry(store.to_owned()).or_default();
        if held
            .state
            .as_ref()
            .is_some_and(|s| s.following == following)
        {
            return;
        }
        let state = StoreState {
            store: store.to_owned(),
            following,
            since_ns: t_ns,
        };
        held.state = Some(state.clone());
        book.record(t_ns, VisualChange::Store { state });
    }

    /// The stores followed, by name.
    fn store_names(&self) -> Vec<String> {
        self.lock().stores.keys().cloned().collect()
    }

    /// Lets go of `store` and everything it held.
    pub(crate) fn forget(&self, store: &str, t_ns: i64) {
        let mut book = self.lock();
        if book.stores.remove(store).is_some() {
            book.record(
                t_ns,
                VisualChange::Gone {
                    store: store.to_owned(),
                },
            );
        }
    }

    /// Lets go of every store, as the machine connected changes.
    pub(crate) fn clear(&self, t_ns: i64) {
        for store in self.store_names() {
            self.forget(&store, t_ns);
        }
    }
}

/// A field mask path in the protobuf's own names: viam-server's fake store sends them
/// as JSON names (`poseInObserverFrame.pose.y`), the specification and Viam's `draw`
/// package as field names (`pose_in_observer_frame`).
fn snake(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 4);
    for c in path.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn pose_field(old: &mut common::Pose, new: &common::Pose, field: &str) -> bool {
    let (to, from) = match field {
        "x" => (&mut old.x, new.x),
        "y" => (&mut old.y, new.y),
        "z" => (&mut old.z, new.z),
        "o_x" => (&mut old.o_x, new.o_x),
        "o_y" => (&mut old.o_y, new.o_y),
        "o_z" => (&mut old.o_z, new.o_z),
        "theta" => (&mut old.theta, new.theta),
        _ => return false,
    };
    *to = from;
    true
}

/// Puts the field of `new` that `rest` names, under a shape, into `old`. `rest` is
/// what follows the shape: empty for the whole shape.
fn shape_field(old: &mut common::Geometry, new: &common::Geometry, rest: &[&str]) -> bool {
    use common::geometry::GeometryType;
    let same_kind = std::mem::discriminant(&old.geometry_type)
        == std::mem::discriminant(&new.geometry_type)
        && old.geometry_type.is_some();
    if rest.is_empty() || !same_kind {
        // The whole shape, or a shape of another kind, whose fields all come with it.
        old.geometry_type.clone_from(&new.geometry_type);
        return true;
    }
    match (old.geometry_type.as_mut(), new.geometry_type.as_ref(), rest) {
        (Some(GeometryType::Box(o)), Some(GeometryType::Box(n)), ["dims_mm"]) => {
            o.dims_mm.clone_from(&n.dims_mm);
        }
        (Some(GeometryType::Box(o)), Some(GeometryType::Box(n)), ["dims_mm", axis]) => {
            let (o, n) = (
                o.dims_mm.get_or_insert_with(Default::default),
                n.dims_mm.clone().unwrap_or_default(),
            );
            match *axis {
                "x" => o.x = n.x,
                "y" => o.y = n.y,
                "z" => o.z = n.z,
                _ => return false,
            }
        }
        (Some(GeometryType::Sphere(o)), Some(GeometryType::Sphere(n)), ["radius_mm"]) => {
            o.radius_mm = n.radius_mm;
        }
        (Some(GeometryType::Capsule(o)), Some(GeometryType::Capsule(n)), ["radius_mm"]) => {
            o.radius_mm = n.radius_mm;
        }
        (Some(GeometryType::Capsule(o)), Some(GeometryType::Capsule(n)), ["length_mm"]) => {
            o.length_mm = n.length_mm;
        }
        // A mesh or cloud comes whole whatever part of it changed.
        (Some(GeometryType::Mesh(_) | GeometryType::Pointcloud(_)), _, _) => {
            old.geometry_type.clone_from(&new.geometry_type);
        }
        _ => return false,
    }
    true
}

/// Puts the field of `new` that `path` names into `old`. False for a path not
/// understood, after which the whole transform must be read.
fn merge(old: &mut common::Transform, new: &common::Transform, path: &str) -> bool {
    let path = snake(path);
    let parts: Vec<&str> = path.split('.').collect();
    match parts.as_slice() {
        ["uuid"] => true,
        ["reference_frame"] => {
            old.reference_frame.clone_from(&new.reference_frame);
            true
        }
        ["pose_in_observer_frame"] => {
            old.pose_in_observer_frame
                .clone_from(&new.pose_in_observer_frame);
            true
        }
        ["pose_in_observer_frame", rest @ ..] => {
            let o = old
                .pose_in_observer_frame
                .get_or_insert_with(Default::default);
            let n = new.pose_in_observer_frame.clone().unwrap_or_default();
            match rest {
                ["reference_frame"] => {
                    o.reference_frame = n.reference_frame;
                    true
                }
                ["pose"] => {
                    o.pose = n.pose;
                    true
                }
                ["pose", field] => pose_field(
                    o.pose.get_or_insert_with(Default::default),
                    &n.pose.unwrap_or_default(),
                    field,
                ),
                _ => false,
            }
        }
        ["physical_object"] => {
            old.physical_object.clone_from(&new.physical_object);
            true
        }
        ["physical_object", rest @ ..] => {
            let o = old.physical_object.get_or_insert_with(Default::default);
            let n = new.physical_object.clone().unwrap_or_default();
            match rest {
                ["label"] => {
                    o.label = n.label;
                    true
                }
                ["center"] => {
                    o.center = n.center;
                    true
                }
                ["center", field] => pose_field(
                    o.center.get_or_insert_with(Default::default),
                    &n.center.unwrap_or_default(),
                    field,
                ),
                // `geometry_type.value.radius_mm` as the fake writes a oneof's field,
                // or `capsule.radius_mm` by the oneof's own name.
                ["geometry_type", "value", rest @ ..] | ["geometry_type", rest @ ..] => {
                    shape_field(o, &n, rest)
                }
                [
                    "box" | "sphere" | "capsule" | "mesh" | "pointcloud",
                    rest @ ..,
                ] => shape_field(o, &n, rest),
                _ => false,
            }
        }
        ["metadata"] => {
            old.metadata.clone_from(&new.metadata);
            true
        }
        ["metadata", key] => {
            let value = new
                .metadata
                .as_ref()
                .and_then(|m| m.fields.get(*key))
                .cloned();
            let fields = &mut old.metadata.get_or_insert_with(Default::default).fields;
            match value {
                Some(value) => fields.insert((*key).to_owned(), value),
                None => fields.remove(*key),
            };
            true
        }
        _ => false,
    }
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

/// Follows every world state store `stores` names, for as long as it runs: a task for
/// each store it asks, and the reason for each viam-server says has failed. A store
/// that is no longer named is let go of.
pub(crate) async fn follow(
    visuals: Arc<Visuals>,
    client: Client,
    stores: impl Fn() -> Stores + Send,
) -> std::convert::Infallible {
    let mut running = JoinSet::new();
    let mut following: HashMap<String, AbortHandle> = HashMap::new();
    loop {
        let now = stores();
        let t_ns = now_ns();
        for (store, reason) in &now.failed {
            if let Some(task) = following.remove(store) {
                task.abort();
            }
            visuals.follow_as(
                store,
                Following::Failed {
                    reason: reason.clone(),
                },
                t_ns,
            );
        }
        for store in &now.ask {
            if following.get(store).is_none_or(AbortHandle::is_finished) {
                let task = running.spawn(follow_store(
                    Arc::clone(&visuals),
                    client.clone(),
                    store.clone(),
                ));
                following.insert(store.clone(), task);
            }
        }
        for store in visuals.store_names() {
            let named = now.ask.contains(&store) || now.failed.iter().any(|(s, _)| *s == store);
            if !named {
                if let Some(task) = following.remove(&store) {
                    task.abort();
                }
                visuals.forget(&store, t_ns);
            }
        }
        while running.try_join_next().is_some() {}
        tokio::time::sleep(STORES_EVERY).await;
    }
}

/// How following a store's stream ended.
enum Ended {
    /// It cannot stream, for this reason.
    CannotStream(String),
    /// The stream was open and ended, or what the store holds could not be read.
    Broke,
}

/// Follows one store until the task is ended: by its stream while it can, by asking
/// twice a second while it cannot.
async fn follow_store(visuals: Arc<Visuals>, client: Client, store: String) {
    let mut wait = Duration::from_millis(250);
    loop {
        match stream_store(&visuals, &client, &store).await {
            Ended::CannotStream(why) => {
                tracing::debug!(store, why, "a world state store cannot stream; polling it");
                poll_store(&visuals, &client, &store, why).await;
                wait = Duration::from_millis(250);
            }
            Ended::Broke => {
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(MOST_PATIENCE);
            }
        }
    }
}

/// Reads all `store` holds into `visuals`, or says it is silent.
async fn read_whole(visuals: &Visuals, client: &Client, store: &str) -> bool {
    match client.store_transforms(store).await {
        Ok(transforms) => {
            visuals.replace(store, transforms, now_ns());
            true
        }
        Err(error) => {
            visuals.follow_as(
                store,
                Following::Silent {
                    reason: error.to_string(),
                },
                now_ns(),
            );
            false
        }
    }
}

/// Follows `store`'s stream of changes until it ends.
async fn stream_store(visuals: &Visuals, client: &Client, store: &str) -> Ended {
    let request = StreamRequest {
        name: store.to_owned(),
        extra: None,
    };
    let mut stream = match client
        .server_stream::<_, ChangeMessage>(STREAM, request)
        .await
    {
        Ok(stream) => stream,
        Err(error) => return Ended::CannotStream(error.to_string()),
    };
    // viam-server sends an empty reply first, so a stream that sends nothing in the
    // call limit is a store that cannot stream.
    let first = match tokio::time::timeout(client.timeout(), stream.message()).await {
        Ok(Ok(Some(first))) => first,
        Ok(Ok(None)) => return Ended::CannotStream("its stream ended at once".to_owned()),
        Ok(Err(status)) => {
            return Ended::CannotStream(
                client
                    .status_error("StreamTransformChanges", &status)
                    .to_string(),
            );
        }
        Err(_) => {
            return Ended::CannotStream(format!(
                "its stream sent nothing in {} ms",
                client.timeout().as_millis()
            ));
        }
    };
    if !read_whole(visuals, client, store).await {
        return Ended::Broke;
    }
    visuals.follow_as(store, Following::Streaming, now_ns());
    take(visuals, client, store, first).await;
    let mut check = tokio::time::interval(CHECK_EVERY);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    check.tick().await;
    loop {
        tokio::select! {
            message = stream.message() => match message {
                Ok(Some(change)) => take(visuals, client, store, change).await,
                Ok(None) => return Ended::Broke,
                Err(status) => {
                    tracing::debug!(store, %status, "a world state store's stream ended");
                    return Ended::Broke;
                }
            },
            _ = check.tick() => check_store(visuals, client, store).await,
        }
    }
}

/// Applies one change, reading the thing whole when the change is not enough.
async fn take(visuals: &Visuals, client: &Client, store: &str, change: ChangeMessage) {
    if let Applied::Fetch(uuid) = visuals.apply(store, change, now_ns()) {
        match client.store_transform(store, uuid).await {
            Ok(Some(transform)) => visuals.set(store, transform, now_ns()),
            Ok(None) => {}
            Err(error) => tracing::debug!(store, %error, "could not read a changed thing"),
        }
    }
}

/// Asks a streaming store for its ids: says it is silent when it does not answer, and
/// reads it whole when they are not the ids held.
async fn check_store(visuals: &Visuals, client: &Client, store: &str) {
    let listed: Result<ListUuidsResponse, MachineError> = client
        .call(
            LIST_UUIDS,
            ListUuidsRequest {
                name: store.to_owned(),
                extra: None,
            },
        )
        .await;
    match listed {
        Ok(listed) => {
            let ids: BTreeSet<Vec<u8>> = listed.uuids.into_iter().collect();
            if ids != visuals.uuids(store) && !read_whole(visuals, client, store).await {
                return;
            }
            visuals.follow_as(store, Following::Streaming, now_ns());
        }
        Err(error) => visuals.follow_as(
            store,
            Following::Silent {
                reason: error.to_string(),
            },
            now_ns(),
        ),
    }
}

/// Asks `store` what it holds twice a second, for half a minute.
async fn poll_store(visuals: &Visuals, client: &Client, store: &str, why: String) {
    let mut ask = tokio::time::interval(POLL_EVERY);
    ask.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let until = tokio::time::Instant::now() + STREAM_AGAIN_AFTER;
    while tokio::time::Instant::now() < until {
        ask.tick().await;
        if read_whole(visuals, client, store).await {
            visuals.follow_as(store, Following::Polling { why: why.clone() }, now_ns());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::Shape;
    use prost_types::value::Kind;

    fn ball(uuid: &str, x: f64) -> common::Transform {
        common::Transform {
            reference_frame: format!("ball {uuid}"),
            pose_in_observer_frame: Some(common::PoseInFrame {
                reference_frame: "world".to_owned(),
                pose: Some(common::Pose {
                    x,
                    y: 7.0,
                    o_z: 1.0,
                    ..Default::default()
                }),
                goal_cloud: None,
            }),
            physical_object: Some(common::Geometry {
                center: None,
                label: String::new(),
                geometry_type: Some(common::geometry::GeometryType::Sphere(common::Sphere {
                    radius_mm: 50.0,
                })),
            }),
            uuid: uuid.as_bytes().to_vec(),
            metadata: None,
        }
    }

    fn capsule(uuid: &str) -> common::Transform {
        let mut t = ball(uuid, 0.0);
        if let Some(g) = &mut t.physical_object {
            g.geometry_type = Some(common::geometry::GeometryType::Capsule(common::Capsule {
                radius_mm: 100.0,
                length_mm: 1000.0,
            }));
        }
        t
    }

    fn change(kind: i32, transform: common::Transform, paths: &[&str]) -> ChangeMessage {
        ChangeMessage {
            change_type: kind,
            transform: Some(transform),
            updated_fields: (!paths.is_empty()).then(|| prost_types::FieldMask {
                paths: paths.iter().map(|p| (*p).to_owned()).collect(),
            }),
        }
    }

    fn xs(visuals: &Visuals) -> Vec<(String, f64)> {
        visuals
            .now()
            .obstacles
            .into_iter()
            .map(|o| (o.name, o.placement.x))
            .collect()
    }

    fn sets(visuals: &Visuals, after: u64) -> usize {
        visuals
            .events_after(after)
            .iter()
            .filter(|e| matches!(e.what, VisualChange::Set { .. }))
            .count()
    }

    #[test]
    fn replace_should_say_each_thing_held_once() {
        let visuals = Visuals::default();

        visuals.replace("seen", vec![ball("a", 1.0), ball("b", 2.0)], 10);

        assert_eq!(
            xs(&visuals),
            [("ball a".to_owned(), 1.0), ("ball b".to_owned(), 2.0)]
        );
        assert_eq!(sets(&visuals, 0), 2);
    }

    #[test]
    fn replace_should_say_nothing_when_nothing_changed() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        let before = visuals.revision();

        visuals.replace("seen", vec![ball("a", 1.0)], 20);

        assert_eq!(visuals.revision(), before);
    }

    #[test]
    fn replace_should_take_away_what_is_no_longer_held() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0), ball("b", 2.0)], 10);

        visuals.replace("seen", vec![ball("b", 2.0)], 20);

        assert_eq!(xs(&visuals), [("ball b".to_owned(), 2.0)]);
        let last = visuals.events_after(2);
        assert_eq!(
            last.iter().map(|e| e.what.clone()).collect::<Vec<_>>(),
            [VisualChange::Removed {
                store: "seen".to_owned(),
                uuid: "61".to_owned()
            }]
        );
    }

    #[test]
    fn replace_should_leave_other_stores_alone() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);

        visuals.replace("other", vec![], 20);

        assert_eq!(xs(&visuals), [("ball a".to_owned(), 1.0)]);
    }

    #[test]
    fn an_addition_should_show_the_thing() {
        let visuals = Visuals::default();

        let applied = visuals.apply("seen", change(ADDED, ball("a", 3.0), &[]), 10);

        assert_eq!(applied, Applied::Done);
        assert_eq!(xs(&visuals), [("ball a".to_owned(), 3.0)]);
    }

    #[test]
    fn a_removal_should_take_the_thing_away() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        let removed = common::Transform {
            uuid: b"a".to_vec(),
            ..Default::default()
        };

        visuals.apply("seen", change(REMOVED, removed, &[]), 20);

        assert!(visuals.now().obstacles.is_empty());
    }

    #[test]
    fn the_empty_first_reply_should_change_nothing() {
        let visuals = Visuals::default();

        visuals.apply("seen", ChangeMessage::default(), 10);

        assert_eq!(visuals.revision(), 0);
    }

    #[test]
    fn an_update_of_the_whole_pose_should_move_the_thing() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);

        visuals.apply(
            "seen",
            change(UPDATED, ball("a", 500.0), &["pose_in_observer_frame"]),
            20,
        );

        assert_eq!(xs(&visuals), [("ball a".to_owned(), 500.0)]);
    }

    #[test]
    fn an_update_of_one_field_should_keep_the_others_as_they_were() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        // As viam-server's fake store sends one: only what changed, by JSON name.
        let partial = common::Transform {
            uuid: b"a".to_vec(),
            pose_in_observer_frame: Some(common::PoseInFrame {
                reference_frame: String::new(),
                pose: Some(common::Pose {
                    y: 900.0,
                    ..Default::default()
                }),
                goal_cloud: None,
            }),
            ..Default::default()
        };

        visuals.apply(
            "seen",
            change(UPDATED, partial, &["poseInObserverFrame.pose.y"]),
            20,
        );

        let now = &visuals.now().obstacles[0];
        assert_eq!(
            (now.placement.x, now.placement.y, now.parent.as_str()),
            (1.0, 900.0, "world")
        );
    }

    #[test]
    fn an_update_of_a_shapes_size_should_resize_it() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![capsule("c")], 10);
        let partial = common::Transform {
            uuid: b"c".to_vec(),
            physical_object: Some(common::Geometry {
                center: None,
                label: String::new(),
                geometry_type: Some(common::geometry::GeometryType::Capsule(common::Capsule {
                    radius_mm: 150.0,
                    length_mm: 1500.0,
                })),
            }),
            ..Default::default()
        };

        visuals.apply(
            "seen",
            change(
                UPDATED,
                partial,
                &[
                    "physicalObject.geometryType.value.radiusMm",
                    "physicalObject.geometryType.value.lengthMm",
                ],
            ),
            20,
        );

        let now = &visuals.now().obstacles[0];
        assert_eq!(
            now.geometry.as_ref().map(|g| g.shape.clone()),
            Some(Shape::Capsule {
                radius: 150.0,
                length: 1500.0
            })
        );
        assert_eq!(now.placement.y, 7.0, "the place is kept");
    }

    #[test]
    fn an_update_of_one_metadata_key_should_recolour_the_thing() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        let mut partial = common::Transform {
            uuid: b"a".to_vec(),
            ..Default::default()
        };
        partial.metadata = Some(prost_types::Struct {
            fields: [(
                "opacity".to_owned(),
                prost_types::Value {
                    kind: Some(Kind::NumberValue(0.25)),
                },
            )]
            .into(),
        });

        visuals.apply("seen", change(UPDATED, partial, &["metadata.opacity"]), 20);

        assert_eq!(visuals.now().obstacles[0].opacity, Some(0.25));
    }

    #[test]
    fn an_update_with_no_mask_should_take_the_whole_transform() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);

        visuals.apply("seen", change(UPDATED, capsule("a"), &[]), 20);

        assert!(matches!(
            visuals.now().obstacles[0]
                .geometry
                .as_ref()
                .map(|g| &g.shape),
            Some(Shape::Capsule { .. })
        ));
    }

    #[test]
    fn an_update_of_a_thing_not_held_should_ask_for_it_whole() {
        let visuals = Visuals::default();

        let applied = visuals.apply(
            "seen",
            change(UPDATED, ball("z", 1.0), &["pose_in_observer_frame"]),
            10,
        );

        assert_eq!(applied, Applied::Fetch(b"z".to_vec()));
    }

    #[test]
    fn an_update_of_a_field_not_understood_should_ask_for_the_thing_whole() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);

        let applied = visuals.apply(
            "seen",
            change(UPDATED, ball("a", 2.0), &["pose_in_observer_frame.wobble"]),
            20,
        );

        assert_eq!(applied, Applied::Fetch(b"a".to_vec()));
    }

    #[test]
    fn an_update_that_changes_nothing_shown_should_say_nothing() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        let before = visuals.revision();

        visuals.apply(
            "seen",
            change(UPDATED, ball("a", 1.0), &["pose_in_observer_frame"]),
            20,
        );

        assert_eq!(visuals.revision(), before);
    }

    #[test]
    fn follow_as_should_say_only_a_change_of_state() {
        let visuals = Visuals::default();

        visuals.follow_as("seen", Following::Streaming, 10);
        visuals.follow_as("seen", Following::Streaming, 20);
        visuals.follow_as(
            "seen",
            Following::Silent {
                reason: "timed out".to_owned(),
            },
            30,
        );

        assert_eq!(visuals.revision(), 2);
        assert_eq!(
            visuals.now().stores,
            [StoreState {
                store: "seen".to_owned(),
                following: Following::Silent {
                    reason: "timed out".to_owned()
                },
                since_ns: 30
            }]
        );
    }

    #[test]
    fn a_silent_store_should_keep_what_it_last_held() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);

        visuals.follow_as(
            "seen",
            Following::Silent {
                reason: "timed out".to_owned(),
            },
            20,
        );

        assert_eq!(xs(&visuals), [("ball a".to_owned(), 1.0)]);
    }

    #[test]
    fn forget_should_take_away_a_store_and_all_it_held() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        visuals.follow_as("seen", Following::Streaming, 10);

        visuals.forget("seen", 20);

        assert_eq!(visuals.now().obstacles, []);
        assert_eq!(visuals.now().stores, []);
        assert_eq!(
            visuals.events_after(visuals.revision() - 1)[0].what,
            VisualChange::Gone {
                store: "seen".to_owned()
            }
        );
    }

    #[test]
    fn clear_should_forget_every_store() {
        let visuals = Visuals::default();
        visuals.replace("seen", vec![ball("a", 1.0)], 10);
        visuals.replace("other", vec![ball("b", 1.0)], 10);

        visuals.clear(20);

        assert_eq!(visuals.now().obstacles, []);
    }

    #[test]
    fn events_after_should_give_only_the_newer_ones_in_order() {
        let visuals = Visuals::default();
        for x in 1..=4 {
            visuals.replace("seen", vec![ball("a", f64::from(x))], i64::from(x));
        }

        let seqs: Vec<u64> = visuals.events_after(2).iter().map(|e| e.seq).collect();

        assert_eq!(seqs, [3, 4]);
    }

    #[test]
    fn the_journal_should_keep_only_the_newest_changes() {
        let visuals = Visuals::default();
        for x in 0..(MOST_VISUAL_EVENTS + 5) {
            visuals.replace("seen", vec![ball("a", x as f64)], 0);
        }

        let kept = visuals.events_after(0);

        assert_eq!(kept.len(), MOST_VISUAL_EVENTS);
        assert_eq!(kept[0].seq, 6);
    }

    #[test]
    fn a_store_state_should_send_its_time_as_text() {
        let state = StoreState {
            store: "seen".to_owned(),
            following: Following::Polling {
                why: "no stream".to_owned(),
            },
            since_ns: 1_763_000_000_123_456_789,
        };

        let json = serde_json::to_value(&state).unwrap();

        assert_eq!(
            json,
            serde_json::json!({ "store": "seen", "state": "polling", "why": "no stream", "since_ns": "1763000000123456789" })
        );
        assert_eq!(serde_json::from_value::<StoreState>(json).unwrap(), state);
    }

    #[test]
    fn snake_should_turn_json_names_into_field_names() {
        assert_eq!(
            snake("physicalObject.geometryType.value.radiusMm"),
            "physical_object.geometry_type.value.radius_mm"
        );
        assert_eq!(snake("pose_in_observer_frame"), "pose_in_observer_frame");
    }
}
