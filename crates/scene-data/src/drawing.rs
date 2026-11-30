//! What a message draws: groups of points, instanced shapes, lines, triangles, text,
//! models and grids, each group in one frame at one time.

use disrupt_clouds::{Pose, Time};

/// A colour as four bytes, red, green, blue and alpha, as the message gave it (sRGB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    /// Opaque white.
    pub const WHITE: Rgba = Rgba([255, 255, 255, 255]);

    /// The nearest bytes to a colour given as four numbers from 0 to 1, as ROS's
    /// `std_msgs/ColorRGBA` and `foxglove.Color` give one. Out of range is clamped; NaN is 0.
    pub fn from_unit(r: f64, g: f64, b: f64, a: f64) -> Self {
        Rgba([r, g, b, a].map(unit_byte))
    }
}

/// A number from 0 to 1 as the nearest byte.
pub(crate) fn unit_byte(v: f64) -> u8 {
    if v.is_nan() {
        return 0;
    }
    // In range by the clamp, so the cast cannot truncate.
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What one message draws, or what the markers or entities a topic holds draw now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    /// Everything to draw, by the frame and time it is in.
    pub groups: Vec<Group>,
    /// What was left out and why, as Foxglove lists a topic's errors: a marker of an
    /// unknown type, a line strip of one point, a cloud field that runs past its point.
    pub problems: Vec<String>,
}

impl Drawing {
    /// A drawing of one group.
    pub fn of(group: Group) -> Self {
        Self {
            groups: vec![group],
            problems: Vec::new(),
        }
    }

    /// Whether it draws nothing.
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(Group::is_empty)
    }
}

/// Everything in one frame at one time. The panel places a group by the transform from
/// its frame to the fixed frame, at its stamp, or at the time shown when it is
/// frame-locked; then by its pose; then draws what it holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// The frame the group is in, as the message named it.
    pub frame_id: String,
    /// The message's stamp.
    pub stamp: Time,
    /// Whether to place it by the newest transform rather than the one at its stamp.
    pub frame_locked: bool,
    /// Where the group sits in its frame: a cloud's, scan's or grid's own pose; the
    /// identity for markers, entities and poses, whose primitives carry their own.
    pub pose: Pose,
    /// Who drew each primitive, which each names by its place here: `ns/id` for a
    /// marker, the id of an entity. Empty for a message drawn alone.
    pub owners: Vec<String>,
    /// Cubes, one instance each.
    pub cubes: Vec<Instance>,
    /// Spheres, one instance each.
    pub spheres: Vec<Instance>,
    /// Cylinders and cones, one instance each; arrows are a cylinder and a cone.
    pub cylinders: Vec<Instance>,
    /// Lines.
    pub lines: Vec<Lines>,
    /// Triangles.
    pub triangles: Vec<Triangles>,
    /// Text.
    pub texts: Vec<Text>,
    /// Models to fetch, or carried whole.
    pub models: Vec<Model>,
    /// Points.
    pub points: Vec<Points>,
    /// Grids, as textures.
    pub grids: Vec<Grid>,
    /// Camera pictures, each a texture on a surface.
    pub pictures: Vec<Picture>,
}

impl Group {
    /// An empty group in `frame_id` at `stamp`, at the identity pose.
    pub fn new(frame_id: impl Into<String>, stamp: Time) -> Self {
        Self {
            frame_id: frame_id.into(),
            stamp,
            frame_locked: false,
            pose: Pose::default(),
            owners: Vec::new(),
            cubes: Vec::new(),
            spheres: Vec::new(),
            cylinders: Vec::new(),
            lines: Vec::new(),
            triangles: Vec::new(),
            texts: Vec::new(),
            models: Vec::new(),
            points: Vec::new(),
            grids: Vec::new(),
            pictures: Vec::new(),
        }
    }

    /// Whether it draws nothing.
    pub fn is_empty(&self) -> bool {
        self.cubes.is_empty()
            && self.spheres.is_empty()
            && self.cylinders.is_empty()
            && self.lines.is_empty()
            && self.triangles.is_empty()
            && self.texts.is_empty()
            && self.models.is_empty()
            && self.points.is_empty()
            && self.grids.is_empty()
            && self.pictures.is_empty()
    }

    /// The instances of one kind of shape.
    pub fn shapes_mut(&mut self, kind: Shape) -> &mut Vec<Instance> {
        match kind {
            Shape::Cube => &mut self.cubes,
            Shape::Sphere => &mut self.spheres,
            Shape::Cylinder => &mut self.cylinders,
        }
    }
}

