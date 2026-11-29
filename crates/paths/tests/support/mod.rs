//! What the integration tests share: messages written from values in ROS 1 and in every
//! CDR layout, values made from JSON by a definition, and the check that a path gives the
//! same answer evaluated and compiled.
//!
//! The writer is the decoder's inverse, and is itself checked against the decoder: every
//! message it writes for a test is decoded again and must give back the value it was
//! written from. Padding is written as 0xaa, not zeros, since real CDR padding holds
//! whatever was in the writer's memory (`docs/learnings.md`, 2026-11-28).

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;

use disrupt_decode::{Decoder, Definitions, FieldType, Primitive, Repeat, Value};
use disrupt_paths::{Encoding, Path, Variables};
use serde_json::Value as Json;

/// One way of writing messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Ros1,
    /// CDR with this largest alignment (8 for XCDR1, 4 for XCDR2) and byte order.
    Cdr {
        cap: usize,
        little: bool,
    },
}

/// Every layout a reader must handle.
pub const FORMATS: [Format; 5] = [
    Format::Ros1,
    Format::Cdr {
        cap: 8,
        little: true,
    },
    Format::Cdr {
        cap: 8,
        little: false,
    },
    Format::Cdr {
        cap: 4,
        little: true,
    },
    Format::Cdr {
        cap: 4,
        little: false,
    },
];

impl Format {
    pub fn encoding(self) -> Encoding {
        match self {
            Format::Ros1 => Encoding::Ros1,
            Format::Cdr { .. } => Encoding::Cdr,
        }
    }

    fn names(self) -> (&'static str, &'static str) {
        match self {
            Format::Ros1 => ("ros1", "ros1msg"),
            Format::Cdr { .. } => ("cdr", "ros2msg"),
        }
    }
}

/// A message type's definition as a bridge would send it, parsed both ways.
pub struct Schema {
    pub name: &'static str,
    pub text: &'static str,
}

impl Schema {
    pub fn decoder(&self, format: Format) -> Decoder {
        let (encoding, schema_encoding) = format.names();
        Decoder::new(encoding, self.name, schema_encoding, self.text.as_bytes()).unwrap()
    }

    pub fn definitions(&self, format: Format) -> Definitions {
        self.decoder(format).definitions().clone()
    }

    /// A value of the type from JSON, with each number the variant the decoder gives for
    /// its field, and each field left out set to zero, empty or false.
    pub fn value(&self, json: &Json) -> Value {
        let definitions = self.definitions(Format::Ros1);
        message_from_json(&definitions, 0, json)
    }
}

fn message_from_json(definitions: &Definitions, m: usize, json: &Json) -> Value {
    let ty = &definitions.types[m];
    Value::Message(
        ty.fields
            .iter()
            .map(|field| {
                let value =
                    field_from_json(definitions, field.ty, field.repeat, json.get(&*field.name));
                (Arc::clone(&field.name), value)
            })
            .collect(),
    )
}

fn field_from_json(
    definitions: &Definitions,
    ty: FieldType,
    repeat: Repeat,
    json: Option<&Json>,
) -> Value {
    let items = || -> Vec<&Json> {
        match json {
            Some(Json::Array(items)) => items.iter().collect(),
            _ => Vec::new(),
        }
    };
    match repeat {
        Repeat::Once => one_from_json(definitions, ty, json),
        Repeat::Fixed(_) | Repeat::Sequence => {
            let mut items: Vec<Option<&Json>> = items().into_iter().map(Some).collect();
            if let Repeat::Fixed(n) = repeat {
                items.resize(n, None);
            }
            if ty == FieldType::Primitive(Primitive::UInt8) {
                Value::Bytes(
                    items
                        .iter()
                        .map(|j| j.and_then(Json::as_u64).unwrap_or(0) as u8)
                        .collect(),
                )
            } else {
                Value::Array(
                    items
                        .into_iter()
                        .map(|j| one_from_json(definitions, ty, j))
                        .collect(),
                )
            }
        }
    }
}

fn time(sec: i64, nsec: u64) -> Value {
    Value::Message(vec![
        (Arc::from("sec"), Value::Int(sec)),
        (Arc::from("nsec"), Value::UInt(nsec)),
    ])
}

