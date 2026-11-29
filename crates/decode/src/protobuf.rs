//! Protobuf (`protobuf` messages, `protobuf` schemas), through `prost-reflect`.
//!
//! The schema is a binary `FileDescriptorSet` holding the message's file and every file it
//! imports; the schema name is the message's full name, `foxglove.RawImage`. A message is
//! read as Foxglove reads it: every field in the order the descriptor declares, with
//! protobuf's defaults for scalars the message left out; a message field the message left
//! out is [`Value::Null`]; a member of a `oneof` (proto3's `optional` among them) that is
//! not set is left out; an enum is its number; a map is a message keyed by each entry's
//! key, in key order; `google.protobuf.Timestamp` and `Duration` are `{sec, nsec}`, as
//! every other time in the app is.

use std::collections::HashMap;
use std::sync::Arc;

use prost_reflect::{
    DescriptorPool, DynamicMessage, Kind, MapKey, MessageDescriptor, ReflectMessage, Value as Proto,
};

use crate::definition::{Constant, Definitions, Field, FieldType, MessageType, Primitive, Repeat};
use crate::{DecodeError, Value};

const TIMESTAMP: &str = "google.protobuf.Timestamp";
const DURATION: &str = "google.protobuf.Duration";

/// Reads the messages of one protobuf channel.
#[derive(Debug)]
pub(crate) struct Protobuf {
    message: MessageDescriptor,
}

impl Protobuf {
    /// Finds the message named `name` in a `FileDescriptorSet`.
    pub(crate) fn new(name: &str, schema: &[u8]) -> Result<(Self, Definitions), DecodeError> {
        let pool = DescriptorPool::decode(schema)
            .map_err(|e| DecodeError::Schema(format!("not a FileDescriptorSet: {e}")))?;
        let message = pool.get_message_by_name(name).ok_or_else(|| {
            DecodeError::Schema(format!("the descriptors declare no message `{name}`"))
        })?;
        let definitions = definitions(&message);
        Ok((Self { message }, definitions))
    }

    /// Reads one message.
    pub(crate) fn decode(&self, data: &[u8]) -> Result<Value, DecodeError> {
        let message = DynamicMessage::decode(self.message.clone(), data).map_err(|e| {
            DecodeError::Malformed {
                at: 0,
                reason: format!("not a `{}`: {e}", self.message.full_name()),
            }
        })?;
        Ok(message_value(&message))
    }
}

fn message_value(message: &DynamicMessage) -> Value {
    let descriptor = message.descriptor();
    if matches!(descriptor.full_name(), TIMESTAMP | DURATION) {
        return time(message);
    }
    let mut fields = Vec::with_capacity(descriptor.fields().len());
    for field in descriptor.fields() {
        let present = message.has_field(&field);
        if field.containing_oneof().is_some() && !present {
            continue;
        }
        let singular_message =
            !field.is_list() && !field.is_map() && matches!(field.kind(), Kind::Message(_));
        let value = if singular_message && !present {
            Value::Null
        } else {
            value(&message.get_field(&field))
        };
        fields.push((Arc::from(field.name()), value));
    }
    Value::Message(fields)
}

fn value(value: &Proto) -> Value {
    match value {
        Proto::Bool(b) => Value::Bool(*b),
        Proto::I32(i) => Value::Int(i64::from(*i)),
        Proto::I64(i) => Value::Int(*i),
        Proto::U32(u) => Value::UInt(u64::from(*u)),
        Proto::U64(u) => Value::UInt(*u),
        Proto::F32(f) => Value::Float(f64::from(*f)),
        Proto::F64(f) => Value::Float(*f),
        Proto::String(s) => Value::String(s.clone()),
        Proto::Bytes(b) => Value::Bytes(b.to_vec()),
        Proto::EnumNumber(n) => Value::Int(i64::from(*n)),
        Proto::Message(m) => message_value(m),
        Proto::List(items) => Value::Array(items.iter().map(self::value).collect()),
        Proto::Map(map) => {
            let mut entries: Vec<(&MapKey, &Proto)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            Value::Message(
                entries
                    .into_iter()
                    .map(|(key, v)| (Arc::from(key_text(key)), self::value(v)))
                    .collect(),
            )
        }
    }
}

