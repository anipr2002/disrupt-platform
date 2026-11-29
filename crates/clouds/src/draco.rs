//! A Draco payload to the packed cloud Foxglove's app makes of it.
//!
//! What Foxglove's worker (`WorkerCompressedPointCloudDecoder.worker-*.js` in the app's
//! bundle, read on 2026-11-29) does, rule by rule, and where each is kept here:
//!
//! - An empty payload is an empty cloud with no fields and a stride of 0, not an error.
//! - A header that names a mesh, or any geometry but a point cloud, is refused.
//! - The POSITION attribute must exist and be three float32 components; it becomes `x`,
//!   `y`, `z`, first in every point.
//! - Every other attribute follows, in the order the payload holds them, with its own
//!   numeric type. A COLOR of three or four components is `red`, `green`, `blue` and
//!   `alpha`; any other attribute is named by its metadata's `name`, else its
//!   `attribute_name` (each trimmed, and skipped when that leaves nothing), else
//!   `attribute_<unique id>`. One of several components gets `_x`, `_y`, `_z`, `_w` (two
//!   to four components) or `_0`, `_1`, … (five or more). A name already taken gets `_1`,
//!   `_2`, … until it is not.
//! - A 64-bit integer or boolean attribute is refused: no `PackedElementField` holds one.
//! - A cloud over 268,435,456 bytes is refused.
//!
//! The limit is draco-core's own ceiling, so a payload claiming more is refused before
//! anything is allocated for it; draco-core's budget, always on, refuses allocations the
//! payload is too short to be describing.

use std::collections::HashSet;

use draco_core::{
    DataType, DecodeLimits, DecoderBuffer, ErrorKind, GeometryAttributeType, PointAttribute,
    PointCloud as DracoCloud, PointCloudDecoder, PointIndex,
};

use crate::CloudError;
use crate::packed::{Field, NumericType, PackedCloud};

/// The most bytes a decoded cloud may take, as Foxglove's worker allows (`Tn`, 256 MiB).
pub const MAX_DECODED_BYTES: u64 = 256 << 20;

/// What POSITION takes per point, the least any accepted point takes.
const POSITION_BYTES: u64 = 12;

/// Decodes a Draco payload into the cloud Foxglove's app makes of it, on this thread.
pub fn decode_draco(payload: &[u8]) -> Result<PackedCloud, CloudError> {
    decode(payload, MAX_DECODED_BYTES, 1)
}

/// [`decode_draco`], with a ceiling on the decoded bytes and on the threads draco-core
/// may use (`0` for as many as the machine has, up to sixteen).
pub(crate) fn decode(
    payload: &[u8],
    max_bytes: u64,
    threads: i32,
) -> Result<PackedCloud, CloudError> {
    if payload.is_empty() {
        return Ok(PackedCloud::default());
    }
    if let Some(geometry) = geometry_type(payload).filter(|&g| g != 0) {
        return Err(CloudError::NotPointCloud { geometry });
    }
    // A cloud with more points than this would be over the ceiling on POSITION alone, so
    // the point count is refused as soon as the header gives it.
    let limits = DecodeLimits::default()
        .with_max_points(max_bytes / POSITION_BYTES)
        .with_max_decoded_bytes(max_bytes);
    let mut buffer = DecoderBuffer::new(payload).with_limits(limits);
    let mut decoder = PointCloudDecoder::new();
    decoder.set_threads(threads);
    let mut cloud = DracoCloud::new();
    decoder
        .decode(&mut buffer, &mut cloud)
        .map_err(|error| match error.kind() {
            ErrorKind::LimitExceeded => CloudError::TooLarge(error.message().to_string()),
            _ => CloudError::Draco(error.to_string()),
        })?;
    pack(&cloud)
}

/// The geometry a whole Draco header says follows: 0 for a point cloud, 1 for a mesh.
fn geometry_type(payload: &[u8]) -> Option<u8> {
    // "DRACO", two version bytes, the geometry, the method and two bytes of flags: Google's
    // decoder answers only once it has all eleven.
    if payload.len() < 11 || !payload.starts_with(b"DRACO") {
        return None;
    }
    payload.get(7).copied()
}

/// One attribute and where it goes in each point.
struct Column<'a> {
    attribute: &'a PointAttribute,
    names: Vec<String>,
    numeric_type: NumericType,
}

