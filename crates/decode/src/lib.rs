//! Reads robot messages from schemas known only at run time.
//!
//! A source hands over a message as the bytes it was written in, with the schema that says
//! how (`crates/foxglove-ws`, and file readers to come). A [`Decoder`] is made once per
//! channel from that schema and turns each message into a [`Value`]: the whole message,
//! for Raw Messages, tables, user scripts and anything else that needs all of it. Reading
//! one field straight from the bytes, without building the message, is for plots and
//! comes later.
//!
//! What each channel's encoding and schema encoding say, and how it is read:
//!
//! | Encoding | Schema | Read |
//! |---|---|---|
//! | `ros1` | `ros1msg` | Packed, little-endian, strings and sequences after a 32-bit length |
//! | `cdr` | `ros2msg`, `ros2idl`, `omgidl` | CDR: XCDR1 as every ROS 2 middleware writes it, with its parameter lists, and XCDR2 with its delimiter and member headers |
//! | `protobuf` | `protobuf` | A `FileDescriptorSet`, through `prost-reflect`; times as `{sec, nsec}` |
//! | `json` | `jsonschema`, or none | As written; strings the schema marks base64 become bytes |
//! | `flatbuffer` | `flatbuffer` | A `.bfbs` reflection schema, read by a reader of our own, as is every message |
//!
//! Messages look as they do in Foxglove, so that a message path or layout made there finds
//! the same fields here. ROS 2's `builtin_interfaces/Time` and `Duration` read as
//! `{sec, nsec}`, as Foxglove reads them, though ROS 2 names the second field `nanosec`;
//! only the name changes, and a `ros2msg` schema may leave their definitions out, since
//! Foxglove never needs them.
//!
//! A field a message did not carry is shown as Foxglove's reader of that format shows it:
//! left out of its [`Value::Message`], so that a path to it finds nothing, where Foxglove
//! gives `undefined`; [`Value::Null`] where Foxglove gives `null`; a default where it gives
//! one. ROS 1 and ROS 2 messages carry every field.
//!
//! | Format | Left out | `null` | A default |
//! |---|---|---|---|
//! | CDR from IDL | The missing end of an appendable type; an optional member not there | Never | A member absent from a mutable type: its `@default` (one value, on a sequence or array too), or zero, `false`, `""`, empty, or a struct of these |
//! | Protobuf | A member of a `oneof` (proto3's `optional` too) not set | A message field not set | Any other field not set: the field's default, empty if repeated or a map |
//! | JSON | A key not written | A `null` written | Never |
//! | FlatBuffers | A string, struct, table, vector or union not written | An optional scalar (`= null`) not written | Any other scalar not written: the schema's default, deprecated fields too |
//!
//! Every CDR-family schema becomes the same internal types, read by one reader: ROS
//! message definitions are parsed as [`Definitions`]; ROS 2 IDL and OMG IDL by a parser of
//! the IDL they use (modules, structs, unions, enums, typedefs, constants, sequences,
//! arrays, and the annotations that change the bytes). Padding holds whatever was in the
//! writer's memory, not zeros (`docs/learnings.md`, 2026-11-28), so it is skipped and never
//! checked.
//!
//! [`Decoder::definitions`] describes every format the same way, as ROS does: the types a
//! message holds, their fields, and what each field holds.
//!
//! The crate does no I/O and runs no async. A message cannot make it allocate more than
//! its own size suggests: a count is checked against the bytes left before anything is
//! reserved for it, and the defaults shown for what it left out are bounded too.

mod cdr;
mod definition;
mod flatbuffer;
mod idl;
mod json;
mod protobuf;
mod schema;
#[cfg(test)]
mod testing;
mod value;

pub use definition::{Constant, Definitions, Field, FieldType, MessageType, Primitive, Repeat};
pub use value::{Value, float_json, non_finite_name};

use std::sync::Arc;

use schema::Schema;

