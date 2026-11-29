//! `visualization_msgs/Marker` and `MarkerArray`: every type, and the markers a topic
//! holds by namespace and id as actions add, change and delete them.
//!
//! A marker is drawn in its own frame at its own stamp, so markers sharing a frame, a
//! stamp and frame-locking are drawn as one group: a `MarkerArray` of 10,000 cubes is
//! one set of 10,000 instances, not 10,000 things to draw. Each primitive says which
//! marker drew it ([`Group::owners`]), named `ns:id` as Foxglove names markers.
//!
//! Where each rule comes from: RViz (`rviz/default_plugin/markers/*.cpp`, noetic-devel),
//! Foxglove's 3D panel (`renderables/markers/*.ts` and `TopicMarkers.ts` in Studio 1.86,
//! read in Lichtblick, which keeps that code). Where the two differ, Foxglove is followed,
//! being the panel this one reproduces, except for triangle lists, as said there.
//!
//! - **State.** `ADD` (also `MODIFY`, the same number) puts a marker in place of any with
//!   its namespace and id, a change of type included. `DELETE` removes one. `DELETEALL`
//!   removes every marker in its namespace, or on the whole topic when its namespace is
//!   empty, as Foxglove does; RViz removes the whole topic's whatever the namespace.
//!   Markers in a `MarkerArray` are applied in order, so a `DELETEALL` first clears what
//!   came before it. Any other action or type is refused with a problem, as Foxglove
//!   refuses it.
//! - **Lifetime.** A marker with a lifetime other than 0 is gone once the time shown is
//!   past when it was received plus its lifetime, as Foxglove times it (RViz counts from
//!   when it arrived too).
//! - **Frame-locked.** Placed by the newest transform rather than the one at its stamp;
//!   the group says so.
//! - **Arrow.** With two points, from the first to the second: shaft diameter `scale.x`,
//!   head diameter `scale.y`, head length `scale.z` clamped to the arrow's length, or 23 %
//!   of it when `scale.z` is 0. Otherwise along the pose's +x: `scale.x` long, shaft 77 %
//!   of it and as wide as `scale.y` by `scale.z`, head 23 % and twice as wide (RViz's
//!   `setDefaultProportions`, `set(0.77, 1.0, 0.23, 2.0)`). RViz refuses one point;
//!   Foxglove draws it by its pose, and so does this.
//! - **Cube, sphere, cylinder.** Sized by `scale` along the pose's axes; a cylinder
//!   stands along z.
//! - **Line strip and line list.** `scale.x` wide, in metres. At least two points, or
//!   nothing is drawn and a problem said, as Foxglove; a list's odd last point is dropped.
//!   A point that is not finite is skipped, as RViz skips it.
//! - **Cube list, sphere list, points.** One shape or point at each point, turned by the
//!   pose and sized by `scale` (points: `scale.x` across, as Foxglove sizes them; RViz
//!   also uses `scale.y` for their height). At least one point.
//! - **Colours of lines, lists and points.** `colors[i]` for point `i` where there is
//!   one, the marker's `color` past the end, as Foxglove reads them; RViz uses `colors`
//!   only when there is one for every point.
//! - **Text.** Faces the view, at the pose's position, `scale.z` tall (a capital letter's
//!   height in RViz, the line height in Foxglove).
//! - **Mesh resource.** A model to fetch by `mesh_resource`, at the pose, scaled by
//!   `scale`, coloured by `color` or keeping its own materials when
//!   `mesh_use_embedded_materials` is set; a ROS 2 marker's `mesh_file` carries the model
//!   itself.
//! - **Triangle list.** As RViz draws it, where Foxglove does less: vertices scaled by
//!   `scale` (Foxglove ignores it; a scale left all 0 is taken as 1 here, so a marker
//!   Foxglove draws is not lost); a colour per vertex when `colors` has one per point, or
//!   per triangle when it has one per triangle, each colour's alpha multiplied by
//!   `color`'s (Foxglove reads `colors[i]` per vertex whatever the count, and multiplies
//!   nothing); otherwise `color`. A last triangle short of three points is dropped.

use std::collections::{BTreeMap, HashMap};

use disrupt_clouds::{Pose, Time};
use disrupt_decode::Value;

use crate::drawing::{
    Instance, LineKind, Lines, Model, PointColours, Points, Rgba, Shape, Text, Triangles,
    VertexColours,
};
use crate::geometry::{self, Quat, Z_TO_X, f32x3, f32x4};
use crate::points::MOST_POINTS;
use crate::read::{
    boolean, bytes, colour, field, header, items, nanoseconds, pose, text, time, vector3, whole,
};
use crate::thin::thin;
use crate::{Drawing, Group, SceneError};

