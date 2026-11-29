//! `foxglove.SceneUpdate`: the entities a topic holds by id, as deletions remove them and
//! entities replace them, each drawn from its arrows, cubes, spheres, cylinders, lines,
//! triangles, texts and models.
//!
//! Where each rule comes from: Foxglove's schemas (`SceneUpdate`, `SceneEntity`,
//! `SceneEntityDeletion` and each primitive, as the Foxglove SDK documents them) and its
//! 3D panel (`SceneEntities.ts`, `TopicEntities.ts` and `primitives/*.ts` in Studio 1.86,
//! read in Lichtblick):
//!
//! - A message's deletions are applied before its entities. `MATCHING_ID` deletes the
//!   entity with that id; `ALL` deletes every entity on the topic. The schema says only
//!   entities earlier than the deletion's timestamp are deleted, but Foxglove's panel
//!   ignores the timestamp, and publishers leave it 0, so this ignores it too.
//! - An entity replaces any held with its id, every primitive of it.
//! - An entity with a lifetime other than 0 is gone once the time shown is past when it
//!   was received plus its lifetime, as Foxglove's panel times it (the schema says
//!   relative to its timestamp; the two agree for live data).
//! - Frame-locked entities are placed by the newest transform; the group says so.
//! - An arrow points along its pose's +x from its tail; a cylinder stands along z, its
//!   bottom and top faces `bottom_scale` and `top_scale` of its diameter; lines are a
//!   strip, a loop or a list, `thickness` wide in metres or pixels (`scale_invariant`),
//!   coloured by `colors` when there are any (`colors[i]` for point `i`, `color` past
//!   their end) and `color` otherwise; `indices`, when given, pick the points (and
//!   colours) in order, and an index past the end refuses the primitive; triangles take
//!   three points each, a short last one dropped; text is `font_size` tall, in metres or
//!   pixels; a model keeps its own materials unless `override_color`.

use std::collections::{BTreeMap, HashMap};

use disrupt_clouds::{Pose, Time};
use disrupt_decode::Value;

use crate::drawing::{Instance, LineKind, Lines, Model, Shape, Text, Triangles, VertexColours};
use crate::geometry::{self, IDENTITY, Z_TO_X, f32x3, f32x4};
use crate::markers::{arrow, instance};
use crate::read::{
    boolean, bytes, colour, field, items, nanoseconds, number, pose, text, time, vector3, whole,
};
use crate::{Drawing, Group, SceneError};

/// `foxglove.SceneEntityDeletion`'s types.
const MATCHING_ID: i64 = 0;
const ALL: i64 = 1;

/// One entity, drawn in its own frame, every primitive's owner 0.
#[derive(Debug, Clone)]
struct Entity {
    frame_id: String,
    stamp: Time,
    frame_locked: bool,
    expires_ns: Option<i64>,
    drawn: Group,
}

/// The entities one topic holds, by id.
#[derive(Debug, Clone, Default)]
pub struct Entities {
    held: BTreeMap<String, Entity>,
}

impl Entities {
    /// No entities.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many entities are held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether none is held.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Forgets every entity, as when playback jumps.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Applies a `foxglove.SceneUpdate` received at `received_ns`: its deletions, then its
    /// entities. Gives the problems with it.
    pub fn add_update(
        &mut self,
        message: &Value,
        received_ns: i64,
    ) -> Result<Vec<String>, SceneError> {
        let mut problems = Vec::new();
        let mut entities = Vec::new();
        for entity in items(message, "entities")? {
            entities.push(read_entity(entity, received_ns, &mut problems)?);
        }
        for deletion in items(message, "deletions")? {
            match whole(deletion, "type")? {
                MATCHING_ID => {
                    self.held.remove(text(deletion, "id")?);
                }
                ALL => self.held.clear(),
                other => problems.push(format!("deletion type {other} is not a deletion type")),
            }
        }
        for (id, entity) in entities {
            self.held.insert(id, entity);
        }
        Ok(problems)
    }

    /// Forgets the entities whose lifetime has run out by `now_ns`.
    pub fn expire(&mut self, now_ns: i64) {
        self.held
            .retain(|_, entity| entity.expires_ns.is_none_or(|at| now_ns <= at));
    }

