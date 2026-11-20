//! What a program drew, as the Scene draws it, read from Viam's own messages.
//!
//! An entity arrives as Viam's `common.v1.Transform` (a box, ball, capsule, mesh or
//! point cloud at a pose in a named frame) or the visualizer's `draw.v1.Drawing` (a
//! line, points, arrows, a NURBS curve or a 3D model). Both become one [`Entity`]:
//! where it is, relative to which frame, what shape, and in what colours. Poses and
//! sizes stay as Viam gives them, millimetres and orientation vectors in degrees, so
//! the numbers the Scene shows are the caller's.
//!
//! Points are the one thing kept apart: a cloud can hold millions, so they are decoded
//! once into [`Points`] in metres, as a camera's are, and thinned for each view like a
//! camera's ([`disrupt_engine::cloud`]). A transform's cloud comes as a PCD file in
//! metres; a drawing's points come as 32-bit floats in millimetres.
//!
//! What Viam's own page does, followed here: a shape's `center` places a box, ball or
//! capsule within its frame, but not points, lines or arrows, which are placed by the
//! entity's pose alone (`src/lib/components/Entities/` in viamrobotics/visualization).

use base64::Engine as _;
use disrupt_engine::cloud::Points;
use serde::{Deserialize, Serialize};

use crate::proto::draw::v1 as draw;
use crate::proto::viam::common::v1 as common;
use crate::{MOST_LINE_POINTS, Refusal};

/// The frame an entity with no parent named is placed in.
pub const WORLD: &str = "world";

/// Viam's pose: millimetres, and an orientation vector with a turn about it in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    /// Millimetres.
    pub x: f64,
    /// Millimetres.
    pub y: f64,
    /// Millimetres.
    pub z: f64,
    /// The direction the frame's z axis points.
    pub o_x: f64,
    /// See `o_x`.
    pub o_y: f64,
    /// See `o_x`.
    pub o_z: f64,
    /// Degrees turned about that direction.
    pub theta: f64,
}

impl Pose {
    /// Where the frame itself is: nowhere along, pointing up, not turned.
    pub const ORIGIN: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        o_x: 0.0,
        o_y: 0.0,
        o_z: 1.0,
        theta: 0.0,
    };

    fn of(pose: Option<&common::Pose>) -> Self {
        pose.map_or(Self::ORIGIN, |p| Self {
            x: p.x,
            y: p.y,
            z: p.z,
            o_x: p.o_x,
            o_y: p.o_y,
            o_z: p.o_z,
            theta: p.theta,
        })
    }
}

/// What an entity is, and its size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    /// A box, by its full size along each axis, in millimetres.
    Box {
        /// Millimetres.
        x: f64,
        /// Millimetres.
        y: f64,
        /// Millimetres.
        z: f64,
    },
    /// A ball.
    Sphere {
        /// Millimetres.
        radius: f64,
    },
    /// A cylinder with rounded ends, along z.
    Capsule {
        /// Millimetres.
        radius: f64,
        /// End to end, ends included, in millimetres.
        length: f64,
    },
    /// Points, fetched on their own and thinned for the view.
    Points {
        /// The points received.
        count: usize,
        /// The points the caller said it would send, which is more than `count` while
        /// a cloud sent in chunks is still arriving.
        total: usize,
        /// How large the caller asked each point to be drawn, in millimetres, or null
        /// for a cloud, whose points have no size.
        size: Option<f32>,
    },
    /// A line through points in order.
    Line {
        /// x, y and z of each point in turn, millimetres.
        positions: Vec<f32>,
        /// How thick the caller asked the line to be, in millimetres.
        width: f32,
        /// How large the dot at each point is, in millimetres.
        dot_size: f32,
    },
    /// Arrows, each from a point along a direction.
    Arrows {
        /// x, y and z in millimetres, then the direction's x, y and z, for each arrow.
        poses: Vec<f32>,
    },
    /// A mesh, which the Scene does not draw.
    Mesh {
        /// What it is, such as `ply`.
        content_type: String,
    },
    /// A NURBS curve, which the Scene does not draw.
    Nurbs,
    /// A 3D model, such as glTF, which the Scene does not draw.
    Model,
    /// A frame with no shape: a place other entities can be drawn in.
    Frame,
}