/// Packs a decoded Draco cloud as Foxglove's worker does.
fn pack(cloud: &DracoCloud) -> Result<PackedCloud, CloudError> {
    let points = cloud.num_points();
    let position_id = cloud.named_attribute_id(GeometryAttributeType::Position);
    let position = attribute(cloud, position_id).ok_or(CloudError::NoPosition)?;
    if position.data_type() != DataType::Float32 || position.num_components() != 3 {
        return Err(CloudError::Position {
            data_type: format!("{:?}", position.data_type()),
            components: position.num_components(),
        });
    }
    let mut columns = vec![Column {
        attribute: position,
        names: vec!["x".into(), "y".into(), "z".into()],
        numeric_type: NumericType::Float32,
    }];
    let mut taken: HashSet<String> = columns[0].names.iter().cloned().collect();
    for id in (0..cloud.num_attributes()).filter(|&id| id != position_id) {
        let Some(attribute) = attribute(cloud, id) else {
            continue;
        };
        let numeric_type =
            numeric_type(attribute.data_type()).ok_or_else(|| CloudError::DataType {
                unique_id: attribute.unique_id(),
                data_type: format!("{:?}", attribute.data_type()),
            })?;
        let names = unique(names(cloud, attribute), &mut taken);
        columns.push(Column {
            attribute,
            names,
            numeric_type,
        });
    }

    let mut fields = Vec::new();
    let mut stride = 0usize;
    for column in &columns {
        for name in &column.names {
            fields.push(Field {
                name: name.clone(),
                // Under 256 MiB a point, as the ceiling on the whole cloud makes it.
                offset: u32::try_from(stride).map_err(|_| too_large(stride))?,
                numeric_type: column.numeric_type,
            });
            stride += column.numeric_type.size();
        }
    }
    let point_stride = u32::try_from(stride).map_err(|_| too_large(stride))?;
    let mut data = vec![0; points * stride];
    let mut at = 0;
    for column in &columns {
        let width = column.names.len() * column.numeric_type.size();
        copy_column(column.attribute, points, &mut data, stride, at, width)?;
        at += width;
    }
    Ok(PackedCloud {
        point_stride,
        fields,
        data,
    })
}

/// The attribute with this id, if there is one.
fn attribute(cloud: &DracoCloud, id: i32) -> Option<&PointAttribute> {
    if id < 0 {
        return None;
    }
    cloud.try_attribute(id).ok()
}

fn too_large(bytes: usize) -> CloudError {
    CloudError::TooLarge(format!("a point would take {bytes} bytes"))
}

/// The field type an attribute's values keep, as Foxglove's worker maps Draco's types.
fn numeric_type(data_type: DataType) -> Option<NumericType> {
    Some(match data_type {
        DataType::Int8 => NumericType::Int8,
        DataType::Uint8 => NumericType::Uint8,
        DataType::Int16 => NumericType::Int16,
        DataType::Uint16 => NumericType::Uint16,
        DataType::Int32 => NumericType::Int32,
        DataType::Uint32 => NumericType::Uint32,
        DataType::Float32 => NumericType::Float32,
        DataType::Float64 => NumericType::Float64,
        DataType::Int64 | DataType::Uint64 | DataType::Bool | DataType::Invalid => return None,
    })
}

/// The names of an attribute's fields, before any is made unique.
fn names(cloud: &DracoCloud, attribute: &PointAttribute) -> Vec<String> {
    let components = usize::from(attribute.num_components());
    if attribute.attribute_type() == GeometryAttributeType::Color && matches!(components, 3 | 4) {
        return ["red", "green", "blue", "alpha"][..components]
            .iter()
            .map(|name| (*name).to_string())
            .collect();
    }
    let base = metadata_name(cloud, attribute.unique_id())
        .unwrap_or_else(|| format!("attribute_{}", attribute.unique_id()));
    if components <= 1 {
        return vec![base];
    }
    let axes: &[&str] = match components {
        2 => &["x", "y"],
        3 => &["x", "y", "z"],
        4 => &["x", "y", "z", "w"],
        _ => &[],
    };
    (0..components)
        .map(|i| match axes.get(i) {
            Some(axis) => format!("{base}_{axis}"),
            None => format!("{base}_{i}"),
        })
        .collect()
}