    /// What the entities held draw at `now_ns`, leaving out any whose lifetime has run out.
    pub fn drawing(&self, now_ns: i64) -> Drawing {
        let mut drawing = Drawing::default();
        let mut groups: HashMap<(&str, i64, i64, bool), usize> = HashMap::new();
        for (id, entity) in &self.held {
            if entity.expires_ns.is_some_and(|at| now_ns > at) {
                continue;
            }
            let key = (
                entity.frame_id.as_str(),
                entity.stamp.sec,
                entity.stamp.nsec,
                entity.frame_locked,
            );
            let index = *groups.entry(key).or_insert_with(|| {
                let mut group = Group::new(entity.frame_id.clone(), entity.stamp);
                group.frame_locked = entity.frame_locked;
                drawing.groups.push(group);
                drawing.groups.len() - 1
            });
            let group = &mut drawing.groups[index];
            let owner = group.owners.len() as u32;
            group.owners.push(id.clone());
            merge(group, &entity.drawn, owner);
        }
        drawing
    }
}

/// Adds what `from` draws to `into`, as drawn by `owner`.
fn merge(into: &mut Group, from: &Group, owner: u32) {
    let owned = |i: &Instance| Instance { owner, ..*i };
    into.cubes.extend(from.cubes.iter().map(owned));
    into.spheres.extend(from.spheres.iter().map(owned));
    into.cylinders.extend(from.cylinders.iter().map(owned));
    into.lines
        .extend(from.lines.iter().map(|l| Lines { owner, ..l.clone() }));
    into.triangles.extend(
        from.triangles
            .iter()
            .map(|t| Triangles { owner, ..t.clone() }),
    );
    into.texts
        .extend(from.texts.iter().map(|t| Text { owner, ..t.clone() }));
    into.models
        .extend(from.models.iter().map(|m| Model { owner, ..m.clone() }));
}

fn read_entity(
    message: &Value,
    received_ns: i64,
    problems: &mut Vec<String>,
) -> Result<(String, Entity), SceneError> {
    let id = text(message, "id")?.to_string();
    let frame_id = text(message, "frame_id")?.to_string();
    let stamp = time(field(message, "timestamp"), "timestamp")?;
    let lifetime_ns = nanoseconds(time(field(message, "lifetime"), "lifetime")?);
    let mut drawn = Group::new(frame_id.clone(), stamp);

    for item in items(message, "arrows")? {
        let pose = geometry::unit(&pose(field(item, "pose"))?);
        let shaft = number(item, "shaft_length")?;
        let shaft_d = number(item, "shaft_diameter")?;
        let head = number(item, "head_length")?;
        let head_d = number(item, "head_diameter")?;
        arrow(
            &mut drawn,
            &pose,
            [0.0; 3],
            [1.0, 0.0, 0.0],
            Z_TO_X,
            (shaft, [shaft_d, shaft_d]),
            (head, [head_d, head_d]),
            colour(field(item, "color"))?,
            0,
        );
    }
    for (name, shape) in [
        ("cubes", Shape::Cube),
        ("spheres", Shape::Sphere),
        ("cylinders", Shape::Cylinder),
    ] {
        for item in items(message, name)? {
            let pose = geometry::unit(&pose(field(item, "pose"))?);
            let mut one = instance(
                &pose,
                [0.0; 3],
                IDENTITY,
                vector3(field(item, "size"))?,
                colour(field(item, "color"))?,
                0,
            );
            if shape == Shape::Cylinder {
                one.bottom = number(item, "bottom_scale")? as f32;
                one.top = number(item, "top_scale")? as f32;
            }
            drawn.shapes_mut(shape).push(one);
        }
    }
    for item in items(message, "lines")? {
        let kind = match whole(item, "type")? {
            0 => LineKind::Strip,
            1 => LineKind::Loop,
            2 => LineKind::List,
            other => {
                problems.push(format!("entity {id}: line type {other} is not a line type"));
                continue;
            }
        };
        let Some((positions, colours)) = vertices(item, &id, problems)? else {
            continue;
        };
        drawn.lines.push(Lines {
            kind,
            owner: 0,
            width: number(item, "thickness")? as f32,
            scale_invariant: boolean(item, "scale_invariant")?,
            positions,
            colours,
        });
    }
    for item in items(message, "triangles")? {
        let Some((mut positions, mut colours)) = vertices(item, &id, problems)? else {
            continue;
        };
        let n = positions.len() / 3;
        if n % 3 != 0 {
            problems.push(format!(
                "entity {id}: {n} triangle points are not a whole number of triangles"
            ));
            positions.truncate((n - n % 3) * 3);
            if let VertexColours::Each(each) = &mut colours {
                each.truncate(n - n % 3);
            }
        }
        if !positions.is_empty() {
            drawn.triangles.push(Triangles {
                owner: 0,
                positions,
                colours,
            });
        }
    }
    for item in items(message, "texts")? {
        let pose = geometry::unit(&pose(field(item, "pose"))?);
        drawn.texts.push(Text {
            owner: 0,
            position: f32x3(pose.position),
            orientation: f32x4(pose.orientation),
            size: number(item, "font_size")? as f32,
            colour: colour(field(item, "color"))?,
            billboard: boolean(item, "billboard")?,
            scale_invariant: boolean(item, "scale_invariant")?,
            text: text(item, "text")?.to_string(),
        });
    }
    for item in items(message, "models")? {
        let pose = geometry::unit(&pose(field(item, "pose"))?);
        drawn.models.push(Model {
            owner: 0,
            position: f32x3(pose.position),
            orientation: f32x4(pose.orientation),
            scale: f32x3(vector3(field(item, "scale"))?),
            colour: colour(field(item, "color"))?,
            own_colours: !boolean(item, "override_color")?,
            url: text(item, "url")?.to_string(),
            media_type: text(item, "media_type")?.to_string(),
            data: bytes(item, "data")?.into_owned(),
        });
    }
    Ok((
        id,
        Entity {
            frame_id,
            stamp,
            frame_locked: boolean(message, "frame_locked")?,
            expires_ns: (lifetime_ns != 0).then(|| received_ns.saturating_add(lifetime_ns)),
            drawn,
        },
    ))
}