/// `visualization_msgs/Marker`'s types.
mod kind {
    pub const ARROW: i64 = 0;
    pub const CUBE: i64 = 1;
    pub const SPHERE: i64 = 2;
    pub const CYLINDER: i64 = 3;
    pub const LINE_STRIP: i64 = 4;
    pub const LINE_LIST: i64 = 5;
    pub const CUBE_LIST: i64 = 6;
    pub const SPHERE_LIST: i64 = 7;
    pub const POINTS: i64 = 8;
    pub const TEXT_VIEW_FACING: i64 = 9;
    pub const MESH_RESOURCE: i64 = 10;
    pub const TRIANGLE_LIST: i64 = 11;
}

/// `visualization_msgs/Marker`'s actions. `MODIFY` is `ADD`'s number.
mod action {
    pub const ADD: i64 = 0;
    pub const DELETE: i64 = 2;
    pub const DELETEALL: i64 = 3;
}

/// RViz's default arrow, in shares of its length and width.
const SHAFT_LENGTH: f64 = 0.77;
const SHAFT_DIAMETER: f64 = 1.0;
const HEAD_LENGTH: f64 = 0.23;
const HEAD_DIAMETER: f64 = 2.0;

/// One marker, read.
#[derive(Debug, Clone, PartialEq)]
struct Marker {
    ns: String,
    id: i64,
    kind: i64,
    action: i64,
    frame_id: String,
    stamp: Time,
    pose: Pose,
    scale: [f64; 3],
    colour: Rgba,
    /// The colour's alpha from 0 to 1, which a triangle list multiplies its colours' by.
    alpha: f64,
    lifetime_ns: i64,
    frame_locked: bool,
    points: Vec<[f64; 3]>,
    colours: Vec<(Rgba, f64)>,
    text: String,
    mesh_resource: String,
    mesh_data: Vec<u8>,
    mesh_media_type: String,
    mesh_use_embedded_materials: bool,
}

impl Marker {
    fn read(message: &Value) -> Result<Self, SceneError> {
        let (frame_id, stamp) = header(message)?;
        let alpha_of = |value: Option<&Value>| -> Result<f64, SceneError> {
            match value {
                Some(c) => crate::read::number_or(c, "a", 1.0),
                None => Ok(1.0),
            }
        };
        let mesh_file = field(message, "mesh_file");
        let (mesh_data, mesh_media_type) = match mesh_file {
            Some(file) => {
                let data = bytes(file, "data")?.into_owned();
                let media = media_type(text(file, "filename")?);
                (data, media)
            }
            None => (Vec::new(), String::new()),
        };
        Ok(Self {
            ns: text(message, "ns")?.to_string(),
            id: whole(message, "id")?,
            kind: whole(message, "type")?,
            action: whole(message, "action")?,
            frame_id: frame_id.to_string(),
            stamp,
            pose: geometry::unit(&pose(field(message, "pose"))?),
            scale: vector3(field(message, "scale"))?,
            colour: colour(field(message, "color"))?,
            alpha: alpha_of(field(message, "color"))?,
            lifetime_ns: nanoseconds(time(field(message, "lifetime"), "lifetime")?),
            frame_locked: boolean(message, "frame_locked")?,
            points: items(message, "points")?
                .iter()
                .map(|p| vector3(Some(p)))
                .collect::<Result<_, _>>()?,
            colours: items(message, "colors")?
                .iter()
                .map(|c| Ok((colour(Some(c))?, alpha_of(Some(c))?)))
                .collect::<Result<_, SceneError>>()?,
            text: text(message, "text")?.to_string(),
            mesh_resource: text(message, "mesh_resource")?.to_string(),
            mesh_data,
            mesh_media_type,
            mesh_use_embedded_materials: boolean(message, "mesh_use_embedded_materials")?,
        })
    }

    /// The name Foxglove gives a marker: `ns:id`, or `id` with no namespace.
    fn name(&self) -> String {
        if self.ns.is_empty() {
            self.id.to_string()
        } else {
            format!("{}:{}", self.ns, self.id)
        }
    }

    /// Point `i`'s colour: `colors[i]`, or `color` past the end of `colors`.
    fn colour_of(&self, i: usize) -> Rgba {
        self.colours.get(i).map_or(self.colour, |c| c.0)
    }
}

/// The media type of a model named `filename`, by its extension.
fn media_type(filename: &str) -> String {
    let extension = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match extension.as_str() {
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "stl" => "model/stl",
        "dae" => "model/vnd.collada+xml",
        "obj" => "model/obj",
        _ => "",
    }
    .to_string()
}

