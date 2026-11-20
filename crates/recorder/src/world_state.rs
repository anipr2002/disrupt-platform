//! What the machine's world state stores held, in a recording: each change as it
//! arrived, so playing back shows what modules published at any moment.
//!
//! | Topic | Schema | One message is |
//! |---|---|---|
//! | `/world_state/<store>` | `foxglove.SceneUpdate` | things the store added or changed, each an entity whose id is the thing's id and whose frame is the one the store placed it in, drawn as boxes, spheres and cylinders in metres with its name beside it, so Foxglove's 3D panel shows it; or things it took away, by id. The thing as the Scene shows it (`disrupt_machine::Obstacle`) is the entity's metadata `disrupt.obstacle`, in JSON, which is what is read back, every number to within its last bit |
//! | `/world_state/stores` | `disrupt.WorldStateStore` | how a store was followed from then (`disrupt_machine::StoreState`: streaming, polling, silent or failed, with the reason), or that it was taken off the machine |
//!
//! A file starts with everything every store held then, each store's as one update
//! that first deletes everything on its topic, so it plays back on its own. The
//! machine connection numbers each change; a recorder that fell so far behind that
//! changes were let go of before it read them writes everything held again the same
//! way, so what plays back is right again from there. A capsule is drawn in Foxglove
//! as a cylinder and two spheres; a mesh or a cloud of points is named and not drawn,
//! as in the Scene.
//!
//! Recordings made before the stores were kept have neither topic, and play back with
//! nothing reported.

use std::collections::{BTreeMap, HashMap};

use disrupt_machine::{
    Obstacle, Placement, Shape, StoreState, VisualChange, VisualEvent, VisualsNow,
};
use serde::{Deserialize, Serialize};

use crate::format::{Kind, log_time};
use crate::writer::FileWriter;
use crate::{Machine, RecordError};

/// The topics things are written under, one per store.
pub(crate) const STORE_TOPICS: &str = "/world_state/";
/// The topic how each store was followed is written under.
pub(crate) const STORES: &str = "/world_state/stores";

/// The metadata key an entity carries the thing in, exactly.
const OBSTACLE_KEY: &str = "disrupt.obstacle";

pub(crate) const SCENE_UPDATE: Kind = Kind {
    name: "foxglove.SceneUpdate",
    schema: r##"{"type":"object","$defs":{"time":{"type":"object","properties":{"sec":{"type":"integer","minimum":0},"nsec":{"type":"integer","minimum":0,"maximum":999999999}}},"vector":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"}}},"pose":{"type":"object","properties":{"position":{"$ref":"#/$defs/vector"},"orientation":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"},"w":{"type":"number"}}}}},"color":{"type":"object","properties":{"r":{"type":"number"},"g":{"type":"number"},"b":{"type":"number"},"a":{"type":"number"}}}},"properties":{"deletions":{"type":"array","items":{"type":"object","properties":{"timestamp":{"$ref":"#/$defs/time"},"type":{"type":"integer","description":"0 MATCHING_ID, 1 ALL"},"id":{"type":"string"}}}},"entities":{"type":"array","items":{"type":"object","properties":{"timestamp":{"$ref":"#/$defs/time"},"frame_id":{"type":"string"},"id":{"type":"string"},"lifetime":{"$ref":"#/$defs/time"},"frame_locked":{"type":"boolean"},"metadata":{"type":"array","items":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"string"}}}},"arrows":{"type":"array"},"cubes":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"size":{"$ref":"#/$defs/vector"},"color":{"$ref":"#/$defs/color"}}}},"spheres":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"size":{"$ref":"#/$defs/vector"},"color":{"$ref":"#/$defs/color"}}}},"cylinders":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"size":{"$ref":"#/$defs/vector"},"bottom_scale":{"type":"number"},"top_scale":{"type":"number"},"color":{"$ref":"#/$defs/color"}}}},"lines":{"type":"array"},"triangles":{"type":"array"},"texts":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"billboard":{"type":"boolean"},"font_size":{"type":"number"},"scale_invariant":{"type":"boolean"},"color":{"$ref":"#/$defs/color"},"text":{"type":"string"}}}},"models":{"type":"array"}}}}}}"##,
};

