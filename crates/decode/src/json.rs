//! JSON (`json` messages, described by a `jsonschema` schema or by none).
//!
//! A message is read as it is written, objects keeping the order of their keys (the last
//! of a repeated key wins, as in JavaScript) and whole numbers kept whole. What the schema
//! adds is Foxglove's one convention that changes a value: a string the schema marks
//! `"contentEncoding": "base64"` is bytes, and becomes [`Value::Bytes`]. Foxglove's times
//! are objects of `sec` and `nsec` already, and stay so.
//!
//! The schema also gives the [`Definitions`]: each object's properties in order, a nested
//! object as a type of its own named `Parent.property`, one titled `time` or `duration` as
//! Foxglove titles them as that primitive, base64 strings as sequences of `uint8`, and
//! arrays as sequences of their items. Local references (`$ref` to `#/...`), `allOf`,
//! `anyOf`, `oneOf` and a `type` that lists several are followed; a property whose type
//! cannot be told is left out of the definitions, though it is still read.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

use crate::definition::{Definitions, Field, FieldType, MessageType, Primitive, Repeat};
use crate::{DecodeError, Value};

/// References and nested schemas are followed no deeper than this.
const DEEPEST: usize = 32;

/// Base64 as JavaScript's `atob` reads it: padding there or not.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Where in a message the schema says there are bytes.
#[derive(Debug, Clone, PartialEq)]
enum Bytes {
    /// This value.
    Here,
    /// Inside these properties.
    Object(Vec<(String, Bytes)>),
    /// Inside each item.
    Items(Box<Bytes>),
    /// Inside whichever of these the value is.
    Either(Vec<Bytes>),
}

/// Reads the messages of one JSON channel.
#[derive(Debug)]
pub(crate) struct Json {
    bytes: Option<Bytes>,
}

impl Json {
    /// A reader for messages of type `name`, described by `schema`, which may be empty.
    pub(crate) fn new(name: &str, schema: &[u8]) -> Result<(Self, Definitions), DecodeError> {
        let mut definitions = Definitions {
            types: vec![MessageType {
                name: name.to_string(),
                fields: Vec::new(),
                constants: Vec::new(),
            }],
        };
        if schema.is_empty() {
            return Ok((Self { bytes: None }, definitions));
        }
        let root =
            parse(schema).map_err(|e| DecodeError::Schema(format!("not a JSON Schema: {e}")))?;
        Shapes {
            root: &root,
            types: &mut definitions.types,
        }
        .fill(0, &root, 0);
        Ok((
            Self {
                bytes: bytes(&root, &root, 0),
            },
            definitions,
        ))
    }

    /// Reads one message.
    pub(crate) fn decode(&self, data: &[u8]) -> Result<Value, DecodeError> {
        let mut value = parse(data).map_err(|e| DecodeError::Malformed {
            at: offset(data, e.line(), e.column()),
            reason: format!("not JSON: {e}"),
        })?;
        if let Some(bytes) = &self.bytes {
            apply(bytes, &mut value, "message")?;
        }
        Ok(value)
    }
}

fn parse(data: &[u8]) -> Result<Value, serde_json::Error> {
    let mut deserializer = serde_json::Deserializer::from_slice(data);
    let Ordered(value) = Ordered::deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

/// The byte a line and column from serde_json fall on.
fn offset(data: &[u8], line: usize, column: usize) -> usize {
    let line_start = data
        .split_inclusive(|&b| b == b'\n')
        .take(line.saturating_sub(1))
        .map(<[u8]>::len)
        .sum::<usize>();
    (line_start + column.saturating_sub(1)).min(data.len())
}

/// A JSON value read into a [`Value`], objects keeping their keys' order.
struct Ordered(Value);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(OrderedVisitor).map(Ordered)
    }
}

struct OrderedVisitor;

/// Objects with more keys than this find a repeated key through an index, not a search.
const INDEXED_KEYS: usize = 16;

