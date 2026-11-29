//! Points packed one after another, as `sensor_msgs/PointCloud2`, `foxglove.PointCloud`
//! and a decoded `foxglove.CompressedPointCloud` hold them, read into what the GPU takes:
//! positions as `f32`, and the value or colour the panel's colour mode needs.
//!
//! What Foxglove's 3D panel does with a cloud (`PointClouds.ts`, `colorMode.ts` and
//! `pointClouds/fieldReaders.ts` in Studio 1.86, read in Lichtblick, which keeps that
//! code), and where this differs:
//!
//! - A field is usable when its `count` is 1 and it ends inside a point. At least two of
//!   `x`, `y` and `z` must be usable; a missing one reads 0.
//! - Colour by a field's value (colour map or gradient): the value as its type holds it.
//!   The smallest and largest are found among the points drawn, as Foxglove finds them
//!   when the settings give none; here only finite values count, where one NaN makes
//!   Foxglove's range NaN.
//! - Packed `rgb` and `rgba` (Foxglove's "BGR packed" and "BGRA packed"): a field four
//!   or more bytes wide is read as the `uint32` in its first four bytes, whatever its type
//!   says, since PCL packs colours into a `float32`; blue is its lowest byte, then green,
//!   red and alpha. `rgb` leaves alpha to the panel (Foxglove's "explicit alpha"); `rgba`
//!   takes it from the top byte. A narrower field is read as its value and taken as that
//!   `uint32`, as Foxglove's `>>> 0` takes it.
//! - Separate `red`, `green`, `blue` and `alpha` fields: integers scaled to 0–1 by their
//!   type's largest value (signed ones floored at −1), floats as they are; a missing one is
//!   0, so a cloud without `alpha` draws transparent in this mode, as in Foxglove.
//! - Chosen automatically, as Foxglove's `autoSelectColorSettings` chooses: the first field
//!   named `rgb` or `rgba` in any case, packed; else the first named `intensity` or `i`, by
//!   value; else `z`; else the first field; and separate fields whenever all four are there.
//! - A colour field that is not there colours by `x`, as in Foxglove, and says so.
//! - Foxglove refuses big-endian clouds; here they are read in their own byte order.
//!   Foxglove ignores `row_step`, `width` and `height` and reads every `point_step` bytes
//!   as a point; here a point is at `row × row_step + column × point_step`, so the padding
//!   at the end of an organised cloud's rows is not drawn as points.
//! - Foxglove draws points whose position is NaN or infinite and leaves the GPU to drop
//!   them; here they are left out and counted. A cloud that says it is dense (`is_dense`)
//!   is still checked, and a problem said when it is not.

use disrupt_clouds::NumericType;

use crate::SceneError;
use crate::drawing::{PointColours, PointField, Points, unit_byte};
use crate::thin::thin;

/// The most points a view is given, as the engine's `MOST_POINTS`: no panel has more
/// pixels than this, and a million points draw in a few milliseconds.
pub const MOST_POINTS: usize = 1_000_000;

/// How the panel colours points, as Foxglove's colour modes have it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ColourBy {
    /// As Foxglove chooses for a topic it has no settings for.
    #[default]
    Auto,
    /// One colour, the panel's: no data for each point.
    Flat,
    /// A field's value, for a colour map (Turbo, Rainbow) or a gradient.
    Value(String),
    /// A field holding blue, green and red packed (Foxglove's "BGR (packed)").
    Rgb(String),
    /// A field holding blue, green, red and alpha packed (Foxglove's "BGRA (packed)").
    Rgba(String),
    /// Separate `red`, `green`, `blue` and `alpha` fields.
    RgbaFields,
}

/// What the panel asks of points: how many at most, and how to colour them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointOptions {
    /// The most points to give: no more than the view has pixels for (rule 1).
    pub budget: usize,
    /// How to colour them.
    pub colour: ColourBy,
}

impl Default for PointOptions {
    fn default() -> Self {
        Self {
            budget: MOST_POINTS,
            colour: ColourBy::Auto,
        }
    }
}

/// One field of a cloud's points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldSpec {
    pub name: String,
    pub offset: usize,
    pub numeric_type: NumericType,
    pub count: u64,
}

impl FieldSpec {
    fn usable(&self, point_step: usize) -> bool {
        self.count == 1
            && self
                .offset
                .checked_add(self.numeric_type.size())
                .is_some_and(|end| end <= point_step)
    }
}

