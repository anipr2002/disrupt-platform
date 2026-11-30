//! A decoded message.

use std::sync::Arc;

use serde_json::{Map, Number, Value as Json};

/// One decoded value: a primitive, an array, or a message of named fields.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// True or false.
    Bool(bool),
    /// A signed whole number.
    Int(i64),
    /// An unsigned whole number.
    UInt(u64),
    /// A floating-point number.
    Float(f64),
    /// Text.
    String(String),
    /// An array of unsigned bytes, kept whole: pictures and clouds are made of these.
    Bytes(Vec<u8>),
    /// Any other array.
    Array(Vec<Value>),
    /// A message: its fields, in order, by name. A field the message did not carry is
    /// left out where Foxglove leaves it out, so a message need not have every field its
    /// type declares.
    Message(Vec<(Arc<str>, Value)>),
    /// Nothing, where Foxglove shows `null`: JSON's `null`, a protobuf message field the
    /// message did not carry, an optional FlatBuffers scalar it did not carry.
    Null,
}

/// What a number JSON cannot hold is called, as JavaScript writes it, and so as
/// Foxglove shows it: `NaN`, `Infinity` or `-Infinity`. Rust's own `inf` would be a
/// spelling the person sees nowhere else. `None` for a finite number.
pub fn non_finite_name(f: f64) -> Option<&'static str> {
    if f.is_nan() {
        Some("NaN")
    } else if f == f64::INFINITY {
        Some("Infinity")
    } else if f == f64::NEG_INFINITY {
        Some("-Infinity")
    } else {
        None
    }
}

/// A number as JSON: itself where JSON can hold it, otherwise its name as text
/// ([`non_finite_name`]).
pub fn float_json(f: f64) -> Json {
    match non_finite_name(f) {
        Some(name) => Json::String(name.into()),
        None => Number::from_f64(f).map_or(Json::Null, Json::Number),
    }
}

impl Value {
    /// ROS 1's time or duration, as `{sec, nsec}`.
    pub(crate) fn time(sec: i64, nsec: u32) -> Self {
        Value::Message(vec![
            (Arc::from("sec"), Value::Int(sec)),
            (Arc::from("nsec"), Value::UInt(u64::from(nsec))),
        ])
    }

    /// The field with this name, if this is a message that has one.
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Message(fields) => fields.iter().find(|(n, _)| &**n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Follows a path of field names and array indexes, as `["pose", "position", "x"]` or
    /// `["values", "0"]`.
    pub fn at(&self, path: &[&str]) -> Option<&Value> {
        path.iter().try_fold(self, |value, step| match value {
            Value::Array(items) => items.get(step.parse::<usize>().ok()?),
            _ => value.get(step),
        })
    }

    /// The value as a number, if it is one.
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Int(i) => Some(i as f64),
            Value::UInt(u) => Some(u as f64),
            Value::Float(f) => Some(f),
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            _ => None,
        }
    }

    /// The value as JSON, as Raw Messages shows it. Numbers JSON cannot hold (NaN and the
    /// infinities) become their names as text, so that they are seen rather than lost
    /// (see [`float_json`]).
    pub fn to_json(&self) -> Json {
        match self {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(i) => Json::from(*i),
            Value::UInt(u) => Json::from(*u),
            Value::Float(f) => float_json(*f),
            Value::String(s) => Json::String(s.clone()),
            Value::Bytes(bytes) => Json::Array(bytes.iter().map(|b| Json::from(*b)).collect()),
            Value::Array(items) => Json::Array(items.iter().map(Value::to_json).collect()),
            Value::Message(fields) => Json::Object(
                fields
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_json()))
                    .collect::<Map<_, _>>(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn to_json_should_name_numbers_json_cannot_hold_as_javascript_does() {
        let value = Value::Array(vec![
            Value::Float(f64::INFINITY),
            Value::Float(f64::NEG_INFINITY),
            Value::Float(f64::NAN),
            Value::Float(-0.5),
        ]);

        assert_eq!(
            value.to_json(),
            json!(["Infinity", "-Infinity", "NaN", -0.5])
        );
    }

    #[test]
    fn non_finite_name_should_be_none_for_a_finite_number() {
        assert_eq!(non_finite_name(f64::MAX), None);
        assert_eq!(non_finite_name(0.0), None);
    }
}