impl Shape {
    /// Whether the Scene draws it.
    pub fn drawn(&self) -> bool {
        !matches!(self, Self::Mesh { .. } | Self::Nurbs | Self::Model)
    }
}

/// One thing a program drew. Read back from JSON it is as a recording kept it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    /// Viam's id for it, 32 hexadecimal digits.
    pub uuid: String,
    /// Its own name, which other entities can name as their parent.
    pub name: String,
    /// The frame it is placed in: one of the machine's, another entity's, or `world`.
    pub parent: String,
    /// Where it is in its parent.
    pub pose: Pose,
    /// Where its shape is centred within it.
    pub center: Pose,
    /// What it is.
    pub shape: Shape,
    /// Red, green and blue, a byte each: one colour, one per point of a line or arrow,
    /// or none to use the Scene's own. A cloud's colours for each point travel with its
    /// points.
    pub colours: Vec<u8>,
    /// How opaque it is, 0 to 255.
    pub opacity: u8,
    /// The caller asked for it not to be shown.
    pub invisible: bool,
    /// The caller asked for its axes to be shown.
    pub axes: bool,
    /// Whether it came as a `Drawing` rather than a `Transform`, which `RemoveAllDrawings`
    /// and `RemoveAllTransforms` tell apart.
    pub drawing: bool,
    /// The store's revision when it last changed: a renderer draws it again when this
    /// does.
    pub revision: u64,
    /// When it last changed, nanoseconds since 1970, as a decimal string.
    pub t_ns: String,
}

/// An entity as a program sent it, without the bytes of its points.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    Transform(common::Transform),
    Drawing(draw::Drawing),
}

impl Source {
    pub(crate) fn uuid(&self) -> &[u8] {
        match self {
            Self::Transform(t) => &t.uuid,
            Self::Drawing(d) => &d.uuid,
        }
    }

    pub(crate) fn set_uuid(&mut self, uuid: [u8; 16]) {
        let uuid = bytes::Bytes::copy_from_slice(&uuid);
        match self {
            Self::Transform(t) => t.uuid = uuid,
            Self::Drawing(d) => d.uuid = uuid,
        }
    }

    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Transform(t) => &t.reference_frame,
            Self::Drawing(d) => &d.reference_frame,
        }
    }

    pub(crate) fn is_drawing(&self) -> bool {
        matches!(self, Self::Drawing(_))
    }
}

/// How a drawing sent in chunks is coming along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunking {
    /// The points the caller said it would send.
    pub total: usize,
}

/// An entity read from what a program sent: the parts a renderer is told about, its
/// points if it has any, and the message it came in with those points taken out.
#[derive(Debug, Clone)]
pub(crate) struct Read {
    pub source: Source,
    pub entity: Entity,
    pub points: Option<Points>,
    pub chunking: Option<Chunking>,
}

/// Millimetres in a metre: a drawing's points come in millimetres, clouds are kept in
/// metres.
const MILLIMETRES: f32 = 1000.0;

/// The bytes of a stride of 32-bit floats per point: x, y and z.
const XYZ: u32 = 12;

/// Reads `source` into what the Scene draws. CPU work: a cloud of a million points
/// takes milliseconds, so run it on a blocking thread.
pub(crate) fn read(mut source: Source) -> Result<Read, Refusal> {
    let read = match &mut source {
        Source::Transform(t) => read_transform(t)?,
        Source::Drawing(d) => read_drawing(d)?,
    };
    let (entity, points, chunking) = read;
    Ok(Read {
        source,
        entity,
        points,
        chunking,
    })
}