/// Where a cloud's points are in its data.
#[derive(Debug, Clone)]
pub(crate) struct Layout<'a> {
    pub data: &'a [u8],
    pub fields: Vec<FieldSpec>,
    pub point_step: usize,
    pub row_step: usize,
    pub width: usize,
    pub height: usize,
    pub big_endian: bool,
    pub dense: bool,
}

/// How to read one field: its offset in a point and its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reader {
    offset: usize,
    numeric_type: NumericType,
}

impl Reader {
    /// Reads the field of the point starting at `at`, which the layout's checks put in
    /// bounds.
    fn read(self, data: &[u8], at: usize, big: bool) -> f64 {
        let at = at + self.offset;
        macro_rules! get {
            ($t:ty, $n:expr) => {{
                let mut bytes = [0u8; $n];
                if let Some(slice) = data.get(at..at + $n) {
                    bytes.copy_from_slice(slice);
                }
                if big {
                    <$t>::from_be_bytes(bytes)
                } else {
                    <$t>::from_le_bytes(bytes)
                }
            }};
        }
        match self.numeric_type {
            NumericType::Uint8 => f64::from(data.get(at).copied().unwrap_or(0)),
            NumericType::Int8 => f64::from(data.get(at).copied().unwrap_or(0) as i8),
            NumericType::Uint16 => f64::from(get!(u16, 2)),
            NumericType::Int16 => f64::from(get!(i16, 2)),
            NumericType::Uint32 => f64::from(get!(u32, 4)),
            NumericType::Int32 => f64::from(get!(i32, 4)),
            NumericType::Float32 => f64::from(get!(f32, 4)),
            NumericType::Float64 => get!(f64, 8),
        }
    }

    /// The `uint32` in the field's first four bytes, for a packed colour.
    fn read_packed(self, data: &[u8], at: usize, big: bool) -> u32 {
        if self.numeric_type.size() < 4 {
            // A narrower field's value, taken as a uint32 as JavaScript's `>>> 0` takes it.
            let value = self.read(data, at, big);
            return if value.is_finite() {
                (value.trunc().rem_euclid(4_294_967_296.0)) as u32
            } else {
                0
            };
        }
        let at = at + self.offset;
        let mut bytes = [0u8; 4];
        if let Some(slice) = data.get(at..at + 4) {
            bytes.copy_from_slice(slice);
        }
        if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    /// The field's value scaled to 0–1 as a GPU normalises an integer, as Foxglove reads
    /// separate colour fields.
    fn read_normalised(self, data: &[u8], at: usize, big: bool) -> f64 {
        let value = self.read(data, at, big);
        match self.numeric_type {
            NumericType::Uint8 => value / 255.0,
            NumericType::Int8 => (value / 127.0).max(-1.0),
            NumericType::Uint16 => value / 65_535.0,
            NumericType::Int16 => (value / 32_767.0).max(-1.0),
            NumericType::Uint32 => value / 4_294_967_295.0,
            NumericType::Int32 => (value / 2_147_483_647.0).max(-1.0),
            NumericType::Float32 | NumericType::Float64 => value,
        }
    }
}

/// What colours the points, resolved against the cloud's fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    Flat,
    Value(Reader, String),
    Packed(Reader, String, bool),
    Fields([Option<Reader>; 4]),
}

/// The colour mode Foxglove's `autoSelectColorSettings` picks for these field names.
pub(crate) fn auto_colour(names: &[&str], packed: bool, separate: bool) -> ColourBy {
    if separate
        && ["red", "green", "blue", "alpha"]
            .iter()
            .all(|n| names.contains(n))
    {
        return ColourBy::RgbaFields;
    }
    if packed
        && let Some(name) = names
            .iter()
            .find(|n| matches!(n.to_lowercase().as_str(), "rgb" | "rgba"))
    {
        return if name.eq_ignore_ascii_case("rgb") {
            ColourBy::Rgb((*name).to_string())
        } else {
            ColourBy::Rgba((*name).to_string())
        };
    }
    let best = names
        .iter()
        .find(|n| matches!(n.to_lowercase().as_str(), "intensity" | "i"))
        .or_else(|| names.iter().find(|n| **n == "z"))
        .or_else(|| names.first());
    match best {
        Some(name) => ColourBy::Value((*name).to_string()),
        None => ColourBy::Flat,
    }
}

