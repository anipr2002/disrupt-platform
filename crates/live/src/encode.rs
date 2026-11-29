//! A message written as JSON with its type's field names, encoded as ROS writes it, for
//! publishing and calling services through a bridge that takes only its own encoding:
//! foxglove_bridge on ROS 1 takes `ros1` alone, and an older one on ROS 2 takes `cdr`.
//!
//! A field the JSON leaves out is written as its zero (`0`, `false`, `""`, an empty
//! sequence, a fixed array of zeros, a message of zeros), as Foxglove's Publish panel
//! writes it. A value of the wrong kind, or a number that does not fit its type, is
//! refused, naming the field. Times are `{sec, nsec}`, as messages read here show them;
//! `nanosec`, as ROS 2 names it, is taken too.
//!
//! CDR is XCDR1, little-endian, as every ROS 2 middleware writes it: a four-byte header,
//! then each value aligned to its own size, counted from after the header; strings and
//! sequences after a 32-bit count, a string's counting its closing NUL; a message with no
//! fields as the one byte ROS 2 gives it. ROS 1 is packed, little-endian, its strings and
//! sequences after a 32-bit count.

use std::collections::HashMap;

use disrupt_decode::{Definitions, FieldType, MessageType, Primitive, Repeat};
use serde_json::Value as Json;

/// How the bytes are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// ROS 1's packed encoding.
    Ros1,
    /// ROS 2's CDR (XCDR1, little-endian).
    Cdr,
}

/// A type's name as definitions hold it: `geometry_msgs/Twist` for
/// `geometry_msgs/msg/Twist`.
pub fn normalised(name: &str) -> String {
    name.trim()
        .replacen("/msg/", "/", 1)
        .replacen("/srv/", "/", 1)
}

/// The definitions of the type called `name` and everything it holds, taken from
/// `definitions`, which hold it somewhere among their types; `None` when they do not.
pub fn rooted(definitions: &Definitions, name: &str) -> Option<Definitions> {
    let wanted = normalised(name);
    let root = definitions
        .types
        .iter()
        .position(|ty| normalised(&ty.name) == wanted)?;
    // Every type reachable from the root, in the order first reached, the root first.
    let mut order = vec![root];
    let mut at = 0;
    while at < order.len() {
        for field in &definitions.types[order[at]].fields {
            if let FieldType::Message(index) = field.ty
                && !order.contains(&index)
            {
                order.push(index);
            }
        }
        at += 1;
    }
    let renumber: HashMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(new, &old)| (old, new))
        .collect();
    let types = order
        .iter()
        .map(|&old| {
            let ty = &definitions.types[old];
            MessageType {
                name: ty.name.clone(),
                fields: ty
                    .fields
                    .iter()
                    .map(|field| {
                        let mut field = field.clone();
                        if let FieldType::Message(index) = field.ty {
                            field.ty = FieldType::Message(renumber[&index]);
                        }
                        field
                    })
                    .collect(),
                constants: ty.constants.clone(),
            }
        })
        .collect();
    Some(Definitions { types })
}

/// `message`, a message of the first type in `definitions`, encoded as `wire` lays it out.
pub fn encode(definitions: &Definitions, wire: Wire, message: &Json) -> Result<Vec<u8>, String> {
    let mut writer = Writer {
        definitions,
        wire,
        out: match wire {
            Wire::Ros1 => Vec::new(),
            Wire::Cdr => vec![0x00, 0x01, 0x00, 0x00],
        },
        path: Vec::new(),
    };
    writer.message(0, Some(message))?;
    Ok(writer.out)
}

struct Writer<'a> {
    definitions: &'a Definitions,
    wire: Wire,
    out: Vec<u8>,
    /// Where in the message the value being written is, for refusals.
    path: Vec<String>,
}

