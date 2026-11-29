//! Grids: `nav_msgs/OccupancyGrid` and `foxglove.Grid`, as one texture each in the x–y
//! plane of the grid's pose.
//!
//! - An occupancy grid's cells are coloured through RViz's "map" palette, Foxglove's
//!   default for maps (`makeMapPalette` in RViz's `map_display.cpp`): 0 (free) white to
//!   100 (occupied) black in steps of grey, 101 to 127 green and −128 to −2 red to yellow
//!   for values no map should hold, and −1 (unknown) a grey green.
//! - A `foxglove.Grid` is coloured by its `red`, `green`, `blue` and `alpha` fields when
//!   it has all four, as Foxglove's "RGBA (separate fields)"; otherwise by the value of
//!   the field asked for, or of its first field, through the panel's colour map. Cells
//!   are read at `row × row_stride + column × cell_stride`, in the byte order of the
//!   numeric type, little endian as the schema says.
//! - A grid larger than [`MOST_CELLS`] is refused, saying so: a texture past that is
//!   more than any view shows (rule 1).

use disrupt_decode::Value;

use crate::drawing::{Grid, GridCells, Rgba};
use crate::points::finite_range;
use crate::read::{
    bytes, count, field, header, items, malformed, number, pose, signed_bytes, text, time,
};
use crate::{Drawing, Group, SceneError};

/// The most cells a grid may have: 4096 × 4096.
pub const MOST_CELLS: u64 = 4096 * 4096;

/// RViz's "map" palette, by the cell's byte (−1 is 255).
fn map_palette() -> Box<[Rgba; 256]> {
    let mut palette = Box::new([Rgba([0, 0, 0, 255]); 256]);
    for (i, slot) in palette.iter_mut().enumerate().take(101) {
        let v = (255 - (255 * i) / 100) as u8;
        *slot = Rgba([v, v, v, 255]);
    }
    for slot in palette.iter_mut().take(128).skip(101) {
        *slot = Rgba([0, 255, 0, 255]);
    }
    for (i, slot) in palette.iter_mut().enumerate().take(255).skip(128) {
        *slot = Rgba([255, ((255 * (i - 128)) / (254 - 128)) as u8, 0, 255]);
    }
    palette[255] = Rgba([0x70, 0x89, 0x86, 255]);
    palette
}

fn check_size(columns: u64, rows: u64) -> Result<(u32, u32), SceneError> {
    let cells = columns.saturating_mul(rows);
    if cells > MOST_CELLS {
        return Err(SceneError::Invalid(format!(
            "the grid has {columns} × {rows} cells, more than the {MOST_CELLS} drawn"
        )));
    }
    Ok((
        u32::try_from(columns).unwrap_or(u32::MAX),
        u32::try_from(rows).unwrap_or(u32::MAX),
    ))
}

/// Draws a `nav_msgs/OccupancyGrid`.
pub fn occupancy_grid(message: &Value) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    let info = field(message, "info").ok_or_else(|| malformed("info", "is missing"))?;
    let resolution = number(info, "resolution")?;
    let (width, height) = check_size(count(info, "width")?, count(info, "height")?)?;
    let data = signed_bytes(message, "data")?;
    let cells = width as usize * height as usize;
    if data.len() < cells {
        return Err(SceneError::Invalid(format!(
            "the map is {width} × {height} cells but holds {}",
            data.len()
        )));
    }
    let mut group = Group::new(frame_id, stamp);
    group.pose = pose(info.get("origin"))?;
    group.grids.push(Grid {
        owner: 0,
        columns: width,
        rows: height,
        x: 0,
        y: 0,
        width,
        height,
        cell_size: [resolution as f32; 2],
        colour_field: String::new(),
        cells: GridCells::Occupancy {
            values: data[..cells].to_vec(),
            palette: map_palette(),
        },
    });
    Ok(Drawing::of(group))
}

