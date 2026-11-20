//! What programs have drawn, and Viam's rules for changing it.
//!
//! The rules are those of Viam's own draw service (`draw/draw_service.go` in
//! viamrobotics/visualization): adding an entity with an id already drawn replaces it;
//! an update names the fields it changes, or replaces the whole entity when it names
//! none; and a drawing sent in chunks is created by its first chunk and grown by each
//! update after it that names no fields.
//!
//! Work that takes time, decoding and ordering a cloud's points, is done before the
//! store is locked, so a renderer asking what is drawn never waits behind it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use disrupt_engine::cloud::{Cloud, Points};

use crate::entity::{self, Chunking, Entity, Read, Shape, Source};
use crate::proto::draw::v1 as draw;
use crate::proto::viam::common::v1 as common;
use crate::{Listening, MOST_ENTITIES, MOST_POINTS_KEPT, Refusal};

/// What programs have drawn, shared between the listener that takes their calls and the
/// data link that shows them.
#[derive(Debug, Default)]
pub struct Drawings {
    inner: Mutex<Inner>,
    listening: Mutex<Listening>,
    watcher: Mutex<Option<Watcher>>,
}

/// One change to what is drawn, told to whoever watches ([`Drawings::watch`]) as it
/// is made, such as the recorder.
#[derive(Debug, Clone)]
pub struct Change {
    /// The store's revision after it, which goes up by one with every change.
    pub revision: u64,
    /// When it was made, nanoseconds since 1970.
    pub t_ns: i64,
    /// What changed.
    pub what: Changed,
}

/// What a [`Change`] did.
#[derive(Debug, Clone)]
pub enum Changed {
    /// An entity drawn, or changed: as it is now, with its points when it has any.
    /// The points are the very ones kept, so a pose changed alone carries the same
    /// cloud as before.
    Drawn {
        /// The entity, as [`Drawings::since`] gives it. Boxed, as it is many times the
        /// size of the other changes.
        entity: Box<Entity>,
        /// Its points, ready to thin.
        cloud: Option<Arc<Cloud>>,
    },
    /// Entities a program took away, by id.
    Removed {
        /// Their ids, 32 hexadecimal digits each.
        uuids: Vec<String>,
    },
    /// The operator took everything away at once.
    Cleared,
}

/// A thing drawn, with its points when it has any.
pub type WithPoints = (Entity, Option<Arc<Cloud>>);

/// Told each change, under the store's lock, so changes arrive in the order made.
struct Watcher(Arc<dyn Fn(Change) + Send + Sync>);

impl std::fmt::Debug for Watcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Watcher")
    }
}

#[derive(Debug, Default)]
struct Inner {
    /// Goes up by one with every change.
    revision: u64,
    /// Goes up by one with every entity added, so they are listed in the order drawn.
    added: u64,
    entities: HashMap<[u8; 16], Stored>,
    /// Points held by every entity together.
    points: usize,
}

#[derive(Debug, Clone)]
struct Stored {
    added: u64,
    source: Source,
    entity: Entity,
    cloud: Option<Arc<Cloud>>,
    chunking: Option<Chunking>,
}

impl Stored {
    fn points(&self) -> usize {
        self.cloud.as_ref().map_or(0, |c| c.len())
    }
}

/// What is drawn, as of one revision.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The revision it is of.
    pub revision: u64,
    /// Everything drawn, in the order first drawn.
    pub entities: Vec<Entity>,
}

/// An entity read and made ready to store, outside the lock.
#[derive(Debug)]
pub(crate) struct Ready {
    uuid: [u8; 16],
    read: Read,
    cloud: Option<Arc<Cloud>>,
}

/// Reads one entity of an `AddEntity` call. CPU work: run it on a blocking thread.
pub(crate) fn ready(entity: Option<draw::add_entity_request::Entity>) -> Result<Ready, Refusal> {
    use draw::add_entity_request::Entity as Given;
    let mut source = match entity {
        Some(Given::Transform(t)) => Source::Transform(t),
        Some(Given::Drawing(d)) => Source::Drawing(d),
        None => return Err(Refusal::invalid("entity is required")),
    };
    // An id that is not one is replaced, as Viam's service replaces it.
    let uuid = uuid_of(source.uuid()).unwrap_or_else(|_| new_uuid());
    source.set_uuid(uuid);
    let read = entity::read(source)?;
    let cloud = cloud_of(read.points.clone())?;
    Ok(Ready { uuid, read, cloud })
}

