//! What a vision service found in 3D, as a recording holds it: Foxglove's own
//! `foxglove.SceneUpdate` for the objects, and `foxglove.PointCloud` for their points,
//! so a recording's segments show in Foxglove's 3D panel.
//!
//! Each answer kept is two messages at the same log time:
//!
//! - on `/segments/<camera>`, a scene update that first takes away everything the
//!   last one showed, then gives one entity per object, numbered in the order the
//!   service gave them: a cube for each box and a sphere for each ball (a capsule is
//!   drawn as a cylinder, which Foxglove has and capsules it has not), and its label
//!   as text above it, in metres as Foxglove measures. The entity's metadata holds
//!   what Foxglove's shapes cannot: the label, the service, and the shapes exactly as
//!   the machine described them (`geometries`, millimetres, JSON), which is what is
//!   read back.
//! - on `/segment_points/<camera>`, every object's points in one cloud, each with the
//!   number of its object in a field called `object`, which Foxglove can colour by.

use std::collections::BTreeMap;

use disrupt_engine::cloud::{Cloud, Points};
use disrupt_engine::segments::Segment;
use disrupt_machine::{Geometry, Placement, Segments, Shape};
use serde::{Deserialize, Serialize};

use crate::cloud::CloudMessage;
use crate::format::{Kind, log_time};

/// The topics the objects are written under, one per camera: `/segments/<camera>`.
pub(crate) const SEGMENTS: &str = "/segments/";
/// The topics their points are written under: `/segment_points/<camera>`.
pub(crate) const SEGMENT_POINTS: &str = "/segment_points/";
/// The field of a point that says which object it belongs to.
const OBJECT: &str = "object";

/// Foxglove's scene update, with the primitives this module writes spelled out.
pub(crate) const SCENE_UPDATE: Kind = Kind {
    name: "foxglove.SceneUpdate",
    schema: r##"{"type":"object","$defs":{"time":{"type":"object","properties":{"sec":{"type":"integer","minimum":0},"nsec":{"type":"integer","minimum":0,"maximum":999999999}}},"vector3":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"}}},"pose":{"type":"object","properties":{"position":{"$ref":"#/$defs/vector3"},"orientation":{"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},"z":{"type":"number"},"w":{"type":"number"}}}}},"color":{"type":"object","properties":{"r":{"type":"number"},"g":{"type":"number"},"b":{"type":"number"},"a":{"type":"number"}}},"shape":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"size":{"$ref":"#/$defs/vector3"},"color":{"$ref":"#/$defs/color"}}}},"properties":{"deletions":{"type":"array","items":{"type":"object","properties":{"timestamp":{"$ref":"#/$defs/time"},"type":{"type":"integer","description":"0 MATCHING_ID, 1 ALL"},"id":{"type":"string"}}}},"entities":{"type":"array","items":{"type":"object","properties":{"timestamp":{"$ref":"#/$defs/time"},"frame_id":{"type":"string"},"id":{"type":"string"},"lifetime":{"type":"object","properties":{"sec":{"type":"integer"},"nsec":{"type":"integer"}}},"frame_locked":{"type":"boolean"},"metadata":{"type":"array","items":{"type":"object","properties":{"key":{"type":"string"},"value":{"type":"string"}}}},"arrows":{"type":"array"},"cubes":{"type":"array","items":{"$ref":"#/$defs/shape"}},"spheres":{"type":"array","items":{"$ref":"#/$defs/shape"}},"cylinders":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"size":{"$ref":"#/$defs/vector3"},"bottom_scale":{"type":"number"},"top_scale":{"type":"number"},"color":{"$ref":"#/$defs/color"}}}},"lines":{"type":"array"},"triangles":{"type":"array"},"texts":{"type":"array","items":{"type":"object","properties":{"pose":{"$ref":"#/$defs/pose"},"billboard":{"type":"boolean"},"font_size":{"type":"number"},"scale_invariant":{"type":"boolean"},"color":{"$ref":"#/$defs/color"},"text":{"type":"string"}}}},"models":{"type":"array"}}}}}}"##,
};

/// Foxglove's deletion of every entity the topic showed before.
const DELETE_ALL: u8 = 1;
/// Metres in a millimetre: the machine measures in millimetres, Foxglove in metres.
const METRES: f64 = 1e-3;

