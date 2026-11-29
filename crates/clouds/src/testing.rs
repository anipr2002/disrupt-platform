//! Draco clouds written for the tests by draco-core's own encoder.

use draco_core::{
    DataType, EncoderBuffer, EncoderOptions, GeometryAttributeType, Metadata, PointAttribute,
    PointCloud as DracoCloud, PointCloudEncoder,
};

use crate::PackedCloud;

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
