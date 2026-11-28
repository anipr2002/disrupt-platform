//! Reads robot messages from schemas known only at run time.
//!
//! A source hands over a message as the bytes it was written in, with the schema that says
//! how (`crates/foxglove-ws`, and file readers to come). A [`Decoder`] is made once per
//! channel from that schema and turns each message into a [`Value`]: the whole message,
//! for Raw Messages, tables, user scripts and anything else that needs all of it. Reading
//! one field straight from the bytes, without building the message, is for plots and
//! comes later.
//!
//! So far: ROS 1 (`ros1` with `ros1msg`) and ROS 2 (`cdr` with `ros2msg`). ROS 1 is
//! packed, little-endian, with strings and sequences prefixed by a 32-bit length. CDR, as
//! every ROS 2 middleware writes it, starts with a 4-byte encapsulation header saying the
//! byte order and version, then aligns each value to its own size counted from after that
//! header: up to 8 bytes in XCDR1, which ROS 2 writes, and up to 4 in XCDR2. Padding holds
//! whatever was in the writer's memory, not zeros (`docs/learnings.md`, 2026-11-28), so it
//! is skipped and never checked. Strings carry a closing NUL in CDR and none in ROS 1.
//!
//! The crate does no I/O and runs no async. A message cannot make it allocate more than
//! its own size suggests: a count is checked against the bytes left before anything is
//! reserved for it.

mod definition;
mod value;

pub use definition::{Constant, Definitions, Field, FieldType, MessageType, Primitive, Repeat};
pub use value::Value;

use std::sync::Arc;

/// A sequence of things that take no bytes (empty ROS 1 messages) may not claim more
/// than this many, so a corrupt count cannot make the decoder spin.
const MOST_EMPTY_ELEMENTS: usize = 1 << 20;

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
    #[error(
        "CDR representation {0:#04x} cannot be read (parameter lists and delimited types are not ROS 2's)"
    )]
    Representation(u8),
    /// A wide string, which nothing here reads yet.
    #[error("`{0}` is a wide string, which cannot be read yet")]
    WideString(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Ros1,
    Cdr,
}

/// Reads the messages of one channel.
#[derive(Debug, Clone)]
pub struct Decoder {
    definitions: Arc<Definitions>,
    encoding: Encoding,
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
        let (encoding, ros1) = match (encoding, schema_encoding) {
            ("ros1", "ros1msg") => (Encoding::Ros1, true),
            ("cdr", "ros2msg") => (Encoding::Cdr, false),
            _ => {
                return Err(DecodeError::Unsupported {
                    encoding: encoding.to_string(),
                    schema_encoding: schema_encoding.to_string(),
                });
            }
        };
        let text = std::str::from_utf8(schema).map_err(|_| DecodeError::NotText)?;
        Ok(Self {
            definitions: Arc::new(Definitions::parse(schema_name, text, ros1)?),
            encoding,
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
        let mut cursor = match self.encoding {
            Encoding::Ros1 => Cursor::ros1(data),
            Encoding::Cdr => Cursor::cdr(data)?,
        };
        let value = Reader {
            definitions: &self.definitions,
            cdr: self.encoding == Encoding::Cdr,
        }
        .message(&mut cursor, 0, "message")?;
        Ok((value, cursor.pos))
    }
}

/// Where reading has got to in a message's bytes.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
    little: bool,
    /// Where alignment is counted from: after CDR's header.
    base: usize,
    /// The largest alignment: 8 in XCDR1, 4 in XCDR2, none in ROS 1.
    most_align: usize,
    /// CDR strings carry a closing NUL in their length.
    nul: bool,
}

