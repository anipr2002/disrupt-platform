//! Point clouds: `sensor_msgs/PointCloud2`, `foxglove.PointCloud` and
//! `foxglove.CompressedPointCloud`, the last decoded by `disrupt-clouds` into the packed
//! cloud Foxglove's app makes of it and then read as a `foxglove.PointCloud`, as the app
//! draws it. How points are read and coloured is in the module that reads them,
//! `points`.

use disrupt_clouds::{CompressedPointCloud, NumericType, PackedCloud, Pose, Time};
use disrupt_decode::Value;

use crate::points::{FieldSpec, Layout, PointOptions, read_points};
use crate::read::{boolean, bytes, count, field, header, items, pose, text, time, whole};
use crate::{Drawing, Group, SceneError};

/// `sensor_msgs/PointField`'s numbering of types, which is not Foxglove's.
fn ros_type(datatype: i64) -> Option<NumericType> {
    Some(match datatype {
        1 => NumericType::Int8,
        2 => NumericType::Uint8,
        3 => NumericType::Int16,
        4 => NumericType::Uint16,
        5 => NumericType::Int32,
        6 => NumericType::Uint32,
        7 => NumericType::Float32,
        8 => NumericType::Float64,
        _ => return None,
    })
}

/// `foxglove.PackedElementField`'s numbering of types.
pub(crate) fn foxglove_type(number: i64) -> Option<NumericType> {
    Some(match number {
        1 => NumericType::Uint8,
        2 => NumericType::Int8,
        3 => NumericType::Uint16,
        4 => NumericType::Int16,
        5 => NumericType::Uint32,
        6 => NumericType::Int32,
        7 => NumericType::Float32,
        8 => NumericType::Float64,
        _ => return None,
    })
}

fn offset(value: &Value) -> Result<usize, SceneError> {
    usize::try_from(count(value, "offset")?)
        .map_err(|_| SceneError::Invalid("a field's offset is too large".into()))
}

fn size(value: &Value, name: &str) -> Result<usize, SceneError> {
    usize::try_from(count(value, name)?)
        .map_err(|_| SceneError::Invalid(format!("`{name}` is too large")))
}

/// Draws a `sensor_msgs/PointCloud2`.
pub fn point_cloud2(message: &Value, options: &PointOptions) -> Result<Drawing, SceneError> {
    let (frame_id, stamp) = header(message)?;
    let data = bytes(message, "data")?;
    let mut problems = Vec::new();
    let mut fields = Vec::new();
    for item in items(message, "fields")? {
        let name = text(item, "name")?;
        match ros_type(whole(item, "datatype")?) {
            Some(numeric_type) => fields.push(FieldSpec {
                name: name.to_string(),
                offset: offset(item)?,
                numeric_type,
                count: count(item, "count")?,
            }),
            None => problems.push(format!(
                "field `{name}` has a type that is not a number type"
            )),
        }
    }
    let layout = Layout {
        data: &data,
        fields,
        point_step: size(message, "point_step")?,
        row_step: size(message, "row_step")?,
        width: size(message, "width")?,
        height: size(message, "height")?,
        big_endian: boolean(message, "is_bigendian")?,
        dense: boolean(message, "is_dense")?,
    };
    let points = read_points(&layout, options, &mut problems)?;
    let mut group = Group::new(frame_id, stamp);
    group.points.push(points);
    Ok(Drawing {
        groups: vec![group],
        problems,
    })
}

/// Draws a `foxglove.PointCloud`.
pub fn foxglove_point_cloud(
    message: &Value,
    options: &PointOptions,
) -> Result<Drawing, SceneError> {
    let data = bytes(message, "data")?;
    let mut problems = Vec::new();
    let mut fields = Vec::new();
    for item in items(message, "fields")? {
        let name = text(item, "name")?;
        match foxglove_type(whole(item, "type")?) {
            Some(numeric_type) => fields.push(FieldSpec {
                name: name.to_string(),
                offset: offset(item)?,
                numeric_type,
                count: 1,
            }),
            None => problems.push(format!(
                "field `{name}` has a type that is not a number type"
            )),
        }
    }
    let stride = size(message, "point_stride")?;
    cloud_drawing(
        text(message, "frame_id")?,
        time(field(message, "timestamp"), "timestamp")?,
        pose(field(message, "pose"))?,
        &data,
        fields,
        stride,
        options,
        problems,
    )
}