/// Why a schema or a message could not be read.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    /// This pair of message and schema encodings is not read yet.
    #[error("messages in `{encoding}` described by `{schema_encoding}` cannot be read yet")]
    Unsupported {
        /// The message encoding.
        encoding: String,
        /// The schema encoding.
        schema_encoding: String,
    },
    /// The definition could not be parsed.
    #[error("definition, line {line}: {reason}")]
    Definition {
        /// The line, from 1.
        line: usize,
        /// What was wrong.
        reason: String,
    },
    /// The schema was not UTF-8 text.
    #[error("the definition is not UTF-8 text")]
    NotText,
    /// The message ended before its definition did.
    #[error("the message ends at byte {len}, but `{field}` needs {needed} bytes from byte {at}")]
    TooShort {
        /// What was being read.
        field: String,
        /// How many bytes it needed.
        needed: usize,
        /// Where it started.
        at: usize,
        /// The message's length.
        len: usize,
    },
    /// The CDR header names a representation this reader does not know.
    #[error("CDR representation {0:#04x} cannot be read: it is neither XCDR1 nor XCDR2")]
    Representation(u8),
    /// A wide string, which nothing here reads yet.
    #[error("`{0}` is a wide string, which cannot be read yet")]
    WideString(String),
    /// The message says something about itself that cannot be right: a header or length
    /// that runs past the end of what holds it, say.
    #[error("the message is malformed at byte {at}: {reason}")]
    Malformed {
        /// Where reading had got to.
        at: usize,
        /// What was wrong.
        reason: String,
    },
    /// The schema and message are valid, but use something this reader does not read yet.
    #[error("{0} cannot be read yet")]
    Unreadable(String),
    /// A binary or JSON schema could not be read, or does not declare the type named.
    #[error("the schema cannot be read: {0}")]
    Schema(String),
}

/// How a channel's messages are read.
#[derive(Debug)]
enum Format {
    /// ROS 1, or CDR.
    Cdr {
        schema: Schema,
        ros1: bool,
    },
    Protobuf(protobuf::Protobuf),
    Json(json::Json),
    FlatBuffer(flatbuffer::FlatBuffer),
}

/// Reads the messages of one channel.
#[derive(Debug, Clone)]
pub struct Decoder {
    definitions: Arc<Definitions>,
    format: Arc<Format>,
}

impl Decoder {
    /// A decoder for messages written in `encoding`, described by a schema named
    /// `schema_name`, written in `schema_encoding`, whose bytes are `schema`: the four
    /// things a channel says about itself.
    pub fn new(
        encoding: &str,
        schema_name: &str,
        schema_encoding: &str,
        schema: &[u8],
    ) -> Result<Self, DecodeError> {
        let unsupported = || DecodeError::Unsupported {
            encoding: encoding.to_string(),
            schema_encoding: schema_encoding.to_string(),
        };
        let text = || std::str::from_utf8(schema).map_err(|_| DecodeError::NotText);
        let (definitions, format) = match (encoding, schema_encoding) {
            ("ros1", "ros1msg") | ("cdr", "ros2msg") => {
                let ros1 = encoding == "ros1";
                let definitions = Definitions::parse(schema_name, text()?, ros1)?;
                let schema = Schema::from_definitions(&definitions, !ros1);
                (definitions, Format::Cdr { schema, ros1 })
            }
            ("cdr", "ros2idl" | "omgidl") => {
                let schema = idl::parse(text()?, schema_name, schema_encoding == "ros2idl")?;
                (
                    schema.definitions(),
                    Format::Cdr {
                        schema,
                        ros1: false,
                    },
                )
            }
            ("protobuf", "protobuf") => {
                let (reader, definitions) = protobuf::Protobuf::new(schema_name, schema)?;
                (definitions, Format::Protobuf(reader))
            }
            ("json", "jsonschema" | "") => {
                let (reader, definitions) = json::Json::new(schema_name, schema)?;
                (definitions, Format::Json(reader))
            }
            ("flatbuffer", "flatbuffer") => {
                let (reader, definitions) = flatbuffer::FlatBuffer::new(schema_name, schema)?;
                (definitions, Format::FlatBuffer(reader))
            }
            _ => return Err(unsupported()),
        };
        Ok(Self {
            definitions: Arc::new(definitions),
            format: Arc::new(format),
        })
    }

    /// The type and its dependencies.
    pub fn definitions(&self) -> &Definitions {
        &self.definitions
    }