impl<'a> Cursor<'a> {
    fn ros1(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            little: true,
            base: 0,
            most_align: 1,
            nul: false,
        }
    }

    fn cdr(data: &'a [u8]) -> Result<Self, DecodeError> {
        let header = data.get(..4).ok_or(DecodeError::TooShort {
            field: "CDR header".into(),
            needed: 4,
            at: 0,
            len: data.len(),
        })?;
        let representation = header[1];
        let most_align = match representation {
            // CDR_BE, CDR_LE: XCDR1, as ROS 2 writes it.
            0x00 | 0x01 => 8,
            // PLAIN_CDR2 in both numberings that exist.
            0x06 | 0x07 | 0x10 | 0x11 => 4,
            other => return Err(DecodeError::Representation(other)),
        };
        Ok(Self {
            data,
            pos: 4,
            little: representation & 1 == 1,
            base: 4,
            most_align,
            nul: true,
        })
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn align(&mut self, size: usize) {
        let align = size.min(self.most_align);
        if align > 1 {
            let offset = (self.pos - self.base) % align;
            if offset != 0 {
                self.pos += align - offset;
            }
        }
    }

    fn take(&mut self, n: usize, field: &str) -> Result<&'a [u8], DecodeError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&end| end <= self.data.len());
        let Some(end) = end else {
            return Err(DecodeError::TooShort {
                field: field.to_string(),
                needed: n,
                at: self.pos,
                len: self.data.len(),
            });
        };
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn fixed<const N: usize>(&mut self, field: &str) -> Result<[u8; N], DecodeError> {
        self.align(N);
        let mut bytes = [0u8; N];
        bytes.copy_from_slice(self.take(N, field)?);
        if !self.little {
            bytes.reverse();
        }
        Ok(bytes)
    }

    fn u32(&mut self, field: &str) -> Result<u32, DecodeError> {
        self.fixed::<4>(field).map(u32::from_le_bytes)
    }

    fn string(&mut self, field: &str) -> Result<String, DecodeError> {
        let len = self.u32(field)? as usize;
        let bytes = self.take(len, field)?;
        // CDR counts the closing NUL; some writers send a length of 0 for "".
        let text = match (self.nul, bytes.split_last()) {
            (true, Some((0, text))) => text,
            _ => bytes,
        };
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}

struct Reader<'d> {
    definitions: &'d Definitions,
    cdr: bool,
}