/// The first of the attribute's metadata entries `name` and `attribute_name` that is not
/// blank, trimmed.
fn metadata_name(cloud: &DracoCloud, unique_id: u32) -> Option<String> {
    let metadata = cloud.attribute_metadata_by_unique_id(unique_id)?.metadata();
    ["name", "attribute_name"].iter().find_map(|key| {
        let text = c_string(metadata.get_raw(key)?);
        let trimmed = js_trim(&text);
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

/// An entry's bytes as the worker gets them: through a C string, so up to the first NUL.
fn c_string(raw: &[u8]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

/// What JavaScript's `String.prototype.trim` takes off both ends, which is not quite
/// Rust's `trim`: JavaScript's takes U+FEFF and leaves U+0085.
fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c != '\u{85}' && (c.is_whitespace() || c == '\u{feff}'))
}

/// Each name, or the first of `name_1`, `name_2`, … not yet taken; then taken.
fn unique(names: Vec<String>, taken: &mut HashSet<String>) -> Vec<String> {
    names
        .into_iter()
        .map(|name| {
            let mut candidate = name.clone();
            let mut n = 1;
            while taken.contains(&candidate) {
                candidate = format!("{name}_{n}");
                n += 1;
            }
            taken.insert(candidate.clone());
            candidate
        })
        .collect()
}

/// Copies an attribute's value for every point into its place in each point.
fn copy_column(
    attribute: &PointAttribute,
    points: usize,
    data: &mut [u8],
    stride: usize,
    at: usize,
    width: usize,
) -> Result<(), CloudError> {
    let short = || CloudError::Values {
        unique_id: attribute.unique_id(),
        points,
    };
    let values = attribute.buffer().data();
    let entry = usize::from(attribute.num_components()) * attribute.data_type().byte_length();
    let step = usize::try_from(attribute.byte_stride()).map_err(|_| short())?;
    if points > 0 && entry != width {
        return Err(short());
    }
    if attribute.is_mapping_identity() && step == entry {
        // Every point's value in order, as draco-core decodes every point cloud: copied a
        // whole value at a time, which a million points a cloud needs.
        let values = values.get(..points * entry).ok_or_else(short)?;
        match width {
            _ if width == stride => data.copy_from_slice(values),
            1 => interleave::<1>(values, data, stride, at),
            2 => interleave::<2>(values, data, stride, at),
            4 => interleave::<4>(values, data, stride, at),
            8 => interleave::<8>(values, data, stride, at),
            12 => interleave::<12>(values, data, stride, at),
            _ => {
                for (out, value) in data
                    .chunks_exact_mut(stride)
                    .zip(values.chunks_exact(width))
                {
                    out[at..at + width].copy_from_slice(value);
                }
            }
        }
        return Ok(());
    }
    for (point, out) in data.chunks_exact_mut(stride).enumerate() {
        let index = attribute.mapped_index(PointIndex(point as u32)).0 as usize;
        let from = index.checked_mul(step).ok_or_else(short)?;
        let value = values.get(from..from + entry).ok_or_else(short)?;
        out[at..at + width].copy_from_slice(value);
    }
    Ok(())
}

/// Puts each `N`-byte value at `at` in its point. `N` known when compiling makes each copy
/// a move or two rather than a call.
fn interleave<const N: usize>(values: &[u8], data: &mut [u8], stride: usize, at: usize) {
    let (values, _) = values.as_chunks::<N>();
    for (out, value) in data.chunks_exact_mut(stride).zip(values) {
        out[at..at + N].copy_from_slice(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        Method, attribute_with, cloud_with_position, encode, expected, fixture_names, generic,
        lossless_input, named, payload, position_values,
    };

    /// The fixtures Foxglove's app cannot read and this crate does; each has a test below.
    const READ_WHERE_FOXGLOVE_CANNOT: [&str; 2] = ["sdk-empty", "sdk-lossless"];

    fn names_of(cloud: &PackedCloud) -> Vec<&str> {
        cloud.fields.iter().map(|f| f.name.as_str()).collect()
    }

    fn sequential(cloud: DracoCloud) -> PackedCloud {
        decode_draco(&encode(cloud, Method::Sequential, 0)).unwrap()
    }

    #[test]
    fn decode_should_give_an_empty_cloud_with_no_fields_for_an_empty_payload() {
        assert_eq!(decode_draco(&[]), Ok(PackedCloud::default()));
    }

    #[test]
    fn decode_should_put_position_first_as_x_y_z_float32() {
        let cloud = sequential(cloud_with_position(&[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]));

        assert_eq!(names_of(&cloud), ["x", "y", "z"]);
        assert_eq!(cloud.point_stride, 12);
        assert!(
            cloud
                .fields
                .iter()
                .all(|f| f.numeric_type == NumericType::Float32)
        );
        let offsets: Vec<u32> = cloud.fields.iter().map(|f| f.offset).collect();
        assert_eq!(offsets, [0, 4, 8]);
        assert_eq!(position_values(&cloud), [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
    }

    #[test]
    fn decode_should_pack_each_attribute_after_position_in_its_own_type() {
        let mut draco = cloud_with_position(&[[0.0; 3], [1.0; 3]]);
        named(
            &mut draco,
            generic(DataType::Uint16, 1, &[7, 0, 9, 1]),
            "ring",
        );

        let cloud = sequential(draco);

        assert_eq!(names_of(&cloud), ["x", "y", "z", "ring"]);
        let ring = cloud.field("ring").unwrap();
        assert_eq!((ring.offset, ring.numeric_type), (12, NumericType::Uint16));
        assert_eq!(cloud.point_stride, 14);
        assert_eq!(&cloud.data[12..14], &[7, 0]);
        assert_eq!(&cloud.data[26..28], &[9, 1]);
    }

    #[test]
    fn decode_should_place_each_one_byte_value_in_its_point() {
        let mut draco = cloud_with_position(&[[1.0; 3], [2.0; 3]]);
        named(&mut draco, generic(DataType::Int8, 1, &[3, 0xfc]), "return");

        let cloud = sequential(draco);

        assert_eq!(cloud.point_stride, 13);
        assert_eq!((cloud.data[12], cloud.data[25]), (3, 0xfc));
        assert_eq!(position_values(&cloud), [[1.0; 3], [2.0; 3]]);
    }

    #[test]
    fn decode_should_name_a_three_component_colour_red_green_blue() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        draco.add_attribute(attribute_with(
            GeometryAttributeType::Color,
            DataType::Uint8,
            3,
            &[10, 20, 30],
        ));

        let cloud = sequential(draco);

        assert_eq!(names_of(&cloud), ["x", "y", "z", "red", "green", "blue"]);
        assert_eq!(&cloud.data[12..15], &[10, 20, 30]);
    }

    #[test]
    fn decode_should_name_a_four_component_colour_with_alpha() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        draco.add_attribute(attribute_with(
            GeometryAttributeType::Color,
            DataType::Uint8,
            4,
            &[1, 2, 3, 4],
        ));

        let cloud = sequential(draco);

        assert_eq!(
            names_of(&cloud),
            ["x", "y", "z", "red", "green", "blue", "alpha"]
        );
    }

    #[test]
    fn decode_should_name_a_colour_of_other_sizes_as_any_attribute() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(attribute_with(
            GeometryAttributeType::Color,
            DataType::Uint8,
            2,
            &[1, 2],
        ));

        let cloud = sequential(draco);

        assert_eq!(
            names_of(&cloud),
            [
                "x".to_string(),
                "y".into(),
                "z".into(),
                format!("attribute_{id}_x"),
                format!("attribute_{id}_y")
            ]
        );
    }

    #[test]
    fn decode_should_name_an_attribute_by_its_unique_id_without_metadata() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(generic(DataType::Uint8, 1, &[5]));

        let cloud = sequential(draco);

        assert_eq!(cloud.fields[3].name, format!("attribute_{id}"));
    }

    #[test]
    fn decode_should_fall_back_to_attribute_name_when_name_is_blank() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(generic(DataType::Uint8, 1, &[5]));
        let mut metadata = draco_core::Metadata::new();
        metadata.set_raw("name", b" \t".to_vec()).unwrap();
        metadata
            .set_raw("attribute_name", b" reflectivity ".to_vec())
            .unwrap();
        draco.set_attribute_metadata(id, metadata).unwrap();

        let cloud = sequential(draco);

        assert_eq!(cloud.fields[3].name, "reflectivity");
    }

    #[test]
    fn decode_should_prefer_name_over_attribute_name() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(generic(DataType::Uint8, 1, &[5]));
        let mut metadata = draco_core::Metadata::new();
        metadata.set_raw("name", b"ring".to_vec()).unwrap();
        metadata
            .set_raw("attribute_name", b"reflectivity".to_vec())
            .unwrap();
        draco.set_attribute_metadata(id, metadata).unwrap();

        assert_eq!(sequential(draco).fields[3].name, "ring");
    }

    #[test]
    fn decode_should_suffix_axes_to_an_attribute_of_several_components() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        named(
            &mut draco,
            generic(DataType::Float32, 4, &[0; 16]),
            "orientation",
        );
        named(&mut draco, generic(DataType::Uint8, 2, &[0; 2]), "uv");

        let cloud = sequential(draco);

        assert_eq!(
            &names_of(&cloud)[3..],
            [
                "orientation_x",
                "orientation_y",
                "orientation_z",
                "orientation_w",
                "uv_x",
                "uv_y"
            ]
        );
    }

    #[test]
    fn decode_should_number_the_components_of_five_or_more() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        named(&mut draco, generic(DataType::Uint8, 5, &[0; 5]), "bins");

        let cloud = sequential(draco);

        assert_eq!(
            &names_of(&cloud)[3..],
            ["bins_0", "bins_1", "bins_2", "bins_3", "bins_4"]
        );
    }

    #[test]
    fn decode_should_suffix_a_name_already_taken() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        named(&mut draco, generic(DataType::Uint8, 1, &[1]), "x");
        named(&mut draco, generic(DataType::Uint8, 1, &[2]), "x");
        named(&mut draco, generic(DataType::Uint8, 1, &[3]), "x_1");

        let cloud = sequential(draco);

        assert_eq!(&names_of(&cloud)[3..], ["x_1", "x_2", "x_1_1"]);
    }

    #[test]
    fn decode_should_refuse_a_64_bit_integer_attribute() {
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(generic(DataType::Int64, 1, &[0; 8]));

        let result = decode_draco(&encode(draco, Method::Sequential, 0));

        assert_eq!(
            result,
            Err(CloudError::DataType {
                unique_id: id as u32,
                data_type: "Int64".into()
            })
        );
    }

    #[test]
    fn decode_should_refuse_a_cloud_with_no_position() {
        let mut draco = DracoCloud::new();
        draco.set_num_points(1);
        draco.add_attribute(generic(DataType::Float32, 3, &[0; 12]));

        let result = decode_draco(&encode(draco, Method::Sequential, 0));

        assert_eq!(result, Err(CloudError::NoPosition));
    }

    #[test]
    fn decode_should_refuse_a_position_that_is_not_three_float32s() {
        let mut draco = DracoCloud::new();
        draco.set_num_points(1);
        draco.add_attribute(attribute_with(
            GeometryAttributeType::Position,
            DataType::Float32,
            2,
            &[0; 8],
        ));

        let result = decode_draco(&encode(draco, Method::Sequential, 0));

        assert_eq!(
            result,
            Err(CloudError::Position {
                data_type: "Float32".into(),
                components: 2
            })
        );
    }

    #[test]
    fn decode_should_refuse_a_position_of_another_type() {
        let mut draco = DracoCloud::new();
        draco.set_num_points(1);
        draco.add_attribute(attribute_with(
            GeometryAttributeType::Position,
            DataType::Int32,
            3,
            &[0; 12],
        ));

        let result = decode_draco(&encode(draco, Method::Sequential, 0));

        assert_eq!(
            result,
            Err(CloudError::Position {
                data_type: "Int32".into(),
                components: 3
            })
        );
    }

    #[test]
    fn decode_should_refuse_a_mesh() {
        let mut payload = encode(cloud_with_position(&[[0.0; 3]]), Method::Sequential, 0);
        payload[7] = 1;

        assert_eq!(
            decode_draco(&payload),
            Err(CloudError::NotPointCloud { geometry: 1 })
        );
    }

    #[test]
    fn decode_should_refuse_what_is_not_draco() {
        let result = decode_draco(b"PLY not a draco payload");

        assert!(matches!(result, Err(CloudError::Draco(_))), "{result:?}");
    }

    #[test]
    fn decode_should_refuse_a_cloud_over_the_ceiling_and_take_one_at_it() {
        // Three float32 positions and one uint16: 14 bytes a point, 42 for three.
        let mut draco = cloud_with_position(&[[0.0; 3], [1.0; 3], [2.0; 3]]);
        named(&mut draco, generic(DataType::Uint16, 1, &[0; 6]), "ring");
        let payload = encode(draco, Method::Sequential, 0);

        assert_eq!(decode(&payload, 42, 1).map(|c| c.data.len()), Ok(42));
        assert!(
            matches!(decode(&payload, 41, 1), Err(CloudError::TooLarge(_))),
            "{:?}",
            decode(&payload, 41, 1)
        );
    }

    #[test]
    fn decode_should_refuse_a_point_count_over_the_ceiling_from_the_header() {
        // Points beyond what POSITION alone could hold under the ceiling: refused before a
        // single value is read.
        let payload = encode(cloud_with_position(&[[0.0; 3]; 4]), Method::Sequential, 0);

        let result = decode(&payload, 47, 1);

        assert!(
            matches!(&result, Err(CloudError::TooLarge(m)) if m.contains("points")),
            "{result:?}"
        );
    }

    /// A payload of one point whose header claims `points`: refused before anything is
    /// allocated for them, one way or the other.
    fn claiming(points: u32) -> Vec<u8> {
        let mut payload = encode(cloud_with_position(&[[0.0; 3]]), Method::Sequential, 0);
        // After the eleven bytes of header, with no metadata: the point count.
        payload[11..15].copy_from_slice(&points.to_le_bytes());
        payload
    }

    #[test]
    fn decode_draco_should_refuse_a_header_claiming_more_than_256_mib_of_positions() {
        // 22,369,622 points of 12 bytes: 268,435,464 bytes, 8 over the limit.
        let result = decode_draco(&claiming(22_369_622));

        assert!(matches!(result, Err(CloudError::TooLarge(_))), "{result:?}");
    }

    #[test]
    fn decode_draco_should_let_a_header_claim_up_to_256_mib_of_positions() {
        // 22,369,621 points: 268,435,452 bytes, under the limit, so the payload is refused
        // only for not holding them.
        let result = decode_draco(&claiming(22_369_621));

        assert!(matches!(result, Err(CloudError::Draco(_))), "{result:?}");
    }

    #[test]
    fn max_decoded_bytes_should_be_foxgloves_safety_limit() {
        assert_eq!(MAX_DECODED_BYTES, 268_435_456);
    }

    #[test]
    fn decode_should_keep_a_zero_point_cloud_s_fields() {
        let mut draco = cloud_with_position(&[]);
        named(&mut draco, generic(DataType::Float32, 1, &[]), "intensity");

        let cloud = sequential(draco);

        assert_eq!(names_of(&cloud), ["x", "y", "z", "intensity"]);
        assert_eq!(cloud.point_stride, 16);
        assert!(cloud.data.is_empty());
    }

    #[test]
    fn decode_should_give_the_same_cloud_on_every_thread_count() {
        let positions: Vec<[f32; 3]> = (0..2000).map(|i| [i as f32, 0.5, -1.0]).collect();
        let payload = encode(cloud_with_position(&positions), Method::KdTree, 12);

        assert_eq!(
            decode(&payload, MAX_DECODED_BYTES, 0),
            decode(&payload, MAX_DECODED_BYTES, 1)
        );
    }

    #[test]
    fn pack_should_follow_an_explicit_mapping_of_points_to_values() {
        let mut draco = cloud_with_position(&[[0.0; 3]; 3]);
        let mut ring = generic(DataType::Uint8, 1, &[10, 20]);
        ring.set_explicit_mapping_from(&[
            draco_core::AttributeValueIndex(1),
            draco_core::AttributeValueIndex(1),
            draco_core::AttributeValueIndex(0),
        ]);
        named(&mut draco, ring, "ring");

        let cloud = pack(&draco).unwrap();

        let rings: Vec<u8> = cloud.data.chunks(13).map(|p| p[12]).collect();
        assert_eq!(rings, [20, 20, 10]);
    }

    #[test]
    fn pack_should_place_values_of_any_width() {
        // Three uint16 components: six bytes, a width with no copy of its own.
        let mut draco = cloud_with_position(&[[0.0; 3]; 2]);
        named(
            &mut draco,
            generic(
                DataType::Uint16,
                3,
                &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
            ),
            "rgb16",
        );

        let cloud = pack(&draco).unwrap();

        assert_eq!(&cloud.data[12..18], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(&cloud.data[30..36], &[7, 8, 9, 10, 11, 12]);
    }

    #[test]
    fn pack_should_refuse_a_mapping_to_a_value_that_is_not_there() {
        let mut draco = cloud_with_position(&[[0.0; 3]; 2]);
        let mut ring = generic(DataType::Uint8, 1, &[10, 20]);
        ring.set_explicit_mapping_from(&[
            draco_core::AttributeValueIndex(0),
            draco_core::AttributeValueIndex(2),
        ]);
        let id = draco.add_attribute(ring);

        assert_eq!(
            pack(&draco),
            Err(CloudError::Values {
                unique_id: id as u32,
                points: 2
            })
        );
    }

    #[test]
    fn pack_should_refuse_an_attribute_with_fewer_values_than_points() {
        let mut draco = cloud_with_position(&[[0.0; 3]; 3]);
        let id = draco.add_attribute(generic(DataType::Uint8, 1, &[1, 2]));

        assert_eq!(
            pack(&draco),
            Err(CloudError::Values {
                unique_id: id as u32,
                points: 3
            })
        );
    }

    #[test]
    fn pack_should_refuse_an_attribute_whose_values_are_not_as_wide_as_its_fields() {
        // An attribute of no components still gets a field, as Foxglove's worker gives it
        // one, but has no values to fill it with.
        let mut draco = cloud_with_position(&[[0.0; 3]]);
        let id = draco.add_attribute(generic(DataType::Uint8, 0, &[]));

        assert_eq!(
            pack(&draco),
            Err(CloudError::Values {
                unique_id: id as u32,
                points: 1
            })
        );
    }

    // Foxglove's worker gives an attribute of no components one field, and refuses it
    // only when there are points to give values for.
    #[test]
    fn pack_should_give_an_attribute_of_no_components_a_field_when_there_are_no_points() {
        let mut draco = cloud_with_position(&[]);
        let id = draco.add_attribute(generic(DataType::Uint8, 0, &[]));

        let cloud = pack(&draco).unwrap();

        assert_eq!(cloud.fields[3].name, format!("attribute_{id}"));
        assert_eq!(cloud.point_stride, 13);
    }

    #[test]
    fn js_trim_should_take_what_javascript_takes() {
        assert_eq!(js_trim("\u{feff}\u{3000} ring\t\n\u{a0}"), "ring");
        assert_eq!(js_trim("\u{85}ring\u{85}"), "\u{85}ring\u{85}");
    }

    #[test]
    fn c_string_should_end_at_the_first_nul() {
        assert_eq!(c_string(b"ring\0ignored"), "ring");
        assert_eq!(c_string(b"ring"), "ring");
    }

    #[test]
    fn geometry_type_should_need_the_whole_header() {
        assert_eq!(geometry_type(b"DRACO\x02\x02\x01\x00\x00\x00"), Some(1));
        assert_eq!(geometry_type(b"DRACO\x02\x02\x01\x00\x00"), None);
        assert_eq!(geometry_type(b"DRACU\x02\x02\x01\x00\x00\x00"), None);
    }

    // Every payload in fixtures/draco, written by the Foxglove SDK's encoder or Google's,
    // against what Foxglove's app made of it (fixtures/expected): the same fields, offsets,
    // types and bytes, or a refusal where it refused.
    #[test]
    fn decode_should_agree_with_foxgloves_app_on_every_fixture() {
        let names = fixture_names();
        assert!(names.len() >= 17, "{names:?}");
        for name in names
            .iter()
            .filter(|n| !READ_WHERE_FOXGLOVE_CANNOT.contains(&n.as_str()))
        {
            let ours = decode_draco(&payload(name));
            match expected(name) {
                Ok(cloud) => assert!(ours.as_ref() == Ok(&cloud), "{name}: {ours:?}"),
                Err(error) => assert!(ours.is_err(), "{name}: Foxglove refused it ({error})"),
            }
        }
    }

    #[test]
    fn decode_should_refuse_a_mesh_from_googles_encoder() {
        assert_eq!(
            decode_draco(&payload("google-mesh")),
            Err(CloudError::NotPointCloud { geometry: 1 })
        );
    }

    #[test]
    fn decode_should_refuse_a_cloud_cut_short() {
        let result = decode_draco(&payload("google-kdtree-12-truncated"));

        assert!(matches!(result, Err(CloudError::Draco(_))), "{result:?}");
    }

    #[test]
    fn decode_should_name_attributes_as_foxgloves_app_does() {
        let cloud = decode_draco(&payload("google-names")).unwrap();

        assert_eq!(
            names_of(&cloud),
            [
                "x",
                "y",
                "z",
                "red",
                "green",
                "blue",
                "alpha",
                "intensity",
                "intensity_1",
                "x_1",
                "attribute_7_x",
                "attribute_7_y",
                "attribute_7_z",
                "bins_0",
                "bins_1",
                "bins_2",
                "bins_3",
                "bins_4"
            ]
        );
    }

    // Google's decoder decodes the float64 field, but its JavaScript binding has no way to
    // hand float64 values over, so Foxglove's app refuses the cloud. Ours gives exactly
    // what went in, whose fields the SDK laid out as Foxglove's app lays them out.
    #[test]
    fn decode_should_read_a_float64_field_that_foxgloves_app_refuses() {
        assert_eq!(
            expected("sdk-lossless"),
            Err("Draco attribute decoding failed".into())
        );

        let cloud = decode_draco(&payload("sdk-lossless")).unwrap();

        assert_eq!(
            names_of(&cloud),
            ["x", "y", "z", "intensity", "ring", "range"]
        );
        assert_eq!(
            cloud.field("range").map(|f| (f.offset, f.numeric_type)),
            Some((18, NumericType::Float64))
        );
        assert_eq!(cloud.data, lossless_input());
    }

    // Google's decoder fails on draco-core's coding of an empty integer attribute, so
    // Foxglove's app refuses the SDK's cloud of no points whenever it has an integer
    // field. Ours gives no points, with the cloud's fields.
    #[test]
    fn decode_should_read_an_empty_cloud_from_the_sdk_that_foxgloves_app_refuses() {
        assert_eq!(
            expected("sdk-empty"),
            Err("Draco decoding failed: Failed to decode point attributes.".into())
        );

        let cloud = decode_draco(&payload("sdk-empty")).unwrap();

        assert_eq!(names_of(&cloud), ["x", "y", "z", "intensity", "ring"]);
        assert_eq!(cloud.point_stride, 18);
        assert!(cloud.data.is_empty());
    }
}