type Parts = (Entity, Option<Points>, Option<Chunking>);

fn parent_of(pose: Option<&common::PoseInFrame>) -> String {
    match pose.map(|p| p.reference_frame.as_str()) {
        None | Some("") => WORLD.to_owned(),
        Some(parent) => parent.to_owned(),
    }
}

fn entity(name: &str, pose: Option<&common::PoseInFrame>, shape: Shape, look: Look) -> Entity {
    Entity {
        uuid: String::new(),
        name: name.to_owned(),
        parent: parent_of(pose),
        pose: Pose::of(pose.and_then(|p| p.pose.as_ref())),
        center: Pose::ORIGIN,
        shape,
        colours: look.colours,
        opacity: look.opacities.first().copied().unwrap_or(u8::MAX),
        invisible: look.invisible,
        axes: look.axes,
        drawing: false,
        revision: 0,
        t_ns: String::new(),
    }
}

/// The colours and visibility the caller gave.
#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    colours: Vec<u8>,
    opacities: Vec<u8>,
    axes: bool,
    invisible: bool,
}

/// A transform's metadata is an untyped struct, which Viam's client fills with its
/// colours and opacities as base64 (`MetadataToStruct` in its `draw/transform.go`).
fn look_of_struct(metadata: Option<&prost_types::Struct>) -> Result<Look, Refusal> {
    use prost_types::value::Kind;
    let Some(fields) = metadata.map(|m| &m.fields) else {
        return Ok(Look::default());
    };
    let bytes = |key: &str| -> Result<Vec<u8>, Refusal> {
        match fields.get(key).and_then(|v| v.kind.as_ref()) {
            Some(Kind::StringValue(text)) => base64::engine::general_purpose::STANDARD
                .decode(text)
                .map_err(|_| Refusal::invalid(format!("metadata.{key} is not base64"))),
            _ => Ok(Vec::new()),
        }
    };
    let flag = |key: &str| {
        matches!(
            fields.get(key).and_then(|v| v.kind.as_ref()),
            Some(Kind::BoolValue(true))
        )
    };
    Ok(Look {
        colours: whole_colours(bytes("colors")?),
        opacities: bytes("opacities")?,
        axes: flag("show_axes_helper"),
        invisible: flag("invisible"),
    })
}

fn look_of(metadata: Option<&draw::Metadata>) -> Look {
    metadata.map_or_else(Look::default, |m| Look {
        colours: whole_colours(m.colors.clone().unwrap_or_default().to_vec()),
        opacities: m.opacities.clone().unwrap_or_default().to_vec(),
        axes: m.show_axes_helper.unwrap_or(false),
        invisible: m.invisible.unwrap_or(false),
    })
}

/// Colours three bytes at a time; a stray byte or two at the end is no colour.
fn whole_colours(mut colours: Vec<u8>) -> Vec<u8> {
    colours.truncate(colours.len() / 3 * 3);
    colours
}