fn key_text(key: &MapKey) -> String {
    match key {
        MapKey::Bool(b) => b.to_string(),
        MapKey::I32(i) => i.to_string(),
        MapKey::I64(i) => i.to_string(),
        MapKey::U32(u) => u.to_string(),
        MapKey::U64(u) => u.to_string(),
        MapKey::String(s) => s.clone(),
    }
}

/// A `Timestamp` or `Duration` as `{sec, nsec}`. A negative duration has negative
/// nanoseconds too, so they stay signed.
fn time(message: &DynamicMessage) -> Value {
    let seconds = message
        .get_field_by_name("seconds")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let nanos = message
        .get_field_by_name("nanos")
        .and_then(|v| v.as_i32())
        .unwrap_or(0);
    match u32::try_from(nanos) {
        Ok(nanos) => Value::time(seconds, nanos),
        Err(_) => Value::Message(vec![
            (Arc::from("sec"), Value::Int(seconds)),
            (Arc::from("nsec"), Value::Int(i64::from(nanos))),
        ]),
    }
}

/// The message and every message it holds, the root first. A time is
/// [`Primitive::Time`] or [`Primitive::Duration`]; bytes are a sequence of `uint8`, as in
/// ROS, since both decode to [`Value::Bytes`]; an enum is `int32`, with its values as
/// constants of the message that holds it, as Foxglove lists them; a map is a sequence of
/// its entry type, as its descriptor declares it.
fn definitions(root: &MessageDescriptor) -> Definitions {
    let mut order = vec![root.clone()];
    let mut index = HashMap::from([(root.full_name().to_string(), 0)]);
    let mut next = 0;
    while let Some(descriptor) = order.get(next).cloned() {
        for field in descriptor.fields() {
            if let Kind::Message(inner) = field.kind()
                && !matches!(inner.full_name(), TIMESTAMP | DURATION)
                && !index.contains_key(inner.full_name())
            {
                index.insert(inner.full_name().to_string(), order.len());
                order.push(inner);
            }
        }
        next += 1;
    }
    let types = order
        .iter()
        .map(|descriptor| {
            let mut constants: Vec<Constant> = Vec::new();
            let fields = descriptor
                .fields()
                .map(|field| {
                    let ty = match field.kind() {
                        Kind::Double => FieldType::Primitive(Primitive::Float64),
                        Kind::Float => FieldType::Primitive(Primitive::Float32),
                        Kind::Int32 | Kind::Sint32 | Kind::Sfixed32 => {
                            FieldType::Primitive(Primitive::Int32)
                        }
                        Kind::Int64 | Kind::Sint64 | Kind::Sfixed64 => {
                            FieldType::Primitive(Primitive::Int64)
                        }
                        Kind::Uint32 | Kind::Fixed32 => FieldType::Primitive(Primitive::UInt32),
                        Kind::Uint64 | Kind::Fixed64 => FieldType::Primitive(Primitive::UInt64),
                        Kind::Bool => FieldType::Primitive(Primitive::Bool),
                        Kind::String => FieldType::Primitive(Primitive::String),
                        Kind::Bytes => FieldType::Primitive(Primitive::UInt8),
                        Kind::Enum(e) => {
                            for v in e.values() {
                                if !constants.iter().any(|c| c.name == v.name()) {
                                    constants.push(Constant {
                                        ty: "int32".into(),
                                        name: v.name().to_string(),
                                        value: v.number().to_string(),
                                    });
                                }
                            }
                            FieldType::Primitive(Primitive::Int32)
                        }
                        Kind::Message(m) => match m.full_name() {
                            TIMESTAMP => FieldType::Primitive(Primitive::Time),
                            DURATION => FieldType::Primitive(Primitive::Duration),
                            name => FieldType::Message(index.get(name).copied().unwrap_or(0)),
                        },
                    };
                    let repeat =
                        if field.is_list() || field.is_map() || matches!(field.kind(), Kind::Bytes)
                        {
                            Repeat::Sequence
                        } else {
                            Repeat::Once
                        };
                    Field {
                        name: Arc::from(field.name()),
                        ty,
                        repeat,
                    }
                })
                .collect();
            MessageType {
                name: descriptor.full_name().to_string(),
                fields,
                constants,
            }
        })
        .collect();
    Definitions { types }
}