/// A robot or a file can send anything: mutations of real payloads must decode or be
/// refused, never panic, hang or break the cloud's shape.
#[cfg(test)]
mod untrusted {
    use std::time::{Duration, Instant};

    use proptest::prelude::*;
    use proptest::sample::Index;

    use super::*;
    use crate::testing::{fixture_names, payload};

    /// A ceiling below the real one, so that a mutation which makes a header claim
    /// millions of points costs this shared machine tens of megabytes, not hundreds. The
    /// rule it tests is the same at any ceiling.
    const CEILING: u64 = 32 << 20;

    #[derive(Debug, Clone)]
    enum Mutation {
        Flip(Index, u8),
        Set(Index, u8),
        /// Within the first 64 bytes, where the header and the attribute descriptions
        /// that size everything sit.
        SetEarly(u8, u8),
        Truncate(Index),
        Insert(Index, Vec<u8>),
        Remove(Index, u8),
    }

    fn mutation() -> impl Strategy<Value = Mutation> {
        prop_oneof![
            (any::<Index>(), 0u8..8).prop_map(|(at, bit)| Mutation::Flip(at, bit)),
            (any::<Index>(), any::<u8>()).prop_map(|(at, b)| Mutation::Set(at, b)),
            (0u8..64, any::<u8>()).prop_map(|(at, b)| Mutation::SetEarly(at, b)),
            any::<Index>().prop_map(Mutation::Truncate),
            (any::<Index>(), prop::collection::vec(any::<u8>(), 1..16))
                .prop_map(|(at, bytes)| Mutation::Insert(at, bytes)),
            (any::<Index>(), 1u8..32).prop_map(|(at, n)| Mutation::Remove(at, n)),
        ]
    }