fn read_transform(t: &mut common::Transform) -> Result<Parts, Refusal> {
    use common::geometry::GeometryType;
    let look = look_of_struct(t.metadata.as_ref())?;
    let pose = t.pose_in_observer_frame.as_ref();
    let Some(geometry) = t.physical_object.as_mut() else {
        return Ok((
            entity(&t.reference_frame, pose, Shape::Frame, look),
            None,
            None,
        ));
    };
    let center = Pose::of(geometry.center.as_ref());
    let (shape, points) = match geometry.geometry_type.as_mut() {
        None => (Shape::Frame, None),
        Some(GeometryType::Box(b)) => {
            let dims = b.dims_mm.clone().unwrap_or_default();
            (
                Shape::Box {
                    x: dims.x,
                    y: dims.y,
                    z: dims.z,
                },
                None,
            )
        }
        Some(GeometryType::Sphere(s)) => (
            Shape::Sphere {
                radius: s.radius_mm,
            },
            None,
        ),
        Some(GeometryType::Capsule(c)) => (
            Shape::Capsule {
                radius: c.radius_mm,
                length: c.length_mm,
            },
            None,
        ),
        Some(GeometryType::Mesh(m)) => {
            // Not drawn, so not kept.
            m.mesh = bytes::Bytes::new();
            (
                Shape::Mesh {
                    content_type: m.content_type.clone(),
                },
                None,
            )
        }
        Some(GeometryType::Pointcloud(cloud)) => {
            // Kept apart from the message once read, so an update that leaves the shape
            // alone finds none here.
            let points = if cloud.point_cloud.is_empty() {
                Points::default()
            } else {
                disrupt_engine::pcd::decode_pcd(&cloud.point_cloud)
                    .map_err(|e| Refusal::invalid(format!("{} is {}", t.reference_frame, e.what)))?
            };
            // Kept as points instead.
            cloud.point_cloud = bytes::Bytes::new();
            let count = points.positions.len();
            (
                Shape::Points {
                    count,
                    total: count,
                    size: None,
                },
                Some(points),
            )
        }
    };
    let mut drawn = entity(&t.reference_frame, pose, shape, look);
    // Viam's page centres shapes, not clouds.
    if points.is_none() {
        drawn.center = center;
    }
    let points = points.map(|p| colour_points(p, &mut drawn.colours));
    Ok((drawn, points, None))
}

fn read_drawing(d: &mut draw::Drawing) -> Result<Parts, Refusal> {
    use draw::shape::GeometryType;
    let look = look_of(d.metadata.as_ref());
    let chunks = d.metadata.as_ref().and_then(|m| m.chunks.clone());
    let pose = d.pose_in_observer_frame.as_ref();
    let Some(shape) = d.physical_object.as_mut() else {
        let mut drawn = entity(&d.reference_frame, pose, Shape::Frame, look);
        drawn.drawing = true;
        return Ok((drawn, None, None));
    };
    let center = Pose::of(shape.center.as_ref());
    let name = d.reference_frame.as_str();
    let mut points = None;
    let mut chunking = None;
    let kind = match shape.geometry_type.as_mut() {
        None => Shape::Frame,
        Some(GeometryType::Points(p)) => {
            let positions = floats(&p.positions, name, 3)?;
            let count = positions.len() / 3;
            let total = match &chunks {
                Some(chunks) => {
                    if chunks.stride != XYZ {
                        return Err(Refusal::invalid(format!(
                            "{name} comes in chunks of {} bytes a point, where 12 was expected",
                            chunks.stride
                        )));
                    }
                    let total = chunks.total as usize;
                    chunking = Some(Chunking { total });
                    total.max(count)
                }
                None => count,
            };
            points = Some(points_in_metres(&positions));
            p.positions = bytes::Bytes::new();
            Shape::Points {
                count,
                total,
                size: Some(p.point_size.unwrap_or(DEFAULT_POINT_SIZE)),
            }
        }
        Some(GeometryType::Line(line)) => {
            let positions = floats(&line.positions, name, 3)?;
            if positions.len() / 3 > MOST_LINE_POINTS {
                return Err(too_many(name, positions.len() / 3));
            }
            Shape::Line {
                positions,
                width: line.line_width.unwrap_or(DEFAULT_LINE_WIDTH),
                dot_size: line.dot_size.unwrap_or(DEFAULT_DOT_SIZE),
            }
        }
        Some(GeometryType::Arrows(arrows)) => {
            let poses = floats(&arrows.poses, name, 6)?;
            if poses.len() / 6 > MOST_LINE_POINTS {
                return Err(too_many(name, poses.len() / 6));
            }
            Shape::Arrows { poses }
        }
        Some(GeometryType::Model(model)) => {
            // Not drawn, so its files are not kept.
            model.assets.clear();
            Shape::Model
        }
        Some(GeometryType::Nurbs(_)) => Shape::Nurbs,
    };
    let mut drawn = entity(name, pose, kind, look);
    drawn.drawing = true;
    if points.is_none() {
        drawn.center = center;
    }
    let points = points.map(|p| colour_points(p, &mut drawn.colours));
    Ok((drawn, points, chunking))
}

