//! A `foxglove.CompressedPointCloud`, as `disrupt-decode` reads it from any encoding.
//!
//! Each encoding gives the same fields, `timestamp`, `frame_id`, `pose`, `data` and
//! `format`, with `data` as [`Value::Bytes`]: protobuf's `bytes`, FlatBuffers' `[ubyte]`,
//! CDR's `sequence<uint8>` and `uint8[]`, and JSON's base64 where the channel's JSON
//! Schema marks it so, as Foxglove's does. What one leaves out is filled in as Foxglove's
//! app fills it in before decoding (its shared `normalize` helpers, read from the bundle):
//! a missing time is zero, a missing pose is at the origin and unturned, a missing
//! number in either is zero (even a quaternion's `w`, when the quaternion is there but
//! its `w` is not), and missing text is empty.

use std::borrow::Cow;

use disrupt_decode::Value;

use crate::draco::decode;
use crate::{CloudError, MAX_DECODED_BYTES, PackedCloud};

/// A time, as a message carries it: seconds, and nanoseconds within the second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Time {
    /// Seconds.
    pub sec: i64,
    /// Nanoseconds.
    pub nsec: i64,
}

/// Where a cloud sits in its frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// `x`, `y`, `z`.
    pub position: [f64; 3],
    /// `x`, `y`, `z`, `w`.
    pub orientation: [f64; 4],
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            orientation: [0.0, 0.0, 0.0, 1.0],
        }
    }
}

/// A `foxglove.CompressedPointCloud`, borrowing its payload from the decoded message.
#[derive(Debug, Clone, PartialEq)]
pub struct CompressedPointCloud<'a> {
    /// When the cloud was taken.
    pub timestamp: Time,
    /// The frame its points are in.
    pub frame_id: &'a str,
    /// Where the cloud sits in that frame.
    pub pose: Pose,
    /// The compressed points. Borrowed, except from a message that wrote its bytes as an
    /// array of numbers.
    pub data: Cow<'a, [u8]>,
    /// How `data` is compressed. Only `draco` is read, as in Foxglove's app.
    pub format: &'a str,
}

/// A decoded `foxglove.PointCloud`, as Foxglove's app makes one of a compressed cloud.
#[derive(Debug, Clone, PartialEq)]
pub struct PointCloud {
    /// The compressed cloud's time.
    pub timestamp: Time,
    /// The compressed cloud's frame.
    pub frame_id: String,
    /// The compressed cloud's pose.
    pub pose: Pose,
    /// The points.
    pub cloud: PackedCloud,
}

impl<'a> CompressedPointCloud<'a> {
    /// Reads the message's fields.
    pub fn from_value(message: &'a Value) -> Result<Self, CloudError> {
        Ok(Self {
            timestamp: time(present(message.get("timestamp")))?,
            frame_id: text(message.get("frame_id"), "frame_id")?,
            pose: pose(present(message.get("pose")))?,
            data: bytes(message.get("data"))?,
            format: text(message.get("format"), "format")?,
        })
    }

    /// Decodes the points, refusing any format but `draco`.
    pub fn decode(&self) -> Result<PointCloud, CloudError> {
        self.decode_on(1)
    }

    /// [`decode`](Self::decode), letting draco-core use up to `threads` threads: `0` for as
    /// many as the machine has, up to sixteen.
    pub fn decode_on(&self, threads: i32) -> Result<PointCloud, CloudError> {
        if self.format != "draco" {
            return Err(CloudError::Format(self.format.to_string()));
        }
        Ok(PointCloud {
            timestamp: self.timestamp,
            frame_id: self.frame_id.to_string(),
            pose: self.pose,
            cloud: decode(&self.data, MAX_DECODED_BYTES, threads)?,
        })
    }
}

/// Reads and decodes a `foxglove.CompressedPointCloud` in one step.
pub fn decode_message(message: &Value) -> Result<PointCloud, CloudError> {
    CompressedPointCloud::from_value(message)?.decode()
}

/// The value, unless it is missing or `null`, which Foxglove's app treats alike.
fn present(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| !matches!(v, Value::Null))
}

fn malformed(field: &'static str, reason: &str) -> CloudError {
    CloudError::Message {
        field,
        reason: reason.to_string(),
    }
}

fn text<'a>(value: Option<&'a Value>, field: &'static str) -> Result<&'a str, CloudError> {
    match present(value) {
        None => Ok(""),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(malformed(field, "is not text")),
    }
}

