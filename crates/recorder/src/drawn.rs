//! What programs drew with Viam's visualizer client (`disrupt_draw`), in a recording:
//! each change as it arrived, so playing back shows what was drawn at any moment.
//!
//! | Topic | Schema | One message is |
//! |---|---|---|
//! | `/drawings/changes` | `disrupt.DrawingChange` | one change: a thing drawn or changed, as the Scene draws it (`disrupt_draw::Entity`); things a program took away, by id; or the operator clearing everything |
//! | `/drawings/points/<id>` | `foxglove.PointCloud` | the points of the thing with that id, thinned to [`KEPT_POINTS`] as a camera's kept clouds are, written with each change that gave it new points; its `frame_id` is the thing's name |
//!
//! A file starts with everything drawn at that moment, as changes at its start, so it
//! plays back on its own. A change that moved a thing without giving it new points
//! writes no points; the points it has are the newest written for it by then.
//!
//! Recordings made before drawings were kept have neither topic, and play back with
//! nothing drawn.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Weak};

use disrupt_draw::{Change, Changed, Drawings, Entity};
use disrupt_engine::cloud::{Cloud, KEPT_POINTS};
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
    /// again. Weak, so a cloud taken away is not kept alive by the recorder.
    clouds: HashMap<String, Weak<Cloud>>,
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
                write(writer, change.t_ns, &ChangeMessage::Cleared { revision })
            }
        }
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
            let written = self
                .clouds
                .get(&entity.uuid)
                .is_some_and(|w| Weak::ptr_eq(w, &Arc::downgrade(cloud)));
            if !written {
                let kept = cloud.thin(KEPT_POINTS);
                writer.write(
                    &format!("{DRAWN_POINTS}{}", entity.uuid),
                    POINT_CLOUD,
                    BTreeMap::new,
                    t_ns,
                    &CloudMessage::new(t_ns, &entity.name, &kept.points),
                )?;
                self.clouds
                    .insert(entity.uuid.clone(), Arc::downgrade(cloud));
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
}