impl Reader<'_> {
    fn message(
        &self,
        cursor: &mut Cursor<'_>,
        index: usize,
        at: &str,
    ) -> Result<Value, DecodeError> {
        let ty = &self.definitions.types[index];
        // ROS 2 gives an empty message one byte, so that it is something in DDS.
        if ty.fields.is_empty() && self.cdr {
            cursor.take(1, at)?;
        }
        let mut fields = Vec::with_capacity(ty.fields.len());
        for field in &ty.fields {
            let value = self.field(cursor, field)?;
            fields.push((Arc::clone(&field.name), value));
        }
        Ok(Value::Message(fields))
    }

    fn field(&self, cursor: &mut Cursor<'_>, field: &Field) -> Result<Value, DecodeError> {
        match field.repeat {
            Repeat::Once => self.one(cursor, field.ty, &field.name),
            Repeat::Fixed(n) => self.many(cursor, field.ty, n, &field.name),
            Repeat::Sequence => {
                let n = cursor.u32(&field.name)? as usize;
                self.many(cursor, field.ty, n, &field.name)
            }
        }
    }

    fn many(
        &self,
        cursor: &mut Cursor<'_>,
        ty: FieldType,
        n: usize,
        name: &str,
    ) -> Result<Value, DecodeError> {
        if ty == FieldType::Primitive(Primitive::UInt8) {
            return Ok(Value::Bytes(cursor.take(n, name)?.to_vec()));
        }
        let each = match ty {
            FieldType::Primitive(p) => p.min_size(),
            FieldType::Message(m) => self.definitions.min_size(m) + usize::from(self.cdr),
        };
        let too_many = if each == 0 {
            n > MOST_EMPTY_ELEMENTS
        } else {
            n.saturating_mul(each) > cursor.remaining()
        };
        if too_many {
            return Err(DecodeError::TooShort {
                field: name.to_string(),
                needed: n.saturating_mul(each.max(1)),
                at: cursor.pos,
                len: cursor.data.len(),
            });
        }
        let mut values = Vec::with_capacity(n);
        for _ in 0..n {
            values.push(self.one(cursor, ty, name)?);
        }
        Ok(Value::Array(values))
    }

    fn one(
        &self,
        cursor: &mut Cursor<'_>,
        ty: FieldType,
        name: &str,
    ) -> Result<Value, DecodeError> {
        let primitive = match ty {
            FieldType::Message(index) => return self.message(cursor, index, name),
            FieldType::Primitive(p) => p,
        };
        Ok(match primitive {
            Primitive::Bool => Value::Bool(cursor.fixed::<1>(name)?[0] != 0),
            Primitive::Int8 => Value::Int(i64::from(i8::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt8 => Value::UInt(u64::from(cursor.fixed::<1>(name)?[0])),
            Primitive::Int16 => Value::Int(i64::from(i16::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt16 => Value::UInt(u64::from(u16::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Int32 => Value::Int(i64::from(i32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::UInt32 => Value::UInt(u64::from(u32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Int64 => Value::Int(i64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::UInt64 => Value::UInt(u64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::Float32 => Value::Float(f64::from(f32::from_le_bytes(cursor.fixed(name)?))),
            Primitive::Float64 => Value::Float(f64::from_le_bytes(cursor.fixed(name)?)),
            Primitive::String => Value::String(cursor.string(name)?),
            Primitive::WString => return Err(DecodeError::WideString(name.to_string())),
            // ROS 1's time and duration, named as Foxglove names them.
            Primitive::Time => {
                let sec = u32::from_le_bytes(cursor.fixed(name)?);
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(i64::from(sec), nsec)
            }
            Primitive::Duration => {
                let sec = i32::from_le_bytes(cursor.fixed(name)?);
                let nsec = u32::from_le_bytes(cursor.fixed(name)?);
                Value::time(i64::from(sec), nsec)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;

    /// A channel captured from a real bridge (`crates/foxglove-ws/examples/capture.rs`):
    /// its decoder and its messages, as they arrived.
    fn captured(folder: &str) -> (Decoder, Vec<Vec<u8>>) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(folder);
        let channel: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("channel.json")).unwrap()).unwrap();
        let schema = std::fs::read(dir.join("schema")).unwrap();
        let decoder = Decoder::new(
            channel["encoding"].as_str().unwrap(),
            channel["schema_name"].as_str().unwrap(),
            channel["schema_encoding"].as_str().unwrap(),
            &schema,
        )
        .unwrap();
        let messages = (0..)
            .map(|i| dir.join(format!("{i}.bin")))
            .take_while(|path| path.exists())
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        (decoder, messages)
    }

    /// Decodes, and checks the definition accounted for the whole message: all of it in
    /// ROS 1, all but CDR's closing padding in ROS 2.
    fn whole(decoder: &Decoder, data: &[u8]) -> Value {
        let (value, read) = decoder.decode_counting(data).unwrap();
        let left = data.len() - read;
        match decoder.encoding {
            Encoding::Ros1 => assert_eq!(left, 0, "{left} bytes left unread"),
            Encoding::Cdr => assert!(left < 4, "{left} bytes left unread"),
        }
        value
    }

    fn number(value: &Value, path: &[&str]) -> f64 {
        value
            .at(path)
            .and_then(Value::as_f64)
            .unwrap_or_else(|| panic!("{path:?} in {value:?}"))
    }

    fn text<'a>(value: &'a Value, path: &[&str]) -> &'a str {
        match value.at(path) {
            Some(Value::String(s)) => s,
            other => panic!("{path:?} is {other:?}"),
        }
    }

    #[test]
    fn decode_should_read_a_real_ros2_pose_with_its_doubles_aligned() {
        let (decoder, messages) = captured("ros2/fixture_pose");

        let pose = whole(&decoder, &messages[0]);

        assert_eq!(
            pose.to_json(),
            json!({
                "header": {"stamp": {"sec": 1, "nanosec": 2}, "frame_id": "map"},
                "pose": {
                    "position": {"x": 1.0, "y": 2.0, "z": 3.0},
                    "orientation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0}
                }
            })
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
        let error = Decoder::new("protobuf", "foxglove.Pose", "protobuf", b"").unwrap_err();
        assert_eq!(
            error,
            DecodeError::Unsupported {
                encoding: "protobuf".into(),
                schema_encoding: "protobuf".into()
            }
        );
    }

    #[test]
    fn new_should_refuse_a_cdr_representation_ros2_does_not_write() {
        let decoder = Decoder::new("cdr", "pkg/N", "ros2msg", b"uint32 a\n").unwrap();
        // 0x03 is a parameter list, which only mutable types use.
        assert_eq!(
            decoder
                .decode(&[0x00, 0x03, 0x00, 0x00, 1, 0, 0, 0])
                .unwrap_err(),
            DecodeError::Representation(0x03)
        );
    }
}