/// What Viam's client draws a point as when not told, in millimetres
/// (`draw.DefaultPointSize`).
const DEFAULT_POINT_SIZE: f32 = 10.0;
/// What Viam's client draws a line as when not told, in millimetres.
const DEFAULT_LINE_WIDTH: f32 = 5.0;
/// What Viam's client draws a line's dots as when not told, in millimetres.
const DEFAULT_DOT_SIZE: f32 = 10.0;

fn too_many(name: &str, count: usize) -> Refusal {
    Refusal::exhausted(format!(
        "{name} has {count} points; the Scene draws lines and arrows of at most {MOST_LINE_POINTS}"
    ))
}

/// How many colours `source`'s metadata gives.
pub(crate) fn given_colours(source: &Source) -> Result<usize, Refusal> {
    Ok(match source {
        Source::Transform(t) => look_of_struct(t.metadata.as_ref())?.colours.len() / 3,
        Source::Drawing(d) => look_of(d.metadata.as_ref()).colours.len() / 3,
    })
}

/// Little-endian 32-bit floats, `per` to each element.
pub(crate) fn floats(bytes: &[u8], name: &str, per: usize) -> Result<Vec<f32>, Refusal> {
    if !bytes.len().is_multiple_of(4 * per) {
        return Err(Refusal::invalid(format!(
            "{name} has {} bytes of positions, which is not a whole number of {per} 32-bit floats",
            bytes.len()
        )));
    }
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect())
}

/// Points given in millimetres, as kept: in metres.
pub(crate) fn points_in_metres(positions: &[f32]) -> Points {
    Points {
        positions: positions
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| [p[0] / MILLIMETRES, p[1] / MILLIMETRES, p[2] / MILLIMETRES])
            .collect(),
        colours: None,
    }
}

