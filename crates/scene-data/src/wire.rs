//! The binary layout of a [`Drawing`], for the renderer.
//!
//! Everything is little-endian, and every field starts on a four-byte boundary, so the
//! renderer can view positions, instances, values and colours as `Float32Array`s and
//! `Uint8Array`s on the received buffer, and hand them to the GPU, without copying.
//! Strings are a `u32` byte length, then UTF-8, then zeros to the next four bytes.
//!
//! ```text
//! header
//!      0  4  magic            "DSCN" (0x4e435344 read as a u32)
//!      4  4  version          1
//!      8  4  group count
//!     12  4  problem count
//!     16     problems         strings
//!            groups
//!
//! group
//!            frame_id         string
//!      0  8  stamp sec        i64
//!      8  4  stamp nsec       u32
//!     12  4  flags            bit 0: frame-locked
//!     16 56  pose             f64 × 7: x y z, qx qy qz qw
//!     72  4  owner count
//!            owners           strings
//!         4  section count
//!            sections         each: u32 tag, u32 body length in bytes, body
//!
//! tag 1 cubes, 2 spheres, 3 cylinders
//!         4  count
//!            instances        56 bytes each: f32 × 3 position, f32 × 4 orientation,
//!                             f32 × 3 scale, u8 × 4 colour, u32 owner, f32 bottom, f32 top
//! tag 4 lines
//!         4  kind             0 strip, 1 loop, 2 list
//!         4  owner
//!         4  width            f32
//!         4  flags            bit 0: width in pixels; bit 1: a colour per vertex
//!         4  vertex count     n
//!            positions        f32 × 3n
//!            colours          u8 × 4n, or u8 × 4 for all
//! tag 5 triangles
//!         4  owner
//!         4  flags            bit 1: a colour per vertex
//!         4  vertex count     n, three a triangle
//!            positions        f32 × 3n
//!            colours          u8 × 4n, or u8 × 4 for all
//! tag 6 texts
//!         4  count
//!            each             f32 × 3 position, f32 × 4 orientation, f32 size,
//!                             u8 × 4 colour, u32 owner, u32 flags (bit 0: faces the
//!                             view; bit 1: size in pixels), string text
//! tag 7 models
//!         4  count
//!            each             f32 × 3 position, f32 × 4 orientation, f32 × 3 scale,
//!                             u8 × 4 colour, u32 owner, u32 flags (bit 0: keep its own
//!                             colours), string url, string media type, bytes data
//!                             (u32 length, bytes, zeros to four)
//! tag 8 points
//!      0  4  owner
//!      4  4  count            n
//!      8  4  of               finite points before thinning
//!     12  4  not finite       points left out
//!     16  4  voxel edge       f32, metres; 0 when none was thinned out
//!     20  4  size             f32, metres; 0 when the panel sizes them
//!     24  4  colour kind      0 flat, 1 values, 2 RGBA
//!     28  4  min              f32
//!     32  4  max              f32
//!            colour field     string
//!         4  field count
//!            fields           each: string name, u32 numeric type
//!            positions        f32 × 3n
//!            colours          values: f32 × n; RGBA: u8 × 4n; flat: nothing
//! tag 9 grid
//!      0  4  owner
//!      4  4  columns          of the whole grid
//!      8  4  rows             of the whole grid
//!     12  4  x                first column here
//!     16  4  y                first row here
//!     20  4  width            columns here
//!     24  4  height           rows here
//!     28  8  cell size        f32 × 2, metres
//!     36  4  format           0 flat, 1 occupancy, 2 values, 3 RGBA
//!     40  4  min              f32
//!     44  4  max              f32
//!            colour field     string
//!            cells            occupancy: u8 × 4 × 256 palette, then u8 × width × height
//!                             and zeros to four; values: f32 × width × height;
//!                             RGBA: u8 × 4 × width × height
//! ```
//!
//! The renderer's reader is `apps/desktop/src/lib/scene-data/drawing.ts`. Change both
//! together, and the version with any change to the layout.

use disrupt_clouds::Pose;

use crate::Drawing;
use crate::drawing::{GridCells, Group, Instance, LineKind, PointColours, Rgba, VertexColours};

/// First four bytes of every encoded drawing: `"DSCN"` read as a little-endian `u32`.
pub const MAGIC: u32 = u32::from_le_bytes(*b"DSCN");

/// The version of the layout.
pub const VERSION: u32 = 1;

/// Section tags.
const CUBES: u32 = 1;
const SPHERES: u32 = 2;
const CYLINDERS: u32 = 3;
const LINES: u32 = 4;
const TRIANGLES: u32 = 5;
const TEXTS: u32 = 6;
const MODELS: u32 = 7;
const POINTS: u32 = 8;
const GRID: u32 = 9;