fn cloud_of(points: Option<Points>) -> Result<Option<Arc<Cloud>>, Refusal> {
    points
        .map(|p| {
            Cloud::new(p)
                .map(Arc::new)
                .map_err(|e| Refusal::invalid(e.to_string()))
        })
        .transpose()
}

/// A random version 4 id, for an entity sent with none.
fn new_uuid() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    // Without a random source, ids still differ by time.
    if getrandom::fill(&mut bytes).is_err() {
        bytes.copy_from_slice(&now_ns().to_le_bytes().repeat(2)[..16]);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

pub(crate) fn uuid_of(raw: &[u8]) -> Result<[u8; 16], Refusal> {
    raw.try_into().map_err(|_| {
        Refusal::invalid(format!(
            "invalid uuid: {} bytes where 16 were expected",
            raw.len()
        ))
    })
}

/// An id as Viam's service writes one in its messages: 8-4-4-4-12 hexadecimal digits.
fn dashed(uuid: &[u8; 16]) -> String {
    let hex = hex(uuid);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn not_found(uuid: &[u8; 16]) -> Refusal {
    Refusal::not_found(format!("entity {} not found", dashed(uuid)))
}

impl Drawings {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Nothing is left half changed under the lock, so a panic elsewhere spoils nothing.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tells `watcher` every change made from now on, in the order made, while the
    /// store is locked: it must be quick, such as sending on a channel. Replaces any
    /// watcher set before.
    pub fn watch(&self, watcher: impl Fn(Change) + Send + Sync + 'static) {
        *self.watcher.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Watcher(Arc::new(watcher)));
    }

    /// Tells the watcher, if any, of a change just made at `revision`. Called with the
    /// store locked, so no later change can be told first.
    fn tell(&self, revision: u64, what: Changed) {
        let watcher = self
            .watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|w| Arc::clone(&w.0));
        if let Some(watcher) = watcher {
            watcher(Change {
                revision,
                t_ns: now_ns(),
                what,
            });
        }
    }

    /// Everything drawn, in the order first drawn, each with its points, and the
    /// revision it is of: what a recording starts from.
    pub fn drawn(&self) -> (u64, Vec<WithPoints>) {
        let inner = self.lock();
        let mut stored: Vec<&Stored> = inner.entities.values().collect();
        stored.sort_by_key(|s| s.added);
        (
            inner.revision,
            stored
                .into_iter()
                .map(|s| (s.entity.clone(), s.cloud.clone()))
                .collect(),
        )
    }

    /// Whether programs can draw here, and where.
    pub fn listening(&self) -> Listening {
        self.listening
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn set_listening(&self, listening: Listening) {
        *self
            .listening
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = listening;
    }

    /// The revision of what is drawn now, which goes up with every change.
    pub fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// How many entities are drawn.
    pub fn count(&self) -> usize {
        self.lock().entities.len()
    }

    /// Everything drawn, unless it is still as it was at revision `since`.
    pub fn since(&self, since: Option<u64>) -> Option<Snapshot> {
        let inner = self.lock();
        if since == Some(inner.revision) {
            return None;
        }
        let mut stored: Vec<&Stored> = inner.entities.values().collect();
        stored.sort_by_key(|s| s.added);
        Some(Snapshot {
            revision: inner.revision,
            entities: stored.into_iter().map(|s| s.entity.clone()).collect(),
        })
    }

    /// The points of the entity `uuid` (32 hexadecimal digits) and when they were
    /// drawn, ready to thin, or `None` when it has none.
    pub fn cloud(&self, uuid: &str) -> Option<(i64, Arc<Cloud>)> {
        let inner = self.lock();
        let stored = inner.entities.values().find(|s| s.entity.uuid == uuid)?;
        let t_ns = stored.entity.t_ns.parse().unwrap_or(0);
        stored.cloud.as_ref().map(|c| (t_ns, Arc::clone(c)))
    }

    /// Takes away everything drawn, as the operator asks; says how many there were.
    pub fn clear(&self) -> usize {
        self.take_away(|_| true, true)
    }

    /// Stores what `ready` made, replacing an entity with the same id.
    pub(crate) fn add(&self, ready: Vec<Ready>) -> Result<Vec<[u8; 16]>, Refusal> {
        let mut inner = self.lock();
        // The whole batch fits or none of it is stored, as Viam's service does.
        let mut points = inner.points;
        let mut count = inner.entities.len();
        for r in &ready {
            match inner.entities.get(&r.uuid) {
                Some(old) => points = points.saturating_sub(old.points()),
                None => count += 1,
            }
            points += r.cloud.as_ref().map_or(0, |c| c.len());
        }
        if count > MOST_ENTITIES {
            return Err(Refusal::exhausted(format!(
                "the Scene holds at most {MOST_ENTITIES} drawn things; remove some first"
            )));
        }
        if points > MOST_POINTS_KEPT {
            return Err(Refusal::exhausted(format!(
                "the Scene holds at most {MOST_POINTS_KEPT} drawn points, and this would make {points}; remove some first"
            )));
        }
        let mut ids = Vec::with_capacity(ready.len());
        for r in ready {
            let Ready { uuid, read, cloud } = r;
            let added = match inner.entities.get(&uuid) {
                Some(old) => old.added,
                None => {
                    inner.added += 1;
                    inner.added
                }
            };
            inner.store(
                uuid,
                Stored {
                    added,
                    source: read.source,
                    entity: read.entity,
                    cloud,
                    chunking: read.chunking,
                },
            );
            self.tell_drawn(&inner, &uuid);
            ids.push(uuid);
        }
        Ok(ids)
    }

    /// Changes the entity `uuid` as an `UpdateEntity` call asks. CPU work: run it on a
    /// blocking thread.
    pub(crate) fn update(&self, request: draw::UpdateEntityRequest) -> Result<(), Refusal> {
        use draw::update_entity_request::Entity as Given;
        if request.uuid.is_empty() {
            return Err(Refusal::invalid("uuid is required"));
        }
        let uuid = uuid_of(&request.uuid)?;
        let incoming = match request.entity {
            Some(Given::Transform(t)) => Source::Transform(t),
            Some(Given::Drawing(d)) => Source::Drawing(d),
            None => return Err(Refusal::invalid("entity is required")),
        };
        let paths = request.updated_fields.map(|m| m.paths).unwrap_or_default();
        let before = self
            .lock()
            .entities
            .get(&uuid)
            .cloned()
            .ok_or_else(|| not_found(&uuid))?;
        if before.source.is_drawing() != incoming.is_drawing() {
            return Err(Refusal::invalid(if before.source.is_drawing() {
                "entity type mismatch: existing entity is a drawing, not a transform"
            } else {
                "entity type mismatch: existing entity is a transform, not a drawing"
            }));
        }
        let after = if before.chunking.is_some() && paths.is_empty() {
            grown(&before, incoming)?
        } else {
            changed(&before, incoming, &paths)?
        };
        let mut inner = self.lock();
        // Another call changed or took it meanwhile: this change was made to what it was.
        if inner.entities.get(&uuid).map(|s| s.entity.revision) != Some(before.entity.revision) {
            return Err(Refusal::aborted(format!(
                "entity {} changed while this update was made; send it again",
                dashed(&uuid)
            )));
        }
        let points = inner.points.saturating_sub(before.points()) + after.points();
        if points > MOST_POINTS_KEPT {
            return Err(Refusal::exhausted(format!(
                "the Scene holds at most {MOST_POINTS_KEPT} drawn points, and this would make {points}; remove some first"
            )));
        }
        inner.store(uuid, after);
        self.tell_drawn(&inner, &uuid);
        Ok(())
    }

    /// Tells the watcher that the entity `uuid` was just stored.
    fn tell_drawn(&self, inner: &Inner, uuid: &[u8; 16]) {
        if let Some(stored) = inner.entities.get(uuid) {
            self.tell(
                inner.revision,
                Changed::Drawn {
                    entity: Box::new(stored.entity.clone()),
                    cloud: stored.cloud.clone(),
                },
            );
        }
    }

    /// Takes the entity `uuid` away.
    pub(crate) fn remove(&self, uuid: &[u8]) -> Result<(), Refusal> {
        if uuid.is_empty() {
            return Err(Refusal::invalid("uuid is required"));
        }
        let uuid = uuid_of(uuid)?;
        let mut inner = self.lock();
        let gone = inner
            .entities
            .remove(&uuid)
            .ok_or_else(|| not_found(&uuid))?;
        inner.points = inner.points.saturating_sub(gone.points());
        inner.revision += 1;
        self.tell(
            inner.revision,
            Changed::Removed {
                uuids: vec![hex(&uuid)],
            },
        );
        Ok(())
    }

    /// Takes away the entities `which` picks, as a program asks; says how many.
    pub(crate) fn remove_where(&self, which: impl Fn(&Source) -> bool) -> usize {
        self.take_away(which, false)
    }

    /// Takes away the entities `which` picks; says how many. `cleared` says the
    /// operator took everything away, rather than a program some of it.
    fn take_away(&self, which: impl Fn(&Source) -> bool, cleared: bool) -> usize {
        let mut inner = self.lock();
        let mut uuids = Vec::new();
        inner.entities.retain(|uuid, s| {
            let goes = which(&s.source);
            if goes {
                uuids.push(hex(uuid));
            }
            !goes
        });
        inner.points = inner.entities.values().map(Stored::points).sum();
        let removed = uuids.len();
        if removed > 0 {
            inner.revision += 1;
            uuids.sort();
            self.tell(
                inner.revision,
                if cleared {
                    Changed::Cleared
                } else {
                    Changed::Removed { uuids }
                },
            );
        }
        removed
    }

    /// Whether the entity `uuid` is drawn.
    pub(crate) fn has(&self, uuid: &[u8]) -> Result<bool, Refusal> {
        let uuid = uuid_of(uuid)?;
        Ok(self.lock().entities.contains_key(&uuid))
    }
}

impl Inner {
    fn store(&mut self, uuid: [u8; 16], mut stored: Stored) {
        self.revision += 1;
        stored.entity.uuid = hex(&uuid);
        stored.entity.revision = self.revision;
        stored.entity.t_ns = now_ns().to_string();
        let old = self.entities.insert(uuid, stored);
        self.points = self
            .points
            .saturating_sub(old.as_ref().map_or(0, Stored::points))
            + self.entities.get(&uuid).map_or(0, Stored::points);
    }
}

/// `before`, a drawing sent in chunks, with the next chunk's points added.
fn grown(before: &Stored, incoming: Source) -> Result<Stored, Refusal> {
    let Source::Drawing(drawing) = incoming else {
        return Err(Refusal::invalid("a chunk must be a drawing"));
    };
    let name = before.entity.name.clone();
    let Some(draw::shape::GeometryType::Points(chunk)) = drawing
        .physical_object
        .as_ref()
        .and_then(|s| s.geometry_type.as_ref())
    else {
        return Err(Refusal::unimplemented(format!(
            "{name} arrives in chunks, which the Scene takes only for points"
        )));
    };
    let positions = entity::floats(&chunk.positions, &name, 3)?;
    let mut colours = drawing
        .metadata
        .as_ref()
        .and_then(|m| m.colors.as_ref())
        .map(|c| c.to_vec())
        .unwrap_or_default();
    colours.truncate(colours.len() / 3 * 3);
    let new = entity::colour_points(entity::points_in_metres(&positions), &mut colours);
    let mut all = before
        .cloud
        .as_ref()
        .map(|c| c.points().clone())
        .unwrap_or_default();
    let had = all.positions.len();
    let added = new.positions.len();
    all.positions.extend(new.positions);
    all.colours = match (all.colours.take(), new.colours) {
        (None, None) => None,
        // Points given no colour of their own where the others have one take the
        // entity's, or a quiet grey.
        (old, new) => {
            let fill = before
                .entity
                .colours
                .get(..3)
                .map_or([161, 161, 170], |c| [c[0], c[1], c[2]]);
            let mut colours = old.unwrap_or_else(|| vec![fill; had]);
            colours.extend(new.unwrap_or_else(|| vec![fill; added]));
            Some(colours)
        }
    };
    let mut after = before.clone();
    let count = all.positions.len();
    after.cloud = cloud_of(Some(all))?;
    if let Shape::Points {
        count: shown,
        total,
        ..
    } = &mut after.entity.shape
    {
        *shown = after.cloud.as_ref().map_or(count, |c| c.len());
        *total = (*total).max(*shown);
    }
    Ok(after)
}

/// The paths of an update this service understands, for a transform and a drawing.
const TRANSFORM_PATHS: &[&str] = &[
    "reference_frame",
    "pose_in_observer_frame",
    "pose_in_observer_frame.pose",
    "pose_in_observer_frame.reference_frame",
    "physical_object",
    "uuid",
    "metadata",
];
const DRAWING_PATHS: &[&str] = &[
    "reference_frame",
    "pose_in_observer_frame",
    "pose_in_observer_frame.pose",
    "pose_in_observer_frame.reference_frame",
    "physical_object",
    "uuid",
    "metadata",
    "metadata.colors",
    "metadata.opacities",
    "metadata.invisible",
    "metadata.show_axes_helper",
];

/// `before` with the fields `paths` names taken from `incoming`, or all of them when
/// it names none.
fn changed(before: &Stored, incoming: Source, paths: &[String]) -> Result<Stored, Refusal> {
    let known = if incoming.is_drawing() {
        DRAWING_PATHS
    } else {
        TRANSFORM_PATHS
    };
    if let Some(path) = paths.iter().find(|p| !known.contains(&p.as_str())) {
        return Err(Refusal::invalid(format!(
            "invalid field path {path:?}: this Scene updates {}",
            known.join(", ")
        )));
    }
    let selects = |path: &str| paths.is_empty() || paths.iter().any(|p| p == path);
    if paths.iter().any(|p| p == "reference_frame") && incoming.name() != before.source.name() {
        return Err(Refusal::invalid(
            "reference_frame cannot change: remove the entity and add a new one",
        ));
    }
    let new_shape = selects("physical_object");
    let mut merged = before.source.clone();
    match (&mut merged, incoming) {
        (Source::Transform(old), Source::Transform(new)) => {
            merge_pose(
                &mut old.pose_in_observer_frame,
                new.pose_in_observer_frame,
                &selects,
            );
            if new_shape {
                old.physical_object = new.physical_object;
            }
            if selects("metadata") {
                old.metadata = new.metadata;
            }
        }
        (Source::Drawing(old), Source::Drawing(new)) => {
            merge_pose(
                &mut old.pose_in_observer_frame,
                new.pose_in_observer_frame,
                &selects,
            );
            if new_shape {
                old.physical_object = new.physical_object;
            }
            merge_metadata(&mut old.metadata, new.metadata, paths);
        }
        _ => return Err(Refusal::invalid("entity type mismatch")),
    }
    let uuid = uuid_of(before.source.uuid())?;
    merged.set_uuid(uuid);
    if !new_shape && before.cloud.is_some() && entity::given_colours(&merged)? > 1 {
        return Err(Refusal::invalid(format!(
            "the colours of each of {}'s points cannot change on their own: draw it again",
            before.entity.name
        )));
    }
    let read = entity::read(merged)?;
    let mut after = before.clone();
    after.source = read.source;
    if new_shape {
        after.cloud = cloud_of(read.points)?;
        after.chunking = read.chunking;
        after.entity = read.entity;
    } else {
        // The shape is as it was: only where it is and how it looks changed.
        let shape = before.entity.shape.clone();
        after.entity = Entity {
            shape,
            ..read.entity
        };
    }
    Ok(after)
}

fn merge_pose(
    old: &mut Option<common::PoseInFrame>,
    new: Option<common::PoseInFrame>,
    selects: &impl Fn(&str) -> bool,
) {
    if selects("pose_in_observer_frame") {
        *old = new;
        return;
    }
    let new = new.unwrap_or_default();
    let old = old.get_or_insert_with(Default::default);
    if selects("pose_in_observer_frame.pose") {
        old.pose = new.pose;
    }
    if selects("pose_in_observer_frame.reference_frame") {
        old.reference_frame = new.reference_frame;
    }
}

fn merge_metadata(old: &mut Option<draw::Metadata>, new: Option<draw::Metadata>, paths: &[String]) {
    if paths.is_empty() || paths.iter().any(|p| p == "metadata") {
        *old = new;
        return;
    }
    let new = new.unwrap_or_default();
    let old = old.get_or_insert_with(Default::default);
    for path in paths {
        match path.as_str() {
            "metadata.colors" => old.colors = new.colors.clone(),
            "metadata.opacities" => old.opacities = new.opacities.clone(),
            "metadata.invisible" => old.invisible = new.invisible,
            "metadata.show_axes_helper" => old.show_axes_helper = new.show_axes_helper,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Code;

    fn floats(values: &[f32]) -> bytes::Bytes {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn sphere(name: &str, uuid: Option<[u8; 16]>) -> draw::add_entity_request::Entity {
        draw::add_entity_request::Entity::Transform(common::Transform {
            reference_frame: name.to_owned(),
            pose_in_observer_frame: Some(common::PoseInFrame {
                reference_frame: "world".to_owned(),
                pose: Some(common::Pose {
                    o_z: 1.0,
                    ..Default::default()
                }),
                goal_cloud: None,
            }),
            physical_object: Some(common::Geometry {
                center: None,
                label: name.to_owned(),
                geometry_type: Some(common::geometry::GeometryType::Sphere(common::Sphere {
                    radius_mm: 30.0,
                })),
            }),
            uuid: uuid
                .map(|u| bytes::Bytes::copy_from_slice(&u))
                .unwrap_or_default(),
            metadata: None,
        })
    }

    fn points(name: &str, uuid: [u8; 16], count: usize, chunks: Option<u32>) -> draw::Drawing {
        draw::Drawing {
            reference_frame: name.to_owned(),
            pose_in_observer_frame: None,
            physical_object: Some(draw::Shape {
                center: None,
                label: name.to_owned(),
                geometry_type: Some(draw::shape::GeometryType::Points(draw::Points {
                    positions: floats(&(0..count * 3).map(|i| i as f32).collect::<Vec<_>>()),
                    point_size: None,
                })),
            }),
            uuid: bytes::Bytes::copy_from_slice(&uuid),
            metadata: Some(draw::Metadata {
                chunks: chunks.map(|total| draw::Chunks {
                    chunk_size: count as u32,
                    total,
                    stride: 12,
                }),
                ..Default::default()
            }),
        }
    }

    fn add(drawings: &Drawings, entity: draw::add_entity_request::Entity) -> [u8; 16] {
        let ids = drawings
            .add(vec![ready(Some(entity)).expect("reads")])
            .expect("stored");
        ids[0]
    }

    fn entity(drawings: &Drawings) -> Entity {
        drawings.since(None).expect("drawn").entities.remove(0)
    }

    const ID: [u8; 16] = [7; 16];

    #[test]
    fn add_should_replace_an_entity_drawn_again_with_the_same_id() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some(ID)));

        add(&drawings, sphere("ball", Some(ID)));

        assert_eq!(drawings.count(), 1);
    }

    #[test]
    fn add_should_make_an_id_for_an_entity_sent_with_none() {
        let drawings = Drawings::default();

        let id = add(&drawings, sphere("ball", None));

        assert_eq!((id[6] >> 4, id[8] >> 6), (4, 2));
    }

    #[test]
    fn add_should_go_up_a_revision_each_time() {
        let drawings = Drawings::default();
        let before = drawings.revision();

        add(&drawings, sphere("ball", None));

        assert_eq!(drawings.revision(), before + 1);
    }

    #[test]
    fn since_should_say_nothing_when_nothing_changed() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", None));

        assert_eq!(drawings.since(Some(drawings.revision())), None);
    }

    #[test]
    fn since_should_list_entities_in_the_order_first_drawn() {
        let drawings = Drawings::default();
        add(&drawings, sphere("b", Some([2; 16])));
        add(&drawings, sphere("a", Some([1; 16])));
        add(&drawings, sphere("b", Some([2; 16])));

        let names: Vec<String> = drawings
            .since(None)
            .expect("drawn")
            .entities
            .into_iter()
            .map(|e| e.name)
            .collect();

        assert_eq!(names, ["b", "a"]);
    }

    #[test]
    fn add_should_refuse_a_batch_that_would_hold_too_many_points_and_store_none_of_it() {
        let drawings = Drawings::default();
        let big = draw::add_entity_request::Entity::Drawing(points("big", [1; 16], 10, None));
        let mut batch = vec![ready(Some(sphere("ball", Some(ID)))).expect("reads")];
        let mut huge = ready(Some(big)).expect("reads");
        // As if it held more than the store may.
        huge.cloud = cloud_of(Some(Points {
            positions: vec![[0.0; 3]; MOST_POINTS_KEPT + 1],
            colours: None,
        }))
        .expect("a cloud");
        batch.push(huge);

        let refusal = drawings.add(batch).expect_err("too many points");

        assert_eq!(
            (refusal.code, drawings.count()),
            (Code::ResourceExhausted, 0)
        );
    }

    #[test]
    fn add_should_refuse_more_entities_than_the_scene_holds() {
        let drawings = Drawings::default();
        let batch: Vec<Ready> = (0..=MOST_ENTITIES)
            .map(|_| ready(Some(sphere("ball", None))).expect("reads"))
            .collect();

        let refusal = drawings.add(batch).expect_err("too many");

        assert_eq!(refusal.code, Code::ResourceExhausted);
    }

    #[test]
    fn remove_should_say_an_unknown_entity_was_not_found_as_viam_does() {
        let drawings = Drawings::default();

        let refusal = drawings.remove(&ID).expect_err("nothing drawn");

        assert_eq!(
            (refusal.code, refusal.message.as_str()),
            (
                Code::NotFound,
                "entity 07070707-0707-0707-0707-070707070707 not found"
            )
        );
    }

    #[test]
    fn remove_should_refuse_an_id_that_is_not_sixteen_bytes() {
        let refusal = Drawings::default().remove(&[1, 2]).expect_err("short");

        assert_eq!(refusal.code, Code::InvalidArgument);
    }

    #[test]
    fn clear_should_take_everything_away_and_say_how_much() {
        let drawings = Drawings::default();
        add(&drawings, sphere("a", None));
        add(&drawings, sphere("b", None));

        assert_eq!((drawings.clear(), drawings.count()), (2, 0));
    }

    #[test]
    fn remove_where_should_take_only_drawings_when_asked() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", None));
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("dots", [3; 16], 2, None)),
        );

        let removed = drawings.remove_where(Source::is_drawing);

        assert_eq!((removed, entity(&drawings).name.as_str()), (1, "ball"));
    }

    #[test]
    fn update_should_move_an_entity_when_only_its_pose_is_named() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some(ID)));
        let draw::add_entity_request::Entity::Transform(mut moved) = sphere("ball", Some(ID))
        else {
            unreachable!()
        };
        moved.pose_in_observer_frame = Some(common::PoseInFrame {
            reference_frame: "elsewhere".to_owned(),
            pose: Some(common::Pose {
                z: 500.0,
                o_z: 1.0,
                ..Default::default()
            }),
            goal_cloud: None,
        });
        // Not named, so not taken.
        moved.physical_object = None;

        drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Transform(moved)),
                updated_fields: Some(prost_types::FieldMask {
                    paths: vec!["pose_in_observer_frame.pose".to_owned()],
                }),
            })
            .expect("updated");

        let e = entity(&drawings);
        assert_eq!(
            (e.pose.z, e.parent.as_str(), e.shape),
            (500.0, "world", Shape::Sphere { radius: 30.0 })
        );
    }

    #[test]
    fn update_should_refuse_a_path_it_does_not_know() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some(ID)));
        let draw::add_entity_request::Entity::Transform(t) = sphere("ball", Some(ID)) else {
            unreachable!()
        };

        let refusal = drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Transform(t)),
                updated_fields: Some(prost_types::FieldMask {
                    paths: vec!["physical_object.sphere".to_owned()],
                }),
            })
            .expect_err("unknown path");

        assert_eq!(refusal.code, Code::InvalidArgument);
    }

    #[test]
    fn update_should_say_an_unknown_entity_was_not_found() {
        let draw::add_entity_request::Entity::Transform(t) = sphere("ball", Some(ID)) else {
            unreachable!()
        };

        let refusal = Drawings::default()
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Transform(t)),
                updated_fields: None,
            })
            .expect_err("nothing drawn");

        assert_eq!(refusal.code, Code::NotFound);
    }

    #[test]
    fn update_should_refuse_a_drawing_for_a_transform() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some(ID)));

        let refusal = drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Drawing(points(
                    "ball", ID, 1, None,
                ))),
                updated_fields: None,
            })
            .expect_err("mismatch");

        assert_eq!(
            refusal.message,
            "entity type mismatch: existing entity is a transform, not a drawing"
        );
    }

    #[test]
    fn update_should_grow_a_drawing_sent_in_chunks() {
        let drawings = Drawings::default();
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("cloud", ID, 2, Some(5))),
        );

        drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Drawing(points(
                    "cloud", ID, 3, None,
                ))),
                updated_fields: None,
            })
            .expect("grown");

        let e = entity(&drawings);
        assert_eq!(
            e.shape,
            Shape::Points {
                count: 5,
                total: 5,
                size: Some(10.0)
            }
        );
        let (_, cloud) = drawings.cloud(&e.uuid).expect("has points");
        assert_eq!(cloud.len(), 5);
    }

    #[test]
    fn update_should_replace_a_whole_entity_when_no_fields_are_named() {
        let drawings = Drawings::default();
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("dots", ID, 4, None)),
        );

        drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Drawing(points(
                    "dots", ID, 1, None,
                ))),
                updated_fields: None,
            })
            .expect("replaced");

        let (_, cloud) = drawings.cloud(&hex(&ID)).expect("has points");
        assert_eq!(cloud.len(), 1);
    }

    #[test]
    fn cloud_should_be_none_for_an_entity_without_points() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some(ID)));

        assert!(drawings.cloud(&hex(&ID)).is_none());
    }

    /// What a watcher heard, as `(revision, kind)`.
    fn heard(drawings: &Drawings) -> Arc<Mutex<Vec<Change>>> {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&heard);
        drawings.watch(move |change| into.lock().expect("not poisoned").push(change));
        heard
    }

    fn kinds(heard: &Mutex<Vec<Change>>) -> Vec<(u64, String)> {
        heard
            .lock()
            .expect("not poisoned")
            .iter()
            .map(|c| {
                let kind = match &c.what {
                    Changed::Drawn { entity, .. } => format!("drawn {}", entity.name),
                    Changed::Removed { uuids } => format!("removed {}", uuids.len()),
                    Changed::Cleared => "cleared".to_owned(),
                };
                (c.revision, kind)
            })
            .collect()
    }

    #[test]
    fn watch_should_hear_each_change_in_the_order_made() {
        let drawings = Drawings::default();
        let heard = heard(&drawings);
        add(&drawings, sphere("a", Some([1; 16])));
        add(&drawings, sphere("b", Some([2; 16])));
        drawings.remove(&[1; 16]).expect("removed");

        drawings.clear();

        assert_eq!(
            kinds(&heard),
            [
                (1, "drawn a".to_owned()),
                (2, "drawn b".to_owned()),
                (3, "removed 1".to_owned()),
                (4, "cleared".to_owned()),
            ]
        );
    }

    #[test]
    fn watch_should_hear_a_program_take_some_away_as_removed() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some([1; 16])));
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("dots", [3; 16], 2, None)),
        );
        let heard = heard(&drawings);

        drawings.remove_where(Source::is_drawing);

        let changes = heard.lock().expect("not poisoned");
        assert!(
            matches!(&changes[..], [Change { what: Changed::Removed { uuids }, .. }] if uuids == &[hex(&[3; 16])])
        );
    }

    #[test]
    fn watch_should_hear_nothing_when_nothing_was_there_to_clear() {
        let drawings = Drawings::default();
        let heard = heard(&drawings);

        drawings.clear();

        assert!(kinds(&heard).is_empty());
    }

    #[test]
    fn watch_should_hear_the_points_kept_with_a_drawing() {
        let drawings = Drawings::default();
        let heard = heard(&drawings);

        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("dots", ID, 4, None)),
        );

        let changes = heard.lock().expect("not poisoned");
        let Changed::Drawn { cloud, .. } = &changes[0].what else {
            panic!("a drawing was expected");
        };
        assert_eq!(cloud.as_ref().map(|c| c.len()), Some(4));
    }

    #[test]
    fn watch_should_hear_an_update_with_the_entity_as_it_now_is() {
        let drawings = Drawings::default();
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("cloud", ID, 2, Some(5))),
        );
        let heard = heard(&drawings);

        drawings
            .update(draw::UpdateEntityRequest {
                uuid: bytes::Bytes::copy_from_slice(&ID),
                entity: Some(draw::update_entity_request::Entity::Drawing(points(
                    "cloud", ID, 3, None,
                ))),
                updated_fields: None,
            })
            .expect("grown");

        let changes = heard.lock().expect("not poisoned");
        let Changed::Drawn { entity, cloud } = &changes[0].what else {
            panic!("a drawing was expected");
        };
        assert_eq!(
            (entity.revision, cloud.as_ref().map(|c| c.len())),
            (changes[0].revision, Some(5))
        );
    }

    #[test]
    fn drawn_should_give_everything_with_its_points_and_the_revision() {
        let drawings = Drawings::default();
        add(&drawings, sphere("ball", Some([1; 16])));
        add(
            &drawings,
            draw::add_entity_request::Entity::Drawing(points("dots", [3; 16], 2, None)),
        );

        let (revision, all) = drawings.drawn();

        let summary: Vec<(&str, Option<usize>)> = all
            .iter()
            .map(|(e, c)| (e.name.as_str(), c.as_ref().map(|c| c.len())))
            .collect();
        assert_eq!(
            (revision, summary),
            (2, vec![("ball", None), ("dots", Some(2))])
        );
    }

    #[test]
    fn dashed_should_write_an_id_as_viam_does() {
        let id = [
            0x92, 0x4c, 0x8f, 0xf5, 0xa9, 0xe2, 0x51, 0x8e, 0xa5, 0x3d, 0x1d, 0xbf, 0x13, 0x72,
            0x2c, 0x4d,
        ];

        assert_eq!(dashed(&id), "924c8ff5-a9e2-518e-a53d-1dbf13722c4d");
    }
}