pub(crate) const WORLD_STATE_STORE: Kind = Kind {
    name: "disrupt.WorldStateStore",
    schema: r#"{"type":"object","properties":{"store":{"type":"string"},"state":{"type":"string","enum":["streaming","polling","silent","failed","gone"],"description":"streaming: its changes arrived as made; polling: it could not stream, so it was asked twice a second; silent: it did not answer, and what it last held was kept; failed: viam-server said it had failed; gone: it was taken off the machine"},"why":{"type":"string","description":"For polling: why it could not stream"},"reason":{"type":"string","description":"For silent and failed: how the call failed, or viam-server's reason"},"since_ns":{"type":"string","description":"When it began, nanoseconds since 1970"}},"required":["store","state"]}"#,
};

/// The quiet grey the Scene draws a thing in when its store gives no colour.
const QUIET: Colour = Colour {
    r: 228.0 / 255.0,
    g: 228.0 / 255.0,
    b: 231.0 / 255.0,
    a: 0.6,
};

#[derive(Debug, Serialize, Deserialize)]
struct Time {
    sec: u64,
    nsec: u32,
}

impl Time {
    fn at(t_ns: i64) -> Self {
        let t = log_time(t_ns);
        Self {
            sec: t / 1_000_000_000,
            // Below a billion, so it fits.
            nsec: u32::try_from(t % 1_000_000_000).unwrap_or(0),
        }
    }