/// A marker held, and when it goes.
#[derive(Debug, Clone)]
struct Held {
    marker: Marker,
    /// When it expires, in nanoseconds, or `None` to keep it until deleted.
    expires_ns: Option<i64>,
}

/// The markers one topic holds, by namespace and id.
#[derive(Debug, Clone, Default)]
pub struct Markers {
    held: BTreeMap<(String, i64), Held>,
}

impl Markers {
    /// No markers.
    pub fn new() -> Self {
        Self::default()
    }

    /// How many markers are held.
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// Whether none is held.
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Forgets every marker, as when playback jumps.
    pub fn clear(&mut self) {
        self.held.clear();
    }

    /// Applies a `visualization_msgs/Marker` received at `received_ns`. Gives the problems
    /// with it: a marker refused, or drawn in part.
    pub fn add_marker(
        &mut self,
        message: &Value,
        received_ns: i64,
    ) -> Result<Vec<String>, SceneError> {
        let mut problems = Vec::new();
        self.apply(Marker::read(message)?, received_ns, &mut problems);
        Ok(problems)
    }

    /// Applies a `visualization_msgs/MarkerArray` received at `received_ns`, marker by
    /// marker in order.
    pub fn add_array(
        &mut self,
        message: &Value,
        received_ns: i64,
    ) -> Result<Vec<String>, SceneError> {
        let markers = items(message, "markers")?
            .iter()
            .map(Marker::read)
            .collect::<Result<Vec<_>, _>>()?;
        let mut problems = Vec::new();
        for marker in markers {
            self.apply(marker, received_ns, &mut problems);
        }
        Ok(problems)
    }

    fn apply(&mut self, marker: Marker, received_ns: i64, problems: &mut Vec<String>) {
        match marker.action {
            action::ADD => {
                if !(kind::ARROW..=kind::TRIANGLE_LIST).contains(&marker.kind) {
                    problems.push(format!(
                        "marker {} has type {}, which is not a marker type",
                        marker.name(),
                        marker.kind
                    ));
                    return;
                }
                if let Some(problem) = refusal(&marker) {
                    problems.push(problem);
                    return;
                }
                let expires_ns = (marker.lifetime_ns != 0)
                    .then(|| received_ns.saturating_add(marker.lifetime_ns));
                self.held
                    .insert((marker.ns.clone(), marker.id), Held { marker, expires_ns });
            }
            action::DELETE => {
                self.held.remove(&(marker.ns.clone(), marker.id));
            }
            action::DELETEALL => {
                if marker.ns.is_empty() {
                    self.held.clear();
                } else {
                    self.held.retain(|(ns, _), _| *ns != marker.ns);
                }
            }
            other => problems.push(format!(
                "marker {} has action {other}, which is not a marker action",
                marker.name()
            )),
        }
    }

    /// Forgets the markers whose lifetime has run out by `now_ns`.
    pub fn expire(&mut self, now_ns: i64) {
        self.held
            .retain(|_, held| held.expires_ns.is_none_or(|at| now_ns <= at));
    }

    /// What the markers held draw at `now_ns`, leaving out any whose lifetime has run
    /// out, with no more than `budget` points in each `POINTS` marker.
    pub fn drawing(&self, now_ns: i64, budget: usize) -> Drawing {
        let mut drawing = Drawing::default();
        let mut groups: HashMap<(&str, i64, i64, bool), usize> = HashMap::new();
        for held in self.held.values() {
            if held.expires_ns.is_some_and(|at| now_ns > at) {
                continue;
            }
            let marker = &held.marker;
            let key = (
                marker.frame_id.as_str(),
                marker.stamp.sec,
                marker.stamp.nsec,
                marker.frame_locked,
            );
            let index = *groups.entry(key).or_insert_with(|| {
                let mut group = Group::new(marker.frame_id.clone(), marker.stamp);
                group.frame_locked = marker.frame_locked;
                drawing.groups.push(group);
                drawing.groups.len() - 1
            });
            let group = &mut drawing.groups[index];
            let owner = group.owners.len() as u32;
            group.owners.push(marker.name());
            draw(marker, owner, group, budget, &mut drawing.problems);
        }
        drawing
    }
}

/// Why Foxglove draws nothing of a marker it is given, if it does not.
fn refusal(marker: &Marker) -> Option<String> {
    let n = marker.points.len();
    let what = match marker.kind {
        kind::LINE_STRIP => "LINE_STRIP",
        kind::LINE_LIST => "LINE_LIST",
        kind::CUBE_LIST => "CUBE_LIST",
        kind::SPHERE_LIST => "SPHERE_LIST",
        kind::POINTS => "POINTS",
        _ => return None,
    };
    let least = if matches!(marker.kind, kind::LINE_STRIP | kind::LINE_LIST) {
        2
    } else {
        1
    };
    (n < least).then(|| match n {
        0 => format!("{what} marker {} has no points", marker.name()),
        _ => format!("{what} marker {} only has one point", marker.name()),
    })
}