#[cfg(test)]
mod tests {
    use foxglove::Encode;
    use foxglove::messages::{
        Color, CubePrimitive, Duration, KeyValuePair, LinePrimitive, Log, Point3, Pose, Quaternion,
        RawImage, SceneEntity, SceneEntityDeletion, SceneUpdate, Timestamp, Vector3,
        line_primitive, log, scene_entity_deletion,
    };
    use prost::Message as _;
    use prost_reflect::{DynamicMessage, Value as Proto};
    use prost_types::field_descriptor_proto::{Label, Type};
    use prost_types::{
        DescriptorProto, EnumDescriptorProto, EnumValueDescriptorProto, FieldDescriptorProto,
        FileDescriptorProto, FileDescriptorSet, MessageOptions, OneofDescriptorProto,
    };
    use serde_json::json;

    use crate::definition::{FieldType, Primitive, Repeat};
    use crate::testing::whole;
    use crate::{DecodeError, Decoder, Value};

    /// The decoder for a Foxglove SDK message's own schema, and the message as its own
    /// encoder wrote it.
    fn written<T: Encode>(message: &T) -> (Decoder, Vec<u8>) {
        let schema = T::get_schema().unwrap();
        assert_eq!(T::get_message_encoding(), "protobuf");
        let decoder =
            Decoder::new("protobuf", &schema.name, &schema.encoding, &schema.data).unwrap();
        let mut data = Vec::new();
        message.encode(&mut data).unwrap();
        (decoder, data)
    }

    fn raw_image() -> RawImage {
        RawImage {
            timestamp: Some(Timestamp::new(1_700_000_000, 5)),
            frame_id: "camera".into(),
            width: 2,
            height: 1,
            encoding: "rgb8".into(),
            step: 6,
            data: vec![1, 2, 3, 4, 5, 255].into(),
        }
    }

    #[test]
    fn decode_should_read_a_raw_image_the_foxglove_sdk_wrote() {
        let (decoder, data) = written(&raw_image());

        let image = whole(&decoder, &data);

        assert_eq!(
            image.to_json(),
            json!({
                "timestamp": {"sec": 1_700_000_000, "nsec": 5},
                "frame_id": "camera",
                "width": 2,
                "height": 1,
                "encoding": "rgb8",
                "step": 6,
                "data": [1, 2, 3, 4, 5, 255]
            })
        );
        assert_eq!(
            image.get("data"),
            Some(&Value::Bytes(vec![1, 2, 3, 4, 5, 255]))
        );
    }

