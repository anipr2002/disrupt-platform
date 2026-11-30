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
//!      4  4  version          2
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
//! tag 10 picture
//!      0  4  owner
//!      4  4  width            pixels across
//!      8  4  height           rows of pixels
//!     12  4  columns          cells across the mesh
//!     16  4  rows             cells down the mesh
//!     20  4  tint             u8 × 4
//!     24     positions        f32 × 3 × (columns + 1) × (rows + 1), row by row from
//!                             the picture's top left
//!            pixels           u8 × 4 × width × height, row 0 the top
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
pub const VERSION: u32 = 2;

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
const PICTURE: u32 = 10;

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
        + g.pictures
            .iter()
            .map(|p| p.pixels.len() + p.positions.len() * 4 + 32)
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
        + group.pictures.len()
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
    for picture in &group.pictures {
        out.section(PICTURE, |out| {
            for v in [
                picture.owner,
                picture.width,
                picture.height,
                picture.columns,
                picture.rows,
            ] {
                out.u32(v);
            }
            out.rgba(picture.tint);
            out.f32s(&picture.positions);
            out.0.extend_from_slice(&picture.pixels);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Grid, Lines, Model, Picture, PointField, Points, Text, Triangles};
    use disrupt_clouds::Time;

    fn instance(n: f32, colour: [u8; 4]) -> Instance {
        Instance {
            position: [n, n + 0.5, -n],
            orientation: [0.0, 0.0, 0.707_106_77, 0.707_106_77],
            scale: [1.0, 2.0, 0.25],
            colour: Rgba(colour),
            owner: 1,
            bottom: 0.5,
            top: 1.0,
        }
    }

    fn colours(n: usize) -> Vec<Rgba> {
        (0..n)
            .map(|i| Rgba([u8::try_from(i * 40).expect("fits"), 0, 255, 200]))
            .collect()
    }

    /// A drawing with one of everything the layout can say: every tag, every flag set
    /// and unset, every colour and cell format, strings and bytes whose lengths are not
    /// multiples of four, text that is not ASCII, an empty group and problems. The
    /// renderer's reader (`drawing.ts`) is tested against the same bytes.
    fn everything() -> Drawing {
        let mut group = Group::new(
            "map",
            Time {
                sec: 1_763_000_000,
                nsec: 123_456_789,
            },
        );
        group.frame_locked = true;
        group.pose = Pose {
            position: [1.0, -2.0, 0.5],
            orientation: [0.0, 0.0, 0.382_683_43, 0.923_879_5],
        };
        group.owners = vec!["arm/1".into(), "entité".into()];
        group.cubes = vec![instance(1.0, [255, 0, 0, 255])];
        group.spheres = vec![
            instance(2.0, [0, 255, 0, 128]),
            instance(3.0, [0, 0, 255, 255]),
        ];
        group.cylinders = vec![Instance {
            top: 0.0,
            ..instance(4.0, [10, 20, 30, 40])
        }];
        group.lines = vec![
            Lines {
                kind: LineKind::Strip,
                owner: 0,
                width: 2.0,
                scale_invariant: true,
                positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
                colours: VertexColours::One(Rgba([1, 2, 3, 4])),
            },
            Lines {
                kind: LineKind::Loop,
                owner: 1,
                width: 0.05,
                scale_invariant: false,
                positions: vec![0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0],
                colours: VertexColours::Each(colours(3)),
            },
            Lines {
                kind: LineKind::List,
                owner: 0,
                width: 0.1,
                scale_invariant: false,
                positions: vec![0.0, 0.0, 2.0, 1.0, 0.0, 2.0],
                colours: VertexColours::One(Rgba::WHITE),
            },
        ];
        group.triangles = vec![
            Triangles {
                owner: 1,
                positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                colours: VertexColours::One(Rgba([9, 8, 7, 6])),
            },
            Triangles {
                owner: 0,
                positions: vec![0.0, 0.0, 3.0, 1.0, 0.0, 3.0, 0.0, 1.0, 3.0],
                colours: VertexColours::Each(colours(3)),
            },
        ];
        group.texts = vec![
            Text {
                owner: 0,
                position: [0.0, 0.0, 1.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                size: 12.0,
                colour: Rgba::WHITE,
                billboard: true,
                scale_invariant: true,
                text: "gripper".into(),
            },
            Text {
                owner: 1,
                position: [1.0, 0.0, 1.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                size: 0.2,
                colour: Rgba([255, 255, 0, 255]),
                billboard: false,
                scale_invariant: false,
                text: "Δx 0.5 m".into(),
            },
        ];
        group.models = vec![
            Model {
                owner: 0,
                position: [0.0, 0.0, 0.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                colour: Rgba([200, 200, 200, 255]),
                own_colours: true,
                url: "package://robot/meshes/base.stl".into(),
                media_type: String::new(),
                data: Vec::new(),
            },
            Model {
                owner: 1,
                position: [0.0, 1.0, 0.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: [0.001, 0.001, 0.001],
                colour: Rgba([255, 0, 255, 255]),
                own_colours: false,
                url: String::new(),
                media_type: "model/stl".into(),
                data: vec![1, 2, 3, 4, 5],
            },
        ];
        let fields = vec![
            PointField {
                name: "x".into(),
                numeric_type: 7,
            },
            PointField {
                name: "intensity".into(),
                numeric_type: 7,
            },
        ];
        group.points = vec![
            Points {
                owner: 0,
                positions: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                colours: PointColours::Flat,
                colour_field: String::new(),
                fields: Vec::new(),
                of: 2,
                not_finite: 0,
                voxel_m: 0.0,
                size: 0.0,
            },
            Points {
                owner: 1,
                positions: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 0.0],
                colours: PointColours::Values {
                    values: vec![0.0, 50.5, 100.0],
                    min: 0.0,
                    max: 100.0,
                },
                colour_field: "intensity".into(),
                fields: fields.clone(),
                of: 10,
                not_finite: 2,
                voxel_m: 0.05,
                size: 0.02,
            },
            Points {
                owner: 0,
                positions: vec![0.0, 0.0, 1.0],
                colours: PointColours::Rgba(vec![255, 128, 0, 255]),
                colour_field: "rgba".into(),
                fields,
                of: 1,
                not_finite: 0,
                voxel_m: 0.0,
                size: 0.0,
            },
        ];
        let grid = |cells: GridCells, field: &str| Grid {
            owner: 0,
            columns: 4,
            rows: 3,
            x: 1,
            y: 0,
            width: 3,
            height: 1,
            cell_size: [0.05, 0.1],
            colour_field: field.into(),
            cells,
        };
        let mut palette = Box::new([Rgba::default(); 256]);
        for (i, colour) in palette.iter_mut().enumerate() {
            let v = u8::try_from(i).expect("fits");
            *colour = Rgba([v, v, v, if i == 255 { 0 } else { 255 }]);
        }
        group.grids = vec![
            grid(GridCells::Flat, ""),
            // Three cells: a byte each, then a zero to four.
            grid(
                GridCells::Occupancy {
                    values: vec![0, 100, 255],
                    palette,
                },
                "",
            ),
            grid(
                GridCells::Values {
                    values: vec![-1.0, 0.0, 2.5],
                    min: -1.0,
                    max: 2.5,
                },
                "elevation",
            ),
            grid(
                GridCells::Rgba(vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 128]),
                "colour",
            ),
        ];
        // A picture two pixels by one on a mesh of one cell, its corners a metre away.
        group.pictures = vec![Picture {
            owner: 2,
            width: 2,
            height: 1,
            columns: 1,
            rows: 1,
            tint: Rgba([255, 255, 255, 200]),
            positions: vec![
                -0.5, -0.25, 1.0, 0.5, -0.25, 1.0, -0.5, 0.25, 1.0, 0.5, 0.25, 1.0,
            ],
            pixels: vec![255, 0, 0, 255, 0, 0, 255, 255],
        }];
        let empty = Group::new("bäse", Time { sec: -1, nsec: 0 });
        Drawing {
            groups: vec![group, empty],
            problems: vec![
                "a line strip of one point".into(),
                "marker 3 has an unknown type 42".into(),
            ],
        }
    }

    #[test]
    fn encode_should_start_with_the_magic_version_and_counts() {
        let bytes = encode(&everything());

        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4"));
        assert_eq!(
            (word(0), word(4), word(8), word(12)),
            (MAGIC, VERSION, 2, 2)
        );
        assert_eq!(bytes.len() % 4, 0);
    }

    #[test]
    fn encode_placed_should_write_the_pose_given_in_place_of_the_groups_own() {
        let drawing = everything();
        let pose = Pose {
            position: [7.0, 8.0, 9.0],
            orientation: [0.0, 0.0, 0.0, 1.0],
        };
        let mut moved = drawing.clone();
        moved.groups[0].pose = pose;

        let placed = encode_placed(
            &[
                (&drawing.groups[0], pose),
                (&drawing.groups[1], drawing.groups[1].pose),
            ],
            &drawing.problems,
        );

        assert_eq!(placed, encode(&moved));
    }

    /// The two sides of the layout live in different languages, so neither compiler can
    /// check that they agree. This file is what they are both held to: this test proves
    /// the encoder still produces it, and the desktop app's `drawing.ts` tests prove the
    /// reader still reads it.
    ///
    /// After a deliberate change to the layout, write it again with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-scene-data fixture`, and change the reader
    /// and its expectations in the same change.
    #[test]
    fn encode_should_match_the_fixture_shared_with_the_reader() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/drawing.bin");
        let bytes = encode(&everything());
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
    }
}