impl Layout<'_> {
    pub(crate) fn usable(&self, name: &str) -> Option<Reader> {
        self.fields
            .iter()
            .find(|f| f.name == name && f.usable(self.point_step))
            .map(|f| Reader {
                offset: f.offset,
                numeric_type: f.numeric_type,
            })
    }

    /// How many of the cloud's rows the data holds whole.
    fn rows(&self) -> usize {
        if self.width == 0 || self.point_step == 0 {
            return 0;
        }
        let Some(row_len) = (self.width - 1)
            .checked_mul(self.point_step)
            .and_then(|l| l.checked_add(self.point_step))
        else {
            return 0;
        };
        if row_len > self.data.len() {
            return 0;
        }
        if self.row_step == 0 {
            // Every row in the same place: only one is really there.
            return self.height.min(1);
        }
        // Rows whose last point ends inside the data.
        let whole = (self.data.len() - row_len) / self.row_step + 1;
        whole.min(self.height)
    }

    /// What colours the points: `colour` resolved against the fields, Foxglove's automatic
    /// choice offering packed colours only when `packed` allows them.
    pub(crate) fn plan(&self, colour: &ColourBy, packed: bool, problems: &mut Vec<String>) -> Plan {
        let names: Vec<&str> = self
            .fields
            .iter()
            .filter(|f| f.usable(self.point_step))
            .map(|f| f.name.as_str())
            .collect();
        let colour = match colour {
            ColourBy::Auto => auto_colour(&names, packed, true),
            other => other.clone(),
        };
        let alpha = matches!(colour, ColourBy::Rgba(_));
        let or_x = |name: &str, problems: &mut Vec<String>| match self.usable(name) {
            Some(reader) => Some((reader, name.to_string())),
            None => {
                problems.push(format!(
                    "the points have no field `{name}` to colour by: coloured by `x`, as in Foxglove"
                ));
                self.usable("x").map(|reader| (reader, "x".to_string()))
            }
        };
        match colour {
            ColourBy::Auto | ColourBy::Flat => Plan::Flat,
            ColourBy::Value(name) => match or_x(&name, problems) {
                Some((reader, name)) => Plan::Value(reader, name),
                None => Plan::Flat,
            },
            ColourBy::Rgb(name) | ColourBy::Rgba(name) => match or_x(&name, problems) {
                Some((reader, name)) => Plan::Packed(reader, name, alpha),
                None => Plan::Flat,
            },
            ColourBy::RgbaFields => {
                let readers = ["red", "green", "blue", "alpha"].map(|n| self.usable(n));
                for (reader, name) in readers.iter().zip(["red", "green", "blue", "alpha"]) {
                    if reader.is_none() {
                        problems.push(format!(
                            "the points have no field `{name}`: it reads 0, as in Foxglove"
                        ));
                    }
                }
                Plan::Fields(readers)
            }
        }
    }
}