/// Draws a `foxglove.CompressedPointCloud`: decoded as Foxglove's app decodes it, then
/// drawn as the `foxglove.PointCloud` it makes.
pub fn compressed_point_cloud(
    message: &Value,
    options: &PointOptions,
) -> Result<Drawing, SceneError> {
    let decoded = CompressedPointCloud::from_value(message)?.decode()?;
    let PackedCloud {
        point_stride,
        fields,
        data,
    } = decoded.cloud;
    let fields = fields
        .into_iter()
        .map(|f| FieldSpec {
            name: f.name,
            offset: f.offset as usize,
            numeric_type: f.numeric_type,
            count: 1,
        })
        .collect();
    cloud_drawing(
        &decoded.frame_id,
        decoded.timestamp,
        decoded.pose,
        &data,
        fields,
        point_stride as usize,
        options,
        Vec::new(),
    )
}

/// A `foxglove.PointCloud`'s points, every `stride` bytes.
#[expect(clippy::too_many_arguments, reason = "the fields of one message")]
fn cloud_drawing(
    frame_id: &str,
    stamp: Time,
    pose: Pose,
    data: &[u8],
    fields: Vec<FieldSpec>,
    stride: usize,
    options: &PointOptions,
    mut problems: Vec<String>,
) -> Result<Drawing, SceneError> {
    // Foxglove's `#validateFoxglovePointCloud`.
    if stride == 0 && !data.is_empty() {
        return Err(SceneError::Invalid("`point_stride` is 0".into()));
    }
    if stride > 0 && !data.len().is_multiple_of(stride) {
        return Err(SceneError::Invalid(format!(
            "the data's {} bytes are not a whole number of {stride}-byte points",
            data.len()
        )));
    }
    if fields.is_empty() && !data.is_empty() {
        return Err(SceneError::Invalid("the cloud has no fields".into()));
    }
    let layout = Layout {
        data,
        fields,
        point_step: stride,
        row_step: data.len(),
        width: data.len().checked_div(stride).unwrap_or(0),
        height: 1,
        big_endian: false,
        dense: false,
    };
    let points = read_points(&layout, options, &mut problems)?;
    let mut group = Group::new(frame_id, stamp);
    group.pose = pose;
    group.points.push(points);
    Ok(Drawing {
        groups: vec![group],
        problems,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PointColours;
    use crate::points::ColourBy;
    use crate::testing::{STAMP, captured};

    fn only(drawing: &Drawing) -> &crate::Points {
        &drawing.groups[0].points[0]
    }

    fn draw(folder: &str) -> Drawing {
        let messages = captured(folder);
        point_cloud2(&messages[0], &PointOptions::default()).unwrap()
    }

    #[test]
    fn point_cloud2_should_leave_out_points_that_are_not_finite_ros2() {
        let drawing = draw("ros2/cloud");

        assert_eq!(
            only(&drawing).positions,
            [
                1.0, 2.0, 3.0, -1.0, 0.5, 2.0, 4.0, 5.0, 6.0, 0.25, -0.25, 0.0
            ]
        );
        assert_eq!(only(&drawing).not_finite, 2);
        assert_eq!(only(&drawing).of, 4);
    }

    #[test]
    fn point_cloud2_should_keep_its_frame_and_stamp() {
        let drawing = draw("ros2/cloud");

        assert_eq!(drawing.groups[0].frame_id, "lidar");
        assert_eq!(drawing.groups[0].stamp, STAMP);
    }

    // PCL packs 0x00RRGGBB into a float32 named `rgb`, which Foxglove picks first.
    #[test]
    fn point_cloud2_should_colour_by_packed_rgb_first_ros1() {
        let drawing = draw("ros1/cloud");

        assert_eq!(only(&drawing).colour_field, "rgb");
        assert_eq!(
            only(&drawing).colours,
            PointColours::Rgba(vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0x11, 0x22, 0x33, 255, 255, 255, 255, 255
            ])
        );
    }

    #[test]
    fn point_cloud2_should_offer_every_usable_field() {
        let drawing = draw("ros2/cloud");

        let names: Vec<&str> = only(&drawing)
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(names, ["x", "y", "z", "intensity", "rgb", "ring"]);
    }

    #[test]
    fn point_cloud2_should_colour_by_a_field_asked_for() {
        let messages = captured("ros2/cloud");
        let options = PointOptions {
            colour: ColourBy::Value("ring".into()),
            ..PointOptions::default()
        };

        let drawing = point_cloud2(&messages[0], &options).unwrap();

        assert_eq!(
            only(&drawing).colours,
            PointColours::Values {
                values: vec![0.0, 1.0, 4.0, 5.0],
                min: 0.0,
                max: 5.0
            }
        );
    }

    // Two rows of three, each row ending in 8 bytes of 0xEE that are not a point.
    #[test]
    fn point_cloud2_should_place_points_by_row_step_ros2() {
        let drawing = draw("ros2/cloud_organized");

        assert_eq!(
            only(&drawing).positions,
            [
                0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 2.0, 0.0, 1.0, 0.0, 1.0, 1.0, 2.0, 1.0, 1.0
            ]
        );
    }

    #[test]
    fn point_cloud2_should_take_alpha_from_packed_rgba_ros1() {
        let drawing = draw("ros1/cloud_organized");

        assert_eq!(
            only(&drawing).colours,
            PointColours::Rgba(vec![
                0x10, 0x20, 0x30, 0xFF, 0x40, 0x50, 0x60, 0x80, 0x70, 0x80, 0x90, 0x00, 0xA0, 0xB0,
                0xC0, 0xFF, 0x01, 0x02, 0x03, 0x7F
            ])
        );
    }

    #[test]
    fn point_cloud2_should_read_a_big_endian_cloud_in_its_own_byte_order_ros2() {
        let drawing = draw("ros2/cloud_big_endian");

        assert_eq!(
            only(&drawing).positions,
            [1.5, -2.5, 0.5, 3.0, 4.0, 5.0, -1.0, -1.0, -1.0]
        );
        assert_eq!(
            only(&drawing).colours,
            PointColours::Values {
                values: vec![1000.0, 2000.0, 65535.0],
                min: 1000.0,
                max: 65535.0
            }
        );
        assert!(drawing.problems.is_empty(), "{:?}", drawing.problems);
    }

    #[test]
    fn point_cloud2_should_read_separate_colour_fields_ros1() {
        let drawing = draw("ros1/cloud_rgba_fields");

        assert_eq!(
            only(&drawing).colours,
            PointColours::Rgba(vec![255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 0])
        );
    }

    #[test]
    fn point_cloud2_should_say_when_a_dense_cloud_has_points_that_are_not_finite() {
        let mut messages = captured("ros2/cloud");
        set(&mut messages[0], "is_dense", Value::Bool(true));

        let drawing = point_cloud2(&messages[0], &PointOptions::default()).unwrap();

        assert!(
            drawing.problems.iter().any(|p| p.contains("dense")),
            "{:?}",
            drawing.problems
        );
    }

    #[test]
    fn point_cloud2_should_draw_only_the_rows_its_data_holds() {
        let mut messages = captured("ros2/cloud_organized");
        set(&mut messages[0], "height", Value::UInt(3));

        let drawing = point_cloud2(&messages[0], &PointOptions::default()).unwrap();

        assert_eq!(only(&drawing).len(), 5);
        assert!(
            drawing
                .problems
                .iter()
                .any(|p| p.contains("2 of the cloud's 3 rows"))
        );
    }

    /// Replaces one top-level field of a decoded message.
    fn set(message: &mut Value, name: &str, value: Value) {
        let Value::Message(fields) = message else {
            panic!("not a message");
        };
        let slot = fields.iter_mut().find(|(n, _)| &**n == name).unwrap();
        slot.1 = value;
    }

    mod sdk_messages {
        use ::foxglove::Encode;
        use ::foxglove::messages as fox;

        use super::*;
        use crate::testing::sdk;

        fn cloud(data: Vec<u8>, stride: u32) -> fox::PointCloud {
            fox::PointCloud {
                timestamp: Some(fox::Timestamp::new(5, 6)),
                frame_id: "lidar".into(),
                pose: Some(fox::Pose {
                    position: Some(fox::Vector3 {
                        x: 1.0,
                        y: 2.0,
                        z: 3.0,
                    }),
                    orientation: Some(fox::Quaternion {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                        w: 1.0,
                    }),
                }),
                point_stride: stride,
                fields: ["x", "y", "z"]
                    .iter()
                    .enumerate()
                    .map(|(i, name)| fox::PackedElementField {
                        name: (*name).into(),
                        offset: 4 * i as u32,
                        r#type: fox::packed_element_field::NumericType::Float32 as i32,
                    })
                    .chain([fox::PackedElementField {
                        name: "intensity".into(),
                        offset: 12,
                        r#type: fox::packed_element_field::NumericType::Uint8 as i32,
                    }])
                    .collect(),
                data: data.into(),
            }
        }

        fn points() -> Vec<u8> {
            let mut data = Vec::new();
            for (x, i) in [(1.0f32, 10u8), (2.0, 20)] {
                data.extend(x.to_le_bytes());
                data.extend(0f32.to_le_bytes());
                data.extend(0f32.to_le_bytes());
                data.push(i);
            }
            data
        }

        #[test]
        fn foxglove_point_cloud_should_read_what_the_sdk_wrote() {
            let message = sdk(&cloud(points(), 13));

            let drawing = foxglove_point_cloud(&message, &PointOptions::default()).unwrap();

            assert_eq!(only(&drawing).positions, [1.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
            assert_eq!(
                only(&drawing).colours,
                PointColours::Values {
                    values: vec![10.0, 20.0],
                    min: 10.0,
                    max: 20.0
                }
            );
            assert_eq!(drawing.groups[0].pose.position, [1.0, 2.0, 3.0]);
            assert_eq!(drawing.groups[0].stamp, Time { sec: 5, nsec: 6 });
        }

        #[test]
        fn foxglove_point_cloud_should_refuse_data_that_is_not_whole_points() {
            let message = sdk(&cloud(points(), 12));

            let result = foxglove_point_cloud(&message, &PointOptions::default());

            assert!(matches!(result, Err(SceneError::Invalid(_))), "{result:?}");
        }

        // The SDK's own Draco payload of a lidar, which keeps its points' order.
        #[test]
        fn compressed_point_cloud_should_draw_the_cloud_the_sdk_compressed() {
            let (payload, expected) = crate::testing::sdk_draco();
            let message = sdk(&fox::CompressedPointCloud {
                timestamp: Some(fox::Timestamp::new(5, 6)),
                frame_id: "lidar".into(),
                pose: None,
                data: payload.into(),
                format: "draco".into(),
            });

            let drawing = compressed_point_cloud(&message, &PointOptions::default()).unwrap();

            let float =
                |point: &[u8], at: usize| f32::from_le_bytes(point[at..at + 4].try_into().unwrap());
            let positions: Vec<f32> = expected
                .as_chunks::<18>()
                .0
                .iter()
                .flat_map(|p| [float(p, 0), float(p, 4), float(p, 8)])
                .collect();
            let intensities: Vec<f32> = expected
                .as_chunks::<18>()
                .0
                .iter()
                .map(|p| float(p, 12))
                .collect();
            assert_eq!(only(&drawing).len(), 256);
            assert_eq!(only(&drawing).positions, positions);
            assert_eq!(only(&drawing).colour_field, "intensity");
            let PointColours::Values { values, .. } = &only(&drawing).colours else {
                panic!("{:?}", only(&drawing).colours);
            };
            assert_eq!(values, &intensities);
            assert_eq!(drawing.groups[0].frame_id, "lidar");
        }

        #[test]
        fn compressed_point_cloud_should_refuse_a_format_other_than_draco() {
            let message = sdk(&fox::CompressedPointCloud {
                format: "lzf".into(),
                ..Default::default()
            });

            let result = compressed_point_cloud(&message, &PointOptions::default());

            assert!(matches!(result, Err(SceneError::Cloud(_))), "{result:?}");
        }

        #[test]
        fn sdk_messages_should_be_protobuf() {
            assert_eq!(fox::PointCloud::get_message_encoding(), "protobuf");
        }
    }
}
