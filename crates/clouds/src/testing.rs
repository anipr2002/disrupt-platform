//! Draco clouds written for the tests by draco-core's own encoder.

use draco_core::{
    DataType, EncoderBuffer, EncoderOptions, GeometryAttributeType, Metadata, PointAttribute,
    PointCloud as DracoCloud, PointCloudEncoder,
};

use std::path::{Path, PathBuf};

use crate::{Field, NumericType, PackedCloud};

/// Draco's two ways of coding a point cloud.
#[derive(Debug, Clone, Copy)]
pub enum Method {
    Sequential,
    KdTree,
}

/// Encodes a cloud; `bits` of 0 keeps floats exact (sequential only).
pub fn encode(cloud: DracoCloud, method: Method, bits: i32) -> Vec<u8> {
    let mut options = EncoderOptions::new();
    options.set_encoding_method(match method {
        Method::Sequential => 0,
        Method::KdTree => 1,
    });
    if bits > 0 {
        options.set_global_int("quantization_bits", bits);
    }
    let mut encoder = PointCloudEncoder::new();
    encoder.set_point_cloud(cloud);
    let mut buffer = EncoderBuffer::new();
    encoder.encode(&options, &mut buffer).unwrap();
    buffer.data().to_vec()
}

/// An attribute holding exactly these bytes, as many values as they make.
pub fn attribute_with(
    attribute_type: GeometryAttributeType,
    data_type: DataType,
    components: u8,
    bytes: &[u8],
) -> PointAttribute {
    let entry = usize::from(components) * data_type.byte_length();
    let values = bytes.len().checked_div(entry).unwrap_or(0);
    let mut attribute = PointAttribute::new();
    attribute.init(attribute_type, components, data_type, false, values);
    attribute.buffer_mut().data_mut().copy_from_slice(bytes);
    attribute
}

/// A GENERIC attribute holding these bytes.
pub fn generic(data_type: DataType, components: u8, bytes: &[u8]) -> PointAttribute {
    attribute_with(GeometryAttributeType::Generic, data_type, components, bytes)
}

/// A cloud of these points and nothing else.
pub fn cloud_with_position(points: &[[f32; 3]]) -> DracoCloud {
    let bytes: Vec<u8> = points
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut cloud = DracoCloud::new();
    cloud.set_num_points(points.len());
    cloud.add_attribute(attribute_with(
        GeometryAttributeType::Position,
        DataType::Float32,
        3,
        &bytes,
    ));
    cloud
}

/// Adds an attribute with its name in its metadata, as the Foxglove SDK names fields.
pub fn named(cloud: &mut DracoCloud, attribute: PointAttribute, name: &str) -> i32 {
    let id = cloud.add_attribute(attribute);
    let mut metadata = Metadata::new();
    metadata.set_string("name", name).unwrap();
    cloud.set_attribute_metadata(id, metadata).unwrap();
    id
}

/// The `x`, `y`, `z` of every point of a packed cloud.
pub fn position_values(cloud: &PackedCloud) -> Vec<[f32; 3]> {
    let offsets = ["x", "y", "z"].map(|name| cloud.field(name).unwrap().offset as usize);
    cloud
        .data
        .chunks_exact(cloud.point_stride as usize)
        .map(|point| offsets.map(|o| f32::from_le_bytes(point[o..o + 4].try_into().unwrap())))
        .collect()
}

/// A file under `fixtures`.
pub fn fixture(path: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(path)).unwrap()
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// A Draco payload from `fixtures/draco`.
pub fn payload(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join("draco").join(format!("{name}.drc"))).unwrap()
}

/// The names of every payload Google's decoder was run on.
pub fn fixture_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures().join("expected"))
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".json").map(str::to_string)
        })
        .collect();
    names.sort();
    names
}

/// What Foxglove's app makes of a payload, as `fixtures/expected.mjs` wrote it down: the
/// cloud, or the error it refused the payload with.
pub fn expected(name: &str) -> Result<PackedCloud, String> {
    let folder = fixtures().join("expected");
    let text = std::fs::read_to_string(folder.join(format!("{name}.json"))).unwrap();
    let summary: serde_json::Value = serde_json::from_str(&text).unwrap();
    if let Some(error) = summary.get("error") {
        return Err(error.as_str().unwrap().to_string());
    }
    let fields = summary["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| Field {
            name: field["name"].as_str().unwrap().to_string(),
            offset: field["offset"].as_u64().unwrap() as u32,
            numeric_type: numeric_type(field["type"].as_u64().unwrap()),
        })
        .collect();
    Ok(PackedCloud {
        point_stride: summary["point_stride"].as_u64().unwrap() as u32,
        fields,
        data: std::fs::read(folder.join(format!("{name}.bin"))).unwrap(),
    })
}

/// The points that went into `sdk-lossless`.
pub fn lossless_input() -> Vec<u8> {
    std::fs::read(fixtures().join("draco/sdk-lossless.input.bin")).unwrap()
}

fn numeric_type(number: u64) -> NumericType {
    [
        NumericType::Uint8,
        NumericType::Int8,
        NumericType::Uint16,
        NumericType::Int16,
        NumericType::Uint32,
        NumericType::Int32,
        NumericType::Float32,
        NumericType::Float64,
    ]
    .into_iter()
    .find(|t| u64::from(t.number()) == number)
    .unwrap()
}