impl Writer<'_> {
    fn refuse(&self, what: impl std::fmt::Display) -> String {
        if self.path.is_empty() {
            format!("the message {what}")
        } else {
            format!("`{}` {what}", self.path.join("."))
        }
    }

    /// Pads so the next value of `size` bytes is aligned, in CDR.
    fn align(&mut self, size: usize) {
        if self.wire == Wire::Cdr {
            while !(self.out.len() - 4).is_multiple_of(size) {
                self.out.push(0);
            }
        }
    }

    fn count(&mut self, n: usize) -> Result<(), String> {
        let n = u32::try_from(n).map_err(|_| self.refuse("is too long"))?;
        self.align(4);
        self.out.extend_from_slice(&n.to_le_bytes());
        Ok(())
    }

    fn message(&mut self, index: usize, value: Option<&Json>) -> Result<(), String> {
        let ty = &self.definitions.types[index];
        let object = match value {
            None | Some(Json::Null) => None,
            Some(Json::Object(object)) => Some(object),
            Some(other) => {
                return Err(self.refuse(format!(
                    "should be an object with the fields of `{}`, not {other}",
                    ty.name
                )));
            }
        };
        // ROS 2 gives a message with no fields (std_srvs/Trigger's request, std_msgs/Empty)
        // one of its own, `uint8 structure_needs_at_least_one_member`, which a definition
        // leaves out but the bytes carry: without it, foxglove_bridge's Fast CDR refuses
        // the message. ROS 1 writes nothing for one.
        if ty.fields.is_empty() && self.wire == Wire::Cdr {
            self.out.push(0);
            return Ok(());
        }
        for field in &ty.fields {
            let given = object.and_then(|object| {
                object.get(&*field.name).or_else(|| match &*field.name {
                    // Messages read here show ROS 2's `nanosec` as `nsec`.
                    "nanosec" => object.get("nsec"),
                    "nsec" => object.get("nanosec"),
                    _ => None,
                })
            });
            self.path.push(field.name.to_string());
            self.field(field.ty, field.repeat, given)?;
            self.path.pop();
        }
        Ok(())
    }

    fn field(&mut self, ty: FieldType, repeat: Repeat, value: Option<&Json>) -> Result<(), String> {
        match repeat {
            Repeat::Once => self.one(ty, value),
            Repeat::Fixed(n) => {
                let items = self.items(value)?;
                if !items.is_empty() && items.len() != n {
                    return Err(self.refuse(format!("should hold {n} values, not {}", items.len())));
                }
                for i in 0..n {
                    self.path.push(i.to_string());
                    self.one(ty, items.get(i))?;
                    self.path.pop();
                }
                Ok(())
            }
            Repeat::Sequence => {
                let items = self.items(value)?;
                self.count(items.len())?;
                for (i, item) in items.iter().enumerate() {
                    self.path.push(i.to_string());
                    self.one(ty, Some(item))?;
                    self.path.pop();
                }
                Ok(())
            }
        }
    }

    fn items<'v>(&self, value: Option<&'v Json>) -> Result<&'v [Json], String> {
        match value {
            None | Some(Json::Null) => Ok(&[]),
            Some(Json::Array(items)) => Ok(items),
            Some(other) => Err(self.refuse(format!("should be a list, not {other}"))),
        }
    }

    fn one(&mut self, ty: FieldType, value: Option<&Json>) -> Result<(), String> {
        match ty {
            FieldType::Message(index) => self.message(index, value),
            FieldType::Primitive(primitive) => self.primitive(primitive, value),
        }
    }

    fn integer(&self, value: Option<&Json>, min: i128, max: i128) -> Result<i128, String> {
        let n: i128 = match value {
            None | Some(Json::Null) => 0,
            Some(Json::Bool(b)) => i128::from(*b),
            Some(Json::Number(number)) => {
                if let Some(n) = number.as_i64() {
                    i128::from(n)
                } else if let Some(n) = number.as_u64() {
                    i128::from(n)
                } else {
                    let f = number.as_f64().unwrap_or(f64::NAN);
                    if f.fract() != 0.0 || !f.is_finite() {
                        return Err(self.refuse(format!("should be a whole number, not {f}")));
                    }
                    f as i128
                }
            }
            Some(Json::String(text)) => text
                .trim()
                .parse::<i128>()
                .map_err(|_| self.refuse(format!("should be a whole number, not \"{text}\"")))?,
            Some(other) => {
                return Err(self.refuse(format!("should be a whole number, not {other}")));
            }
        };
        if n < min || n > max {
            return Err(self.refuse(format!(
                "is {n}, which does not fit between {min} and {max}"
            )));
        }
        Ok(n)
    }

    fn float(&self, value: Option<&Json>) -> Result<f64, String> {
        match value {
            None | Some(Json::Null) => Ok(0.0),
            Some(Json::Number(number)) => Ok(number.as_f64().unwrap_or(0.0)),
            Some(Json::String(text)) => match text.trim() {
                "NaN" | "nan" => Ok(f64::NAN),
                "inf" | "Infinity" => Ok(f64::INFINITY),
                "-inf" | "-Infinity" => Ok(f64::NEG_INFINITY),
                other => other
                    .parse()
                    .map_err(|_| self.refuse(format!("should be a number, not \"{text}\""))),
            },
            Some(other) => Err(self.refuse(format!("should be a number, not {other}"))),
        }
    }

    fn fixed(&mut self, bytes: &[u8]) {
        self.align(bytes.len());
        self.out.extend_from_slice(bytes);
    }

    fn primitive(&mut self, primitive: Primitive, value: Option<&Json>) -> Result<(), String> {
        match primitive {
            Primitive::Bool => {
                let b = match value {
                    None | Some(Json::Null) => false,
                    Some(Json::Bool(b)) => *b,
                    Some(Json::Number(n)) if n.as_f64() == Some(0.0) => false,
                    Some(Json::Number(n)) if n.as_f64() == Some(1.0) => true,
                    Some(other) => {
                        return Err(self.refuse(format!("should be true or false, not {other}")));
                    }
                };
                self.out.push(u8::from(b));
            }
            Primitive::Int8 => {
                let n = self.integer(value, i128::from(i8::MIN), i128::from(i8::MAX))?;
                self.out.push((n as i8) as u8);
            }
            Primitive::UInt8 => {
                let n = self.integer(value, 0, i128::from(u8::MAX))?;
                self.out.push(n as u8);
            }
            Primitive::Int16 => {
                let n = self.integer(value, i128::from(i16::MIN), i128::from(i16::MAX))?;
                self.fixed(&(n as i16).to_le_bytes());
            }
            Primitive::UInt16 => {
                let n = self.integer(value, 0, i128::from(u16::MAX))?;
                self.fixed(&(n as u16).to_le_bytes());
            }
            Primitive::Int32 => {
                let n = self.integer(value, i128::from(i32::MIN), i128::from(i32::MAX))?;
                self.fixed(&(n as i32).to_le_bytes());
            }
            Primitive::UInt32 => {
                let n = self.integer(value, 0, i128::from(u32::MAX))?;
                self.fixed(&(n as u32).to_le_bytes());
            }
            Primitive::Int64 => {
                let n = self.integer(value, i128::from(i64::MIN), i128::from(i64::MAX))?;
                self.fixed(&(n as i64).to_le_bytes());
            }
            Primitive::UInt64 => {
                let n = self.integer(value, 0, i128::from(u64::MAX))?;
                self.fixed(&(n as u64).to_le_bytes());
            }
            Primitive::Float32 => {
                let f = self.float(value)?;
                self.fixed(&(f as f32).to_le_bytes());
            }
            Primitive::Float64 => {
                let f = self.float(value)?;
                self.fixed(&f.to_le_bytes());
            }
            Primitive::String => {
                let text = match value {
                    None | Some(Json::Null) => "",
                    Some(Json::String(text)) => text.as_str(),
                    Some(other) => return Err(self.refuse(format!("should be text, not {other}"))),
                };
                match self.wire {
                    Wire::Ros1 => {
                        self.count(text.len())?;
                        self.out.extend_from_slice(text.as_bytes());
                    }
                    Wire::Cdr => {
                        self.count(text.len() + 1)?;
                        self.out.extend_from_slice(text.as_bytes());
                        self.out.push(0);
                    }
                }
            }
            Primitive::WString => {
                return Err(self.refuse("is wide text, which this app cannot write"));
            }
            Primitive::Time | Primitive::Duration => {
                let object = match value {
                    None | Some(Json::Null) => None,
                    Some(Json::Object(object)) => Some(object),
                    Some(other) => {
                        return Err(
                            self.refuse(format!("should be {{\"sec\", \"nsec\"}}, not {other}"))
                        );
                    }
                };
                let sec = object.and_then(|o| o.get("sec"));
                let nsec = object.and_then(|o| o.get("nsec").or_else(|| o.get("nanosec")));
                self.path.push("sec".into());
                let sec = if primitive == Primitive::Time && self.wire == Wire::Ros1 {
                    self.integer(sec, 0, i128::from(u32::MAX))? as u32 as i64
                } else {
                    i64::from(self.integer(sec, i128::from(i32::MIN), i128::from(i32::MAX))? as i32)
                };
                self.path.pop();
                self.path.push("nsec".into());
                let nsec = if primitive == Primitive::Duration && self.wire == Wire::Ros1 {
                    i64::from(
                        self.integer(nsec, i128::from(i32::MIN), i128::from(i32::MAX))? as i32,
                    )
                } else {
                    self.integer(nsec, 0, i128::from(u32::MAX))? as u32 as i64
                };
                self.path.pop();
                self.fixed(&(sec as u32).to_le_bytes());
                self.fixed(&(nsec as u32).to_le_bytes());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use disrupt_decode::Decoder;
    use serde_json::json;

    use super::*;

    const TWIST: &str = "\
geometry_msgs/Vector3 linear
geometry_msgs/Vector3 angular
================================================================================
MSG: geometry_msgs/Vector3
float64 x
float64 y
float64 z
";

    const MIXED: &str = "\
bool on
int8 small
uint16 count
string name
float32[3] three
int32[] many
builtin_interfaces/Time stamp
";

    fn definitions(name: &str, text: &str, ros1: bool) -> Definitions {
        Definitions::parse(name, text, ros1).expect("parses")
    }

    #[test]
    fn ros1_string_should_be_its_length_then_its_bytes() {
        let defs = definitions("std_msgs/String", "string data\n", true);

        let bytes = encode(&defs, Wire::Ros1, &json!({"data": "ping"})).expect("encodes");

        assert_eq!(bytes, [4, 0, 0, 0, b'p', b'i', b'n', b'g']);
    }

    #[test]
    fn cdr_string_should_follow_the_header_counting_its_nul() {
        let defs = definitions("std_msgs/msg/String", "string data\n", false);

        let bytes = encode(&defs, Wire::Cdr, &json!({"data": "hi"})).expect("encodes");

        assert_eq!(bytes, [0, 1, 0, 0, 3, 0, 0, 0, b'h', b'i', 0]);
    }

    #[test]
    fn encoded_message_should_decode_back_to_what_was_written_in_both_wires() {
        let message = json!({
            "on": true,
            "small": -3,
            "count": 513,
            "name": "arm",
            "three": [1.5, 2.5, 3.5],
            "many": [7, -8],
            "stamp": {"sec": 12, "nsec": 34},
        });
        for (wire, encoding, schema_encoding, ros1) in [
            (Wire::Cdr, "cdr", "ros2msg", false),
            (Wire::Ros1, "ros1", "ros1msg", true),
        ] {
            let text = if ros1 {
                MIXED.replace("builtin_interfaces/Time", "time")
            } else {
                MIXED.to_string()
            };
            let defs = definitions("pkg/Mixed", &text, ros1);
            let decoder = Decoder::new(encoding, "pkg/Mixed", schema_encoding, text.as_bytes())
                .expect("reads");

            let bytes = encode(&defs, wire, &message).expect("encodes");
            let back = decoder.decode(&bytes).expect("decodes").to_json();

            assert_eq!(back["on"], json!(true), "{wire:?}");
            assert_eq!(back["small"], json!(-3), "{wire:?}");
            assert_eq!(back["count"], json!(513), "{wire:?}");
            assert_eq!(back["name"], json!("arm"), "{wire:?}");
            assert_eq!(back["three"], json!([1.5, 2.5, 3.5]), "{wire:?}");
            assert_eq!(back["many"], json!([7, -8]), "{wire:?}");
            assert_eq!(back["stamp"], json!({"sec": 12, "nsec": 34}), "{wire:?}");
        }
    }

    #[test]
    fn cdr_doubles_should_be_aligned_to_eight_counted_after_the_header() {
        let defs = definitions("pkg/A", "uint8 a\nfloat64 b\n", false);

        let bytes = encode(&defs, Wire::Cdr, &json!({"a": 1, "b": 2.0})).expect("encodes");

        let mut expected = vec![0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];
        expected.extend_from_slice(&2f64.to_le_bytes());
        assert_eq!(bytes, expected);
    }

    #[test]
    fn missing_fields_should_be_written_as_zeros() {
        let defs = definitions("geometry_msgs/Twist", TWIST, true);

        let bytes = encode(&defs, Wire::Ros1, &json!({"linear": {"x": 0.5}})).expect("encodes");

        let mut expected = 0.5f64.to_le_bytes().to_vec();
        expected.extend_from_slice(&[0; 40]);
        assert_eq!(bytes, expected);
    }

    #[test]
    fn wrong_values_should_be_refused_naming_the_field() {
        let defs = definitions(
            "pkg/Mixed",
            &MIXED.replace("builtin_interfaces/Time", "time"),
            true,
        );
        let refused = |message: Json| encode(&defs, Wire::Ros1, &message).expect_err("refused");

        assert!(refused(json!({"count": 70000})).contains("`count` is 70000, which does not fit"));
        assert!(refused(json!({"name": 3})).contains("`name` should be text"));
        assert!(refused(json!({"three": [1, 2]})).contains("`three` should hold 3 values, not 2"));
        assert!(refused(json!({"many": [1, "x"]})).contains("`many.1` should be a whole number"));
        assert!(refused(json!({"small": 1.5})).contains("should be a whole number"));
        assert!(refused(json!("hello")).contains("the message should be an object"));
    }

    #[test]
    fn rooted_should_take_a_type_held_inside_another_with_what_it_holds() {
        let defs = definitions(
            "geometry_msgs/TwistStamped",
            &format!(
                "std_msgs/Header header\ngeometry_msgs/Twist twist\n{}\nMSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n{}\nMSG: geometry_msgs/Twist\n{TWIST}",
                "=".repeat(80),
                "=".repeat(80)
            ),
            true,
        );

        let twist = rooted(&defs, "geometry_msgs/msg/Twist").expect("found");

        assert_eq!(twist.types[0].name, "geometry_msgs/Twist");
        assert_eq!(twist.types.len(), 2);
        let bytes = encode(&twist, Wire::Ros1, &json!({"angular": {"z": 1.0}})).expect("encodes");
        assert_eq!(bytes.len(), 48);
        assert_eq!(&bytes[40..], &1f64.to_le_bytes());
        assert!(rooted(&defs, "pkg/Nothing").is_none());
    }
}