    /// Reads one message.
    pub fn decode(&self, data: &[u8]) -> Result<Value, DecodeError> {
        self.decode_counting(data).map(|(value, _)| value)
    }

    /// Reads one message, and says how many of its bytes the definition accounted for.
    /// What is left over is CDR's padding, or a definition that does not match.
    pub fn decode_counting(&self, data: &[u8]) -> Result<(Value, usize), DecodeError> {
        match &*self.format {
            Format::Cdr { schema, ros1 } => cdr::decode(schema, *ros1, data),
            // Read whole or not at all.
            Format::Protobuf(reader) => reader.decode(data).map(|value| (value, data.len())),
            Format::Json(reader) => reader.decode(data).map(|value| (value, data.len())),
            Format::FlatBuffer(reader) => reader.decode(data).map(|value| (value, data.len())),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{captured, number, text, whole};

    #[test]
    fn decode_should_read_a_real_ros2_pose_with_its_doubles_aligned() {
        let (decoder, messages) = captured("ros2/fixture_pose");

        let pose = whole(&decoder, &messages[0]);

        assert_eq!(
            pose.to_json(),
            json!({
                "header": {"stamp": {"sec": 1, "nsec": 2}, "frame_id": "map"},
                "pose": {
                    "position": {"x": 1.0, "y": 2.0, "z": 3.0},
                    "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0}
                }
            })
        );
    }

    // As `@foxglove/rosmsg2-serialization` (MessageReader.ts) reads a ROS 2 `time`: an
    // `int32` then a `uint32`, as `{sec, nsec}`.
    #[test]
    fn decode_should_read_ros2_times_as_sec_and_nsec_as_foxglove_does() {
        let (decoder, messages) = captured("ros2/rosout");

        let log = whole(&decoder, &messages[0]);

        let Some(Value::Message(stamp)) = log.get("stamp") else {
            panic!("no stamp in {log:?}");
        };
        let names: Vec<&str> = stamp.iter().map(|(name, _)| &**name).collect();
        assert_eq!(names, ["sec", "nsec"]);
    }

    #[test]
    fn decode_should_read_a_ros2_time_whose_definition_was_left_out() {
        let decoder = Decoder::new(
            "cdr",
            "pkg/Stamp",
            "ros2msg",
            b"builtin_interfaces/Time t\n",
        )
        .unwrap();
        let mut data = vec![0x00, 0x01, 0x00, 0x00];
        data.extend_from_slice(&(-2i32).to_le_bytes());
        data.extend_from_slice(&300_000_000u32.to_le_bytes());

        assert_eq!(
            whole(&decoder, &data).to_json(),
            json!({"t": {"sec": -2, "nsec": 300_000_000}})
        );
    }

    // `@foxglove/rosmsg2-serialization` (MessageReader.ts) reads ROS 1's `time` in a ROS 2
    // definition as it reads ROS 2's own: `{sec: reader.int32(), nsec: reader.uint32()}`.
    #[test]
    fn decode_should_read_a_ros2_definitions_ros1_time_with_signed_seconds() {
        let decoder = Decoder::new("cdr", "pkg/Stamp", "ros2msg", b"time t\n").unwrap();
        let mut data = vec![0x00, 0x01, 0x00, 0x00];
        data.extend_from_slice(&(-2i32).to_le_bytes());
        data.extend_from_slice(&300_000_000u32.to_le_bytes());

        assert_eq!(
            whole(&decoder, &data).to_json(),
            json!({"t": {"sec": -2, "nsec": 300_000_000}})
        );
    }

    // `@foxglove/rosmsg-serialization` (BuiltinDeserialize.ts) reads ROS 1's `time` as two
    // `getUint32`s.
    #[test]
    fn decode_should_read_ros1_time_with_unsigned_seconds() {
        let decoder = Decoder::new("ros1", "pkg/Stamp", "ros1msg", b"time t\n").unwrap();
        let mut data = Vec::new();
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        data.extend_from_slice(&5u32.to_le_bytes());

        assert_eq!(
            whole(&decoder, &data).to_json(),
            json!({"t": {"sec": u64::from(u32::MAX), "nsec": 5}})
        );
    }

    #[test]
    fn decode_should_read_a_real_ros1_pose_packed() {
        let (decoder, messages) = captured("ros1/fixture_pose");

        let pose = whole(&decoder, &messages[0]);

        assert_eq!(number(&pose, &["header", "stamp", "sec"]), 1.0);
        assert_eq!(number(&pose, &["header", "stamp", "nsec"]), 2.0);
        assert_eq!(text(&pose, &["header", "frame_id"]), "map");
        let values: Vec<f64> = ["x", "y", "z"]
            .iter()
            .map(|axis| number(&pose, &["pose", "position", axis]))
            .chain(
                ["x", "y", "z", "w"]
                    .iter()
                    .map(|axis| number(&pose, &["pose", "orientation", axis])),
            )
            .collect();
        assert_eq!(values, [1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0]);
        // rospy counts `seq` up for each message it publishes.
        let next = whole(&decoder, &messages[1]);
        assert_eq!(
            number(&next, &["header", "seq"]),
            number(&pose, &["header", "seq"]) + 1.0
        );
    }

    #[test]
    fn decode_should_read_real_strings_in_both_encodings() {
        for (folder, greeting) in [
            ("ros2/fixture_greeting", "hello from ros 2"),
            ("ros1/fixture_greeting", "hello from ros 1"),
        ] {
            let (decoder, messages) = captured(folder);
            assert_eq!(text(&whole(&decoder, &messages[0]), &["data"]), greeting);
        }
    }

    #[test]
    fn decode_should_read_real_log_lines_from_both_rosouts() {
        for folder in ["ros2/rosout", "ros1/rosout"] {
            let (decoder, messages) = captured(folder);
            for data in &messages {
                let log = whole(&decoder, data);
                assert!(
                    [1.0, 2.0, 4.0, 8.0, 16.0, 10.0, 20.0, 30.0, 40.0, 50.0]
                        .contains(&number(&log, &["level"])),
                    "{folder}: {log:?}"
                );
                assert!(!text(&log, &["name"]).is_empty(), "{folder}");
                assert!(!text(&log, &["msg"]).is_empty(), "{folder}");
            }
        }
    }

    #[test]
    fn decode_should_read_a_real_parameter_event_with_nested_sequences() {
        let (decoder, messages) = captured("ros2/parameter_events");

        let event = whole(&decoder, &messages[0]);

        // Set by hand while capturing: `ros2 param set /fixture greeting "a parameter, set by hand"`.
        assert_eq!(text(&event, &["node"]), "/fixture");
        assert_eq!(
            text(&event, &["changed_parameters", "0", "name"]),
            "greeting"
        );
        // ParameterType 4 is a string.
        assert_eq!(
            number(&event, &["changed_parameters", "0", "value", "type"]),
            4.0
        );
        assert_eq!(
            text(
                &event,
                &["changed_parameters", "0", "value", "string_value"]
            ),
            "a parameter, set by hand"
        );
    }

    #[test]
    fn decode_should_skip_padding_whatever_it_holds() {
        // A std_srvs/SetBool response exactly as the ROS 2 bridge sent it: `ff 00 00` of
        // padding between the bool and the string's length.
        let decoder = Decoder::new(
            "cdr",
            "std_srvs/srv/SetBool_Response",
            "ros2msg",
            b"bool success\nstring message\n",
        )
        .unwrap();
        let mut data = vec![0x00, 0x01, 0x00, 0x00, 1, 0xff, 0x00, 0x00];
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(b"flag on\0");

        let answer = whole(&decoder, &data);

        assert_eq!(
            answer.to_json(),
            json!({"success": true, "message": "flag on"})
        );
    }

    #[test]
    fn decode_should_align_doubles_to_eight_in_xcdr1_as_ros2_writes_it() {
        // Four bytes of padding after `a`, since `b` starts on a multiple of eight counted
        // from after the header. The real messages captured happen not to need this.
        let decoder = Decoder::new("cdr", "pkg/N", "ros2msg", b"uint32 a\nfloat64 b\n").unwrap();
        let mut data = vec![0x00, 0x01, 0x00, 0x00];
        data.extend_from_slice(&7u32.to_le_bytes());
        data.extend_from_slice(&[0xaa; 4]);
        data.extend_from_slice(&2.5f64.to_le_bytes());

        assert_eq!(whole(&decoder, &data).to_json(), json!({"a": 7, "b": 2.5}));
    }

    #[test]
    fn decode_should_read_big_endian_cdr() {
        let decoder = Decoder::new("cdr", "pkg/N", "ros2msg", b"uint32 a\nfloat64 b\n").unwrap();
        let mut data = vec![0x00, 0x00, 0x00, 0x00];
        data.extend_from_slice(&7u32.to_be_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(&2.5f64.to_be_bytes());

        assert_eq!(whole(&decoder, &data).to_json(), json!({"a": 7, "b": 2.5}));
    }

    #[test]
    fn decode_should_align_doubles_to_four_in_xcdr2() {
        let decoder = Decoder::new("cdr", "pkg/N", "ros2msg", b"uint32 a\nfloat64 b\n").unwrap();
        let mut data = vec![0x00, 0x07, 0x00, 0x00];
        data.extend_from_slice(&7u32.to_le_bytes());
        data.extend_from_slice(&2.5f64.to_le_bytes());

        assert_eq!(whole(&decoder, &data).to_json(), json!({"a": 7, "b": 2.5}));
    }

    #[test]
    fn decode_should_give_an_empty_ros2_message_its_one_byte() {
        let decoder = Decoder::new("cdr", "std_msgs/msg/Empty", "ros2msg", b"# nothing\n").unwrap();
        let (value, read) = decoder
            .decode_counting(&[0x00, 0x01, 0x00, 0x00, 0x00])
            .unwrap();
        assert_eq!((value, read), (Value::Message(vec![]), 5));
    }

    #[test]
    fn decode_should_keep_a_byte_array_whole() {
        let decoder =
            Decoder::new("ros1", "pkg/B", "ros1msg", b"uint8[] data\nuint8[2] pair\n").unwrap();
        let data = [3, 0, 0, 0, 7, 8, 9, 1, 2];
        assert_eq!(
            whole(&decoder, &data),
            Value::Message(vec![
                (Arc::from("data"), Value::Bytes(vec![7, 8, 9])),
                (Arc::from("pair"), Value::Bytes(vec![1, 2])),
            ])
        );
    }

    #[test]
    fn decode_should_say_which_field_a_short_message_ends_in() {
        let (decoder, messages) = captured("ros2/fixture_pose");
        let short = &messages[0][..30];

        let error = decoder.decode(short).unwrap_err();

        assert!(
            matches!(&error, DecodeError::TooShort { field, len: 30, .. } if field == "x" || field == "y"),
            "{error:?}"
        );
    }

    #[test]
    fn decode_should_refuse_a_count_the_message_cannot_hold_without_reserving_for_it() {
        let decoder = Decoder::new("ros1", "pkg/S", "ros1msg", b"string[] names\n").unwrap();
        let error = decoder.decode(&u32::MAX.to_le_bytes()).unwrap_err();
        assert!(matches!(error, DecodeError::TooShort { .. }), "{error:?}");
    }

    #[test]
    fn new_should_say_which_encodings_it_cannot_read_yet() {
        let error = Decoder::new("cbor", "pkg/T", "ros2msg", b"").unwrap_err();
        assert_eq!(
            error,
            DecodeError::Unsupported {
                encoding: "cbor".into(),
                schema_encoding: "ros2msg".into()
            }
        );
    }

    #[test]
    fn decode_should_refuse_a_representation_that_is_neither_xcdr1_nor_xcdr2() {
        let decoder = Decoder::new("cdr", "pkg/N", "ros2msg", b"uint32 a\n").unwrap();
        // 0x00 to 0x03 are XCDR1, 0x06 to 0x0b and 0x10 to 0x15 XCDR2.
        assert_eq!(
            decoder
                .decode(&[0x00, 0x04, 0x00, 0x00, 1, 0, 0, 0])
                .unwrap_err(),
            DecodeError::Representation(0x04)
        );
    }
}