/// A line's or triangles' vertices in the entity's frame, picked by `indices` when there
/// are any, with their colours; `None` when an index is past the end.
fn vertices(
    item: &Value,
    id: &str,
    problems: &mut Vec<String>,
) -> Result<Option<(Vec<f32>, VertexColours)>, SceneError> {
    let pose: Pose = geometry::unit(&pose(field(item, "pose"))?);
    let points = items(item, "points")?
        .iter()
        .map(|p| vector3(Some(p)))
        .collect::<Result<Vec<_>, _>>()?;
    let colours = items(item, "colors")?
        .iter()
        .map(|c| colour(Some(c)))
        .collect::<Result<Vec<_>, _>>()?;
    let base = colour(field(item, "color"))?;
    let indices = items(item, "indices")?;
    let order: Vec<usize> = if indices.is_empty() {
        (0..points.len()).collect()
    } else {
        let mut order = Vec::with_capacity(indices.len());
        for index in indices {
            let i = match index {
                Value::UInt(u) => usize::try_from(*u).unwrap_or(usize::MAX),
                Value::Int(i) => usize::try_from(*i).unwrap_or(usize::MAX),
                _ => {
                    return Err(crate::read::malformed(
                        "indices",
                        "holds something that is not an index",
                    ));
                }
            };
            if i >= points.len() {
                problems.push(format!(
                    "entity {id}: index {i} is past the {} points",
                    points.len()
                ));
                return Ok(None);
            }
            order.push(i);
        }
        order
    };
    let positions = order
        .iter()
        .flat_map(|&i| f32x3(geometry::apply(&pose, points[i])))
        .collect();
    let colours = if colours.is_empty() {
        VertexColours::One(base)
    } else {
        VertexColours::Each(
            order
                .iter()
                .map(|&i| colours.get(i).copied().unwrap_or(base))
                .collect(),
        )
    };
    Ok(Some((positions, colours)))
}

#[cfg(test)]
mod tests {
    use ::foxglove::messages as fox;

    use super::*;
    use crate::drawing::Rgba;
    use crate::testing::sdk;

    const NOW: i64 = 5_000;

    fn pose_at(x: f64, y: f64, z: f64) -> Option<fox::Pose> {
        Some(fox::Pose {
            position: Some(fox::Vector3 { x, y, z }),
            orientation: Some(fox::Quaternion {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
            }),
        })
    }

