//! What programs drew with Viam's visualizer client (`disrupt_draw`), in a recording:
//! each change as it arrived, so playing back shows what was drawn at any moment.
//!
//! | Topic | Schema | One message is |
//! |---|---|---|
//! | `/drawings/changes` | `disrupt.DrawingChange` | one change: a thing drawn or changed, as the Scene draws it (`disrupt_draw::Entity`); things a program took away, by id; or the operator clearing everything |
//! | `/drawings/points/<id>` | `foxglove.PointCloud` | the points of the thing with that id, thinned to [`KEPT_POINTS`] and kept at most once every [`KEEP_EVERY_NS`] a thing, as a camera's kept clouds are, at the time of the change that gave them; its `frame_id` is the thing's name |
//!
//! A file starts with everything drawn at that moment, as changes at its start, so it
//! plays back on its own. A change that moved a thing without giving it new points
//! writes no points; the points it has are the newest written for it by then. New
//! points arriving within half a second of those last written are held back and
//! written when the half second is up, at their own time, the newest of them only: a
//! program streaming a cloud of a million points ten times a second would otherwise
//! add 2.5 MB a second (see `docs/learnings.md`). So played back, a thing's points are
//! at most half a second older than its change.
//!
//! Recordings made before drawings were kept have neither topic, and play back with
//! nothing drawn.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Weak};

use disrupt_draw::{Change, Changed, Drawings, Entity};
use disrupt_engine::cloud::{Cloud, KEEP_EVERY_NS, KEPT_POINTS};
use serde::{Deserialize, Serialize};

use crate::RecordError;
use crate::cloud::{CloudMessage, POINT_CLOUD};
use crate::format::Kind;
use crate::writer::FileWriter;

/// The topic changes are written under.
pub(crate) const CHANGES: &str = "/drawings/changes";
/// The topics points are written under, one per thing drawn with points.
pub(crate) const DRAWN_POINTS: &str = "/drawings/points/";

pub(crate) const DRAWING_CHANGE: Kind = Kind {
    name: "disrupt.DrawingChange",
    schema: r#"{"type":"object","properties":{"change":{"type":"string","enum":["drawn","removed","cleared"],"description":"drawn: a thing drawn or changed, as it now is; removed: things a program took away; cleared: the operator took everything away"},"revision":{"type":"integer","description":"The drawings' revision after the change"},"entity":{"type":"object","description":"For drawn: the thing, with its id, name, parent frame, pose in millimetres and degrees, shape, colours, opacity and when it last changed"},"uuids":{"type":"array","items":{"type":"string"},"description":"For removed: the ids taken away"}},"required":["change","revision"]}"#,
};

/// One change, as recorded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub(crate) enum ChangeMessage {
    Drawn { revision: u64, entity: Box<Entity> },
    Removed { revision: u64, uuids: Vec<String> },
    Cleared { revision: u64 },
}

/// What one file being written has of the drawings.
#[derive(Default)]
pub(crate) struct DrawnSoFar {
    /// Changes up to this revision are in the file already.
    through: u64,
    /// The points last written for each thing, so points unchanged are not written
    /// again, and when more may be.
    clouds: HashMap<String, Written>,
    /// New points held back for each thing until more may be written.
    held: HashMap<String, Held>,
}

/// Points written for one thing.
struct Written {
    /// Weak, so a cloud taken away is not kept alive by the recorder.
    cloud: Weak<Cloud>,
    /// When more may be written, by the recorder's clock.
    next_ns: i64,
}

/// Points held back for one thing.
struct Held {
    cloud: Arc<Cloud>,
    /// The thing's name, for the points' `frame_id`.
    name: String,
    /// When the change that gave them was made: the time they are written at.
    t_ns: i64,
}