/// 2⁶³: whole floats from −2⁶³ up to, not including, this are an `i64` exactly.
const TWO_TO_63: f64 = 9_223_372_036_854_775_808.0;

fn time(value: Option<&Value>) -> Result<Time, CloudError> {
    let Some(value) = value else {
        return Ok(Time::default());
    };
    let whole = |name, field| match present(value.get(name)) {
        None => Ok(0),
        Some(Value::Int(i)) => Ok(*i),
        Some(Value::UInt(u)) => i64::try_from(*u).map_err(|_| malformed(field, "is too large")),
        Some(Value::Float(f)) if f.fract() == 0.0 && (-TWO_TO_63..TWO_TO_63).contains(f) => {
            Ok(*f as i64)
        }
        Some(_) => Err(malformed(field, "is not a whole number")),
    };
    Ok(Time {
        sec: whole("sec", "timestamp.sec")?,
        nsec: whole("nsec", "timestamp.nsec")?,
    })
}

fn pose(value: Option<&Value>) -> Result<Pose, CloudError> {
    let mut pose = Pose::default();
    let Some(value) = value else {
        return Ok(pose);
    };
    if let Some(position) = present(value.get("position")) {
        for (slot, axis) in pose.position.iter_mut().zip(["x", "y", "z"]) {
            *slot = number(position, axis, "pose.position")?;
        }
    }
    if let Some(orientation) = present(value.get("orientation")) {
        for (slot, axis) in pose.orientation.iter_mut().zip(["x", "y", "z", "w"]) {
            *slot = number(orientation, axis, "pose.orientation")?;
        }
    }
    Ok(pose)
}

fn number(parent: &Value, name: &str, field: &'static str) -> Result<f64, CloudError> {
    match present(parent.get(name)) {
        None => Ok(0.0),
        Some(Value::Int(i)) => Ok(*i as f64),
        Some(Value::UInt(u)) => Ok(*u as f64),
        Some(Value::Float(f)) => Ok(*f),
        Some(_) => Err(malformed(field, "holds something that is not a number")),
    }
}