    #[test]
    fn decode_should_read_a_scene_update_with_nested_repeated_messages_and_enums() {
        let point = |x| Point3 { x, y: 0.5, z: -1.0 };
        let update = SceneUpdate {
            deletions: vec![SceneEntityDeletion {
                timestamp: Some(Timestamp::new(3, 4)),
                r#type: scene_entity_deletion::Type::All as i32,
                id: String::new(),
            }],
            entities: vec![SceneEntity {
                timestamp: Some(Timestamp::new(10, 20)),
                frame_id: "map".into(),
                id: "robot".into(),
                lifetime: Some(Duration::new(-1, 500_000_000)),
                frame_locked: true,
                metadata: vec![KeyValuePair {
                    key: "owner".into(),
                    value: "bench".into(),
                }],
                cubes: vec![CubePrimitive {
                    pose: Some(Pose {
                        position: Some(Vector3 {
                            x: 1.0,
                            y: 2.0,
                            z: 3.0,
                        }),
                        orientation: Some(Quaternion {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                            w: 1.0,
                        }),
                    }),
                    size: Some(Vector3 {
                        x: 0.1,
                        y: 0.2,
                        z: 0.3,
                    }),
                    color: Some(Color {
                        r: 1.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                }],
                lines: vec![LinePrimitive {
                    r#type: line_primitive::Type::LineLoop as i32,
                    thickness: 0.01,
                    points: vec![point(1.0), point(2.0)],
                    indices: vec![0, 1, 0],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let (decoder, data) = written(&update);

        let value = whole(&decoder, &data).to_json();

        assert_eq!(value["deletions"][0]["type"], json!(1));
        let entity = &value["entities"][0];
        assert_eq!(entity["lifetime"], json!({"sec": -1, "nsec": 500_000_000}));
        assert_eq!(
            entity["metadata"],
            json!([{"key": "owner", "value": "bench"}])
        );
        assert_eq!(
            entity["cubes"][0]["pose"]["position"],
            json!({"x": 1.0, "y": 2.0, "z": 3.0})
        );
        assert_eq!(entity["lines"][0]["type"], json!(1));
        assert_eq!(
            entity["lines"][0]["points"][1],
            json!({"x": 2.0, "y": 0.5, "z": -1.0})
        );
        assert_eq!(entity["lines"][0]["indices"], json!([0, 1, 0]));
        // Left out by the writer: a message field is null, a repeated one empty.
        assert_eq!(entity["lines"][0]["pose"], json!(null));
        assert_eq!(entity["arrows"], json!([]));
    }

    // Foxglove reads protobuf with protobufjs's `toObject(message, {defaults: true})`
    // (parseProtobufSchema.ts in `mcap-support`). Its `converter.toObject` (protobufjs
    // 7.2.4, src/converter.js) sets every field outside a `oneof` that the message left
    // out to the field's `typeDefault`, which for a message field is `null`.
    #[test]
    fn decode_should_give_null_for_a_message_field_the_message_left_out() {
        let (decoder, data) = written(&RawImage {
            timestamp: None,
            ..raw_image()
        });
        assert_eq!(whole(&decoder, &data).get("timestamp"), Some(&Value::Null));
    }

    // `converter.toObject` with `defaults`: a scalar's `typeDefault`.
    #[test]
    fn decode_should_give_protobufs_defaults_for_scalars_the_message_left_out() {
        let (decoder, data) = written(&RawImage::default());

        let image = whole(&decoder, &data);

        assert!(data.is_empty());
        assert_eq!(image.get("width"), Some(&Value::UInt(0)));
        assert_eq!(image.get("frame_id"), Some(&Value::String(String::new())));
        assert_eq!(image.get("data"), Some(&Value::Bytes(vec![])));
    }

    #[test]
    fn decode_should_refuse_bytes_that_are_not_the_message() {
        let (decoder, _) = written(&raw_image());
        // A length-delimited field claiming more bytes than follow.
        let error = decoder.decode(&[0x3a, 0x10, b'a']).unwrap_err();
        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    #[test]
    fn new_should_say_which_message_the_descriptors_do_not_declare() {
        let schema = RawImage::get_schema().unwrap();
        let error =
            Decoder::new("protobuf", "foxglove.Missing", "protobuf", &schema.data).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Schema(reason) if reason.contains("foxglove.Missing")),
            "{error:?}"
        );
    }

    #[test]
    fn new_should_refuse_a_schema_that_is_not_a_file_descriptor_set() {
        let error =
            Decoder::new("protobuf", "foxglove.RawImage", "protobuf", b"\xff\xff\xff").unwrap_err();
        assert!(matches!(error, DecodeError::Schema(_)), "{error:?}");
    }

    #[test]
    fn definitions_should_list_a_message_and_what_it_holds_with_the_root_first() {
        let (decoder, _) = written(&SceneUpdate::default());

        let definitions = decoder.definitions();

        assert_eq!(definitions.types[0].name, "foxglove.SceneUpdate");
        let entity = definitions
            .types
            .iter()
            .find(|t| t.name == "foxglove.SceneEntity")
            .unwrap();
        let shape = |name: &str| {
            let field = entity.fields.iter().find(|f| &*f.name == name).unwrap();
            (field.ty, field.repeat)
        };
        assert_eq!(
            shape("timestamp"),
            (FieldType::Primitive(Primitive::Time), Repeat::Once)
        );
        assert_eq!(
            shape("lifetime"),
            (FieldType::Primitive(Primitive::Duration), Repeat::Once)
        );
        assert!(
            matches!(shape("cubes"), (FieldType::Message(i), Repeat::Sequence) if definitions.types[i].name == "foxglove.CubePrimitive")
        );
    }

    #[test]
    fn definitions_should_show_bytes_as_a_sequence_of_uint8() {
        let (decoder, _) = written(&RawImage::default());
        let data = decoder.definitions().types[0]
            .fields
            .iter()
            .find(|f| &*f.name == "data")
            .unwrap();
        assert_eq!(
            (data.ty, data.repeat),
            (FieldType::Primitive(Primitive::UInt8), Repeat::Sequence)
        );
    }

    #[test]
    fn definitions_should_keep_enum_values_as_constants_of_the_message_holding_them() {
        let (decoder, _) = written(&Log {
            level: log::Level::Warning as i32,
            ..Default::default()
        });
        let constants: Vec<(&str, &str)> = decoder.definitions().types[0]
            .constants
            .iter()
            .map(|c| (&*c.name, &*c.value))
            .collect();
        assert_eq!(
            constants,
            [
                ("UNKNOWN", "0"),
                ("DEBUG", "1"),
                ("INFO", "2"),
                ("WARNING", "3"),
                ("ERROR", "4"),
                ("FATAL", "5")
            ]
        );
    }

    /// A descriptor set by hand, with what Foxglove's schemas never use: a map, a oneof,
    /// a proto3 `optional`, a negative `Duration` and one enum used twice.
    fn extras() -> Vec<u8> {
        let field = |name: &str, number, ty: Type, label: Label| FieldDescriptorProto {
            name: Some(name.into()),
            number: Some(number),
            r#type: Some(ty as i32),
            label: Some(label as i32),
            json_name: Some(name.into()),
            ..Default::default()
        };
        let named = |name: &str, number, ty: Type, label: Label, type_name: &str| {
            let mut f = field(name, number, ty, label);
            f.type_name = Some(type_name.into());
            f
        };
        let entry = DescriptorProto {
            name: Some("CountsEntry".into()),
            field: vec![
                field("key", 1, Type::String, Label::Optional),
                field("value", 2, Type::Int32, Label::Optional),
            ],
            options: Some(MessageOptions {
                map_entry: Some(true),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut number = field("number", 2, Type::Double, Label::Optional);
        number.oneof_index = Some(0);
        let mut text = field("text", 3, Type::String, Label::Optional);
        text.oneof_index = Some(0);
        let mut maybe = field("maybe", 4, Type::Int32, Label::Optional);
        maybe.oneof_index = Some(1);
        maybe.proto3_optional = Some(true);
        let message = DescriptorProto {
            name: Some("Extras".into()),
            field: vec![
                named(
                    "counts",
                    1,
                    Type::Message,
                    Label::Repeated,
                    ".test.Extras.CountsEntry",
                ),
                number,
                text,
                maybe,
                named(
                    "wait",
                    5,
                    Type::Message,
                    Label::Optional,
                    ".google.protobuf.Duration",
                ),
                named("mode_a", 6, Type::Enum, Label::Optional, ".test.Mode"),
                named("mode_b", 7, Type::Enum, Label::Optional, ".test.Mode"),
            ],
            nested_type: vec![entry],
            oneof_decl: vec![
                OneofDescriptorProto {
                    name: Some("either".into()),
                    ..Default::default()
                },
                OneofDescriptorProto {
                    name: Some("_maybe".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mode = EnumDescriptorProto {
            name: Some("Mode".into()),
            value: ["OFF", "ON"]
                .iter()
                .zip(0..)
                .map(|(name, number)| EnumValueDescriptorProto {
                    name: Some((*name).into()),
                    number: Some(number),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let duration = FileDescriptorProto {
            name: Some("google/protobuf/duration.proto".into()),
            package: Some("google.protobuf".into()),
            message_type: vec![DescriptorProto {
                name: Some("Duration".into()),
                field: vec![
                    field("seconds", 1, Type::Int64, Label::Optional),
                    field("nanos", 2, Type::Int32, Label::Optional),
                ],
                ..Default::default()
            }],
            syntax: Some("proto3".into()),
            ..Default::default()
        };
        FileDescriptorSet {
            file: vec![
                duration,
                FileDescriptorProto {
                    name: Some("extras.proto".into()),
                    package: Some("test".into()),
                    dependency: vec!["google/protobuf/duration.proto".into()],
                    message_type: vec![message],
                    enum_type: vec![mode],
                    syntax: Some("proto3".into()),
                    ..Default::default()
                },
            ],
        }
        .encode_to_vec()
    }

    /// An `Extras` written by prost-reflect, with the fields given set.
    fn extras_message(set: &[(&str, Proto)]) -> (Decoder, Vec<u8>) {
        let schema = extras();
        let decoder = Decoder::new("protobuf", "test.Extras", "protobuf", &schema).unwrap();
        let pool = prost_reflect::DescriptorPool::decode(&schema[..]).unwrap();
        let mut message = DynamicMessage::new(pool.get_message_by_name("test.Extras").unwrap());
        for (name, value) in set {
            message.set_field_by_name(name, value.clone());
        }
        (decoder, message.encode_to_vec())
    }

    #[test]
    fn decode_should_key_a_map_by_its_entries_keys_in_order() {
        let counts = Proto::Map(
            [("e", 5), ("b", 2), ("f", 6), ("a", 1), ("d", 4), ("c", 3)]
                .into_iter()
                .map(|(k, v)| (prost_reflect::MapKey::String(k.into()), Proto::I32(v)))
                .collect(),
        );
        let (decoder, data) = extras_message(&[("counts", counts)]);

        // Checked on the value itself: JSON objects here keep no order of their own.
        let Some(Value::Message(counts)) = whole(&decoder, &data).get("counts").cloned() else {
            panic!("counts is not a message");
        };
        let keys: Vec<&str> = counts.iter().map(|(k, _)| &**k).collect();
        assert_eq!(keys, ["a", "b", "c", "d", "e", "f"]);
        assert_eq!(counts[2].1, Value::Int(3));
    }

    // `converter.toObject` gives no default to a field that is `partOf` a `oneof`, and
    // `Type.fromDescriptor` (ext/descriptor) puts a proto3 `optional` in its own.
    #[test]
    fn decode_should_leave_out_oneof_members_that_are_not_set() {
        let (decoder, data) = extras_message(&[("text", Proto::String("chosen".into()))]);
        assert_eq!(
            whole(&decoder, &data).to_json(),
            json!({"counts": {}, "text": "chosen", "wait": null, "mode_a": 0, "mode_b": 0})
        );
    }

    #[test]
    fn decode_should_keep_a_proto3_optional_that_is_set_even_to_its_default() {
        let (decoder, data) = extras_message(&[("maybe", Proto::I32(0))]);
        assert_eq!(
            whole(&decoder, &data).to_json(),
            json!({"counts": {}, "maybe": 0, "wait": null, "mode_a": 0, "mode_b": 0})
        );
    }

    // `converter.toObject` with `defaults`: `[]` for a repeated field, `{}` for a map.
    #[test]
    fn decode_should_give_empty_lists_and_maps_for_fields_the_message_left_out() {
        let (decoder, data) = written(&SceneUpdate::default());
        let (extras, extras_data) = extras_message(&[]);

        assert_eq!(
            whole(&decoder, &data).get("deletions"),
            Some(&Value::Array(vec![]))
        );
        assert_eq!(
            whole(&extras, &extras_data).get("counts"),
            Some(&Value::Message(vec![]))
        );
    }

    /// A proto2 message by hand: a field with a default of its own, and an enum whose
    /// first value is not zero.
    fn settings() -> Decoder {
        let field = |name: &str, number, ty: Type| FieldDescriptorProto {
            name: Some(name.into()),
            number: Some(number),
            r#type: Some(ty as i32),
            label: Some(Label::Optional as i32),
            ..Default::default()
        };
        let mut count = field("count", 1, Type::Int32);
        count.default_value = Some("7".into());
        let mut mode = field("mode", 2, Type::Enum);
        mode.type_name = Some(".test.Mode".into());
        let schema = FileDescriptorSet {
            file: vec![FileDescriptorProto {
                name: Some("settings.proto".into()),
                package: Some("test".into()),
                message_type: vec![DescriptorProto {
                    name: Some("Settings".into()),
                    field: vec![count, mode],
                    ..Default::default()
                }],
                enum_type: vec![EnumDescriptorProto {
                    name: Some("Mode".into()),
                    value: [("HIGH", 3), ("LOW", 4)]
                        .iter()
                        .map(|(name, number)| EnumValueDescriptorProto {
                            name: Some((*name).into()),
                            number: Some(*number),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                }],
                syntax: Some("proto2".into()),
                ..Default::default()
            }],
        }
        .encode_to_vec();
        Decoder::new("protobuf", "test.Settings", "protobuf", &schema).unwrap()
    }

    // protobufjs's `Field.resolve` (src/field.js) takes a field's own `[default = …]`
    // as its `typeDefault`.
    #[test]
    fn decode_should_give_a_proto2_field_left_out_its_own_default_as_foxglove_does() {
        assert_eq!(whole(&settings(), &[]).get("count"), Some(&Value::Int(7)));
    }

    // And an enum's first value, whatever its number.
    #[test]
    fn decode_should_give_an_enum_left_out_its_first_value_as_foxglove_does() {
        assert_eq!(whole(&settings(), &[]).get("mode"), Some(&Value::Int(3)));
    }

    #[test]
    fn decode_should_keep_a_negative_durations_nanoseconds_signed() {
        let pool = prost_reflect::DescriptorPool::decode(&extras()[..]).unwrap();
        let mut wait = DynamicMessage::new(
            pool.get_message_by_name("google.protobuf.Duration")
                .unwrap(),
        );
        wait.set_field_by_name("seconds", Proto::I64(-1));
        wait.set_field_by_name("nanos", Proto::I32(-500_000_000));
        let (decoder, data) = extras_message(&[("wait", Proto::Message(wait))]);

        assert_eq!(
            whole(&decoder, &data).to_json()["wait"],
            json!({"sec": -1, "nsec": -500_000_000})
        );
    }

    #[test]
    fn definitions_should_list_an_enums_values_once_however_many_fields_use_it() {
        let (decoder, _) = extras_message(&[]);
        let names: Vec<&str> = decoder.definitions().types[0]
            .constants
            .iter()
            .map(|c| &*c.name)
            .collect();
        assert_eq!(names, ["OFF", "ON"]);
    }

    // prost-reflect finds it either way; a leading dot is how descriptors name types.
    #[test]
    fn new_should_find_a_message_named_with_a_leading_dot() {
        let schema = RawImage::get_schema().unwrap();
        assert!(Decoder::new("protobuf", ".foxglove.RawImage", "protobuf", &schema.data).is_ok());
    }
}