impl DrawnSoFar {
    /// Writes everything drawn now, at `t_ns`, as a file starts from it.
    pub(crate) fn start(
        &mut self,
        writer: &mut FileWriter,
        t_ns: i64,
        drawings: &Drawings,
    ) -> Result<(), RecordError> {
        let (revision, drawn) = drawings.drawn();
        for (entity, cloud) in drawn {
            self.drawn(
                writer,
                t_ns,
                entity.revision,
                Box::new(entity),
                cloud.as_ref(),
            )?;
        }
        self.through = self.through.max(revision);
        Ok(())
    }

    /// Writes `change`, unless the file has it already.
    pub(crate) fn change(
        &mut self,
        writer: &mut FileWriter,
        change: &Change,
    ) -> Result<(), RecordError> {
        if change.revision <= self.through {
            return Ok(());
        }
        self.through = change.revision;
        let revision = change.revision;
        match &change.what {
            Changed::Drawn { entity, cloud } => self.drawn(
                writer,
                change.t_ns,
                revision,
                entity.clone(),
                cloud.as_ref(),
            ),
            Changed::Removed { uuids } => {
                for uuid in uuids {
                    self.clouds.remove(uuid);
                    self.held.remove(uuid);
                }
                write(
                    writer,
                    change.t_ns,
                    &ChangeMessage::Removed {
                        revision,
                        uuids: uuids.clone(),
                    },
                )
            }
            Changed::Cleared => {
                self.clouds.clear();
                self.held.clear();
                write(writer, change.t_ns, &ChangeMessage::Cleared { revision })
            }
        }
    }

    /// Writes the points held back whose half second is up by `now_ns`, at the time of
    /// the change that gave them. `i64::MAX` writes them all, as a file ends.
    pub(crate) fn flush(
        &mut self,
        writer: &mut FileWriter,
        now_ns: i64,
    ) -> Result<(), RecordError> {
        let due: Vec<String> = self
            .held
            .keys()
            .filter(|uuid| self.clouds.get(*uuid).is_none_or(|w| w.next_ns <= now_ns))
            .cloned()
            .collect();
        for uuid in due {
            if let Some(held) = self.held.remove(&uuid) {
                self.write_points(writer, &uuid, &held.name, held.t_ns, &held.cloud, now_ns)?;
            }
        }
        Ok(())
    }

    /// Writes `cloud`, thinned, as the points of `uuid` at `t_ns`; more may be written
    /// for it from half a second after `now_ns`.
    fn write_points(
        &mut self,
        writer: &mut FileWriter,
        uuid: &str,
        name: &str,
        t_ns: i64,
        cloud: &Arc<Cloud>,
        now_ns: i64,
    ) -> Result<(), RecordError> {
        let kept = cloud.thin(KEPT_POINTS);
        writer.write(
            &format!("{DRAWN_POINTS}{uuid}"),
            POINT_CLOUD,
            BTreeMap::new,
            t_ns,
            &CloudMessage::new(t_ns, name, &kept.points),
        )?;
        self.clouds.insert(
            uuid.to_owned(),
            Written {
                cloud: Arc::downgrade(cloud),
                next_ns: now_ns.saturating_add(KEEP_EVERY_NS),
            },
        );
        Ok(())
    }

    fn drawn(
        &mut self,
        writer: &mut FileWriter,
        t_ns: i64,
        revision: u64,
        entity: Box<Entity>,
        cloud: Option<&Arc<Cloud>>,
    ) -> Result<(), RecordError> {
        if let Some(cloud) = cloud {
            let last = self.clouds.get(&entity.uuid);
            let written = last.is_some_and(|w| Weak::ptr_eq(&w.cloud, &Arc::downgrade(cloud)));
            let held = self
                .held
                .get(&entity.uuid)
                .is_some_and(|h| Arc::ptr_eq(&h.cloud, cloud));
            if written {
                // Back to the points written: none held back are wanted now.
                self.held.remove(&entity.uuid);
            } else if !held {
                if last.is_none_or(|w| w.next_ns <= t_ns) {
                    self.held.remove(&entity.uuid);
                    self.write_points(writer, &entity.uuid, &entity.name, t_ns, cloud, t_ns)?;
                } else {
                    self.held.insert(
                        entity.uuid.clone(),
                        Held {
                            cloud: Arc::clone(cloud),
                            name: entity.name.clone(),
                            t_ns,
                        },
                    );
                }
            }
        }
        write(writer, t_ns, &ChangeMessage::Drawn { revision, entity })
    }
}