/// The three shapes drawn instanced, each of size 1 and centred on its origin: a cube
/// of side 1; a sphere of diameter 1; a cylinder of diameter 1 and height 1 along z.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A cube.
    Cube,
    /// A sphere.
    Sphere,
    /// A cylinder, or a cone or truncated cone by its two ends' scales.
    Cylinder,
}

/// One shape: where it is, how it is turned, its size along each of its axes, and its
/// colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    /// Its centre, in the group's frame.
    pub position: [f32; 3],
    /// How it is turned, `x`, `y`, `z`, `w`.
    pub orientation: [f32; 4],
    /// Its size along its own x, y and z.
    pub scale: [f32; 3],
    /// Its colour.
    pub colour: Rgba,
    /// Who drew it: an index into [`Group::owners`], or 0 when there are none.
    pub owner: u32,
    /// A cylinder's bottom face (at −z) as a share of its diameter: 1 for a cylinder, 0
    /// for a cone pointing down. 1 for other shapes.
    pub bottom: f32,
    /// A cylinder's top face (at +z) as a share of its diameter: 0 for a cone pointing
    /// up, as an arrow's head does. 1 for other shapes.
    pub top: f32,
}

/// How a line's points join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    /// 0–1, 1–2, … (n−2)–(n−1).
    Strip,
    /// A strip that also joins the last point to the first.
    Loop,
    /// 0–1, 2–3, 4–5, …: separate segments.
    List,
}

/// The colours of a line's or triangles' vertices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VertexColours {
    /// One colour for every vertex.
    One(Rgba),
    /// One for each vertex, in order.
    Each(Vec<Rgba>),
}

/// A line of vertices, in the group's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Lines {
    /// How its points join.
    pub kind: LineKind,
    /// Who drew it.
    pub owner: u32,
    /// Its width: metres, or pixels when `scale_invariant`.
    pub width: f32,
    /// Whether `width` is in pixels, the same however far away.
    pub scale_invariant: bool,
    /// x, y and z of each vertex.
    pub positions: Vec<f32>,
    /// Their colours.
    pub colours: VertexColours,
}

/// Triangles, three vertices each, in the group's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Triangles {
    /// Who drew them.
    pub owner: u32,
    /// x, y and z of each vertex, three vertices a triangle.
    pub positions: Vec<f32>,
    /// Their colours.
    pub colours: VertexColours,
}

/// Text at a place.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// Who drew it.
    pub owner: u32,
    /// Where it is, in the group's frame.
    pub position: [f32; 3],
    /// How it is turned, when it does not face the view.
    pub orientation: [f32; 4],
    /// Its height: of a capital letter in metres for a marker, as RViz sets it; the font
    /// size in metres, or pixels when `scale_invariant`, for an entity's text.
    pub size: f32,
    /// Its colour.
    pub colour: Rgba,
    /// Whether it always faces the view.
    pub billboard: bool,
    /// Whether `size` is in pixels.
    pub scale_invariant: bool,
    /// The text.
    pub text: String,
}

/// A model: a mesh resource to fetch by its URL, or one carried in the message.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// Who drew it.
    pub owner: u32,
    /// Where its origin is, in the group's frame.
    pub position: [f32; 3],
    /// How it is turned.
    pub orientation: [f32; 4],
    /// Its scale along each axis.
    pub scale: [f32; 3],
    /// The colour it is drawn in, unless `own_colours` says to keep its own.
    pub colour: Rgba,
    /// Whether to keep the model's own materials: a marker's
    /// `mesh_use_embedded_materials`, or an entity model without `override_color`. RViz
    /// tints a marker's embedded materials by `colour` unless all four of its numbers are 0.
    pub own_colours: bool,
    /// Where to fetch it: `package://`, `file://`, `http(s)://`. Empty when `data` holds it.
    pub url: String,
    /// The media type of `data`, as `model/gltf-binary`; empty for a URL.
    pub media_type: String,
    /// The model itself, when the message carries it.
    pub data: Vec<u8>,
}