/// Reads a cloud's points into what the GPU takes, thinned to the budget.
pub(crate) fn read_points(
    layout: &Layout<'_>,
    options: &PointOptions,
    problems: &mut Vec<String>,
) -> Result<Points, SceneError> {
    let invalid = |s: String| SceneError::Invalid(s);
    if layout.point_step == 0 && !layout.data.is_empty() {
        return Err(invalid("the points are 0 bytes apart".to_string()));
    }
    for field in &layout.fields {
        if field.count == 1 && !field.usable(layout.point_step) {
            problems.push(format!(
                "field `{}` runs past the end of its {}-byte point",
                field.name, layout.point_step
            ));
        }
    }
    let axes = ["x", "y", "z"].map(|n| layout.usable(n));
    if axes.iter().flatten().count() < 2 && !layout.data.is_empty() {
        return Err(invalid(
            "the points need at least two of the fields x, y and z".to_string(),
        ));
    }
    let rows = layout.rows();
    if rows < layout.height && layout.width > 0 {
        problems.push(format!(
            "the data holds {rows} of the cloud's {} rows",
            layout.height
        ));
    }
    let total = rows.saturating_mul(layout.width);
    if total > u32::MAX as usize {
        return Err(invalid(format!(
            "{total} points are more than can be drawn"
        )));
    }
    let plan = layout.plan(&options.colour, true, problems);
    let big = layout.big_endian;
    let data = layout.data;

    // Every finite point's position, and where it is.
    let mut positions = Vec::with_capacity(total.saturating_mul(3));
    let mut offsets: Vec<usize> = Vec::with_capacity(total);
    let fast = !big
        && axes
            .iter()
            .all(|a| a.is_some_and(|r| r.numeric_type == NumericType::Float32));
    for row in 0..rows {
        let start = row * layout.row_step;
        for column in 0..layout.width {
            let at = start + column * layout.point_step;
            let p = if fast {
                axes.map(|a| {
                    let o = at + a.map_or(0, |r| r.offset);
                    data.get(o..o + 4)
                        .and_then(|b| b.try_into().ok())
                        .map_or(f32::NAN, f32::from_le_bytes)
                })
            } else {
                axes.map(|a| a.map_or(0.0, |r| r.read(data, at, big) as f32))
            };
            if p.iter().all(|v| v.is_finite()) {
                positions.extend_from_slice(&p);
                offsets.push(at);
            }
        }
    }
    let finite = offsets.len();
    let not_finite = total - finite;
    if layout.dense && not_finite > 0 {
        problems.push(format!(
            "the cloud says it is dense, but {not_finite} of its points are not finite"
        ));
    }

    let thinned = thin(&positions, options.budget);
    let (positions, offsets) = match &thinned.kept {
        None => (positions, offsets),
        Some(kept) => (
            kept.iter()
                .flat_map(|&i| {
                    let i = i as usize * 3;
                    [positions[i], positions[i + 1], positions[i + 2]]
                })
                .collect(),
            kept.iter().map(|&i| offsets[i as usize]).collect(),
        ),
    };

    let (colours, colour_field) = colours(&plan, data, big, offsets.iter().copied(), offsets.len());

    Ok(Points {
        owner: 0,
        positions,
        colours,
        colour_field,
        fields: layout
            .fields
            .iter()
            .filter(|f| f.usable(layout.point_step))
            .map(|f| PointField {
                name: f.name.clone(),
                numeric_type: f.numeric_type.number(),
            })
            .collect(),
        of: finite,
        not_finite,
        voxel_m: thinned.voxel_m,
        size: 0.0,
    })
}

/// The colour data `plan` needs for the `n` points at `offsets`, and the field it came
/// from.
pub(crate) fn colours(
    plan: &Plan,
    data: &[u8],
    big: bool,
    offsets: impl Iterator<Item = usize>,
    n: usize,
) -> (PointColours, String) {
    match plan {
        Plan::Flat => (PointColours::Flat, String::new()),
        Plan::Value(reader, name) => {
            let values: Vec<f32> = offsets
                .map(|at| reader.read(data, at, big) as f32)
                .collect();
            let (min, max) = finite_range(&values);
            (PointColours::Values { values, min, max }, name.clone())
        }
        Plan::Packed(reader, name, alpha) => {
            let mut rgba = Vec::with_capacity(n * 4);
            for at in offsets {
                let [b, g, r, a] = reader.read_packed(data, at, big).to_le_bytes();
                rgba.extend_from_slice(&[r, g, b, if *alpha { a } else { 255 }]);
            }
            (PointColours::Rgba(rgba), name.clone())
        }
        Plan::Fields(readers) => {
            let mut rgba = Vec::with_capacity(n * 4);
            for at in offsets {
                for reader in readers {
                    rgba.push(reader.map_or(0, |r| unit_byte(r.read_normalised(data, at, big))));
                }
            }
            (PointColours::Rgba(rgba), String::new())
        }
    }
}