/// A shape at `pose` (unit), turned further by `turn`, sized `scale`.
pub(crate) fn instance(
    pose: &Pose,
    centre: [f64; 3],
    turn: Quat,
    scale: [f64; 3],
    colour: Rgba,
    owner: u32,
) -> Instance {
    Instance {
        position: f32x3(geometry::apply(pose, centre)),
        orientation: f32x4(geometry::multiply(pose.orientation, turn)),
        scale: f32x3(scale),
        colour,
        owner,
        bottom: 1.0,
        top: 1.0,
    }
}

/// An arrow from `tail` along the unit `direction`, as a cylinder and a cone, in the
/// marker's frame placed by `pose`.
#[expect(clippy::too_many_arguments, reason = "an arrow's parts")]
pub(crate) fn arrow(
    group: &mut Group,
    pose: &Pose,
    tail: [f64; 3],
    direction: [f64; 3],
    turn: Quat,
    shaft: (f64, [f64; 2]),
    head: (f64, [f64; 2]),
    colour: Rgba,
    owner: u32,
) {
    let along = |d: f64| {
        [
            tail[0] + direction[0] * d,
            tail[1] + direction[1] * d,
            tail[2] + direction[2] * d,
        ]
    };
    let (shaft_length, [shaft_a, shaft_b]) = shaft;
    let (head_length, [head_a, head_b]) = head;
    group.cylinders.push(instance(
        pose,
        along(shaft_length / 2.0),
        turn,
        [shaft_a, shaft_b, shaft_length],
        colour,
        owner,
    ));
    let mut cone = instance(
        pose,
        along(shaft_length + head_length / 2.0),
        turn,
        [head_a, head_b, head_length],
        colour,
        owner,
    );
    cone.top = 0.0;
    group.cylinders.push(cone);
}