/// Gives `points` the caller's colours: one for all of them stays with the entity, one
/// for each point goes with the points, and any other number is a palette taken in
/// turn, as Viam's client takes one. With none, a cloud keeps its own.
pub(crate) fn colour_points(mut points: Points, colours: &mut Vec<u8>) -> Points {
    let given = colours.len() / 3;
    let count = points.positions.len();
    if given == 0 {
        return points;
    }
    if given == 1 && count != 1 {
        // One colour for all: drawn from the entity, so the points carry none.
        points.colours = None;
        return points;
    }
    points.colours = Some(
        (0..count)
            .map(|i| {
                let at = (i % given) * 3;
                [colours[at], colours[at + 1], colours[at + 2]]
            })
            .collect(),
    );
    colours.clear();
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost_types::value::Kind;

    fn floats_bytes(values: &[f32]) -> bytes::Bytes {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn box_transform(name: &str, parent: &str) -> common::Transform {
        common::Transform {
            reference_frame: name.to_owned(),
            pose_in_observer_frame: Some(common::PoseInFrame {
                reference_frame: parent.to_owned(),
                pose: Some(common::Pose {
                    x: 100.0,
                    o_z: 1.0,
                    ..Default::default()
                }),
                goal_cloud: None,
            }),
            physical_object: Some(common::Geometry {
                center: Some(common::Pose {
                    z: 25.0,
                    o_z: 1.0,
                    ..Default::default()
                }),
                label: String::new(),
                geometry_type: Some(common::geometry::GeometryType::Box(
                    common::RectangularPrism {
                        dims_mm: Some(common::Vector3 {
                            x: 200.0,
                            y: 100.0,
                            z: 50.0,
                        }),
                    },
                )),
            }),
            uuid: bytes::Bytes::new(),
            metadata: None,
        }
    }

    fn metadata(fields: &[(&str, Kind)]) -> prost_types::Struct {
        prost_types::Struct {
            fields: fields
                .iter()
                .map(|(k, v)| {
                    (
                        (*k).to_owned(),
                        prost_types::Value {
                            kind: Some(v.clone()),
                        },
                    )
                })
                .collect(),
        }
    }

    fn line(positions: &[f32]) -> draw::Drawing {
        draw::Drawing {
            reference_frame: "path".to_owned(),
            pose_in_observer_frame: None,
            physical_object: Some(draw::Shape {
                center: None,
                label: "path".to_owned(),
                geometry_type: Some(draw::shape::GeometryType::Line(draw::Line {
                    positions: floats_bytes(positions),
                    line_width: None,
                    dot_size: Some(4.0),
                    dot_colors: None,
                })),
            }),
            uuid: bytes::Bytes::new(),
            metadata: Some(draw::Metadata {
                colors: Some(bytes::Bytes::from_static(&[0, 0, 255])),
                ..Default::default()
            }),
        }
    }

    #[test]
    fn read_should_place_a_box_in_its_parent_at_its_pose_and_centre() {
        let read = read(Source::Transform(box_transform("box1", "arm1"))).expect("reads");

        let e = read.entity;
        assert_eq!(
            (e.name.as_str(), e.parent.as_str(), e.pose.x, e.center.z),
            ("box1", "arm1", 100.0, 25.0)
        );
        assert_eq!(
            e.shape,
            Shape::Box {
                x: 200.0,
                y: 100.0,
                z: 50.0
            }
        );
    }

    #[test]
    fn read_should_place_an_entity_with_no_parent_in_the_world() {
        let mut t = box_transform("box1", "");
        t.pose_in_observer_frame = None;

        let e = read(Source::Transform(t)).expect("reads").entity;

        assert_eq!((e.parent.as_str(), e.pose), (WORLD, Pose::ORIGIN));
    }

    #[test]
    fn read_should_take_a_transforms_colour_and_opacity_from_base64_metadata() {
        let mut t = box_transform("box1", "world");
        t.metadata = Some(metadata(&[
            ("colors", Kind::StringValue("/wAA".to_owned())),
            ("opacities", Kind::StringValue("gA==".to_owned())),
            ("invisible", Kind::BoolValue(true)),
        ]));

        let e = read(Source::Transform(t)).expect("reads").entity;

        assert_eq!(
            (e.colours, e.opacity, e.invisible),
            (vec![255, 0, 0], 128, true)
        );
    }

    #[test]
    fn read_should_refuse_colours_that_are_not_base64() {
        let mut t = box_transform("box1", "world");
        t.metadata = Some(metadata(&[("colors", Kind::StringValue("%%%".to_owned()))]));

        let refusal = read(Source::Transform(t)).expect_err("not base64");

        assert_eq!(refusal.message, "metadata.colors is not base64");
    }

    #[test]
    fn read_should_be_fully_opaque_when_no_opacity_is_given() {
        let e = read(Source::Transform(box_transform("box1", "world")))
            .expect("reads")
            .entity;

        assert_eq!(e.opacity, 255);
    }

    #[test]
    fn read_should_keep_a_lines_points_in_millimetres_and_its_dot_size() {
        let e = read(Source::Drawing(line(&[0.0, 0.0, 0.0, 100.0, 100.0, 0.0])))
            .expect("reads")
            .entity;

        assert_eq!(
            e.shape,
            Shape::Line {
                positions: vec![0.0, 0.0, 0.0, 100.0, 100.0, 0.0],
                width: 5.0,
                dot_size: 4.0
            }
        );
        assert_eq!((e.colours, e.drawing), (vec![0, 0, 255], true));
    }

    #[test]
    fn read_should_refuse_positions_that_are_not_whole_points() {
        let refusal = read(Source::Drawing(line(&[0.0, 1.0]))).expect_err("two floats");

        assert_eq!(
            refusal.message,
            "path has 8 bytes of positions, which is not a whole number of 3 32-bit floats"
        );
    }

    #[test]
    fn read_should_refuse_a_line_longer_than_the_scene_draws() {
        let positions = vec![0.0; (MOST_LINE_POINTS + 1) * 3];

        let refusal = read(Source::Drawing(line(&positions))).expect_err("too long");

        assert_eq!(refusal.code, crate::Code::ResourceExhausted);
    }

    #[test]
    fn read_should_turn_drawn_points_into_metres_and_drop_them_from_the_message() {
        let drawing = draw::Drawing {
            reference_frame: "dots".to_owned(),
            pose_in_observer_frame: None,
            physical_object: Some(draw::Shape {
                center: None,
                label: String::new(),
                geometry_type: Some(draw::shape::GeometryType::Points(draw::Points {
                    positions: floats_bytes(&[1000.0, 0.0, -500.0]),
                    point_size: None,
                })),
            }),
            uuid: bytes::Bytes::new(),
            metadata: None,
        };

        let read = read(Source::Drawing(drawing)).expect("reads");

        assert_eq!(
            read.points.expect("has points").positions,
            vec![[1.0, 0.0, -0.5]]
        );
        let Source::Drawing(kept) = read.source else {
            panic!("a drawing stays a drawing");
        };
        let Some(draw::shape::GeometryType::Points(p)) =
            kept.physical_object.and_then(|s| s.geometry_type)
        else {
            panic!("still points");
        };
        assert!(p.positions.is_empty());
        assert_eq!(
            read.entity.shape,
            Shape::Points {
                count: 1,
                total: 1,
                size: Some(10.0)
            }
        );
    }

    #[test]
    fn read_should_not_centre_a_cloud() {
        let mut t = box_transform("cloud1", "world");
        let pcd = b"VERSION .7\nFIELDS x y z\nSIZE 4 4 4\nTYPE F F F\nCOUNT 1 1 1\nWIDTH 0\nHEIGHT 1\nVIEWPOINT 0 0 0 1 0 0 0\nPOINTS 0\nDATA binary\n";
        if let Some(g) = t.physical_object.as_mut() {
            g.geometry_type = Some(common::geometry::GeometryType::Pointcloud(
                common::PointCloud {
                    point_cloud: bytes::Bytes::from_static(pcd),
                },
            ));
        }

        let e = read(Source::Transform(t)).expect("reads").entity;

        assert_eq!(e.center, Pose::ORIGIN);
    }

    #[test]
    fn colour_points_should_keep_one_colour_with_the_entity() {
        let mut colours = vec![1, 2, 3];
        let points = colour_points(points_in_metres(&[0.0; 6]), &mut colours);

        assert_eq!((points.colours, colours), (None, vec![1, 2, 3]));
    }

    #[test]
    fn colour_points_should_give_each_point_its_own_colour() {
        let mut colours = vec![1, 2, 3, 4, 5, 6];
        let points = colour_points(points_in_metres(&[0.0; 6]), &mut colours);

        assert_eq!(points.colours, Some(vec![[1, 2, 3], [4, 5, 6]]));
        assert!(colours.is_empty());
    }

    #[test]
    fn colour_points_should_take_a_palette_in_turn() {
        let mut colours = vec![1, 1, 1, 2, 2, 2];
        let points = colour_points(points_in_metres(&[0.0; 9]), &mut colours);

        assert_eq!(points.colours, Some(vec![[1, 1, 1], [2, 2, 2], [1, 1, 1]]));
    }

    #[test]
    fn colour_points_should_leave_a_clouds_own_colours_when_none_are_given() {
        let mut points = points_in_metres(&[0.0; 3]);
        points.colours = Some(vec![[9, 9, 9]]);

        let points = colour_points(points, &mut Vec::new());

        assert_eq!(points.colours, Some(vec![[9, 9, 9]]));
    }
}