/// The payload. Foxglove's app takes bytes, or an array of numbers as bytes, and gives
/// an empty cloud for anything else; text is refused here instead, since it is almost
/// certainly base64 from a JSON channel without a schema to say so, and an empty cloud
/// would hide that.
fn bytes(value: Option<&Value>) -> Result<Cow<'_, [u8]>, CloudError> {
    match present(value) {
        None => Ok(Cow::Borrowed(&[])),
        Some(Value::Bytes(bytes)) => Ok(Cow::Borrowed(bytes)),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::UInt(u) => u8::try_from(*u).ok(),
                Value::Int(i) => u8::try_from(*i).ok(),
                _ => None,
            })
            .collect::<Option<Vec<u8>>>()
            .map(Cow::Owned)
            .ok_or_else(|| malformed("data", "is an array holding something that is not a byte")),
        Some(Value::String(_)) => Err(malformed(
            "data",
            "is text, not bytes: a JSON channel needs a schema that marks it base64",
        )),
        Some(_) => Err(malformed("data", "is not bytes")),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn message(fields: Vec<(&str, Value)>) -> Value {
        Value::Message(
            fields
                .into_iter()
                .map(|(name, value)| (Arc::from(name), value))
                .collect(),
        )
    }

    fn time_value(sec: Value, nsec: Value) -> Value {
        message(vec![("sec", sec), ("nsec", nsec)])
    }

    #[test]
    fn from_value_should_fill_in_what_a_message_leaves_out_as_foxglove_does() {
        let empty = message(vec![]);

        let cloud = CompressedPointCloud::from_value(&empty).unwrap();

        assert_eq!(
            cloud,
            CompressedPointCloud {
                timestamp: Time::default(),
                frame_id: "",
                pose: Pose::default(),
                data: Cow::Borrowed(&[]),
                format: "",
            }
        );
    }

    // Foxglove's `normalizePose`: a missing pose is at the origin, unturned.
    #[test]
    fn from_value_should_put_a_missing_pose_at_the_origin_unturned() {
        let empty = message(vec![]);

        let cloud = CompressedPointCloud::from_value(&empty).unwrap();

        assert_eq!(cloud.pose.position, [0.0, 0.0, 0.0]);
        assert_eq!(cloud.pose.orientation, [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn from_value_should_treat_null_as_missing() {
        let nulls = message(vec![
            ("timestamp", Value::Null),
            ("frame_id", Value::Null),
            ("pose", Value::Null),
            ("data", Value::Null),
            ("format", Value::Null),
        ]);

        let cloud = CompressedPointCloud::from_value(&nulls).unwrap();

        assert_eq!(cloud.pose, Pose::default());
        assert_eq!(cloud.timestamp, Time::default());
        assert!(cloud.data.is_empty());
    }

    #[test]
    fn from_value_should_borrow_the_payload_without_copying_it() {
        let msg = message(vec![("data", Value::Bytes(vec![1, 2, 3]))]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        let Some(Value::Bytes(original)) = msg.get("data") else {
            panic!("no data");
        };
        assert!(matches!(cloud.data, Cow::Borrowed(b) if std::ptr::eq(b, original.as_slice())));
    }

    #[test]
    fn from_value_should_read_an_array_of_numbers_as_bytes() {
        let msg = message(vec![(
            "data",
            Value::Array(vec![Value::UInt(0), Value::Int(255), Value::UInt(7)]),
        )]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(&*cloud.data, &[0, 255, 7]);
    }

    #[test]
    fn from_value_should_refuse_an_array_holding_what_is_not_a_byte() {
        let msg = message(vec![(
            "data",
            Value::Array(vec![Value::UInt(1), Value::UInt(256)]),
        )]);

        let result = CompressedPointCloud::from_value(&msg);

        assert!(
            matches!(result, Err(CloudError::Message { field: "data", .. })),
            "{result:?}"
        );
    }

    #[test]
    fn from_value_should_refuse_text_where_the_payload_should_be() {
        let msg = message(vec![("data", Value::String("RFJBQ08=".into()))]);

        let result = CompressedPointCloud::from_value(&msg);

        assert!(
            matches!(&result, Err(CloudError::Message { field: "data", reason }) if reason.contains("base64")),
            "{result:?}"
        );
    }

    #[test]
    fn from_value_should_refuse_a_payload_of_another_kind() {
        let msg = message(vec![("data", Value::Float(1.0))]);

        assert!(matches!(
            CompressedPointCloud::from_value(&msg),
            Err(CloudError::Message { field: "data", .. })
        ));
    }

    #[test]
    fn from_value_should_read_a_time_in_any_whole_number() {
        let msg = message(vec![(
            "timestamp",
            time_value(Value::UInt(1_700_000_000), Value::Float(5.0)),
        )]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(
            cloud.timestamp,
            Time {
                sec: 1_700_000_000,
                nsec: 5
            }
        );
    }

    #[test]
    fn from_value_should_read_a_negative_time() {
        let msg = message(vec![(
            "timestamp",
            time_value(Value::Int(-2), Value::Int(3)),
        )]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(cloud.timestamp, Time { sec: -2, nsec: 3 });
    }

    #[test]
    fn from_value_should_fill_a_time_s_missing_part_with_zero() {
        let msg = message(vec![("timestamp", message(vec![("sec", Value::Int(4))]))]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(cloud.timestamp, Time { sec: 4, nsec: 0 });
    }

    #[test]
    fn from_value_should_refuse_a_time_that_is_not_whole() {
        for (sec, field) in [
            (Value::Float(1.5), "timestamp.sec"),
            (Value::String("1".into()), "timestamp.sec"),
            (Value::UInt(u64::MAX), "timestamp.sec"),
        ] {
            let msg = message(vec![("timestamp", time_value(sec, Value::Int(0)))]);

            let result = CompressedPointCloud::from_value(&msg);

            assert!(
                matches!(result, Err(CloudError::Message { field: f, .. }) if f == field),
                "{result:?}"
            );
        }
    }

    #[test]
    fn from_value_should_read_a_whole_float_time_anywhere_an_i64_reaches() {
        let at = |sec| {
            message(vec![(
                "timestamp",
                time_value(Value::Float(sec), Value::Int(0)),
            )])
        };

        let lowest = at(-TWO_TO_63);
        let past_highest = at(TWO_TO_63);

        assert_eq!(
            CompressedPointCloud::from_value(&lowest).map(|c| c.timestamp.sec),
            Ok(i64::MIN)
        );
        assert!(matches!(
            CompressedPointCloud::from_value(&past_highest),
            Err(CloudError::Message {
                field: "timestamp.sec",
                ..
            })
        ));
    }

    #[test]
    fn from_value_should_read_a_pose() {
        let msg = message(vec![(
            "pose",
            message(vec![
                (
                    "position",
                    message(vec![
                        ("x", Value::Float(1.0)),
                        ("y", Value::Int(-2)),
                        ("z", Value::UInt(3)),
                    ]),
                ),
                (
                    "orientation",
                    message(vec![
                        ("x", Value::Float(0.5)),
                        ("y", Value::Float(0.5)),
                        ("z", Value::Float(0.5)),
                        ("w", Value::Float(0.5)),
                    ]),
                ),
            ]),
        )]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(
            cloud.pose,
            Pose {
                position: [1.0, -2.0, 3.0],
                orientation: [0.5, 0.5, 0.5, 0.5]
            }
        );
    }

    // Foxglove's `normalizeQuaternion` fills each missing part with 0, `w` too, and gives
    // the identity only for a quaternion that is missing altogether.
    #[test]
    fn from_value_should_fill_a_quaternion_s_missing_w_with_zero() {
        let msg = message(vec![(
            "pose",
            message(vec![(
                "orientation",
                message(vec![("x", Value::Float(1.0))]),
            )]),
        )]);

        let cloud = CompressedPointCloud::from_value(&msg).unwrap();

        assert_eq!(cloud.pose.orientation, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(cloud.pose.position, [0.0; 3]);
    }

    #[test]
    fn from_value_should_refuse_a_pose_that_holds_text() {
        let msg = message(vec![(
            "pose",
            message(vec![(
                "position",
                message(vec![("x", Value::String("1".into()))]),
            )]),
        )]);

        assert!(matches!(
            CompressedPointCloud::from_value(&msg),
            Err(CloudError::Message {
                field: "pose.position",
                ..
            })
        ));
    }

    #[test]
    fn from_value_should_refuse_a_frame_that_is_not_text() {
        let msg = message(vec![("frame_id", Value::Int(1))]);

        assert!(matches!(
            CompressedPointCloud::from_value(&msg),
            Err(CloudError::Message {
                field: "frame_id",
                ..
            })
        ));
    }

    #[test]
    fn decode_should_refuse_any_format_but_draco() {
        for format in ["", "Draco", "lz4"] {
            let msg = message(vec![("format", Value::String(format.into()))]);

            let result = decode_message(&msg);

            assert_eq!(result, Err(CloudError::Format(format.into())));
        }
    }

    #[test]
    fn decode_should_keep_time_frame_and_pose_with_an_empty_cloud() {
        let msg = message(vec![
            ("timestamp", time_value(Value::Int(9), Value::Int(8))),
            ("frame_id", Value::String("lidar".into())),
            ("format", Value::String("draco".into())),
        ]);

        let cloud = decode_message(&msg).unwrap();

        assert_eq!(
            cloud,
            PointCloud {
                timestamp: Time { sec: 9, nsec: 8 },
                frame_id: "lidar".into(),
                pose: Pose::default(),
                cloud: PackedCloud::default(),
            }
        );
    }

    /// One cloud, as each encoding carries it: the SDK's kd-tree payload, at 1.7e9 s and
    /// 5 ns, in frame `lidar`, at (1, 2, 3) and unturned.
    mod encodings {
        use disrupt_decode::Decoder;
        use foxglove::Encode;
        use foxglove::messages as fox;
        use serde::Serialize;

        use super::super::*;
        use crate::testing::{expected, fixture, payload};

        fn sent() -> PointCloud {
            PointCloud {
                timestamp: Time {
                    sec: 1_700_000_000,
                    nsec: 5,
                },
                frame_id: "lidar".into(),
                pose: Pose {
                    position: [1.0, 2.0, 3.0],
                    orientation: [0.0, 0.0, 0.0, 1.0],
                },
                cloud: expected("sdk-kdtree-12").unwrap(),
            }
        }

        fn foxglove_message() -> fox::CompressedPointCloud {
            fox::CompressedPointCloud {
                timestamp: Some(fox::Timestamp::new(1_700_000_000, 5)),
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
                data: payload("sdk-kdtree-12").into(),
                format: "draco".into(),
            }
        }

        fn read(decoder: &Decoder, data: &[u8]) -> Result<PointCloud, CloudError> {
            decode_message(&decoder.decode(data).unwrap())
        }

        #[test]
        fn decode_message_should_read_protobuf_the_sdk_wrote() {
            let schema = fox::CompressedPointCloud::get_schema().unwrap();
            let decoder =
                Decoder::new("protobuf", &schema.name, &schema.encoding, &schema.data).unwrap();
            let mut data = Vec::new();
            foxglove_message().encode(&mut data).unwrap();

            assert_eq!(read(&decoder, &data), Ok(sent()));
        }

        // The SDK's JSON writes bytes as base64, which Foxglove's JSON Schema marks so.
        #[test]
        fn decode_message_should_read_json_the_sdk_wrote_with_its_schema() {
            let schema = fixture("schemas/jsonschema/CompressedPointCloud.json");
            let decoder = Decoder::new(
                "json",
                "foxglove.CompressedPointCloud",
                "jsonschema",
                &schema,
            )
            .unwrap();
            let data = serde_json::to_vec(&foxglove_message()).unwrap();

            assert_eq!(read(&decoder, &data), Ok(sent()));
        }

        // Without a schema, nothing says the base64 is bytes.
        #[test]
        fn decode_message_should_refuse_json_the_sdk_wrote_without_a_schema() {
            let decoder = Decoder::new("json", "foxglove.CompressedPointCloud", "", b"").unwrap();
            let data = serde_json::to_vec(&foxglove_message()).unwrap();

            let result = read(&decoder, &data);

            assert!(
                matches!(result, Err(CloudError::Message { field: "data", .. })),
                "{result:?}"
            );
        }

        #[test]
        fn decode_message_should_read_flatbuffers_flatc_wrote() {
            let schema = fixture("schemas/flatbuffer/CompressedPointCloud.bfbs");
            let decoder = Decoder::new(
                "flatbuffer",
                "foxglove.CompressedPointCloud",
                "flatbuffer",
                &schema,
            )
            .unwrap();
            let data = fixture("schemas/flatbuffer/compressed_point_cloud.bin");

            assert_eq!(read(&decoder, &data), Ok(sent()));
        }

        #[derive(Serialize)]
        struct Vector3 {
            x: f64,
            y: f64,
            z: f64,
        }

        #[derive(Serialize)]
        struct Quaternion {
            x: f64,
            y: f64,
            z: f64,
            w: f64,
        }

        #[derive(Serialize)]
        struct PoseCdr {
            position: Vector3,
            orientation: Quaternion,
        }

        /// `foxglove_msgs/msg/CompressedPointCloud` and `foxglove::CompressedPointCloud`
        /// lay out alike in CDR; only the seconds' sign differs, which these do not reach.
        #[derive(Serialize)]
        struct CompressedCdr {
            sec: u32,
            nsec: u32,
            frame_id: String,
            pose: PoseCdr,
            data: Vec<u8>,
            format: String,
        }

        fn cdr_message() -> Vec<u8> {
            let message = CompressedCdr {
                sec: 1_700_000_000,
                nsec: 5,
                frame_id: "lidar".into(),
                pose: PoseCdr {
                    position: Vector3 {
                        x: 1.0,
                        y: 2.0,
                        z: 3.0,
                    },
                    orientation: Quaternion {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                        w: 1.0,
                    },
                },
                data: payload("sdk-kdtree-12"),
                format: "draco".into(),
            };
            cdr::serialize::<_, _, cdr::CdrLe>(&message, cdr::Infinite).unwrap()
        }

        #[test]
        fn decode_message_should_read_ros2_cdr_of_foxglove_msgs() {
            let schema = fixture("schemas/ros2/CompressedPointCloud.msg");
            let decoder = Decoder::new(
                "cdr",
                "foxglove_msgs/msg/CompressedPointCloud",
                "ros2msg",
                &schema,
            )
            .unwrap();

            assert_eq!(read(&decoder, &cdr_message()), Ok(sent()));
        }

        #[test]
        fn decode_message_should_read_cdr_of_foxgloves_omgidl() {
            let schema: Vec<u8> = [
                "Time",
                "Vector3",
                "Quaternion",
                "Pose",
                "CompressedPointCloud",
            ]
            .iter()
            .flat_map(|name| fixture(&format!("schemas/omgidl/{name}.idl")))
            .collect();
            let decoder =
                Decoder::new("cdr", "foxglove::CompressedPointCloud", "omgidl", &schema).unwrap();

            assert_eq!(read(&decoder, &cdr_message()), Ok(sent()));
        }
    }
}