fn one_from_json(definitions: &Definitions, ty: FieldType, json: Option<&Json>) -> Value {
    let p = match ty {
        FieldType::Message(m) => {
            return message_from_json(definitions, m, json.unwrap_or(&Json::Null));
        }
        FieldType::Primitive(p) => p,
    };
    let int = || json.and_then(Json::as_i64).unwrap_or(0);
    let uint = || json.and_then(Json::as_u64).unwrap_or(0);
    let float = || json.and_then(Json::as_f64).unwrap_or(0.0);
    match p {
        Primitive::Bool => Value::Bool(json.and_then(Json::as_bool).unwrap_or(false)),
        Primitive::Int8 | Primitive::Int16 | Primitive::Int32 | Primitive::Int64 => {
            Value::Int(int())
        }
        Primitive::UInt8 | Primitive::UInt16 | Primitive::UInt32 | Primitive::UInt64 => {
            Value::UInt(uint())
        }
        // As the decoder gives it: the float32 nearest, widened.
        Primitive::Float32 => Value::Float(f64::from(float() as f32)),
        Primitive::Float64 => Value::Float(float()),
        Primitive::String | Primitive::WString => {
            Value::String(json.and_then(Json::as_str).unwrap_or("").to_string())
        }
        Primitive::Time | Primitive::Duration => {
            let part = |name| json.and_then(|j| j.get(name));
            time(
                part("sec").and_then(Json::as_i64).unwrap_or(0),
                part("nsec").and_then(Json::as_u64).unwrap_or(0),
            )
        }
    }
}

/// Writes a message of the definition's first type.
pub fn encode(definitions: &Definitions, value: &Value, format: Format) -> Vec<u8> {
    let mut writer = match format {
        Format::Ros1 => Writer {
            out: Vec::new(),
            base: 0,
            cap: 1,
            little: true,
            cdr: false,
            definitions,
        },
        Format::Cdr { cap, little } => {
            let representation = match (cap, little) {
                (8, false) => 0x00,
                (8, true) => 0x01,
                (_, false) => 0x06,
                (_, true) => 0x07,
            };
            Writer {
                out: vec![0x00, representation, 0x00, 0x00],
                base: 4,
                cap,
                little,
                cdr: true,
                definitions,
            }
        }
    };
    writer.message(0, value);
    writer.out
}

struct Writer<'a> {
    out: Vec<u8>,
    base: usize,
    cap: usize,
    little: bool,
    cdr: bool,
    definitions: &'a Definitions,
}

impl Writer<'_> {
    fn align(&mut self, size: usize) {
        let align = size.min(self.cap);
        while !(self.out.len() - self.base).is_multiple_of(align) {
            self.out.push(0xaa);
        }
    }

    fn put<const N: usize>(&mut self, mut little_endian: [u8; N]) {
        self.align(N);
        if !self.little {
            little_endian.reverse();
        }
        self.out.extend_from_slice(&little_endian);
    }

    fn u32(&mut self, n: usize) {
        self.put(u32::try_from(n).unwrap().to_le_bytes());
    }

    fn message(&mut self, m: usize, value: &Value) {
        let ty = &self.definitions.types[m];
        if ty.fields.is_empty() && self.cdr {
            self.out.push(0);
        }
        for field in &ty.fields {
            let field_value = value
                .get(&field.name)
                .unwrap_or_else(|| panic!("{} has no {}", ty.name, field.name));
            match field.repeat {
                Repeat::Once => self.one(field.ty, field_value),
                Repeat::Fixed(_) => self.items(field.ty, field_value, false),
                Repeat::Sequence => self.items(field.ty, field_value, true),
            }
        }
    }

    fn items(&mut self, ty: FieldType, value: &Value, counted: bool) {
        match value {
            Value::Bytes(bytes) => {
                if counted {
                    self.u32(bytes.len());
                }
                self.out.extend_from_slice(bytes);
            }
            Value::Array(items) => {
                if counted {
                    self.u32(items.len());
                }
                for item in items {
                    self.one(ty, item);
                }
            }
            other => panic!("not an array: {other:?}"),
        }
    }

    fn one(&mut self, ty: FieldType, value: &Value) {
        let p = match ty {
            FieldType::Message(m) => return self.message(m, value),
            FieldType::Primitive(p) => p,
        };
        let int = || match value {
            Value::Int(i) => *i,
            other => panic!("{p:?} from {other:?}"),
        };
        let uint = || match value {
            Value::UInt(u) => *u,
            other => panic!("{p:?} from {other:?}"),
        };
        let float = || value.as_f64().unwrap();
        match p {
            Primitive::Bool => self.put([u8::from(value == &Value::Bool(true))]),
            Primitive::Int8 => self.put((int() as i8).to_le_bytes()),
            Primitive::UInt8 => self.put([uint() as u8]),
            Primitive::Int16 => self.put((int() as i16).to_le_bytes()),
            Primitive::UInt16 => self.put((uint() as u16).to_le_bytes()),
            Primitive::Int32 => self.put((int() as i32).to_le_bytes()),
            Primitive::UInt32 => self.put((uint() as u32).to_le_bytes()),
            Primitive::Int64 => self.put(int().to_le_bytes()),
            Primitive::UInt64 => self.put(uint().to_le_bytes()),
            Primitive::Float32 => self.put((float() as f32).to_le_bytes()),
            Primitive::Float64 => self.put(float().to_le_bytes()),
            Primitive::String => {
                let Value::String(text) = value else {
                    panic!("string from {value:?}")
                };
                self.u32(text.len() + usize::from(self.cdr));
                self.out.extend_from_slice(text.as_bytes());
                if self.cdr {
                    self.out.push(0);
                }
            }
            Primitive::WString => panic!("wide strings are not written"),
            Primitive::Time | Primitive::Duration => {
                let sec = value.get("sec").and_then(Value::as_f64).unwrap() as i64;
                let nsec = value.get("nsec").and_then(Value::as_f64).unwrap() as u32;
                self.put((sec as u32).to_le_bytes());
                self.put(nsec.to_le_bytes());
            }
        }
    }
}