/// How the objects look in Foxglove: indigo, a little see-through, as the app marks
/// what a service found. Their labels are near-black.
const SHAPE: Colour = Colour {
    r: 0.31,
    g: 0.27,
    b: 0.9,
    a: 0.35,
};
const TEXT: Colour = Colour {
    r: 0.09,
    g: 0.09,
    b: 0.11,
    a: 1.0,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Time {
    sec: u64,
    nsec: u32,
}

impl Time {
    fn of(t_ns: i64) -> Self {
        let t = log_time(t_ns);
        Self {
            sec: t / 1_000_000_000,
            // Below a billion, so it fits.
            nsec: u32::try_from(t % 1_000_000_000).unwrap_or(0),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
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
    /// `at`, in metres.
    fn of(at: &Placement) -> Self {
        let r = &at.rotation;
        Self {
            position: Vector {
                x: at.x * METRES,
                y: at.y * METRES,
                z: at.z * METRES,
            },
            orientation: Quaternion {
                x: r.x,
                y: r.y,
                z: r.z,
                w: r.w,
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
struct Deletion {
    timestamp: Time,
    #[serde(rename = "type")]
    kind: u8,
    id: String,
}

/// One object, in Foxglove's form. The primitives are written for Foxglove; only the
/// frame, the number and the metadata are read back.
#[derive(Debug, Serialize, Deserialize)]
struct Entity {
    #[serde(skip_deserializing, default = "no_time")]
    timestamp: Time,
    frame_id: String,
    id: String,
    #[serde(skip_deserializing, default = "no_time")]
    lifetime: Time,
    #[serde(skip_deserializing)]
    frame_locked: bool,
    metadata: Vec<KeyValue>,
    #[serde(skip_deserializing)]
    arrows: Vec<()>,
    #[serde(skip_deserializing)]
    cubes: Vec<Primitive>,
    #[serde(skip_deserializing)]
    spheres: Vec<Primitive>,
    #[serde(skip_deserializing)]
    cylinders: Vec<Cylinder>,
    #[serde(skip_deserializing)]
    lines: Vec<()>,
    #[serde(skip_deserializing)]
    triangles: Vec<()>,
    #[serde(skip_deserializing)]
    texts: Vec<Text>,
    #[serde(skip_deserializing)]
    models: Vec<()>,
}

fn no_time() -> Time {
    Time { sec: 0, nsec: 0 }
}

/// What one service found in one camera's view, as Foxglove's scene update.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SceneMessage {
    #[serde(skip_deserializing)]
    deletions: Vec<Deletion>,
    entities: Vec<Entity>,
}

impl SceneMessage {
    /// What `segments` found at `t_ns`.
    pub(crate) fn new(t_ns: i64, segments: &Segments) -> Self {
        let timestamp = Time::of(t_ns);
        let entities = segments
            .objects
            .iter()
            .enumerate()
            .map(|(i, object)| entity(timestamp, i, &segments.service, object))
            .collect();
        Self {
            deletions: vec![Deletion {
                timestamp,
                kind: DELETE_ALL,
                id: String::new(),
            }],
            entities,
        }
    }
}

fn entity(timestamp: Time, i: usize, service: &str, object: &Segment<Geometry>) -> Entity {
    let mut cubes = Vec::new();
    let mut spheres = Vec::new();
    let mut cylinders = Vec::new();
    let mut texts = Vec::new();
    for geometry in &object.geometries {
        let pose = || Pose::of(&geometry.center);
        let size = |x: f64, y: f64, z: f64| Vector {
            x: x * METRES,
            y: y * METRES,
            z: z * METRES,
        };
        let top = match geometry.shape {
            Shape::Box { x, y, z } => {
                cubes.push(Primitive {
                    pose: pose(),
                    size: size(x, y, z),
                    color: SHAPE,
                });
                z / 2.0
            }
            Shape::Sphere { radius } => {
                let d = radius * 2.0;
                spheres.push(Primitive {
                    pose: pose(),
                    size: size(d, d, d),
                    color: SHAPE,
                });
                radius
            }
            Shape::Capsule { radius, length } => {
                let d = radius * 2.0;
                cylinders.push(Cylinder {
                    pose: pose(),
                    size: size(d, d, length),
                    bottom_scale: 1.0,
                    top_scale: 1.0,
                    color: SHAPE,
                });
                length / 2.0
            }
            Shape::Mesh { .. } | Shape::Points => 0.0,
        };
        if !object.label.is_empty() {
            // Above the shape's top as it stands unturned, near enough for a label.
            let mut above = Pose::of(&geometry.center);
            above.position.z += top * METRES;
            texts.push(Text {
                pose: above,
                billboard: true,
                font_size: 12.0,
                scale_invariant: true,
                color: TEXT,
                text: object.label.clone(),
            });
        }
    }
    let pair = |key: &str, value: String| KeyValue {
        key: key.to_owned(),
        value,
    };
    Entity {
        timestamp,
        frame_id: object.frame.clone(),
        id: i.to_string(),
        // Zero lives until the next update takes it away.
        lifetime: no_time(),
        frame_locked: true,
        metadata: vec![
            pair("label", object.label.clone()),
            pair("service", service.to_owned()),
            pair("points", object.cloud.len().to_string()),
            // Shapes are plain numbers and strings, which always serialise.
            pair(
                "geometries",
                serde_json::to_string(&object.geometries).unwrap_or_default(),
            ),
        ],
        arrows: Vec::new(),
        cubes,
        spheres,
        cylinders,
        lines: Vec::new(),
        triangles: Vec::new(),
        texts,
        models: Vec::new(),
    }
}

/// Every object's points in one cloud, each with the number of its object, in the
/// frame of the first object, or `camera`'s when there are none.
pub(crate) fn points_message(t_ns: i64, camera: &str, segments: &Segments) -> CloudMessage {
    let coloured = segments
        .objects
        .iter()
        .all(|o| o.cloud.points().colours.is_some() || o.cloud.is_empty());
    let mut positions = Vec::with_capacity(segments.points());
    let mut colours = coloured.then(|| Vec::with_capacity(segments.points()));
    let mut objects = Vec::with_capacity(segments.points());
    for (i, object) in segments.objects.iter().enumerate() {
        let points = object.cloud.points();
        positions.extend_from_slice(&points.positions);
        if let (Some(colours), Some(own)) = (colours.as_mut(), points.colours.as_ref()) {
            colours.extend_from_slice(own);
        }
        // Far fewer than four billion objects.
        let number = u32::try_from(i).unwrap_or(u32::MAX);
        objects.extend(std::iter::repeat_n(number, points.positions.len()));
    }
    let frame = segments
        .objects
        .first()
        .map_or(camera, |o| o.frame.as_str());
    CloudMessage::with_index(
        t_ns,
        frame,
        &Points { positions, colours },
        Some((OBJECT, &objects)),
    )
}

/// The objects written at one moment, read back from the scene update and the cloud
/// beside it, or `None` when the scene update is not one this app wrote. Points with
/// no object of theirs are dropped; with no cloud, every object has none.
pub(crate) fn read_back(scene: &SceneMessage, points: Option<&CloudMessage>) -> Option<Segments> {
    let mut entities: Vec<(usize, &Entity)> = scene
        .entities
        .iter()
        .map(|e| e.id.parse().ok().map(|i| (i, e)))
        .collect::<Option<_>>()?;
    entities.sort_by_key(|(i, _)| *i);
    let all = points.and_then(|p| Some((p.points()?, p.index(OBJECT)?)));
    let mut service = String::new();
    let objects = entities
        .into_iter()
        .map(|(i, entity)| {
            let said = |key: &str| {
                entity
                    .metadata
                    .iter()
                    .find(|kv| kv.key == key)
                    .map(|kv| kv.value.as_str())
            };
            if service.is_empty() {
                said("service").unwrap_or_default().clone_into(&mut service);
            }
            let geometries: Vec<Geometry> = serde_json::from_str(said("geometries")?).ok()?;
            let own = all.as_ref().map_or_else(
                || Points {
                    positions: Vec::new(),
                    colours: None,
                },
                |(points, index)| of_object(points, index, i),
            );
            Some(Segment {
                label: said("label").unwrap_or_default().to_owned(),
                frame: entity.frame_id.clone(),
                geometries,
                cloud: std::sync::Arc::new(Cloud::new(own).ok()?),
            })
        })
        .collect::<Option<_>>()?;
    Some(Segments { service, objects })
}

/// The points of `all` whose number in `index` is `object`'s.
fn of_object(all: &Points, index: &[u32], object: usize) -> Points {
    let mine: Vec<usize> = index
        .iter()
        .enumerate()
        .filter(|(_, n)| usize::try_from(**n).is_ok_and(|n| n == object))
        .map(|(i, _)| i)
        .collect();
    Points {
        positions: mine.iter().map(|&i| all.positions[i]).collect(),
        // An object with no points has no colours either, as it was written.
        colours: all
            .colours
            .as_ref()
            .filter(|_| !mine.is_empty())
            .map(|c| mine.iter().map(|&i| c[i]).collect()),
    }
}

/// The metadata of each segments channel: none.
pub(crate) fn no_metadata() -> BTreeMap<String, String> {
    BTreeMap::new()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use disrupt_machine::Rotation;

    use super::*;

    fn cloud(positions: Vec<[f32; 3]>, colour: Option<[u8; 3]>) -> Arc<Cloud> {
        let colours = colour.map(|c| vec![c; positions.len()]);
        Arc::new(Cloud::new(Points { positions, colours }).expect("pairs"))
    }

    fn boxed(z: f64) -> Geometry {
        Geometry {
            label: "crate".to_owned(),
            center: Placement {
                x: 100.0,
                y: -50.0,
                z,
                rotation: Rotation {
                    w: 0.5_f64.sqrt(),
                    x: 0.0,
                    y: 0.0,
                    z: 0.5_f64.sqrt(),
                },
            },
            shape: Shape::Box {
                x: 200.0,
                y: 100.0,
                z: 40.0,
            },
        }
    }

    fn found(colour: Option<[u8; 3]>) -> Segments {
        Segments {
            service: "segmenter".to_owned(),
            objects: vec![
                Segment {
                    label: "crate".to_owned(),
                    frame: "cam".to_owned(),
                    geometries: vec![boxed(600.0)],
                    cloud: cloud(vec![[0.1, -0.05, 0.6], [0.2, -0.05, 0.6]], colour),
                },
                Segment {
                    label: String::new(),
                    frame: "cam".to_owned(),
                    geometries: vec![Geometry {
                        label: String::new(),
                        center: Placement {
                            x: 0.0,
                            y: 0.0,
                            z: 500.0,
                            rotation: Rotation::NONE,
                        },
                        shape: Shape::Sphere { radius: 40.0 },
                    }],
                    cloud: cloud(vec![[0.0, 0.0, 0.5]], colour),
                },
            ],
        }
    }

    fn json(value: &impl Serialize) -> serde_json::Value {
        serde_json::to_value(value).expect("serialises")
    }

    fn written_and_read(segments: &Segments) -> Option<Segments> {
        let scene: SceneMessage =
            serde_json::from_value(json(&SceneMessage::new(5, segments))).expect("reads");
        let points: CloudMessage =
            serde_json::from_value(json(&points_message(5, "cam", segments))).expect("reads");
        read_back(&scene, Some(&points))
    }

    #[test]
    fn segments_should_be_read_back_as_they_were_written() {
        let segments = found(Some([194, 65, 12]));

        assert_eq!(written_and_read(&segments), Some(segments));
    }

    #[test]
    fn segments_with_no_colour_should_be_read_back_with_none() {
        let segments = found(None);

        assert_eq!(written_and_read(&segments), Some(segments));
    }

    #[test]
    fn segments_with_no_points_message_should_be_read_back_with_no_points() {
        let segments = found(None);
        let scene: SceneMessage =
            serde_json::from_value(json(&SceneMessage::new(5, &segments))).expect("reads");

        let back = read_back(&scene, None).expect("reads");

        assert_eq!(
            back.objects
                .iter()
                .map(|o| (o.label.as_str(), o.cloud.len()))
                .collect::<Vec<_>>(),
            [("crate", 0), ("", 0)]
        );
    }

    #[test]
    fn a_scene_update_should_take_away_what_the_last_one_showed() {
        let written = json(&SceneMessage::new(1_500_000_000, &found(None)));

        assert_eq!(
            written["deletions"],
            serde_json::json!([{ "timestamp": { "sec": 1, "nsec": 500_000_000 }, "type": 1, "id": "" }])
        );
    }

    #[test]
    fn a_box_should_be_a_cube_in_metres_for_foxglove() {
        let written = json(&SceneMessage::new(0, &found(None)));

        let cube = &written["entities"][0]["cubes"][0];
        assert_eq!(
            (
                &cube["size"],
                &cube["pose"]["position"],
                &written["entities"][0]["frame_id"]
            ),
            (
                &serde_json::json!({ "x": 0.2, "y": 0.1, "z": 0.04 }),
                &serde_json::json!({ "x": 0.1, "y": -0.05, "z": 0.6 }),
                &serde_json::json!("cam")
            )
        );
    }

    #[test]
    fn a_labelled_object_should_have_its_label_above_it_for_foxglove() {
        let written = json(&SceneMessage::new(0, &found(None)));

        let text = &written["entities"][0]["texts"][0];
        assert_eq!(
            (&text["text"], &text["pose"]["position"]["z"]),
            (&serde_json::json!("crate"), &serde_json::json!(0.62))
        );
        assert_eq!(written["entities"][1]["texts"], serde_json::json!([]));
    }

    #[test]
    fn a_sphere_should_be_a_ball_its_diameter_across_for_foxglove() {
        let written = json(&SceneMessage::new(0, &found(None)));

        assert_eq!(
            written["entities"][1]["spheres"][0]["size"],
            serde_json::json!({ "x": 0.08, "y": 0.08, "z": 0.08 })
        );
    }

    #[test]
    fn each_point_should_say_which_object_it_belongs_to() {
        let message = points_message(0, "cam", &found(None));

        assert_eq!(message.index(OBJECT), Some(vec![0, 0, 1]));
    }

    #[test]
    fn a_scene_update_of_another_app_should_not_be_read() {
        let scene: SceneMessage = serde_json::from_value(serde_json::json!({
            "deletions": [], "entities": [{ "frame_id": "cam", "id": "box", "metadata": [] }]
        }))
        .expect("reads");

        assert_eq!(read_back(&scene, None), None);
    }
}