/// Draws one marker into its group.
fn draw(marker: &Marker, owner: u32, group: &mut Group, budget: usize, problems: &mut Vec<String>) {
    let pose = &marker.pose;
    let [sx, sy, sz] = marker.scale;
    let finite = |p: &[f64; 3]| p.iter().all(|v| v.is_finite());
    let skipped = marker.points.iter().filter(|p| !finite(p)).count();
    if skipped > 0 && marker.kind != kind::ARROW && marker.kind != kind::TRIANGLE_LIST {
        problems.push(format!(
            "marker {}: {skipped} points that are not finite were skipped",
            marker.name()
        ));
    }
    match marker.kind {
        kind::ARROW => {
            if let [p1, p2] = marker.points.as_slice() {
                let d = [p2[0] - p1[0], p2[1] - p1[1], p2[2] - p1[2]];
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                if !(length.is_finite() && length > 0.0) {
                    return;
                }
                let head = if sz != 0.0 {
                    sz.clamp(0.0, length)
                } else {
                    HEAD_LENGTH * length
                };
                let direction = d.map(|c| c / length);
                arrow(
                    group,
                    pose,
                    *p1,
                    direction,
                    geometry::from_z(direction),
                    (length - head, [sx, sx]),
                    (head, [sy, sy]),
                    marker.colour,
                    owner,
                );
            } else {
                // Along +x; the shapes' local x is the marker's −z once laid along x.
                arrow(
                    group,
                    pose,
                    [0.0; 3],
                    [1.0, 0.0, 0.0],
                    Z_TO_X,
                    (
                        SHAFT_LENGTH * sx,
                        [SHAFT_DIAMETER * sz, SHAFT_DIAMETER * sy],
                    ),
                    (HEAD_LENGTH * sx, [HEAD_DIAMETER * sz, HEAD_DIAMETER * sy]),
                    marker.colour,
                    owner,
                );
            }
        }
        kind::CUBE | kind::SPHERE | kind::CYLINDER => {
            let shape = match marker.kind {
                kind::CUBE => Shape::Cube,
                kind::SPHERE => Shape::Sphere,
                _ => Shape::Cylinder,
            };
            group.shapes_mut(shape).push(instance(
                pose,
                [0.0; 3],
                geometry::IDENTITY,
                marker.scale,
                marker.colour,
                owner,
            ));
        }
        kind::LINE_STRIP | kind::LINE_LIST => {
            let mut kept: Vec<usize> = (0..marker.points.len())
                .filter(|&i| finite(&marker.points[i]))
                .collect();
            let kind = if marker.kind == kind::LINE_STRIP {
                LineKind::Strip
            } else {
                if kept.len() % 2 == 1 {
                    problems.push(format!(
                        "LINE_LIST marker {} has an odd number of points ({}): the last is not drawn",
                        marker.name(),
                        kept.len()
                    ));
                    kept.pop();
                }
                LineKind::List
            };
            if kept.len() < 2 {
                return;
            }
            group.lines.push(Lines {
                kind,
                owner,
                width: sx as f32,
                scale_invariant: false,
                positions: kept
                    .iter()
                    .flat_map(|&i| f32x3(geometry::apply(pose, marker.points[i])))
                    .collect(),
                colours: if marker.colours.is_empty() {
                    VertexColours::One(marker.colour)
                } else {
                    VertexColours::Each(kept.iter().map(|&i| marker.colour_of(i)).collect())
                },
            });
        }
        kind::CUBE_LIST | kind::SPHERE_LIST => {
            let shape = if marker.kind == kind::CUBE_LIST {
                Shape::Cube
            } else {
                Shape::Sphere
            };
            for (i, point) in marker.points.iter().enumerate() {
                if finite(point) {
                    let one = instance(
                        pose,
                        *point,
                        geometry::IDENTITY,
                        marker.scale,
                        marker.colour_of(i),
                        owner,
                    );
                    group.shapes_mut(shape).push(one);
                }
            }
        }
        kind::POINTS => {
            let mut positions = Vec::with_capacity(marker.points.len() * 3);
            let mut which = Vec::with_capacity(marker.points.len());
            for (i, point) in marker.points.iter().enumerate() {
                if finite(point) {
                    positions.extend(f32x3(geometry::apply(pose, *point)));
                    which.push(i);
                }
            }
            let of = which.len();
            let thinned = thin(&positions, budget.min(MOST_POINTS));
            if let Some(kept) = &thinned.kept {
                positions = kept
                    .iter()
                    .flat_map(|&k| {
                        let k = k as usize * 3;
                        [positions[k], positions[k + 1], positions[k + 2]]
                    })
                    .collect();
                which = kept.iter().map(|&k| which[k as usize]).collect();
            }
            group.points.push(Points {
                owner,
                positions,
                colours: PointColours::Rgba(
                    which.iter().flat_map(|&i| marker.colour_of(i).0).collect(),
                ),
                colour_field: String::new(),
                fields: Vec::new(),
                of,
                not_finite: skipped,
                voxel_m: thinned.voxel_m,
                size: sx as f32,
            });
        }
        kind::TEXT_VIEW_FACING => group.texts.push(Text {
            owner,
            position: f32x3(pose.position),
            orientation: f32x4(pose.orientation),
            size: sz as f32,
            colour: marker.colour,
            billboard: true,
            scale_invariant: false,
            text: marker.text.clone(),
        }),
        kind::MESH_RESOURCE => group.models.push(Model {
            owner,
            position: f32x3(pose.position),
            orientation: f32x4(pose.orientation),
            scale: f32x3(marker.scale),
            colour: marker.colour,
            own_colours: marker.mesh_use_embedded_materials,
            url: marker.mesh_resource.clone(),
            media_type: marker.mesh_media_type.clone(),
            data: marker.mesh_data.clone(),
        }),
        kind::TRIANGLE_LIST => triangles(marker, owner, group, problems),
        _ => {}
    }
}