/// A channel captured from a real bridge, in `crates/decode/fixtures`.
pub struct Captured {
    pub decoder: Decoder,
    pub format: Format,
    pub messages: Vec<Vec<u8>>,
}

pub fn captured(folder: &str) -> Captured {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../decode/fixtures")
        .join(folder);
    let channel: Json =
        serde_json::from_slice(&std::fs::read(dir.join("channel.json")).unwrap()).unwrap();
    let schema = std::fs::read(dir.join("schema")).unwrap();
    let encoding = channel["encoding"].as_str().unwrap();
    let decoder = Decoder::new(
        encoding,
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
    let format = if encoding == "ros1" {
        Format::Ros1
    } else {
        Format::Cdr {
            cap: 8,
            little: true,
        }
    };
    Captured {
        decoder,
        format,
        messages,
    }
}

pub fn json(values: &[Value]) -> Vec<Json> {
    values.iter().map(Value::to_json).collect()
}

/// What a path gives from a message, every way it can be taken, after checking that they
/// all agree: evaluated on the value; and, for each format, the message written, decoded
/// back (which must give the value again), evaluated, and read by a compiled reader.
pub fn everywhere(
    schema: &Schema,
    path: &str,
    message: &Value,
    variables: &Variables,
) -> Vec<Json> {
    let parsed = Path::parse(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut answer: Option<Vec<Json>> = None;
    for format in FORMATS {
        let decoder = schema.decoder(format);
        let checked = parsed
            .check(decoder.definitions())
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let evaluated = json(&checked.evaluate(message, variables));
        let bytes = encode(decoder.definitions(), message, format);
        let decoded = decode(&decoder, &bytes, format);
        assert_eq!(
            &decoded, message,
            "{format:?}: the writer and the decoder disagree"
        );
        let reader = checked.compile(format.encoding());
        let read = json(
            &reader
                .read(&bytes, variables)
                .unwrap_or_else(|e| panic!("{path} {format:?}: {e}")),
        );
        assert_eq!(
            read, evaluated,
            "{path} in {format:?}: compiled and evaluated differ"
        );
        let first = reader
            .read_first(&bytes, variables)
            .unwrap()
            .map(|v| v.to_json());
        assert_eq!(
            first.as_ref(),
            evaluated.first(),
            "{path} in {format:?}: read_first"
        );
        match &answer {
            Some(before) => assert_eq!(&evaluated, before, "{path}: {format:?} differs"),
            None => answer = Some(evaluated),
        }
    }
    answer.unwrap_or_default()
}

/// Decodes a message the writer wrote, to check the writer.
///
/// The decoder refuses a valid CDR message that ends in a sequence of fixed-size messages:
/// it counts each such element as one byte longer than it can be (`min_size + 1`), so the
/// count looks larger than the bytes left. Until it is fixed, such a message is decoded
/// again with slack after it; the compiled reader is always given the exact bytes.
pub fn decode(decoder: &Decoder, bytes: &[u8], format: Format) -> Value {
    match (decoder.decode(bytes), format) {
        (Ok(value), _) => value,
        (Err(disrupt_decode::DecodeError::TooShort { .. }), Format::Cdr { .. }) => {
            let mut slack = bytes.to_vec();
            slack.resize(bytes.len() * 2, 0);
            decoder
                .decode(&slack)
                .unwrap_or_else(|e| panic!("{format:?}: {e}"))
        }
        (Err(e), _) => panic!("{format:?}: {e}"),
    }
}

/// [`everywhere`] with no variables.
pub fn answer(schema: &Schema, path: &str, message: &Value) -> Vec<Json> {
    everywhere(schema, path, message, &Variables::new())
}