    const ZERO: Self = Self { sec: 0, nsec: 0 };
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Vector {
    x: f64,
    y: f64,
    z: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Quaternion {
    x: f64,
    y: f64,
    z: f64,
    w: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Pose {
    position: Vector,
    orientation: Quaternion,
}

impl Pose {
    /// `at`, in metres, as Foxglove places things.
    fn of(at: Placement) -> Self {
        Self {
            position: Vector {
                x: at.x / 1000.0,
                y: at.y / 1000.0,
                z: at.z / 1000.0,
            },
            orientation: Quaternion {
                x: at.rotation.x,
                y: at.rotation.y,
                z: at.rotation.z,
                w: at.rotation.w,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Colour {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Primitive {
    pose: Pose,
    size: Vector,
    color: Colour,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cylinder {
    pose: Pose,
    size: Vector,
    bottom_scale: f64,
    top_scale: f64,
    color: Colour,
}

#[derive(Debug, Serialize, Deserialize)]
struct Text {
    pose: Pose,
    billboard: bool,
    font_size: f64,
    scale_invariant: bool,
    color: Colour,
    text: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct KeyValue {
    key: String,
    value: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Entity {
    timestamp: Time,
    frame_id: String,
    id: String,
    lifetime: Time,
    frame_locked: bool,
    metadata: Vec<KeyValue>,
    arrows: Vec<()>,
    cubes: Vec<Primitive>,
    spheres: Vec<Primitive>,
    cylinders: Vec<Cylinder>,
    lines: Vec<()>,
    triangles: Vec<()>,
    texts: Vec<Text>,
    models: Vec<()>,
}

/// Foxglove's deletion of the entity with an id.
const MATCHING_ID: u8 = 0;
/// Foxglove's deletion of every entity on the topic.
const ALL: u8 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct Deletion {
    timestamp: Time,
    #[serde(rename = "type")]
    kind: u8,
    id: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct SceneUpdate {
    deletions: Vec<Deletion>,
    entities: Vec<Entity>,
}

/// How a store was followed, or that it was taken off the machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum StoreMessage {
    Followed(StoreState),
    Gone { store: String, state: GoneWord },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GoneWord {
    Gone,
}

/// `thing` as Foxglove draws it, at `t_ns`.
fn entity(t_ns: i64, thing: &Obstacle) -> Entity {
    let colour = match thing.colour {
        Some([r, g, b]) => Colour {
            r: f64::from(r) / 255.0,
            g: f64::from(g) / 255.0,
            b: f64::from(b) / 255.0,
            a: thing.opacity.unwrap_or(1.0),
        },
        None => Colour {
            a: thing.opacity.unwrap_or(QUIET.a),
            ..QUIET
        },
    };
    let mut drawn = Entity {
        timestamp: Time::at(t_ns),
        frame_id: thing.parent.clone(),
        id: thing.uuid.clone(),
        lifetime: Time::ZERO,
        frame_locked: true,
        // A thing always turns into JSON: it is strings and numbers.
        metadata: vec![KeyValue {
            key: OBSTACLE_KEY.to_owned(),
            value: serde_json::to_string(thing).unwrap_or_default(),
        }],
        arrows: Vec::new(),
        cubes: Vec::new(),
        spheres: Vec::new(),
        cylinders: Vec::new(),
        lines: Vec::new(),
        triangles: Vec::new(),
        texts: vec![Text {
            pose: Pose::of(thing.shape_in_parent(0.0).unwrap_or(thing.placement)),
            billboard: true,
            font_size: 12.0,
            scale_invariant: true,
            color: Colour {
                r: 0.25,
                g: 0.25,
                b: 0.27,
                a: 1.0,
            },
            text: thing.name.clone(),
        }],
        models: Vec::new(),
    };
    let (Some(geometry), Some(centre)) = (&thing.geometry, thing.shape_in_parent(0.0)) else {
        return drawn;
    };
    if thing.invisible {
        return drawn;
    }
    let metres = |v: f64| v / 1000.0;
    match &geometry.shape {
        Shape::Box { x, y, z } => drawn.cubes.push(Primitive {
            pose: Pose::of(centre),
            size: Vector {
                x: metres(*x),
                y: metres(*y),
                z: metres(*z),
            },
            color: colour,
        }),
        Shape::Sphere { radius } => {
            let d = metres(2.0 * radius);
            drawn.spheres.push(Primitive {
                pose: Pose::of(centre),
                size: Vector { x: d, y: d, z: d },
                color: colour,
            });
        }
        Shape::Capsule { radius, length } => {
            let d = metres(2.0 * radius);
            let between = (length - 2.0 * radius).max(0.0);
            drawn.cylinders.push(Cylinder {
                pose: Pose::of(centre),
                size: Vector {
                    x: d,
                    y: d,
                    z: metres(between),
                },
                bottom_scale: 1.0,
                top_scale: 1.0,
                color: colour,
            });
            for end in [-0.5, 0.5] {
                if let Some(cap) = thing.shape_in_parent(end * between) {
                    drawn.spheres.push(Primitive {
                        pose: Pose::of(cap),
                        size: Vector { x: d, y: d, z: d },
                        color: colour,
                    });
                }
            }
        }
        Shape::Mesh { .. } | Shape::Points => {}
    }
    drawn
}

fn topic(store: &str) -> String {
    format!("{STORE_TOPICS}{store}")
}

fn write_update(
    writer: &mut FileWriter,
    store: &str,
    t_ns: i64,
    update: &SceneUpdate,
) -> Result<(), RecordError> {
    writer.write(&topic(store), SCENE_UPDATE, BTreeMap::new, t_ns, update)
}

fn write_store(
    writer: &mut FileWriter,
    t_ns: i64,
    message: &StoreMessage,
) -> Result<(), RecordError> {
    writer.write(STORES, WORLD_STATE_STORE, BTreeMap::new, t_ns, message)
}

/// What one file being written has of the stores.
#[derive(Default)]
pub(crate) struct WorldStateSoFar {
    /// Changes up to this number are in the file.
    after: u64,
}

impl WorldStateSoFar {
    /// Writes everything every store holds now, at `t_ns`, as a file starts from it.
    pub(crate) fn start(
        &mut self,
        writer: &mut FileWriter,
        t_ns: i64,
        machine: &dyn Machine,
    ) -> Result<(), RecordError> {
        match machine.visuals() {
            Some(now) => self.write_all(writer, t_ns, &now),
            None => Ok(()),
        }
    }

    fn write_all(
        &mut self,
        writer: &mut FileWriter,
        t_ns: i64,
        now: &VisualsNow,
    ) -> Result<(), RecordError> {
        let mut stores: BTreeMap<&str, Vec<&Obstacle>> = BTreeMap::new();
        for state in &now.stores {
            stores.entry(&state.store).or_default();
        }
        for thing in &now.obstacles {
            stores.entry(&thing.service).or_default().push(thing);
        }
        for (store, things) in stores {
            let update = SceneUpdate {
                deletions: vec![Deletion {
                    timestamp: Time::at(t_ns),
                    kind: ALL,
                    id: String::new(),
                }],
                entities: things.iter().map(|thing| entity(t_ns, thing)).collect(),
            };
            write_update(writer, store, t_ns, &update)?;
        }
        for state in &now.stores {
            write_store(writer, t_ns, &StoreMessage::Followed(state.clone()))?;
        }
        self.after = now.revision;
        Ok(())
    }

    /// Writes each change since the last time, at the time it arrived; everything
    /// again, at `now_ns`, when changes were let go of before they were read.
    pub(crate) fn catch_up(
        &mut self,
        writer: &mut FileWriter,
        machine: &dyn Machine,
        now_ns: i64,
    ) -> Result<(), RecordError> {
        let events = machine.visual_events(self.after);
        if events.first().is_some_and(|e| e.seq > self.after + 1) {
            tracing::warn!(
                missed = events.first().map_or(0, |e| e.seq - self.after - 1),
                "the recorder fell behind the world state stores; writing all they hold"
            );
            return match machine.visuals() {
                Some(now) => self.write_all(writer, now_ns, &now),
                None => Ok(()),
            };
        }
        for event in events {
            self.after = event.seq;
            write_event(writer, &event)?;
        }
        Ok(())
    }
}

fn write_event(writer: &mut FileWriter, event: &VisualEvent) -> Result<(), RecordError> {
    let t_ns = event.t_ns;
    match &event.what {
        VisualChange::Set { obstacle } => write_update(
            writer,
            &obstacle.service,
            t_ns,
            &SceneUpdate {
                deletions: Vec::new(),
                entities: vec![entity(t_ns, obstacle)],
            },
        ),
        VisualChange::Removed { store, uuid } => write_update(
            writer,
            store,
            t_ns,
            &SceneUpdate {
                deletions: vec![Deletion {
                    timestamp: Time::at(t_ns),
                    kind: MATCHING_ID,
                    id: uuid.clone(),
                }],
                entities: Vec::new(),
            },
        ),
        VisualChange::Store { state } => {
            write_store(writer, t_ns, &StoreMessage::Followed(state.clone()))
        }
        VisualChange::Gone { store } => {
            write_update(
                writer,
                store,
                t_ns,
                &SceneUpdate {
                    deletions: vec![Deletion {
                        timestamp: Time::at(t_ns),
                        kind: ALL,
                        id: String::new(),
                    }],
                    entities: Vec::new(),
                },
            )?;
            write_store(
                writer,
                t_ns,
                &StoreMessage::Gone {
                    store: store.clone(),
                    state: GoneWord::Gone,
                },
            )
        }
    }
}

/// One change, as read back.
#[derive(Debug, Clone, PartialEq)]
enum Read {
    /// A store's update: everything it held taken away first, or not, then things
    /// taken away by id, then things as they now are.
    Update {
        store: String,
        all: bool,
        removed: Vec<String>,
        set: Vec<Obstacle>,
    },
    /// How a store was followed.
    Followed(StoreState),
    /// A store taken off the machine.
    Gone(String),
}

/// What the stores held at one moment of a recording.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WorldStateAt {
    /// How many changes had been made by then: the same number means the same
    /// everything, so a renderer can ask often for little.
    pub revision: u64,
    /// Every thing held, by store, then name, then id.
    pub obstacles: Vec<Obstacle>,
    /// How each store was being followed, by name.
    pub stores: Vec<StoreState>,
}

/// The stores' changes of a recording, read once when it is opened.
#[derive(Debug, Default)]
pub struct WorldStateTimeline {
    changes: Vec<(i64, Read)>,
}

impl WorldStateTimeline {
    /// Takes a message of `topic` written at `t_ns`, if it is one of this module's.
    /// Returns `None` for another topic, and `Some(false)` for one that could not be
    /// read.
    pub(crate) fn take(&mut self, topic: &str, t_ns: i64, data: &[u8]) -> Option<bool> {
        if topic == STORES {
            return Some(
                serde_json::from_slice::<StoreMessage>(data)
                    .map(|message| {
                        self.changes.push((
                            t_ns,
                            match message {
                                StoreMessage::Followed(state) => Read::Followed(state),
                                StoreMessage::Gone { store, .. } => Read::Gone(store),
                            },
                        ));
                    })
                    .is_ok(),
            );
        }
        let store = topic.strip_prefix(STORE_TOPICS)?;
        let Ok(update) = serde_json::from_slice::<SceneUpdate>(data) else {
            return Some(false);
        };
        let mut set = Vec::with_capacity(update.entities.len());
        for drawn in update.entities {
            let thing = drawn
                .metadata
                .iter()
                .find(|kv| kv.key == OBSTACLE_KEY)
                .and_then(|kv| serde_json::from_str::<Obstacle>(&kv.value).ok());
            match thing {
                Some(thing) => set.push(thing),
                None => return Some(false),
            }
        }
        self.changes.push((
            t_ns,
            Read::Update {
                store: store.to_owned(),
                all: update.deletions.iter().any(|d| d.kind == ALL),
                removed: update
                    .deletions
                    .into_iter()
                    .filter(|d| d.kind == MATCHING_ID)
                    .map(|d| d.id)
                    .collect(),
                set,
            },
        ));
        Some(true)
    }

    /// Puts the changes in the order they were made. Read in log-time order, those of
    /// one moment keep the order they were written in.
    pub(crate) fn finish(mut self) -> Self {
        self.changes.sort_by_key(|(t_ns, _)| *t_ns);
        self
    }

    /// Whether any store was ever recorded.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// What the stores held at `at_ns`, built from every change up to then.
    pub fn at(&self, at_ns: i64) -> WorldStateAt {
        let applied = self.changes.partition_point(|(t, _)| *t <= at_ns);
        let mut held: HashMap<&str, BTreeMap<&str, &Obstacle>> = HashMap::new();
        let mut stores: BTreeMap<&str, &StoreState> = BTreeMap::new();
        for (_, change) in &self.changes[..applied] {
            match change {
                Read::Update {
                    store,
                    all,
                    removed,
                    set,
                } => {
                    let things = held.entry(store.as_str()).or_default();
                    if *all {
                        things.clear();
                    }
                    for uuid in removed {
                        things.remove(uuid.as_str());
                    }
                    for thing in set {
                        things.insert(thing.uuid.as_str(), thing);
                    }
                }
                Read::Followed(state) => {
                    stores.insert(state.store.as_str(), state);
                }
                Read::Gone(store) => {
                    held.remove(store.as_str());
                    stores.remove(store.as_str());
                }
            }
        }
        let mut obstacles: Vec<Obstacle> = held
            .into_values()
            .flat_map(BTreeMap::into_values)
            .cloned()
            .collect();
        obstacles
            .sort_by(|a, b| (&a.service, &a.name, &a.uuid).cmp(&(&b.service, &b.name, &b.uuid)));
        WorldStateAt {
            revision: u64::try_from(applied).unwrap_or(u64::MAX),
            obstacles,
            stores: stores.into_values().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use disrupt_machine::{Following, Geometry, LogEntry, Rotation};

    use super::*;
    use crate::writer::About;

    /// A machine whose stores hold what a test says.
    #[derive(Default)]
    struct Stores {
        now: Mutex<VisualsNow>,
        events: Mutex<Vec<VisualEvent>>,
    }

    impl Machine for Stores {
        fn address(&self) -> Option<String> {
            Some("bench:8080".to_owned())
        }

        fn logs(&self, _: i64, _: i64, _: usize) -> (Vec<LogEntry>, usize) {
            (Vec::new(), 0)
        }

        fn visuals(&self) -> Option<VisualsNow> {
            Some(self.now.lock().unwrap().clone())
        }

        fn visual_events(&self, after: u64) -> Vec<VisualEvent> {
            let events = self.events.lock().unwrap();
            events.iter().filter(|e| e.seq > after).cloned().collect()
        }
    }

    fn thing(store: &str, uuid: &str, x: f64, shape: Shape) -> Obstacle {
        Obstacle {
            service: store.to_owned(),
            uuid: uuid.to_owned(),
            name: format!("thing {uuid}"),
            parent: "table".to_owned(),
            placement: Placement {
                x,
                y: 0.1,
                z: 2.0,
                rotation: Rotation::from_axis_angle(0.0, 0.0, 1.0, 30.0),
            },
            geometry: Some(Geometry {
                label: String::new(),
                center: Placement::ORIGIN,
                shape,
            }),
            colour: Some([79, 70, 229]),
            opacity: Some(0.5),
            invisible: false,
        }
    }

    /// Not turned, so its numbers read back exactly: serde_json reads a number back to
    /// within its last bit, and a turn's are worked out.
    fn ball(uuid: &str, x: f64) -> Obstacle {
        Obstacle {
            placement: Placement {
                rotation: Rotation::NONE,
                ..thing(
                    "seen",
                    uuid,
                    x,
                    Shape::Box {
                        x: 1.0,
                        y: 1.0,
                        z: 1.0,
                    },
                )
                .placement
            },
            ..thing("seen", uuid, x, Shape::Sphere { radius: 40.0 })
        }
    }

    fn state(store: &str, following: Following, since_ns: i64) -> StoreState {
        StoreState {
            store: store.to_owned(),
            following,
            since_ns,
        }
    }

    fn event(seq: u64, t_ns: i64, what: VisualChange) -> VisualEvent {
        VisualEvent { seq, t_ns, what }
    }

    fn set(obstacle: Obstacle) -> VisualChange {
        VisualChange::Set {
            obstacle: Box::new(obstacle),
        }
    }

    /// Writes a file that starts at 10 from what `machine` holds, takes its changes
    /// at 20, and reads it back.
    fn recorded(machine: &Stores) -> crate::Replay {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("stores.mcap");
        let mut writer = FileWriter::create(
            &path,
            &About {
                machine: "bench:8080".to_owned(),
                name: String::new(),
                by_hand: false,
                started_ns: 10,
            },
        )
        .unwrap();
        let mut so_far = WorldStateSoFar::default();
        so_far.start(&mut writer, 10, machine).unwrap();
        so_far.catch_up(&mut writer, machine, 20).unwrap();
        writer.finish().unwrap();
        crate::Replay::open(&path).unwrap()
    }

    #[test]
    fn a_file_should_start_with_everything_the_stores_hold_exactly() {
        let machine = Stores::default();
        let held = vec![ball("a", 1.0 / 3.0), ball("b", 2.0)];
        *machine.now.lock().unwrap() = VisualsNow {
            revision: 7,
            obstacles: held.clone(),
            stores: vec![state("seen", Following::Streaming, 5)],
        };

        let then = recorded(&machine).world_state().at(10);

        assert_eq!(then.obstacles, held);
        assert_eq!(then.stores, [state("seen", Following::Streaming, 5)]);
    }

    #[test]
    fn each_change_should_play_back_from_the_moment_it_arrived() {
        let machine = Stores::default();
        *machine.events.lock().unwrap() = vec![
            event(1, 100, set(ball("a", 0.0))),
            event(2, 200, set(ball("a", 500.0))),
            event(
                3,
                300,
                VisualChange::Removed {
                    store: "seen".to_owned(),
                    uuid: "a".to_owned(),
                },
            ),
        ];
        let replay = recorded(&machine);
        let x_at = |t: i64| {
            replay
                .world_state()
                .at(t)
                .obstacles
                .first()
                .map(|o| o.placement.x)
        };

        assert_eq!(
            [x_at(50), x_at(150), x_at(250), x_at(350)],
            [None, Some(0.0), Some(500.0), None]
        );
    }

    #[test]
    fn the_revision_should_change_only_where_a_change_was_made() {
        let machine = Stores::default();
        *machine.events.lock().unwrap() = vec![
            event(1, 100, set(ball("a", 0.0))),
            event(2, 200, set(ball("a", 500.0))),
        ];
        let replay = recorded(&machine);

        let revisions = [150, 199, 200].map(|t| replay.world_state().at(t).revision);

        assert_eq!(revisions[0], revisions[1]);
        assert_ne!(revisions[1], revisions[2]);
    }

    #[test]
    fn how_a_store_was_followed_should_play_back_at_its_moment() {
        let machine = Stores::default();
        let silent = Following::Silent {
            reason: "timed out waiting for ListUUIDs (2000 ms)".to_owned(),
        };
        *machine.events.lock().unwrap() = vec![
            event(
                1,
                100,
                VisualChange::Store {
                    state: state("seen", Following::Streaming, 100),
                },
            ),
            event(
                2,
                200,
                VisualChange::Store {
                    state: state("seen", silent.clone(), 200),
                },
            ),
        ];
        let replay = recorded(&machine);

        let at = |t: i64| replay.world_state().at(t).stores[0].following.clone();

        assert_eq!((at(150), at(250)), (Following::Streaming, silent));
    }

    #[test]
    fn a_store_taken_off_the_machine_should_take_its_things_with_it() {
        let machine = Stores::default();
        *machine.events.lock().unwrap() = vec![
            event(1, 100, set(ball("a", 0.0))),
            event(
                2,
                100,
                VisualChange::Store {
                    state: state("seen", Following::Streaming, 100),
                },
            ),
            event(
                3,
                200,
                VisualChange::Gone {
                    store: "seen".to_owned(),
                },
            ),
        ];

        let then = recorded(&machine).world_state().at(250);

        assert_eq!((then.obstacles, then.stores), (vec![], vec![]));
    }

    #[test]
    fn a_recorder_that_fell_behind_should_write_everything_again() {
        let machine = Stores::default();
        *machine.now.lock().unwrap() = VisualsNow {
            revision: 40,
            obstacles: vec![ball("b", 9.0)],
            stores: Vec::new(),
        };
        // Changes 1 to 29 were let go of before the recorder read them.
        *machine.events.lock().unwrap() = vec![event(30, 15, set(ball("a", 1.0)))];
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("behind.mcap");
        let mut writer = FileWriter::create(
            &path,
            &About {
                machine: "bench:8080".to_owned(),
                name: String::new(),
                by_hand: false,
                started_ns: 10,
            },
        )
        .unwrap();
        let mut so_far = WorldStateSoFar::default();

        so_far.catch_up(&mut writer, &machine, 20).unwrap();
        writer.finish().unwrap();

        let replay = crate::Replay::open(&path).unwrap();
        assert_eq!(replay.world_state().at(20).obstacles, [ball("b", 9.0)]);
        assert_eq!(so_far.after, 40);
    }

    #[test]
    fn a_turned_thing_should_read_back_turned_the_same() {
        let machine = Stores::default();
        let turned = thing("seen", "t", 1.0, Shape::Sphere { radius: 40.0 });
        *machine.now.lock().unwrap() = VisualsNow {
            revision: 1,
            obstacles: vec![turned.clone()],
            stores: Vec::new(),
        };

        let back = recorded(&machine).world_state().at(10).obstacles[0]
            .placement
            .rotation;

        let r = turned.placement.rotation;
        assert!(
            [back.w - r.w, back.x - r.x, back.y - r.y, back.z - r.z]
                .iter()
                .all(|d| d.abs() < 1e-15),
            "{back:?} is not {r:?}"
        );
    }

    #[test]
    fn a_store_message_should_read_back_as_it_was_written() {
        for message in [
            StoreMessage::Followed(state(
                "seen",
                Following::Failed {
                    reason: "bad shape".to_owned(),
                },
                1_763_000_000_000_000_001,
            )),
            StoreMessage::Gone {
                store: "seen".to_owned(),
                state: GoneWord::Gone,
            },
        ] {
            let json = serde_json::to_vec(&message).unwrap();
            assert_eq!(
                serde_json::from_slice::<StoreMessage>(&json).unwrap(),
                message
            );
        }
    }

    #[test]
    fn entity_should_draw_a_box_in_metres_in_its_stores_frame() {
        let drawn = entity(
            10,
            &thing(
                "seen",
                "a",
                250.0,
                Shape::Box {
                    x: 300.0,
                    y: 40.0,
                    z: 20.0,
                },
            ),
        );

        assert_eq!((drawn.frame_id.as_str(), drawn.id.as_str()), ("table", "a"));
        let cube = &drawn.cubes[0];
        assert_eq!(
            (cube.size.x, cube.size.y, cube.size.z, cube.pose.position.x),
            (0.3, 0.04, 0.02, 0.25)
        );
        assert_eq!((cube.color.b, cube.color.a), (229.0 / 255.0, 0.5));
        assert_eq!(drawn.texts[0].text, "thing a");
    }

    #[test]
    fn entity_should_draw_a_capsule_as_a_cylinder_between_two_spheres() {
        let mut capsule = thing(
            "seen",
            "c",
            0.0,
            Shape::Capsule {
                radius: 50.0,
                length: 300.0,
            },
        );
        capsule.placement.rotation = Rotation::NONE;

        let drawn = entity(10, &capsule);

        assert_eq!(drawn.cylinders[0].size.z, 0.2);
        let ends: Vec<f64> = drawn.spheres.iter().map(|s| s.pose.position.z).collect();
        assert!(
            (ends[0] + 0.098).abs() < 1e-12 && (ends[1] - 0.102).abs() < 1e-12,
            "{ends:?}"
        );
    }

    #[test]
    fn entity_should_be_the_scenes_quiet_grey_when_the_store_gives_no_colour() {
        let mut plain = ball("a", 0.0);
        plain.colour = None;
        plain.opacity = None;

        let drawn = entity(10, &plain);

        assert_eq!(drawn.spheres[0].color.a, 0.6);
        assert_eq!(drawn.spheres[0].color.r, 228.0 / 255.0);
    }

    /// What recording a store whose things move often costs the recorder's thread and
    /// the file. A measurement, run by hand:
    /// `cargo test --release -p disrupt-recorder --lib cost_of_a_moving_store -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn cost_of_a_moving_store() {
        use std::time::Instant;

        // 20 boxes, each moved 27 times a second for 60 s: 540 changes a second.
        let changes: u32 = 20 * 27 * 60;
        let machine = Stores::default();
        *machine.events.lock().unwrap() = (0..changes)
            .map(|i| {
                let mut moved = thing(
                    "seen",
                    &format!("{:032x}", i % 20),
                    f64::from(i) * 0.37,
                    Shape::Box {
                        x: 200.0,
                        y: 150.0,
                        z: 120.0,
                    },
                );
                moved.name = format!("crate {}", i % 20);
                event(u64::from(i) + 1, 10 + i64::from(i) * 1_851_851, set(moved))
            })
            .collect();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("moving.mcap");
        let mut writer = FileWriter::create(
            &path,
            &About {
                machine: "bench:8080".to_owned(),
                name: String::new(),
                by_hand: false,
                started_ns: 10,
            },
        )
        .unwrap();
        let mut so_far = WorldStateSoFar::default();
        let started = Instant::now();
        so_far.catch_up(&mut writer, &machine, 20).unwrap();
        let written = started.elapsed();
        writer.finish().unwrap();
        let bytes = std::fs::metadata(&path).unwrap().len();
        let started = Instant::now();
        let replay = crate::Replay::open(&path).unwrap();
        let opened = started.elapsed();
        let started = Instant::now();
        let then = replay.world_state().at(30_000_000_000);
        let rebuilt = started.elapsed();
        assert_eq!(then.obstacles.len(), 20);
        println!(
            "{changes} changes: {:.1} µs each on the recorder's thread, {:.0} bytes each in the file ({:.0} MB an hour at 540 a second); opened in {:.0} ms; the moment half way rebuilt in {:.1} ms",
            written.as_secs_f64() * 1e6 / f64::from(changes),
            bytes as f64 / f64::from(changes),
            bytes as f64 / f64::from(changes) * 540.0 * 3600.0 / 1e6,
            opened.as_secs_f64() * 1e3,
            rebuilt.as_secs_f64() * 1e3,
        );
    }
}