/// A triangle list, as RViz draws one.
fn triangles(marker: &Marker, owner: u32, group: &mut Group, problems: &mut Vec<String>) {
    let n = marker.points.len();
    let whole = n - n % 3;
    if whole != n {
        problems.push(format!(
            "TRIANGLE_LIST marker {} has {n} points, which is not a whole number of triangles: the last {} are not drawn",
            marker.name(),
            n - whole
        ));
    }
    let scale = if marker.scale == [0.0; 3] {
        [1.0; 3]
    } else {
        marker.scale
    };
    let pose = &marker.pose;
    let per_vertex = marker.colours.len() == whole && whole > 0;
    let per_face = !per_vertex && whole > 0 && marker.colours.len() == whole / 3;
    let tinted = |c: &(Rgba, f64)| {
        let mut rgba = c.0;
        rgba.0[3] = crate::drawing::unit_byte(c.1 * marker.alpha);
        rgba
    };
    let mut positions = Vec::with_capacity(whole * 3);
    let mut colours = Vec::new();
    for triangle in 0..whole / 3 {
        let corners: Vec<[f64; 3]> = (0..3).map(|c| marker.points[triangle * 3 + c]).collect();
        if corners.iter().any(|p| !p.iter().all(|v| v.is_finite())) {
            continue;
        }
        for (c, corner) in corners.iter().enumerate() {
            let scaled = [
                corner[0] * scale[0],
                corner[1] * scale[1],
                corner[2] * scale[2],
            ];
            positions.extend(f32x3(geometry::apply(pose, scaled)));
            if per_vertex {
                colours.push(tinted(&marker.colours[triangle * 3 + c]));
            } else if per_face {
                colours.push(tinted(&marker.colours[triangle]));
            }
        }
    }
    if positions.is_empty() {
        return;
    }
    group.triangles.push(Triangles {
        owner,
        positions,
        colours: if per_vertex || per_face {
            VertexColours::Each(colours)
        } else {
            VertexColours::One(marker.colour)
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{STAMP, captured};

    const NOW: i64 = 1_000;

    fn first_array(folder: &str) -> Markers {
        let mut markers = Markers::new();
        let problems = markers.add_array(&captured(folder)[0], NOW).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        markers
    }

    fn group(drawing: &Drawing, frame_locked: bool) -> &Group {
        drawing
            .groups
            .iter()
            .find(|g| g.frame_locked == frame_locked)
            .unwrap()
    }

    fn owned<'a, T>(
        group: &'a Group,
        items: &'a [T],
        name: &str,
        owner: impl Fn(&T) -> u32,
    ) -> Vec<&'a T> {
        let index = group.owners.iter().position(|o| o == name).unwrap() as u32;
        items.iter().filter(|i| owner(i) == index).collect()
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
    }

    #[test]
    fn add_array_should_hold_every_marker_of_the_first_array_ros2() {
        let markers = first_array("ros2/markers");

        assert_eq!(markers.len(), 14);
    }

    #[test]
    fn drawing_should_group_markers_by_frame_stamp_and_frame_lock_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);

        assert_eq!(drawing.groups.len(), 2);
        let locked = group(&drawing, true);
        assert_eq!(locked.owners, ["shapes:4"]);
        assert_eq!(locked.frame_id, "map");
        assert_eq!(locked.stamp, STAMP);
    }

    // RViz's ArrowMarker by pose: `set(0.77, 1.0, 0.23, 2.0)` scaled by (2, 0.25, 0.5),
    // along the pose's +x from (1, 0, 0).
    #[test]
    fn drawing_should_draw_an_arrow_by_its_pose_in_rvizs_proportions_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let parts = owned(g, &g.cylinders, "shapes:0", |i| i.owner);

        assert_eq!(parts.len(), 2);
        let (shaft, head) = (parts[0], parts[1]);
        assert!(
            close(&shaft.position, &[1.0 + 0.77, 0.0, 0.0]),
            "{:?}",
            shaft.position
        );
        assert!(close(&shaft.scale, &[0.5, 0.25, 1.54]), "{:?}", shaft.scale);
        assert!(
            close(&head.position, &[1.0 + 1.54 + 0.23, 0.0, 0.0]),
            "{:?}",
            head.position
        );
        assert!(close(&head.scale, &[1.0, 0.5, 0.46]), "{:?}", head.scale);
        assert_eq!((head.bottom, head.top), (1.0, 0.0));
        assert_eq!(shaft.colour, Rgba([255, 0, 0, 255]));
    }

    // From (0, 0, 0) to (0, 0, 1), shaft 0.125 across, head 0.25 across and 23 % long.
    #[test]
    fn drawing_should_draw_an_arrow_between_two_points_ros1() {
        let drawing = first_array("ros1/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let parts = owned(g, &g.cylinders, "shapes:1", |i| i.owner);

        let (shaft, head) = (parts[0], parts[1]);
        assert!(
            close(&shaft.position, &[0.0, 0.0, 0.385]),
            "{:?}",
            shaft.position
        );
        assert!(close(&shaft.scale, &[0.125, 0.125, 0.77]));
        assert!(
            close(&head.position, &[0.0, 0.0, 0.885]),
            "{:?}",
            head.position
        );
        assert!(close(&head.scale, &[0.25, 0.25, 0.23]));
        assert!(close(&shaft.orientation, &[0.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn drawing_should_draw_a_cube_at_its_pose_with_its_scale_and_colour_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let cube = owned(g, &g.cubes, "shapes:2", |i| i.owner)[0];

        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(&cube.position, &[0.0, 1.0, 0.0]));
        assert!(close(&cube.orientation, &[0.0, 0.0, half, half]));
        assert_eq!(cube.scale, [1.0, 2.0, 3.0]);
        assert_eq!(cube.colour, Rgba([0, 0, 255, 128]));
    }

    #[test]
    fn drawing_should_draw_a_sphere_and_a_cylinder_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);

        let sphere = &group(&drawing, false).spheres;
        assert!(
            sphere
                .iter()
                .any(|s| s.position == [0.0, 0.0, 2.0] && s.scale == [0.5; 3])
        );
        let cylinder = &group(&drawing, true).cylinders[0];
        assert_eq!(cylinder.position, [2.0, 2.0, 0.0]);
        assert_eq!(cylinder.scale, [0.25, 0.25, 1.0]);
    }

    #[test]
    fn drawing_should_draw_a_line_strip_with_a_colour_for_each_point_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let strip = owned(g, &g.lines, "lines:5", |l| l.owner)[0];

        assert_eq!(strip.kind, LineKind::Strip);
        assert_eq!(strip.width, 0.0625);
        assert_eq!(
            strip.positions,
            [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0]
        );
        assert_eq!(
            strip.colours,
            VertexColours::Each(vec![
                Rgba([255, 0, 0, 255]),
                Rgba([0, 255, 0, 255]),
                Rgba([0, 0, 255, 255])
            ])
        );
    }

    #[test]
    fn drawing_should_draw_a_line_list_in_the_markers_colour_ros1() {
        let drawing = first_array("ros1/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let list = owned(g, &g.lines, "lines:6", |l| l.owner)[0];

        assert_eq!(list.kind, LineKind::List);
        assert_eq!(list.positions.len(), 12);
        assert_eq!(list.colours, VertexColours::One(Rgba::WHITE));
    }

    // Two points, the second's colour half transparent.
    #[test]
    fn drawing_should_draw_a_cube_list_with_each_points_colour_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let cubes = owned(g, &g.cubes, "shapes:7", |i| i.owner);

        assert_eq!(cubes.len(), 2);
        assert_eq!(cubes[1].position, [1.0, 1.0, 1.0]);
        assert_eq!(cubes[1].colour, Rgba([0, 0, 255, 128]));
        assert_eq!(cubes[1].scale, [0.25; 3]);
    }

    #[test]
    fn drawing_should_draw_a_sphere_list_in_the_markers_colour_ros1() {
        let drawing = first_array("ros1/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let spheres = owned(g, &g.spheres, "shapes:8", |i| i.owner);

        assert_eq!(spheres.len(), 3);
        assert!(
            spheres
                .iter()
                .all(|s| s.colour == Rgba([128, 128, 128, 255]))
        );
    }

    #[test]
    fn drawing_should_draw_points_scale_x_across_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let points = &g.points[0];

        assert_eq!(points.size, 0.0625);
        assert_eq!(
            points.positions,
            [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0]
        );
        assert_eq!(
            points.colours,
            PointColours::Rgba(vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255])
        );
    }

    #[test]
    fn drawing_should_draw_text_facing_the_view_scale_z_tall_ros1() {
        let drawing = first_array("ros1/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let text = &g.texts[0];

        assert_eq!(text.text, "hello");
        assert_eq!(text.position, [0.0, 0.0, 3.0]);
        assert_eq!(text.size, 0.25);
        assert!(text.billboard);
    }

    #[test]
    fn drawing_should_give_a_mesh_resource_as_a_model_to_fetch_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let model = &g.models[0];

        assert_eq!(model.url, "package://robot/meshes/base.dae");
        assert!(model.own_colours);
        assert_eq!(model.colour, Rgba([0, 0, 0, 0]));
        assert!(model.data.is_empty());
    }

    // RViz: two colours for six points is a colour per triangle, alpha times color.a 0.5.
    #[test]
    fn drawing_should_colour_a_triangle_list_by_face_as_rviz_does_ros2() {
        let drawing = first_array("ros2/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let triangles = owned(g, &g.triangles, "shapes:12", |t| t.owner)[0];

        let red = Rgba([255, 0, 0, 128]);
        let green = Rgba([0, 255, 0, 128]);
        assert_eq!(
            triangles.colours,
            VertexColours::Each(vec![red, red, red, green, green, green])
        );
    }

    #[test]
    fn drawing_should_scale_a_triangle_lists_vertices_as_rviz_does_ros1() {
        let drawing = first_array("ros1/markers").drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);

        let triangles = owned(g, &g.triangles, "shapes:13", |t| t.owner)[0];

        assert_eq!(
            triangles.positions,
            [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0]
        );
        assert!(matches!(&triangles.colours, VertexColours::Each(c) if c.len() == 3));
    }

    // The second array deletes shapes:0, scales shapes:2 and turns shapes:3 into a cube.
    #[test]
    fn add_array_should_delete_and_change_markers_ros2() {
        let messages = captured("ros2/markers");
        let mut markers = Markers::new();
        markers.add_array(&messages[0], NOW).unwrap();

        markers.add_array(&messages[1], NOW).unwrap();

        assert_eq!(markers.len(), 13);
        let drawing = markers.drawing(NOW, MOST_POINTS);
        let g = group(&drawing, false);
        assert!(!g.owners.contains(&"shapes:0".to_string()));
        assert_eq!(
            owned(g, &g.cubes, "shapes:2", |i| i.owner)[0].scale,
            [3.0, 2.0, 1.0]
        );
        assert_eq!(owned(g, &g.cubes, "shapes:3", |i| i.owner).len(), 1);
        assert!(owned(g, &g.spheres, "shapes:3", |i| i.owner).is_empty());
    }

    // Foxglove: DELETEALL with a namespace clears only that namespace.
    #[test]
    fn add_array_should_delete_all_of_one_namespace_ros1() {
        let messages = captured("ros1/markers");
        let mut markers = Markers::new();
        markers.add_array(&messages[0], NOW).unwrap();
        markers.add_array(&messages[1], NOW).unwrap();

        markers.add_array(&messages[2], NOW).unwrap();

        assert_eq!(markers.len(), 11);
        assert!(markers.held.keys().all(|(ns, _)| ns != "lines"));
    }

    #[test]
    fn add_array_should_delete_everything_then_add_what_follows_ros2() {
        let messages = captured("ros2/markers");
        let mut markers = Markers::new();
        for message in &messages {
            markers.add_array(message, NOW).unwrap();
        }

        assert_eq!(markers.len(), 1);
        assert!(markers.held.contains_key(&("after".to_string(), 0)));
    }

    // shapes:3 lives 1.5 s from when it was received.
    #[test]
    fn drawing_should_leave_out_a_marker_whose_lifetime_has_run_out() {
        let markers = first_array("ros2/markers");

        let before = markers.drawing(NOW + 1_500_000_000, MOST_POINTS);
        let after = markers.drawing(NOW + 1_500_000_001, MOST_POINTS);

        let has = |d: &Drawing| {
            d.groups
                .iter()
                .any(|g| g.owners.contains(&"shapes:3".to_string()))
        };
        assert!(has(&before));
        assert!(!has(&after));
    }

    #[test]
    fn expire_should_forget_markers_whose_lifetime_has_run_out() {
        let mut markers = first_array("ros2/markers");

        markers.expire(NOW + 2_000_000_000);

        assert_eq!(markers.len(), 13);
    }

    #[test]
    fn add_marker_should_hold_a_single_frame_locked_marker_ros1() {
        let mut markers = Markers::new();

        markers
            .add_marker(&captured("ros1/marker")[0], NOW)
            .unwrap();

        let drawing = markers.drawing(NOW, MOST_POINTS);
        assert_eq!(drawing.groups[0].frame_id, "base_link");
        assert!(drawing.groups[0].frame_locked);
        assert_eq!(drawing.groups[0].owners, ["7"]);
        assert_eq!(drawing.groups[0].cylinders.len(), 2);
    }

    #[test]
    fn add_marker_should_refuse_an_unknown_type() {
        let mut message = captured("ros2/marker").remove(0);
        set(&mut message, "type", Value::Int(42));
        let mut markers = Markers::new();

        let problems = markers.add_marker(&message, NOW).unwrap();

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(markers.is_empty());
    }

    #[test]
    fn add_marker_should_refuse_an_unknown_action() {
        let mut message = captured("ros2/marker").remove(0);
        set(&mut message, "action", Value::Int(1));
        let mut markers = Markers::new();

        let problems = markers.add_marker(&message, NOW).unwrap();

        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(markers.is_empty());
    }

    #[test]
    fn add_marker_should_refuse_a_line_strip_of_one_point() {
        let mut message = captured("ros2/marker").remove(0);
        set(&mut message, "type", Value::Int(kind::LINE_STRIP));
        let mut markers = Markers::new();

        let problems = markers.add_marker(&message, NOW).unwrap();

        assert!(problems[0].contains("no points"), "{problems:?}");
        assert!(markers.is_empty());
    }

    #[test]
    fn media_type_should_follow_the_files_extension() {
        assert_eq!(media_type("robot.STL"), "model/stl");
        assert_eq!(media_type("noextension"), "");
    }

    fn set(message: &mut Value, name: &str, value: Value) {
        let Value::Message(fields) = message else {
            panic!("not a message");
        };
        fields.iter_mut().find(|(n, _)| &**n == name).unwrap().1 = value;
    }
}