/// Reads one value of a `foxglove.PackedElementField`'s numeric type, little endian.
fn read(data: &[u8], at: usize, numeric_type: u64) -> Option<f64> {
    let take = |n: usize| data.get(at..at + n);
    Some(match numeric_type {
        1 => f64::from(*data.get(at)?),
        2 => f64::from(*data.get(at)? as i8),
        3 => f64::from(u16::from_le_bytes(take(2)?.try_into().ok()?)),
        4 => f64::from(i16::from_le_bytes(take(2)?.try_into().ok()?)),
        5 => f64::from(u32::from_le_bytes(take(4)?.try_into().ok()?)),
        6 => f64::from(i32::from_le_bytes(take(4)?.try_into().ok()?)),
        7 => f64::from(f32::from_le_bytes(take(4)?.try_into().ok()?)),
        8 => f64::from_le_bytes(take(8)?.try_into().ok()?),
        _ => return None,
    })
}

/// Draws a `foxglove.Grid`, coloured by `colour_field` (its first field when empty).
pub fn foxglove_grid(message: &Value, colour_field: &str) -> Result<Drawing, SceneError> {
    let frame_id = text(message, "frame_id")?;
    let stamp = time(message.get("timestamp"), "timestamp")?;
    let columns = count(message, "column_count")?;
    let cell_size = field(message, "cell_size");
    let cell = [
        cell_size.map_or(Ok(1.0), |c| number(c, "x"))?,
        cell_size.map_or(Ok(1.0), |c| number(c, "y"))?,
    ];
    let row_stride = count(message, "row_stride")? as usize;
    let cell_stride = count(message, "cell_stride")? as usize;
    let data = bytes(message, "data")?;
    let rows = if row_stride == 0 {
        0
    } else {
        (data.len() / row_stride) as u64
    };
    let (width, height) = check_size(columns, rows)?;
    let fields: Vec<(String, u64, u64)> = items(message, "fields")?
        .iter()
        .map(|f| {
            Ok((
                text(f, "name")?.to_string(),
                count(f, "offset")?,
                count(f, "type")?,
            ))
        })
        .collect::<Result<_, SceneError>>()?;
    if fields.is_empty() {
        return Err(malformed("fields", "is empty"));
    }
    let n = width as usize * height as usize;
    let offset = |row: usize, column: usize| row * row_stride + column * cell_stride;
    let find = |name: &str| fields.iter().find(|(n, _, _)| n == name);
    let separate = ["red", "green", "blue", "alpha"].map(find);
    let mut problems = Vec::new();
    let (cells, colour_field) = if separate.iter().all(Option::is_some) {
        let mut rgba = Vec::with_capacity(n * 4);
        for row in 0..height as usize {
            for column in 0..width as usize {
                for (_, at, kind) in separate.iter().flatten() {
                    let v = read(&data, offset(row, column) + *at as usize, *kind).unwrap_or(0.0);
                    // Integers are 0 to 255 as written; floats 0 to 1.
                    let byte = if *kind >= 7 { v * 255.0 } else { v };
                    rgba.push(byte.clamp(0.0, 255.0) as u8);
                }
            }
        }
        (GridCells::Rgba(rgba), String::new())
    } else {
        let chosen = if colour_field.is_empty() {
            Some(&fields[0])
        } else {
            find(colour_field)
        };
        let (name, at, kind) = match chosen {
            Some(found) => found,
            None => {
                problems.push(format!(
                    "the grid has no field `{colour_field}`, so it is coloured by `{}`",
                    fields[0].0
                ));
                &fields[0]
            }
        };
        let mut values = Vec::with_capacity(n);
        for row in 0..height as usize {
            for column in 0..width as usize {
                values.push(
                    read(&data, offset(row, column) + *at as usize, *kind)
                        .map_or(f32::NAN, |v| v as f32),
                );
            }
        }
        let (min, max) = finite_range(&values);
        (GridCells::Values { values, min, max }, name.clone())
    };
    let mut group = Group::new(frame_id, stamp);
    group.pose = pose(message.get("pose"))?;
    group.grids.push(Grid {
        owner: 0,
        columns: width,
        rows: height,
        x: 0,
        y: 0,
        width,
        height,
        cell_size: [cell[0] as f32, cell[1] as f32],
        colour_field,
        cells,
    });
    let mut drawing = Drawing::of(group);
    drawing.problems = problems;
    Ok(drawing)
}