impl<'de> Visitor<'de> for OrderedVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Int(v))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(i64::try_from(v).map_or(Value::UInt(v), Value::Int))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(Value::Float(v))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(Ordered(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut fields: Vec<(Arc<str>, Value)> = Vec::new();
        let mut index: Option<HashMap<Arc<str>, usize>> = None;
        while let Some(key) = map.next_key::<String>()? {
            let Ordered(value) = map.next_value()?;
            let found = match &index {
                Some(index) => index.get(key.as_str()).copied(),
                None => fields.iter().position(|(k, _)| **k == *key),
            };
            if let Some(at) = found {
                fields[at].1 = value;
                continue;
            }
            let key: Arc<str> = Arc::from(key);
            if let Some(index) = &mut index {
                index.insert(Arc::clone(&key), fields.len());
            }
            fields.push((key, value));
            if index.is_none() && fields.len() > INDEXED_KEYS {
                index = Some(
                    fields
                        .iter()
                        .enumerate()
                        .map(|(i, (k, _))| (Arc::clone(k), i))
                        .collect(),
                );
            }
        }
        Ok(Value::Message(fields))
    }
}

/// Turns the strings the schema says are base64 into bytes.
fn apply(bytes: &Bytes, value: &mut Value, at: &str) -> Result<(), DecodeError> {
    match (bytes, value) {
        (Bytes::Here, value) => {
            if let Value::String(text) = value {
                let decoded =
                    BASE64
                        .decode(text.as_bytes())
                        .map_err(|e| DecodeError::Malformed {
                            at: 0,
                            reason: format!("`{at}` is not base64: {e}"),
                        })?;
                *value = Value::Bytes(decoded);
            }
        }
        (Bytes::Object(properties), Value::Message(fields)) => {
            for (name, inner) in properties {
                if let Some((_, field)) = fields.iter_mut().find(|(k, _)| **k == **name) {
                    apply(inner, field, name)?;
                }
            }
        }
        (Bytes::Items(inner), Value::Array(items)) => {
            for item in items {
                apply(inner, item, at)?;
            }
        }
        (Bytes::Either(choices), value) => {
            let fits = choices.iter().find(|choice| {
                matches!(
                    (choice, &*value),
                    (Bytes::Here, Value::String(_))
                        | (Bytes::Object(_), Value::Message(_))
                        | (Bytes::Items(_), Value::Array(_))
                )
            });
            if let Some(choice) = fits {
                apply(choice, value, at)?;
            }
        }
        // A value that is not what the schema says is left as it is.
        _ => {}
    }
    Ok(())
}

/// The schema a `$ref` points at, or the schema itself.
fn resolve<'a>(schema: &'a Value, root: &'a Value, depth: usize) -> &'a Value {
    let Some(Value::String(reference)) = schema.get("$ref") else {
        return schema;
    };
    if depth > DEEPEST {
        return schema;
    }
    let Some(pointer) = reference.strip_prefix('#') else {
        return schema;
    };
    let mut target = root;
    for step in pointer.split('/').filter(|s| !s.is_empty()) {
        let step = step.replace("~1", "/").replace("~0", "~");
        match target.get(&step) {
            Some(next) => target = next,
            None => return schema,
        }
    }
    resolve(target, root, depth + 1)
}