fn write(writer: &mut FileWriter, t_ns: i64, message: &ChangeMessage) -> Result<(), RecordError> {
    writer.write(CHANGES, DRAWING_CHANGE, BTreeMap::new, t_ns, message)
}

/// What was drawn at one moment of a recording.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawnAt {
    /// How many changes had been made by then: the same number means the same
    /// drawings, so a renderer can ask often for little.
    pub revision: u64,
    /// Everything drawn, in the order first drawn.
    pub entities: Vec<Entity>,
    /// When the operator last cleared everything, at or before that moment.
    pub cleared_ns: Option<i64>,
}

/// The changes of a recording, read once when it is opened.
#[derive(Debug, Default)]
pub struct DrawnTimeline {
    changes: Vec<(i64, ChangeMessage)>,
}

impl DrawnTimeline {
    /// Takes a message of `topic` written at `t_ns`, if it is a change. Returns `None`
    /// for another topic, and `Some(false)` for one that could not be read.
    pub(crate) fn take(&mut self, topic: &str, t_ns: i64, data: &[u8]) -> Option<bool> {
        (topic == CHANGES).then(|| {
            serde_json::from_slice::<ChangeMessage>(data)
                .map(|change| self.changes.push((t_ns, change)))
                .is_ok()
        })
    }

    /// Puts the changes in the order they were made. Read in log-time order, those of
    /// one moment keep the order they were written in.
    pub(crate) fn finish(mut self) -> Self {
        self.changes.sort_by_key(|(t_ns, _)| *t_ns);
        self
    }

    /// Whether anything was ever drawn in the recording.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// How many changes were made by `at_ns`.
    pub fn revision_at(&self, at_ns: i64) -> u64 {
        u64::try_from(self.changes.partition_point(|(t, _)| *t <= at_ns)).unwrap_or(u64::MAX)
    }