/// A buffer being written.
struct Out(Vec<u8>);

impl Out {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn len32(&mut self, v: usize) {
        self.u32(u32::try_from(v).unwrap_or(u32::MAX));
    }
    fn f32(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn f32s(&mut self, v: &[f32]) {
        self.0.reserve(v.len() * 4);
        for x in v {
            self.f32(*x);
        }
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn rgba(&mut self, c: Rgba) {
        self.0.extend_from_slice(&c.0);
    }
    fn pad(&mut self) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
    }
    fn bytes(&mut self, b: &[u8]) {
        self.len32(b.len());
        self.0.extend_from_slice(b);
        self.pad();
    }
    fn string(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    /// Writes a section: its tag, then its body's length, then its body.
    fn section(&mut self, tag: u32, body: impl FnOnce(&mut Out)) {
        self.u32(tag);
        let at = self.0.len();
        self.u32(0);
        body(self);
        self.pad();
        let length = u32::try_from(self.0.len() - at - 4).unwrap_or(u32::MAX);
        self.0[at..at + 4].copy_from_slice(&length.to_le_bytes());
    }
}

/// Encodes a drawing for the renderer.
pub fn encode(drawing: &Drawing) -> Vec<u8> {
    let mut out = Out(Vec::with_capacity(estimate(drawing)));
    out.u32(MAGIC);
    out.u32(VERSION);
    out.len32(drawing.groups.len());
    out.len32(drawing.problems.len());
    for problem in &drawing.problems {
        out.string(problem);
    }
    for group in &drawing.groups {
        write_group(&mut out, group);
    }
    out.0
}

/// Encodes groups held elsewhere, each with the pose given in place of its own, and the
/// problems, as [`encode`] encodes a drawing of them; nothing is copied to make one.
pub fn encode_placed(groups: &[(&Group, Pose)], problems: &[String]) -> Vec<u8> {
    let size: usize = groups.iter().map(|(g, _)| group_estimate(g)).sum();
    let mut out = Out(Vec::with_capacity(size + 64));
    out.u32(MAGIC);
    out.u32(VERSION);
    out.len32(groups.len());
    out.len32(problems.len());
    for problem in problems {
        out.string(problem);
    }
    for (group, pose) in groups {
        write_group_at(&mut out, group, pose);
    }
    out.0
}

/// Roughly how many bytes a drawing takes, so its buffer is reserved once.
fn estimate(drawing: &Drawing) -> usize {
    drawing.groups.iter().map(group_estimate).sum::<usize>() + 64
}

/// Roughly how many bytes a group takes.
fn group_estimate(g: &Group) -> usize {
    256 + (g.cubes.len() + g.spheres.len() + g.cylinders.len()) * 56
        + g.lines
            .iter()
            .map(|l| l.positions.len() * 8 + 32)
            .sum::<usize>()
        + g.triangles
            .iter()
            .map(|t| t.positions.len() * 8 + 32)
            .sum::<usize>()
        + g.points
            .iter()
            .map(|p| p.positions.len() * 6 + 256)
            .sum::<usize>()
        + g.grids
            .iter()
            .map(|grid| grid.width as usize * grid.height as usize * 4 + 1100)
            .sum::<usize>()
}

fn sections(group: &Group) -> usize {
    [&group.cubes, &group.spheres, &group.cylinders]
        .iter()
        .filter(|v| !v.is_empty())
        .count()
        + usize::from(!group.texts.is_empty())
        + usize::from(!group.models.is_empty())
        + group.lines.len()
        + group.triangles.len()
        + group.points.len()
        + group.grids.len()
}

fn write_group(out: &mut Out, group: &Group) {
    write_group_at(out, group, &group.pose);
}

/// Writes a group with `pose` in place of its own, as when it has been placed elsewhere.
fn write_group_at(out: &mut Out, group: &Group, pose: &Pose) {
    out.string(&group.frame_id);
    out.0.extend_from_slice(&group.stamp.sec.to_le_bytes());
    out.u32(u32::try_from(group.stamp.nsec.clamp(0, i64::from(u32::MAX))).unwrap_or(0));
    out.u32(u32::from(group.frame_locked));
    for v in pose.position.iter().chain(&pose.orientation) {
        out.f64(*v);
    }
    out.len32(group.owners.len());
    for owner in &group.owners {
        out.string(owner);
    }
    out.len32(sections(group));
    for (tag, instances) in [
        (CUBES, &group.cubes),
        (SPHERES, &group.spheres),
        (CYLINDERS, &group.cylinders),
    ] {
        if !instances.is_empty() {
            out.section(tag, |out| {
                out.len32(instances.len());
                for i in instances.iter() {
                    write_instance(out, i);
                }
            });
        }
    }
    for line in &group.lines {
        out.section(LINES, |out| {
            out.u32(match line.kind {
                LineKind::Strip => 0,
                LineKind::Loop => 1,
                LineKind::List => 2,
            });
            out.u32(line.owner);
            out.f32(line.width);
            let each = matches!(line.colours, VertexColours::Each(_));
            out.u32(u32::from(line.scale_invariant) | u32::from(each) << 1);
            out.len32(line.positions.len() / 3);
            out.f32s(&line.positions);
            write_colours(out, &line.colours);
        });
    }
    for triangles in &group.triangles {
        out.section(TRIANGLES, |out| {
            out.u32(triangles.owner);
            let each = matches!(triangles.colours, VertexColours::Each(_));
            out.u32(u32::from(each) << 1);
            out.len32(triangles.positions.len() / 3);
            out.f32s(&triangles.positions);
            write_colours(out, &triangles.colours);
        });
    }
    if !group.texts.is_empty() {
        out.section(TEXTS, |out| {
            out.len32(group.texts.len());
            for text in &group.texts {
                out.f32s(&text.position);
                out.f32s(&text.orientation);
                out.f32(text.size);
                out.rgba(text.colour);
                out.u32(text.owner);
                out.u32(u32::from(text.billboard) | u32::from(text.scale_invariant) << 1);
                out.string(&text.text);
            }
        });
    }
    if !group.models.is_empty() {
        out.section(MODELS, |out| {
            out.len32(group.models.len());
            for model in &group.models {
                out.f32s(&model.position);
                out.f32s(&model.orientation);
                out.f32s(&model.scale);
                out.rgba(model.colour);
                out.u32(model.owner);
                out.u32(u32::from(model.own_colours));
                out.string(&model.url);
                out.string(&model.media_type);
                out.bytes(&model.data);
            }
        });
    }
    for points in &group.points {
        out.section(POINTS, |out| {
            out.u32(points.owner);
            out.len32(points.len());
            out.len32(points.of);
            out.len32(points.not_finite);
            out.f32(points.voxel_m);
            out.f32(points.size);
            let (kind, min, max) = match &points.colours {
                PointColours::Flat => (0, f32::NAN, f32::NAN),
                PointColours::Values { min, max, .. } => (1, *min, *max),
                PointColours::Rgba(_) => (2, f32::NAN, f32::NAN),
            };
            out.u32(kind);
            out.f32(min);
            out.f32(max);
            out.string(&points.colour_field);
            out.len32(points.fields.len());
            for field in &points.fields {
                out.string(&field.name);
                out.u32(u32::from(field.numeric_type));
            }
            out.f32s(&points.positions);
            match &points.colours {
                PointColours::Flat => {}
                PointColours::Values { values, .. } => out.f32s(values),
                PointColours::Rgba(rgba) => out.0.extend_from_slice(rgba),
            }
        });
    }
    for grid in &group.grids {
        out.section(GRID, |out| {
            out.u32(grid.owner);
            for v in [
                grid.columns,
                grid.rows,
                grid.x,
                grid.y,
                grid.width,
                grid.height,
            ] {
                out.u32(v);
            }
            out.f32s(&grid.cell_size);
            let (format, min, max) = match &grid.cells {
                GridCells::Flat => (0, f32::NAN, f32::NAN),
                GridCells::Occupancy { .. } => (1, f32::NAN, f32::NAN),
                GridCells::Values { min, max, .. } => (2, *min, *max),
                GridCells::Rgba(_) => (3, f32::NAN, f32::NAN),
            };
            out.u32(format);
            out.f32(min);
            out.f32(max);
            out.string(&grid.colour_field);
            match &grid.cells {
                GridCells::Flat => {}
                GridCells::Occupancy { values, palette } => {
                    for c in palette.iter() {
                        out.rgba(*c);
                    }
                    out.0.extend_from_slice(values);
                }
                GridCells::Values { values, .. } => out.f32s(values),
                GridCells::Rgba(rgba) => out.0.extend_from_slice(rgba),
            }
        });
    }
}

fn write_instance(out: &mut Out, i: &Instance) {
    out.f32s(&i.position);
    out.f32s(&i.orientation);
    out.f32s(&i.scale);
    out.rgba(i.colour);
    out.u32(i.owner);
    out.f32(i.bottom);
    out.f32(i.top);
}

fn write_colours(out: &mut Out, colours: &VertexColours) {
    match colours {
        VertexColours::One(c) => out.rgba(*c),
        VertexColours::Each(each) => {
            for c in each {
                out.rgba(*c);
            }
        }
    }
}