    fn apply(mut data: Vec<u8>, mutation: &Mutation) -> Vec<u8> {
        if data.is_empty() {
            return data;
        }
        match mutation {
            Mutation::Flip(at, bit) => {
                let i = at.index(data.len());
                data[i] ^= 1 << bit;
            }
            Mutation::Set(at, byte) => {
                let i = at.index(data.len());
                data[i] = *byte;
            }
            Mutation::SetEarly(at, byte) => {
                let i = usize::from(*at) % data.len();
                data[i] = *byte;
            }
            Mutation::Truncate(at) => data.truncate(at.index(data.len())),
            Mutation::Insert(at, bytes) => {
                let i = at.index(data.len());
                data.splice(i..i, bytes.iter().copied());
            }
            Mutation::Remove(at, n) => {
                let i = at.index(data.len());
                let end = (i + usize::from(*n)).min(data.len());
                data.drain(i..end);
            }
        }
        data
    }

    fn payloads() -> Vec<Vec<u8>> {
        fixture_names()
            .iter()
            .map(|name| payload(name))
            .filter(|p| !p.is_empty())
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(3000))]

        #[test]
        fn decode_should_never_panic_on_a_mutated_payload(
            which in any::<Index>(),
            mutations in prop::collection::vec(mutation(), 1..6),
        ) {
            let originals = payloads();
            let original = &originals[which.index(originals.len())];
            let data = mutations.iter().fold(original.clone(), apply);

            let started = Instant::now();
            let result = decode(&data, CEILING, 1);
            let took = started.elapsed();

            prop_assert!(took < Duration::from_secs(2), "{took:?} for {mutations:?}");
            if let Ok(cloud) = result {
                let stride = cloud.point_stride as usize;
                prop_assert!(stride > 0 || cloud.data.is_empty());
                prop_assert!(cloud.data.len() as u64 <= CEILING);
                if stride > 0 {
                    prop_assert_eq!(cloud.data.len() % stride, 0);
                }
                for field in &cloud.fields {
                    prop_assert!(field.offset as usize + field.numeric_type.size() <= stride);
                }
            }
        }
    }
}