/// The types a schema allows, `null` aside.
fn types(schema: &Value) -> Vec<&str> {
    match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts
            .iter()
            .filter_map(|t| match t {
                Value::String(t) if t != "null" => Some(t.as_str()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn schemas<'a>(schema: &'a Value, key: &str) -> &'a [Value] {
    match schema.get(key) {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// Where a schema says there are bytes, if anywhere.
fn bytes(schema: &Value, root: &Value, depth: usize) -> Option<Bytes> {
    if depth > DEEPEST {
        return None;
    }
    let schema = resolve(schema, root, depth);
    let base64 = matches!(schema.get("contentEncoding"), Some(Value::String(e)) if e == "base64");
    if base64 && (types(schema).contains(&"string") || schema.get("type").is_none()) {
        return Some(Bytes::Here);
    }
    let mut properties = Vec::new();
    if let Some(Value::Message(props)) = schema.get("properties") {
        for (name, inner) in props {
            if let Some(found) = bytes(inner, root, depth + 1) {
                properties.push((name.to_string(), found));
            }
        }
    }
    for part in schemas(schema, "allOf") {
        match bytes(part, root, depth + 1) {
            Some(Bytes::Object(more)) => properties.extend(more),
            Some(other) => return Some(other),
            None => {}
        }
    }
    let mut choices: Vec<Bytes> = schemas(schema, "anyOf")
        .iter()
        .chain(schemas(schema, "oneOf"))
        .filter_map(|choice| bytes(choice, root, depth + 1))
        .collect();
    if !properties.is_empty() {
        choices.push(Bytes::Object(properties));
    }
    if let Some(items) = schema.get("items").and_then(|i| bytes(i, root, depth + 1)) {
        choices.push(Bytes::Items(Box::new(items)));
    }
    match choices.len() {
        0 => None,
        1 => choices.pop(),
        _ => Some(Bytes::Either(choices)),
    }
}

/// Builds [`Definitions`] from a schema.
struct Shapes<'a> {
    root: &'a Value,
    types: &'a mut Vec<MessageType>,
}

impl Shapes<'_> {
    /// Gives the type at `index` the properties of an object schema.
    fn fill(&mut self, index: usize, schema: &Value, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        let schema = resolve(schema, self.root, depth);
        let mut properties: Vec<(&Arc<str>, &Value)> = Vec::new();
        if let Some(Value::Message(props)) = schema.get("properties") {
            properties.extend(props.iter().map(|(k, v)| (k, v)));
        }
        for part in schemas(schema, "allOf") {
            let part = resolve(part, self.root, depth + 1);
            if let Some(Value::Message(props)) = part.get("properties") {
                properties.extend(props.iter().map(|(k, v)| (k, v)));
            }
        }
        for (name, property) in properties {
            let nested = format!("{}.{name}", self.types[index].name);
            if let Some((ty, repeat)) = self.shape(&nested, property, depth + 1) {
                self.types[index].fields.push(Field {
                    name: Arc::clone(name),
                    ty,
                    repeat,
                });
            }
        }
    }

    fn shape(&mut self, nested: &str, schema: &Value, depth: usize) -> Option<(FieldType, Repeat)> {
        if depth > DEEPEST {
            return None;
        }
        let schema = resolve(schema, self.root, depth);
        let ty = types(schema)
            .first()
            .copied()
            .or_else(|| infer(schema))
            .or_else(|| {
                // `allOf` parts that are objects make an object.
                schemas(schema, "allOf")
                    .iter()
                    .map(|part| resolve(part, self.root, depth + 1))
                    .any(|part| types(part).contains(&"object") || infer(part) == Some("object"))
                    .then_some("object")
            });
        let Some(ty) = ty else {
            // A choice: the first that can be told.
            return schemas(schema, "anyOf")
                .iter()
                .chain(schemas(schema, "oneOf"))
                .find_map(|choice| self.shape(nested, choice, depth + 1));
        };
        let once = |p| Some((FieldType::Primitive(p), Repeat::Once));
        match ty {
            "boolean" => once(Primitive::Bool),
            "integer" => once(Primitive::Int64),
            "number" => once(Primitive::Float64),
            "string" => {
                if matches!(schema.get("contentEncoding"), Some(Value::String(e)) if e == "base64")
                {
                    Some((FieldType::Primitive(Primitive::UInt8), Repeat::Sequence))
                } else {
                    once(Primitive::String)
                }
            }
            "object" => match schema.get("title") {
                Some(Value::String(t)) if t == "time" => once(Primitive::Time),
                Some(Value::String(t)) if t == "duration" => once(Primitive::Duration),
                _ => {
                    let index = self.types.len();
                    self.types.push(MessageType {
                        name: nested.to_string(),
                        fields: Vec::new(),
                        constants: Vec::new(),
                    });
                    self.fill(index, schema, depth + 1);
                    Some((FieldType::Message(index), Repeat::Once))
                }
            },
            "array" => {
                let items = schema.get("items")?;
                let (ty, _) = self.shape(nested, items, depth + 1)?;
                Some((ty, Repeat::Sequence))
            }
            _ => None,
        }
    }
}

/// A schema's type from what it holds, when it does not say. Foxglove's enums are a
/// `oneOf` of `const` numbers with no `type`, each told by its `const`.
fn infer(schema: &Value) -> Option<&'static str> {
    if schema.get("properties").is_some() {
        return Some("object");
    }
    if schema.get("items").is_some() {
        return Some("array");
    }
    let constant = schema.get("const").or_else(|| match schema.get("enum") {
        Some(Value::Array(values)) => values.first(),
        _ => None,
    })?;
    Some(match constant {
        Value::Bool(_) => "boolean",
        Value::Int(_) | Value::UInt(_) => "integer",
        Value::Float(_) => "number",
        Value::String(_) => "string",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use foxglove::Encode;
    use foxglove::messages::{
        ModelPrimitive, PackedElementField, PointCloud, RawImage, SceneEntity, SceneUpdate,
        Timestamp, packed_element_field,
    };
    use serde_json::json;

    use crate::definition::{FieldType, Primitive, Repeat};
    use crate::testing::{fixture, whole};
    use crate::{DecodeError, Decoder, Value};

    fn foxglove_schema(name: &str) -> Decoder {
        let schema = fixture(&format!("foxglove/jsonschema/{name}.json"));
        Decoder::new("json", &format!("foxglove.{name}"), "jsonschema", &schema).unwrap()
    }

    fn plain(schema: &str) -> Decoder {
        Decoder::new("json", "Test", "jsonschema", schema.as_bytes()).unwrap()
    }

    fn keys(value: &Value) -> Vec<&str> {
        match value {
            Value::Message(fields) => fields.iter().map(|(k, _)| &**k).collect(),
            other => panic!("{other:?} is not an object"),
        }
    }

    #[test]
    fn decode_should_read_a_raw_image_the_foxglove_sdk_wrote_as_json() {
        let image = RawImage {
            timestamp: Some(Timestamp::new(7, 8)),
            frame_id: "cam".into(),
            width: 1,
            height: 1,
            encoding: "mono8".into(),
            step: 1,
            data: vec![0, 128, 255].into(),
        };
        let data = serde_json::to_vec(&image).unwrap();

        let value = whole(&foxglove_schema("RawImage"), &data);

        assert_eq!(value.get("data"), Some(&Value::Bytes(vec![0, 128, 255])));
        assert_eq!(value.to_json()["timestamp"], json!({"sec": 7, "nsec": 8}));
        assert_eq!(value.to_json()["frame_id"], json!("cam"));
    }

    #[test]
    fn decode_should_turn_base64_into_bytes_inside_arrays_of_objects() {
        let update = SceneUpdate {
            entities: vec![SceneEntity {
                id: "thing".into(),
                models: vec![ModelPrimitive {
                    media_type: "model/gltf-binary".into(),
                    data: vec![9, 8, 7].into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let data = serde_json::to_vec(&update).unwrap();

        let value = whole(&foxglove_schema("SceneUpdate"), &data);

        assert_eq!(
            value.at(&["entities", "0", "models", "0", "data"]),
            Some(&Value::Bytes(vec![9, 8, 7]))
        );
    }

    #[test]
    fn decode_should_read_a_point_cloud_as_the_sdk_writes_it_enums_and_all() {
        let cloud = PointCloud {
            frame_id: "lidar".into(),
            point_stride: 4,
            fields: vec![PackedElementField {
                name: "x".into(),
                offset: 0,
                r#type: packed_element_field::NumericType::Float32 as i32,
            }],
            data: 1.5f32.to_le_bytes().to_vec().into(),
            ..Default::default()
        };
        let data = serde_json::to_vec(&cloud).unwrap();

        let value = whole(&foxglove_schema("PointCloud"), &data);

        assert_eq!(
            value.get("data"),
            Some(&Value::Bytes(1.5f32.to_le_bytes().to_vec()))
        );
        // The SDK writes an enum by its name, though Foxglove's schema says a number.
        assert_eq!(
            value.at(&["fields", "0", "type"]),
            Some(&Value::String("FLOAT32".into()))
        );
    }

    #[test]
    fn decode_should_keep_the_order_of_an_objects_keys() {
        let value = plain("")
            .decode(br#"{"zebra": 1, "apple": {"y": 2, "x": 3}}"#)
            .unwrap();
        assert_eq!(keys(&value), ["zebra", "apple"]);
        assert_eq!(keys(value.get("apple").unwrap()), ["y", "x"]);
    }

    #[test]
    fn decode_should_let_the_last_of_a_repeated_key_win_in_its_first_place() {
        let value = plain("").decode(br#"{"a": 1, "b": 2, "a": 3}"#).unwrap();
        assert_eq!(value.to_json(), json!({"a": 3, "b": 2}));
        assert_eq!(keys(&value), ["a", "b"]);
    }

    #[test]
    fn decode_should_find_a_repeated_key_among_many() {
        let mut text = String::from("{");
        for i in 0..40 {
            text.push_str(&format!("\"k{i}\": {i}, "));
        }
        text.push_str("\"k3\": \"again\"}");

        let value = plain("").decode(text.as_bytes()).unwrap();

        assert_eq!(keys(&value).len(), 40);
        assert_eq!(value.get("k3"), Some(&Value::String("again".into())));
    }

    #[test]
    fn decode_should_keep_whole_numbers_whole() {
        let value = plain("")
            .decode(br#"{"i": -3, "big": 18446744073709551615, "small": 5, "f": 1.5, "n": null}"#)
            .unwrap();
        assert_eq!(
            value,
            Value::Message(vec![
                (Arc::from("i"), Value::Int(-3)),
                (Arc::from("big"), Value::UInt(u64::MAX)),
                (Arc::from("small"), Value::Int(5)),
                (Arc::from("f"), Value::Float(1.5)),
                (Arc::from("n"), Value::Null),
            ])
        );
    }

    #[test]
    fn decode_should_read_json_described_by_no_schema() {
        let decoder = Decoder::new("json", "anything", "", b"").unwrap();
        assert_eq!(
            decoder.decode(b"[1, \"two\"]").unwrap().to_json(),
            json!([1, "two"])
        );
        assert!(decoder.definitions().types[0].fields.is_empty());
    }

    #[test]
    fn decode_should_say_where_text_stops_being_json() {
        let error = plain("").decode(b"{\"a\": 1,\n \"b\": }").unwrap_err();
        assert!(
            matches!(error, DecodeError::Malformed { at: 15, .. }),
            "{error:?}"
        );
    }

    #[test]
    fn decode_should_refuse_a_base64_field_that_is_not_base64() {
        let error = foxglove_schema("RawImage")
            .decode(br#"{"data": "%%%"}"#)
            .unwrap_err();
        assert!(
            matches!(&error, DecodeError::Malformed { reason, .. } if reason.contains("data")),
            "{error:?}"
        );
    }

    #[test]
    fn decode_should_read_base64_with_or_without_its_padding() {
        let decoder = foxglove_schema("CompressedImage");
        for text in [&br#"{"data": "AQI="}"#[..], br#"{"data": "AQI"}"#] {
            assert_eq!(
                decoder.decode(text).unwrap().get("data"),
                Some(&Value::Bytes(vec![1, 2]))
            );
        }
    }

    const REFERRING: &str = r##"{
        "type": "object",
        "properties": {
            "blob": {"$ref": "#/$defs/blob"},
            "maybe": {"anyOf": [{"type": "null"}, {"$ref": "#/$defs/blob"}]},
            "inner": {"allOf": [{"$ref": "#/$defs/inner"}]}
        },
        "$defs": {
            "blob": {"type": "string", "contentEncoding": "base64"},
            "inner": {"type": "object", "properties": {"raw": {"$ref": "#/$defs/blob"}, "n": {"type": "integer"}}}
        }
    }"##;

    #[test]
    fn decode_should_follow_references_and_alternatives_to_find_bytes() {
        let value = plain(REFERRING)
            .decode(br#"{"blob": "AQ==", "maybe": "Ag==", "inner": {"raw": "Aw==", "n": 1}}"#)
            .unwrap();
        assert_eq!(value.get("blob"), Some(&Value::Bytes(vec![1])));
        assert_eq!(value.get("maybe"), Some(&Value::Bytes(vec![2])));
        assert_eq!(value.at(&["inner", "raw"]), Some(&Value::Bytes(vec![3])));
    }

    #[test]
    fn decode_should_find_bytes_in_whichever_alternative_the_value_is() {
        let decoder = plain(
            r#"{"properties": {"v": {"anyOf": [
                {"type": "string", "contentEncoding": "base64"},
                {"type": "array", "items": {"type": "string", "contentEncoding": "base64"}}
            ]}}}"#,
        );
        assert_eq!(
            decoder.decode(br#"{"v": "AQ=="}"#).unwrap().get("v"),
            Some(&Value::Bytes(vec![1]))
        );
        assert_eq!(
            decoder
                .decode(br#"{"v": ["AQ==", "Ag=="]}"#)
                .unwrap()
                .get("v"),
            Some(&Value::Array(vec![
                Value::Bytes(vec![1]),
                Value::Bytes(vec![2])
            ]))
        );
    }

    #[test]
    fn decode_should_refuse_anything_after_the_json_value() {
        let error = plain("").decode(br#"{"a": 1} {"b": 2}"#).unwrap_err();
        assert!(matches!(error, DecodeError::Malformed { .. }), "{error:?}");
    }

    // Foxglove reads JSON with `JSON.parse` and then `postprocessValue`
    // (parseChannel.ts and parseJsonSchema.ts in `mcap-support`), which decodes base64 and
    // adds nothing, so a property the message did not write is not there, whatever the
    // schema declares.
    #[test]
    fn decode_should_leave_out_a_property_the_message_did_not_write_as_foxglove_does() {
        let decoder = foxglove_schema("RawImage");

        let image = whole(&decoder, br#"{"frame_id": "camera", "width": 2}"#);

        assert_eq!(keys(&image), ["frame_id", "width"]);
        assert_eq!(image.get("data"), None);
    }

    // And a `null` the message did write stays `null`.
    #[test]
    fn decode_should_keep_a_null_the_message_wrote_as_foxglove_does() {
        let decoder = foxglove_schema("RawImage");
        let image = whole(&decoder, br#"{"frame_id": null}"#);
        assert_eq!(image.get("frame_id"), Some(&Value::Null));
    }

    #[test]
    fn decode_should_leave_a_null_where_bytes_may_be() {
        let value = plain(REFERRING).decode(br#"{"maybe": null}"#).unwrap();
        assert_eq!(value.get("maybe"), Some(&Value::Null));
    }

    #[test]
    fn definitions_should_follow_the_schemas_properties_in_order() {
        let decoder = foxglove_schema("RawImage");
        let fields: Vec<(&str, FieldType, Repeat)> = decoder.definitions().types[0]
            .fields
            .iter()
            .map(|f| (&*f.name, f.ty, f.repeat))
            .collect();
        assert_eq!(
            fields,
            [
                (
                    "timestamp",
                    FieldType::Primitive(Primitive::Time),
                    Repeat::Once
                ),
                (
                    "frame_id",
                    FieldType::Primitive(Primitive::String),
                    Repeat::Once
                ),
                (
                    "width",
                    FieldType::Primitive(Primitive::Int64),
                    Repeat::Once
                ),
                (
                    "height",
                    FieldType::Primitive(Primitive::Int64),
                    Repeat::Once
                ),
                (
                    "encoding",
                    FieldType::Primitive(Primitive::String),
                    Repeat::Once
                ),
                ("step", FieldType::Primitive(Primitive::Int64), Repeat::Once),
                (
                    "data",
                    FieldType::Primitive(Primitive::UInt8),
                    Repeat::Sequence
                ),
            ]
        );
    }

    #[test]
    fn definitions_should_take_foxgloves_enums_as_whole_numbers() {
        let decoder = foxglove_schema("Log");
        let level = decoder.definitions().types[0]
            .fields
            .iter()
            .find(|f| &*f.name == "level")
            .unwrap();
        assert_eq!(level.ty, FieldType::Primitive(Primitive::Int64));
    }

    #[test]
    fn definitions_should_name_a_nested_object_after_its_parent_and_property() {
        let decoder = foxglove_schema("PointCloud");
        let definitions = decoder.definitions();
        let fields = definitions.types[0]
            .fields
            .iter()
            .find(|f| &*f.name == "fields")
            .unwrap();
        let FieldType::Message(index) = fields.ty else {
            panic!("{fields:?}");
        };
        assert_eq!(fields.repeat, Repeat::Sequence);
        assert_eq!(definitions.types[index].name, "foxglove.PointCloud.fields");
        let names: Vec<&str> = definitions.types[index]
            .fields
            .iter()
            .map(|f| &*f.name)
            .collect();
        assert_eq!(names, ["name", "offset", "type"]);
    }

    #[test]
    fn definitions_should_take_an_object_titled_duration_as_a_duration() {
        let decoder = foxglove_schema("SceneUpdate");
        let entity = decoder
            .definitions()
            .types
            .iter()
            .find(|t| t.name == "foxglove.SceneUpdate.entities")
            .unwrap();
        let lifetime = entity
            .fields
            .iter()
            .find(|f| &*f.name == "lifetime")
            .unwrap();
        assert_eq!(lifetime.ty, FieldType::Primitive(Primitive::Duration));
    }

    #[test]
    fn definitions_should_follow_references_and_merge_all_of() {
        let decoder = plain(REFERRING);
        let definitions = decoder.definitions();
        let shape = |index: usize, name: &str| {
            let f = definitions.types[index]
                .fields
                .iter()
                .find(|f| &*f.name == name)
                .unwrap();
            (f.ty, f.repeat)
        };
        assert_eq!(
            shape(0, "blob"),
            (FieldType::Primitive(Primitive::UInt8), Repeat::Sequence)
        );
        assert_eq!(
            shape(0, "maybe"),
            (FieldType::Primitive(Primitive::UInt8), Repeat::Sequence)
        );
        let (FieldType::Message(inner), Repeat::Once) = shape(0, "inner") else {
            panic!("inner is not a message");
        };
        assert_eq!(
            shape(inner, "n"),
            (FieldType::Primitive(Primitive::Int64), Repeat::Once)
        );
    }

    #[test]
    fn definitions_should_pass_over_null_among_a_propertys_types() {
        let decoder = plain(r#"{"properties": {"n": {"type": ["null", "integer"]}}}"#);
        assert_eq!(
            decoder.definitions().types[0].fields[0].ty,
            FieldType::Primitive(Primitive::Int64)
        );
    }

    #[test]
    fn new_should_refuse_a_schema_that_is_not_json() {
        let error = Decoder::new("json", "T", "jsonschema", b"{not json").unwrap_err();
        assert!(matches!(error, DecodeError::Schema(_)), "{error:?}");
    }

    #[derive(serde::Serialize, schemars::JsonSchema)]
    struct Joint {
        name: String,
        position: f64,
    }

    #[derive(serde::Serialize, schemars::JsonSchema)]
    enum Mode {
        #[allow(dead_code, reason = "a schema with one choice would not be an enum")]
        Idle,
        Moving,
    }

    #[derive(serde::Serialize, schemars::JsonSchema)]
    struct Arm {
        joints: Vec<Joint>,
        mode: Mode,
        payload: Option<Joint>,
        temperatures: [f32; 2],
        serial: u64,
    }

    #[test]
    fn decode_should_read_a_type_the_foxglove_sdk_made_a_schema_for() {
        let arm = Arm {
            joints: vec![Joint {
                name: "shoulder".into(),
                position: 0.5,
            }],
            mode: Mode::Moving,
            payload: None,
            temperatures: [30.5, 31.0],
            serial: 1 << 40,
        };
        let schema = Arm::get_schema().unwrap();
        let decoder = Decoder::new(
            &Arm::get_message_encoding(),
            &schema.name,
            &schema.encoding,
            &schema.data,
        )
        .unwrap();
        let mut data = Vec::new();
        arm.encode(&mut data).unwrap();

        let value = whole(&decoder, &data);

        assert_eq!(
            value.to_json(),
            json!({
                "joints": [{"name": "shoulder", "position": 0.5}],
                "mode": "Moving",
                "payload": null,
                "temperatures": [30.5, 31.0],
                "serial": 1u64 << 40
            })
        );
        // In the schema's order, which is the struct's or alphabetical as serde_json was
        // built: compared without it.
        let mut shapes: Vec<(&str, Repeat)> = decoder.definitions().types[0]
            .fields
            .iter()
            .map(|f| (&*f.name, f.repeat))
            .collect();
        shapes.sort_by_key(|(name, _)| *name);
        assert_eq!(
            shapes,
            [
                ("joints", Repeat::Sequence),
                ("mode", Repeat::Once),
                ("payload", Repeat::Once),
                ("serial", Repeat::Once),
                ("temperatures", Repeat::Sequence),
            ]
        );
    }
}