    /// What was drawn at `at_ns`, built from every change up to then.
    pub fn at(&self, at_ns: i64) -> DrawnAt {
        let applied = self.changes.partition_point(|(t, _)| *t <= at_ns);
        let mut order: Vec<&str> = Vec::new();
        let mut now: HashMap<&str, &Entity> = HashMap::new();
        let mut cleared_ns = None;
        for (t_ns, change) in &self.changes[..applied] {
            match change {
                ChangeMessage::Drawn { entity, .. } => {
                    if now.insert(entity.uuid.as_str(), entity.as_ref()).is_none() {
                        order.push(entity.uuid.as_str());
                    }
                }
                ChangeMessage::Removed { uuids, .. } => {
                    for uuid in uuids {
                        now.remove(uuid.as_str());
                    }
                    order.retain(|u| now.contains_key(u));
                }
                ChangeMessage::Cleared { .. } => {
                    now.clear();
                    order.clear();
                    cleared_ns = Some(*t_ns);
                }
            }
        }
        DrawnAt {
            revision: u64::try_from(applied).unwrap_or(u64::MAX),
            entities: order
                .into_iter()
                .filter_map(|uuid| now.get(uuid).map(|e| (*e).clone()))
                .collect(),
            cleared_ns,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disrupt_draw::{Pose, Shape};

    fn ball(uuid: &str, revision: u64, x: f64) -> Entity {
        Entity {
            uuid: uuid.to_owned(),
            name: format!("ball {uuid}"),
            parent: "world".to_owned(),
            pose: Pose { x, ..Pose::ORIGIN },
            center: Pose::ORIGIN,
            shape: Shape::Sphere { radius: 30.0 },
            colours: vec![255, 0, 255],
            opacity: 255,
            invisible: false,
            axes: false,
            drawing: false,
            revision,
            t_ns: "1".to_owned(),
        }
    }

    fn timeline(changes: Vec<(i64, ChangeMessage)>) -> DrawnTimeline {
        DrawnTimeline { changes }.finish()
    }

    fn drawn(uuid: &str, revision: u64, x: f64) -> ChangeMessage {
        ChangeMessage::Drawn {
            revision,
            entity: Box::new(ball(uuid, revision, x)),
        }
    }

    fn names_at(timeline: &DrawnTimeline, at: i64) -> Vec<(String, f64)> {
        timeline
            .at(at)
            .entities
            .into_iter()
            .map(|e| (e.uuid, e.pose.x))
            .collect()
    }

    #[test]
    fn at_should_give_each_thing_as_it_stood_then() {
        let timeline = timeline(vec![
            (10, drawn("a", 1, 0.0)),
            (20, drawn("b", 2, 0.0)),
            (30, drawn("a", 3, 500.0)),
        ]);

        assert_eq!(
            (names_at(&timeline, 25), names_at(&timeline, 30)),
            (
                vec![("a".to_owned(), 0.0), ("b".to_owned(), 0.0)],
                vec![("a".to_owned(), 500.0), ("b".to_owned(), 0.0)]
            )
        );
    }

    #[test]
    fn at_should_leave_out_what_a_program_took_away() {
        let timeline = timeline(vec![
            (10, drawn("a", 1, 0.0)),
            (20, drawn("b", 2, 0.0)),
            (
                30,
                ChangeMessage::Removed {
                    revision: 3,
                    uuids: vec!["a".to_owned()],
                },
            ),
        ]);

        assert_eq!(names_at(&timeline, 40), vec![("b".to_owned(), 0.0)]);
    }

    #[test]
    fn at_should_show_nothing_after_a_clear_and_say_when_it_was() {
        let timeline = timeline(vec![
            (10, drawn("a", 1, 0.0)),
            (30, ChangeMessage::Cleared { revision: 2 }),
        ]);

        let after = timeline.at(31);

        assert_eq!(
            (
                after.entities.len(),
                after.cleared_ns,
                timeline.at(29).cleared_ns
            ),
            (0, Some(30), None)
        );
    }

    #[test]
    fn at_should_show_nothing_before_the_first_change() {
        let timeline = timeline(vec![(10, drawn("a", 1, 0.0))]);

        assert_eq!(timeline.at(9), DrawnAt::default());
    }

    #[test]
    fn revision_at_should_change_only_where_a_change_was_made() {
        let timeline = timeline(vec![(10, drawn("a", 1, 0.0)), (30, drawn("a", 2, 1.0))]);

        assert_eq!(
            [5, 10, 29, 30].map(|t| timeline.revision_at(t)),
            [0, 1, 1, 2]
        );
    }

    #[test]
    fn a_change_should_read_back_as_it_was_written() {
        let change = drawn("a", 4, 12.5);

        let json = serde_json::to_vec(&change).unwrap();

        assert_eq!(
            serde_json::from_slice::<ChangeMessage>(&json).unwrap(),
            change
        );
    }

    /// What keeping a large drawing costs the recorder's thread and the recording.
    /// A measurement, run by hand:
    /// `cargo test --release -p disrupt-recorder --lib cost_of_a_large_drawing -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn cost_of_a_large_drawing() {
        use std::time::Instant;

        use disrupt_engine::cloud::Points;

        use crate::writer::About;

        let median = |mut ms: Vec<f64>| {
            ms.sort_by(f64::total_cmp);
            ms[ms.len() / 2]
        };
        println!(
            "points | drawn (ms) | moved (ms) | file (MB) | opened (ms) | points read (ms) | kept"
        );
        for count in [100_000_usize, 1_000_000, 2_000_000, 5_000_000] {
            // A scan of a 2 m room: points spread through it, each with its colour.
            let mut seed = 7_u64;
            let mut next = || {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                (seed >> 40) as f32 / (1_u64 << 24) as f32
            };
            let positions: Vec<[f32; 3]> = (0..count)
                .map(|_| [next() * 2.0, next() * 2.0, next() * 2.0])
                .collect();
            let colours = positions
                .iter()
                .map(|p| [(p[0] * 120.0) as u8, (p[1] * 120.0) as u8, 200])
                .collect();
            let cloud = Arc::new(
                Cloud::new(Points {
                    positions,
                    colours: Some(colours),
                })
                .unwrap(),
            );
            let mut entity = ball("scan", 1, 0.0);
            entity.shape = Shape::Points {
                count,
                total: count,
                size: None,
            };
            let (mut drawn, mut moved, mut opened, mut read, mut bytes) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0);
            let mut kept = 0;
            for _ in 0..5 {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("scan.mcap");
                let mut writer = FileWriter::create(
                    &path,
                    &About {
                        machine: "bench".to_owned(),
                        name: String::new(),
                        by_hand: false,
                        started_ns: 0,
                    },
                )
                .unwrap();
                let mut so_far = DrawnSoFar::default();
                let change = |revision: u64, x: f64| Change {
                    revision,
                    t_ns: i64::try_from(revision).unwrap() * 1_000,
                    what: Changed::Drawn {
                        entity: Box::new(Entity {
                            pose: Pose { x, ..Pose::ORIGIN },
                            revision,
                            ..entity.clone()
                        }),
                        cloud: Some(Arc::clone(&cloud)),
                    },
                };
                let started = Instant::now();
                so_far.change(&mut writer, &change(1, 0.0)).unwrap();
                drawn.push(started.elapsed().as_secs_f64() * 1e3);
                let started = Instant::now();
                so_far.change(&mut writer, &change(2, 50.0)).unwrap();
                moved.push(started.elapsed().as_secs_f64() * 1e3);
                writer.finish().unwrap();
                bytes = std::fs::metadata(&path).unwrap().len();
                let started = Instant::now();
                let replay = crate::Replay::open(&path).unwrap();
                opened.push(started.elapsed().as_secs_f64() * 1e3);
                let started = Instant::now();
                let points = replay.drawn_cloud(&entity.uuid, 1_500).unwrap().unwrap();
                read.push(started.elapsed().as_secs_f64() * 1e3);
                kept = points.cloud.len();
                assert!(kept <= KEPT_POINTS);
            }
            println!(
                "{count} | {:.1} | {:.2} | {:.2} | {:.1} | {:.1} | {kept}",
                median(drawn),
                median(moved),
                bytes as f64 / 1e6,
                median(opened),
                median(read)
            );
            // A program drawing a new cloud of this size ten times a second for ten
            // seconds, as a scan streamed into the Scene.
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("stream.mcap");
            let mut writer = FileWriter::create(
                &path,
                &About {
                    machine: "bench".to_owned(),
                    name: String::new(),
                    by_hand: false,
                    started_ns: 0,
                },
            )
            .unwrap();
            let mut so_far = DrawnSoFar::default();
            let mut busy = 0.0;
            for i in 0..100_u64 {
                // A new cloud each time: the same points, held anew, as the store holds
                // each call's.
                let fresh = Arc::new(Cloud::clone(&cloud));
                let t_ns = i64::try_from(i).unwrap() * 100_000_000;
                let started = Instant::now();
                so_far
                    .change(
                        &mut writer,
                        &Change {
                            revision: i + 1,
                            t_ns,
                            what: Changed::Drawn {
                                entity: Box::new(Entity {
                                    revision: i + 1,
                                    ..entity.clone()
                                }),
                                cloud: Some(fresh),
                            },
                        },
                    )
                    .unwrap();
                so_far.flush(&mut writer, t_ns).unwrap();
                busy += started.elapsed().as_secs_f64() * 1e3;
            }
            so_far.flush(&mut writer, i64::MAX).unwrap();
            writer.finish().unwrap();
            println!(
                "  at 10 a second for 10 s: {:.0} ms of the recorder's thread, {:.1} MB",
                busy,
                std::fs::metadata(&path).unwrap().len() as f64 / 1e6
            );
        }
    }
}