/// What colours points.
#[derive(Debug, Clone, PartialEq)]
pub enum PointColours {
    /// Nothing: the panel's flat colour.
    Flat,
    /// A number for each point, to colour through a colour map or gradient, with the
    /// smallest and largest finite values among the points kept (NaN and NaN when none
    /// is finite).
    Values {
        /// One number for each point.
        values: Vec<f32>,
        /// The smallest finite value.
        min: f32,
        /// The largest finite value.
        max: f32,
    },
    /// Red, green, blue and alpha bytes for each point.
    Rgba(Vec<u8>),
}

/// A field of a cloud's points, offered to colour by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointField {
    /// Its name.
    pub name: String,
    /// What it holds, numbered as `foxglove.PackedElementField` numbers types: `UINT8` is
    /// 1, `FLOAT64` 8.
    pub numeric_type: u8,
}

/// Points, in the group's frame, as the GPU takes them.
#[derive(Debug, Clone, PartialEq)]
pub struct Points {
    /// Who drew them.
    pub owner: u32,
    /// x, y and z of each point.
    pub positions: Vec<f32>,
    /// What colours them.
    pub colours: PointColours,
    /// The field `colours` came from, empty when flat or for points not from a cloud.
    pub colour_field: String,
    /// Every field the cloud's points have, to choose among; empty for points not from a
    /// cloud.
    pub fields: Vec<PointField>,
    /// How many points there were with a finite position, before thinning.
    pub of: usize,
    /// How many points were left out for a position that is NaN or infinite.
    pub not_finite: usize,
    /// The edge of the voxels each point kept stands for, in metres, when some were
    /// thinned out; 0 when none was.
    pub voxel_m: f32,
    /// A marker's point size in metres; 0 for clouds and scans, sized by the panel.
    pub size: f32,
}

impl Points {
    /// How many points there are.
    pub fn len(&self) -> usize {
        self.positions.len() / 3
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }
}

/// What a grid's cells hold.
#[derive(Debug, Clone, PartialEq)]
pub enum GridCells {
    /// An occupancy grid's values, one byte a cell (−1 as 255), coloured through
    /// `palette`: the colour of each of the 256 values, as RViz's and Foxglove's colour
    /// schemes give them.
    Occupancy {
        /// One byte a cell.
        values: Vec<u8>,
        /// Red, green, blue and alpha of each of the 256 values.
        palette: Box<[Rgba; 256]>,
    },
    /// A number for each cell, to colour through a colour map or gradient, with the
    /// smallest and largest finite values.
    Values {
        /// One number a cell.
        values: Vec<f32>,
        /// The smallest finite value.
        min: f32,
        /// The largest finite value.
        max: f32,
    },
    /// Red, green, blue and alpha bytes for each cell.
    Rgba(Vec<u8>),
    /// Nothing: the panel's flat colour.
    Flat,
}

/// A grid of cells in the x–y plane of the group's pose, row 0 along +x from the origin
/// and rows following along +y: a texture at the grid's resolution, or the part of one
/// that an update changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    /// Who drew it.
    pub owner: u32,
    /// Cells across the whole grid.
    pub columns: u32,
    /// Rows of the whole grid.
    pub rows: u32,
    /// The first column here: 0 unless this is an update of part of a grid.
    pub x: u32,
    /// The first row here.
    pub y: u32,
    /// Cells across here.
    pub width: u32,
    /// Rows here.
    pub height: u32,
    /// A cell's size along x and y, in metres.
    pub cell_size: [f32; 2],
    /// The colour field cells were read by, for a `foxglove.Grid`.
    pub colour_field: String,
    /// What the cells hold, `width` × `height` of them, row by row.
    pub cells: GridCells,
}

/// A camera's picture on a surface in the group's frame, as Foxglove's 3D panel shows an
/// image topic placed by its calibration: a mesh of `columns × rows` cells whose vertices
/// are where pixels of the picture lie, and the picture stretched across it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Who drew it.
    pub owner: u32,
    /// The picture's pixels across.
    pub width: u32,
    /// The picture's rows.
    pub height: u32,
    /// Cells across the mesh.
    pub columns: u32,
    /// Cells down the mesh.
    pub rows: u32,
    /// What the picture is multiplied by: Foxglove's `color`, white for the picture as it is.
    pub tint: Rgba,
    /// x, y and z of each vertex, `(columns + 1) × (rows + 1)` of them, row by row from
    /// the picture's top left corner: vertex `(i, j)` is where the picture's point
    /// `(i / columns, j / rows)` of its width and height lies.
    pub positions: Vec<f32>,
    /// Red, green, blue and alpha of each pixel, row 0 the top.
    pub pixels: Vec<u8>,
}