    fn red() -> Option<fox::Color> {
        Some(fox::Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        })
    }

    fn point(x: f64, y: f64, z: f64) -> fox::Point3 {
        fox::Point3 { x, y, z }
    }

    fn entity(id: &str) -> fox::SceneEntity {
        fox::SceneEntity {
            timestamp: Some(fox::Timestamp::new(10, 20)),
            frame_id: "base_link".into(),
            id: id.into(),
            ..Default::default()
        }
    }

    fn update(entities: Vec<fox::SceneEntity>, deletions: Vec<fox::SceneEntityDeletion>) -> Value {
        sdk(&fox::SceneUpdate {
            deletions,
            entities,
        })
    }

    fn held(entities: Vec<fox::SceneEntity>) -> Entities {
        let mut held = Entities::new();
        let problems = held.add_update(&update(entities, vec![]), NOW).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        held
    }

    #[test]
    fn add_update_should_draw_an_arrow_along_x_from_its_tail() {
        let mut e = entity("a");
        e.arrows.push(fox::ArrowPrimitive {
            pose: pose_at(1.0, 0.0, 0.0),
            shaft_length: 2.0,
            shaft_diameter: 0.5,
            head_length: 1.0,
            head_diameter: 1.0,
            color: red(),
        });

        let drawing = held(vec![e]).drawing(NOW);

        let parts = &drawing.groups[0].cylinders;
        assert_eq!(parts[0].position, [2.0, 0.0, 0.0]);
        assert_eq!(parts[0].scale, [0.5, 0.5, 2.0]);
        assert_eq!(parts[1].position, [3.5, 0.0, 0.0]);
        assert_eq!((parts[1].top, parts[1].scale[2]), (0.0, 1.0));
        assert_eq!(parts[0].colour, Rgba([255, 0, 0, 255]));
    }

    #[test]
    fn add_update_should_draw_a_cone_by_its_faces_scales() {
        let mut e = entity("c");
        e.cylinders.push(fox::CylinderPrimitive {
            pose: pose_at(0.0, 0.0, 1.0),
            size: Some(fox::Vector3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            }),
            bottom_scale: 1.0,
            top_scale: 0.25,
            color: red(),
        });

        let drawing = held(vec![e]).drawing(NOW);

        let cone = drawing.groups[0].cylinders[0];
        assert_eq!(
            (cone.scale, cone.bottom, cone.top),
            ([1.0, 2.0, 3.0], 1.0, 0.25)
        );
    }

    #[test]
    fn add_update_should_draw_cubes_and_spheres_by_size() {
        let mut e = entity("s");
        e.cubes.push(fox::CubePrimitive {
            pose: pose_at(1.0, 2.0, 3.0),
            size: Some(fox::Vector3 {
                x: 1.0,
                y: 1.0,
                z: 2.0,
            }),
            color: red(),
        });
        e.spheres.push(fox::SpherePrimitive {
            pose: pose_at(0.0, 0.0, 0.0),
            size: Some(fox::Vector3 {
                x: 0.5,
                y: 0.5,
                z: 0.5,
            }),
            color: None,
        });

        let drawing = held(vec![e]).drawing(NOW);

        let g = &drawing.groups[0];
        assert_eq!(g.cubes[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(g.cubes[0].scale, [1.0, 1.0, 2.0]);
        // A missing colour is opaque black, as Foxglove's normalizeColorRGBA has it.
        assert_eq!(g.spheres[0].colour, Rgba([0, 0, 0, 255]));
    }

    #[test]
    fn add_update_should_pick_line_points_and_colours_by_index() {
        let mut e = entity("l");
        e.lines.push(fox::LinePrimitive {
            r#type: 1,
            pose: pose_at(0.0, 0.0, 1.0),
            thickness: 3.0,
            scale_invariant: true,
            points: vec![point(0.0, 0.0, 0.0), point(1.0, 0.0, 0.0)],
            color: red(),
            colors: vec![fox::Color {
                r: 0.0,
                g: 0.0,
                b: 1.0,
                a: 1.0,
            }],
            indices: vec![1, 0, 1],
        });

        let drawing = held(vec![e]).drawing(NOW);

        let line = &drawing.groups[0].lines[0];
        assert_eq!(line.kind, LineKind::Loop);
        assert!(line.scale_invariant);
        assert_eq!(
            line.positions,
            [1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0]
        );
        let blue = Rgba([0, 0, 255, 255]);
        let red = Rgba([255, 0, 0, 255]);
        assert_eq!(line.colours, VertexColours::Each(vec![red, blue, red]));
    }

    #[test]
    fn add_update_should_refuse_a_line_with_an_index_past_its_points() {
        let mut e = entity("l");
        e.lines.push(fox::LinePrimitive {
            points: vec![point(0.0, 0.0, 0.0)],
            indices: vec![3],
            ..Default::default()
        });
        let mut entities = Entities::new();

        let problems = entities.add_update(&update(vec![e], vec![]), NOW).unwrap();

        assert_eq!(problems.len(), 1);
        assert!(entities.drawing(NOW).groups[0].lines.is_empty());
    }

    #[test]
    fn add_update_should_draw_triangles_three_points_each() {
        let mut e = entity("t");
        e.triangles.push(fox::TriangleListPrimitive {
            pose: pose_at(0.0, 0.0, 0.0),
            points: vec![
                point(0.0, 0.0, 0.0),
                point(1.0, 0.0, 0.0),
                point(0.0, 1.0, 0.0),
                point(5.0, 5.0, 5.0),
            ],
            color: red(),
            colors: vec![],
            indices: vec![],
        });
        let mut entities = Entities::new();

        let problems = entities.add_update(&update(vec![e], vec![]), NOW).unwrap();

        assert_eq!(problems.len(), 1);
        assert_eq!(
            entities.drawing(NOW).groups[0].triangles[0].positions.len(),
            9
        );
    }

    #[test]
    fn add_update_should_draw_text_and_models() {
        let mut e = entity("m");
        e.texts.push(fox::TextPrimitive {
            pose: pose_at(0.0, 0.0, 2.0),
            billboard: true,
            font_size: 12.0,
            scale_invariant: true,
            color: red(),
            text: "label".into(),
        });
        e.models.push(fox::ModelPrimitive {
            pose: pose_at(1.0, 0.0, 0.0),
            scale: Some(fox::Vector3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            }),
            color: red(),
            override_color: true,
            url: "package://robot/base.glb".into(),
            media_type: String::new(),
            data: Default::default(),
        });

        let drawing = held(vec![e]).drawing(NOW);

        let g = &drawing.groups[0];
        assert_eq!((g.texts[0].text.as_str(), g.texts[0].size), ("label", 12.0));
        assert!(g.texts[0].billboard && g.texts[0].scale_invariant);
        assert_eq!(g.models[0].url, "package://robot/base.glb");
        assert!(!g.models[0].own_colours);
    }

    #[test]
    fn add_update_should_replace_an_entity_with_the_same_id() {
        let mut first = entity("x");
        first.cubes.push(fox::CubePrimitive::default());
        let mut second = entity("x");
        second.spheres.push(fox::SpherePrimitive::default());
        let mut entities = held(vec![first]);

        entities
            .add_update(&update(vec![second], vec![]), NOW)
            .unwrap();

        let g = &entities.drawing(NOW).groups[0];
        assert!(g.cubes.is_empty());
        assert_eq!(g.spheres.len(), 1);
    }

    #[test]
    fn add_update_should_delete_by_id_before_adding() {
        let mut entities = held(vec![entity("a"), entity("b")]);
        let deletion = fox::SceneEntityDeletion {
            timestamp: None,
            r#type: 0,
            id: "a".into(),
        };

        entities
            .add_update(&update(vec![entity("a2")], vec![deletion]), NOW)
            .unwrap();

        assert_eq!(entities.held.keys().collect::<Vec<_>>(), ["a2", "b"]);
    }

    #[test]
    fn add_update_should_delete_all_then_add_the_messages_own_entities() {
        let mut entities = held(vec![entity("a"), entity("b")]);
        let deletion = fox::SceneEntityDeletion {
            timestamp: None,
            r#type: 1,
            id: String::new(),
        };

        entities
            .add_update(&update(vec![entity("c")], vec![deletion]), NOW)
            .unwrap();

        assert_eq!(entities.held.keys().collect::<Vec<_>>(), ["c"]);
    }

    #[test]
    fn drawing_should_leave_out_an_entity_whose_lifetime_has_run_out() {
        let mut e = entity("brief");
        e.lifetime = Some(fox::Duration::new(1, 0));
        e.cubes.push(fox::CubePrimitive::default());
        let entities = held(vec![e]);

        assert_eq!(entities.drawing(NOW + 1_000_000_000).groups.len(), 1);
        assert!(entities.drawing(NOW + 1_000_000_001).groups.is_empty());
    }

    #[test]
    fn drawing_should_group_entities_by_frame_and_say_which_drew_what() {
        let mut a = entity("a");
        a.cubes.push(fox::CubePrimitive::default());
        let mut b = entity("b");
        b.cubes.push(fox::CubePrimitive::default());
        let mut locked = entity("c");
        locked.frame_locked = true;

        let drawing = held(vec![a, b, locked]).drawing(NOW);

        assert_eq!(drawing.groups.len(), 2);
        let g = &drawing.groups[0];
        assert_eq!(g.owners, ["a", "b"]);
        assert_eq!(g.cubes.iter().map(|c| c.owner).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(g.stamp, Time { sec: 10, nsec: 20 });
        assert!(drawing.groups[1].frame_locked);
    }
}