/// The smallest and largest finite values, or NaN and NaN when none is finite.
pub(crate) fn finite_range(values: &[f32]) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &v in values {
        if v.is_finite() {
            min = min.min(v);
            max = max.max(v);
        }
    }
    if min > max {
        (f32::NAN, f32::NAN)
    } else {
        (min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, offset: usize, numeric_type: NumericType) -> FieldSpec {
        FieldSpec {
            name: name.into(),
            offset,
            numeric_type,
            count: 1,
        }
    }

    fn xyz() -> Vec<FieldSpec> {
        vec![
            spec("x", 0, NumericType::Float32),
            spec("y", 4, NumericType::Float32),
            spec("z", 8, NumericType::Float32),
        ]
    }

    fn layout(data: &[u8], fields: Vec<FieldSpec>, point_step: usize) -> Layout<'_> {
        Layout {
            data,
            fields,
            point_step,
            row_step: data.len(),
            width: data.len() / point_step.max(1),
            height: 1,
            big_endian: false,
            dense: false,
        }
    }

    fn point(x: f32, y: f32, z: f32, extra: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(x.to_le_bytes());
        out.extend(y.to_le_bytes());
        out.extend(z.to_le_bytes());
        out.extend(extra);
        out
    }

    fn read(layout: &Layout<'_>, colour: ColourBy) -> (Points, Vec<String>) {
        let mut problems = Vec::new();
        let options = PointOptions {
            budget: MOST_POINTS,
            colour,
        };
        let points = read_points(layout, &options, &mut problems).unwrap();
        (points, problems)
    }

    #[test]
    fn auto_colour_should_prefer_packed_rgb_then_intensity_then_z() {
        assert_eq!(
            auto_colour(&["x", "intensity", "RGB"], true, true),
            ColourBy::Rgb("RGB".into())
        );
        assert_eq!(
            auto_colour(&["x", "y", "z", "i"], true, true),
            ColourBy::Value("i".into())
        );
        assert_eq!(
            auto_colour(&["x", "y", "z"], true, true),
            ColourBy::Value("z".into())
        );
        assert_eq!(
            auto_colour(&["range"], true, true),
            ColourBy::Value("range".into())
        );
    }

    #[test]
    fn auto_colour_should_choose_separate_fields_when_all_four_are_there() {
        assert_eq!(
            auto_colour(&["rgb", "red", "green", "blue", "alpha"], true, true),
            ColourBy::RgbaFields
        );
    }

    #[test]
    fn read_points_should_read_a_packed_bgra_field_as_its_bytes() {
        // 0xAARRGGBB little-endian: bytes BB GG RR AA.
        let data = point(1.0, 2.0, 3.0, &[0x30, 0x20, 0x10, 0x80]);
        let mut fields = xyz();
        fields.push(spec("rgba", 12, NumericType::Uint32));

        let (points, _) = read(&layout(&data, fields, 16), ColourBy::Rgba("rgba".into()));

        assert_eq!(
            points.colours,
            PointColours::Rgba(vec![0x10, 0x20, 0x30, 0x80])
        );
    }

    #[test]
    fn read_points_should_leave_alpha_to_the_panel_for_packed_rgb() {
        let data = point(1.0, 2.0, 3.0, &[0x30, 0x20, 0x10, 0x00]);
        let mut fields = xyz();
        fields.push(spec("rgb", 12, NumericType::Float32));

        let (points, _) = read(&layout(&data, fields, 16), ColourBy::Rgb("rgb".into()));

        assert_eq!(
            points.colours,
            PointColours::Rgba(vec![0x10, 0x20, 0x30, 255])
        );
    }

    #[test]
    fn read_points_should_scale_separate_integer_fields_by_their_largest_value() {
        let mut extra = vec![255u8, 0];
        extra.extend(32_767i16.to_le_bytes());
        extra.extend(0.5f32.to_le_bytes());
        extra.extend(65_535u16.to_le_bytes());
        let data = point(0.0, 0.0, 0.0, &extra);
        let mut fields = xyz();
        fields.push(spec("red", 12, NumericType::Uint8));
        fields.push(spec("green", 14, NumericType::Int16));
        fields.push(spec("blue", 16, NumericType::Float32));
        fields.push(spec("alpha", 20, NumericType::Uint16));

        let (points, _) = read(&layout(&data, fields, 22), ColourBy::RgbaFields);

        assert_eq!(points.colours, PointColours::Rgba(vec![255, 255, 128, 255]));
    }

    #[test]
    fn read_points_should_read_a_missing_separate_field_as_zero_and_say_so() {
        let data = point(0.0, 0.0, 0.0, &[255, 255, 255]);
        let mut fields = xyz();
        fields.push(spec("red", 12, NumericType::Uint8));
        fields.push(spec("green", 13, NumericType::Uint8));
        fields.push(spec("blue", 14, NumericType::Uint8));

        let (points, problems) = read(&layout(&data, fields, 15), ColourBy::RgbaFields);

        assert_eq!(points.colours, PointColours::Rgba(vec![255, 255, 255, 0]));
        assert_eq!(problems.len(), 1, "{problems:?}");
    }

    #[test]
    fn read_points_should_colour_by_x_when_the_field_is_not_there() {
        let data = point(5.0, 0.0, 0.0, &[]);

        let (points, problems) = read(
            &layout(&data, xyz(), 12),
            ColourBy::Value("intensity".into()),
        );

        assert_eq!(points.colour_field, "x");
        assert_eq!(
            points.colours,
            PointColours::Values {
                values: vec![5.0],
                min: 5.0,
                max: 5.0
            }
        );
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn read_points_should_read_a_missing_axis_as_zero() {
        let mut data = Vec::new();
        data.extend(1.0f32.to_le_bytes());
        data.extend(2.0f32.to_le_bytes());
        let fields = vec![
            spec("x", 0, NumericType::Float32),
            spec("y", 4, NumericType::Float32),
        ];

        let (points, _) = read(&layout(&data, fields, 8), ColourBy::Flat);

        assert_eq!(points.positions, [1.0, 2.0, 0.0]);
    }

    #[test]
    fn read_points_should_refuse_points_with_only_one_axis() {
        let data = 1.0f32.to_le_bytes();
        let fields = vec![spec("x", 0, NumericType::Float32)];
        let mut problems = Vec::new();

        let result = read_points(
            &layout(&data, fields, 4),
            &PointOptions::default(),
            &mut problems,
        );

        assert!(matches!(result, Err(SceneError::Invalid(_))));
    }

    #[test]
    fn read_points_should_not_use_a_field_that_runs_past_its_point() {
        let data = point(1.0, 2.0, 3.0, &[7]);
        let mut fields = xyz();
        fields.push(spec("intensity", 12, NumericType::Float32));

        let (points, problems) = read(&layout(&data, fields, 13), ColourBy::Auto);

        assert_eq!(points.colour_field, "z");
        assert!(
            problems.iter().any(|p| p.contains("intensity")),
            "{problems:?}"
        );
    }

    #[test]
    fn read_points_should_not_use_a_field_whose_count_is_not_one() {
        let data = point(1.0, 2.0, 3.0, &[0; 8]);
        let mut fields = xyz();
        fields.push(FieldSpec {
            count: 2,
            ..spec("intensity", 12, NumericType::Float32)
        });

        let (points, _) = read(&layout(&data, fields, 20), ColourBy::Auto);

        assert_eq!(points.colour_field, "z");
    }

    #[test]
    fn read_points_should_thin_to_the_budget_and_say_so() {
        let data: Vec<u8> = (0..1000)
            .flat_map(|i| point(i as f32, 0.0, 0.0, &[]))
            .collect();
        let mut problems = Vec::new();
        let options = PointOptions {
            budget: 100,
            colour: ColourBy::Flat,
        };

        let points = read_points(&layout(&data, xyz(), 12), &options, &mut problems).unwrap();

        assert!(points.len() <= 100 && points.len() > 50, "{}", points.len());
        assert_eq!(points.of, 1000);
        assert!(points.voxel_m > 0.0);
    }

    #[test]
    fn read_points_should_keep_each_points_colour_with_it_when_thinned() {
        // Intensity equal to x, so a kept point's value says which point it was.
        let data: Vec<u8> = (0..1000)
            .flat_map(|i| point(i as f32, 0.0, 0.0, &(i as f32).to_le_bytes()))
            .collect();
        let mut fields = xyz();
        fields.push(spec("intensity", 12, NumericType::Float32));
        let options = PointOptions {
            budget: 100,
            colour: ColourBy::Auto,
        };

        let points = read_points(&layout(&data, fields, 16), &options, &mut Vec::new()).unwrap();

        let PointColours::Values { values, .. } = &points.colours else {
            panic!("{:?}", points.colours);
        };
        for (i, value) in values.iter().enumerate() {
            assert_eq!(points.positions[i * 3], *value);
        }
    }

    #[test]
    fn finite_range_should_skip_nan_and_infinity() {
        assert_eq!(
            finite_range(&[f32::NAN, 2.0, f32::INFINITY, -1.0]),
            (-1.0, 2.0)
        );
        assert!(finite_range(&[f32::NAN]).0.is_nan());
    }

    #[test]
    fn read_packed_should_take_a_narrow_field_as_its_value() {
        let reader = Reader {
            offset: 0,
            numeric_type: NumericType::Uint8,
        };

        assert_eq!(reader.read_packed(&[0x42], 0, false), 0x42);
    }
}
