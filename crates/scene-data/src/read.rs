//! Reading fields from a decoded message, as Foxglove's 3D panel reads them.
//!
//! A message decoded from any encoding has the same fields by name, but protobuf, JSON
//! and FlatBuffers may leave some out. What is left out is filled in as Foxglove's
//! `normalizeMessages` helpers fill it in: a missing number is 0, missing text empty, a
//! missing time 0, a missing pose at the origin and unturned (but a quaternion that is
//! there with a component left out has that component 0), a missing colour opaque
//! black, and a colour whose alpha is left out opaque. `null` counts as missing. A field
//! holding the wrong kind of value is an error, never guessed at.

use std::borrow::Cow;

use disrupt_clouds::{Pose, Time};
use disrupt_decode::Value;

use crate::SceneError;
use crate::drawing::Rgba;

/// The value, unless it is missing or `null`, which Foxglove treats alike.
pub(crate) fn present(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| !matches!(v, Value::Null))
}

/// The field, unless it is missing or `null`.
pub(crate) fn field<'a>(parent: &'a Value, name: &str) -> Option<&'a Value> {
    present(parent.get(name))
}

pub(crate) fn malformed(field: &str, reason: &str) -> SceneError {
    SceneError::Message {
        field: field.to_string(),
        reason: reason.to_string(),
    }
}

/// A number, or 0 when missing.
pub(crate) fn number(parent: &Value, name: &str) -> Result<f64, SceneError> {
    number_or(parent, name, 0.0)
}

/// A number, or `default` when missing.
pub(crate) fn number_or(parent: &Value, name: &str, default: f64) -> Result<f64, SceneError> {
    match field(parent, name) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .ok_or_else(|| malformed(name, "is not a number")),
    }
}

/// A whole number, or 0 when missing. A float with a fraction, or out of range, is an
/// error.
pub(crate) fn whole(parent: &Value, name: &str) -> Result<i64, SceneError> {
    match field(parent, name) {
        None => Ok(0),
        Some(Value::Int(i)) => Ok(*i),
        Some(Value::UInt(u)) => i64::try_from(*u).map_err(|_| malformed(name, "is too large")),
        Some(Value::Bool(b)) => Ok(i64::from(*b)),
        Some(Value::Float(f)) if f.fract() == 0.0 && (-TWO_TO_63..TWO_TO_63).contains(f) => {
            Ok(*f as i64)
        }
        Some(_) => Err(malformed(name, "is not a whole number")),
    }
}

/// 2⁶³: whole floats from −2⁶³ up to, not including, this are an `i64` exactly.
const TWO_TO_63: f64 = 9_223_372_036_854_775_808.0;

/// A count or size, which cannot be negative, or 0 when missing.
pub(crate) fn count(parent: &Value, name: &str) -> Result<u64, SceneError> {
    u64::try_from(whole(parent, name)?).map_err(|_| malformed(name, "is negative"))
}

/// True or false, or false when missing.
pub(crate) fn boolean(parent: &Value, name: &str) -> Result<bool, SceneError> {
    match field(parent, name) {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(Value::Int(i)) => Ok(*i != 0),
        Some(Value::UInt(u)) => Ok(*u != 0),
        Some(_) => Err(malformed(name, "is not true or false")),
    }
}

/// Text, or empty when missing.
pub(crate) fn text<'a>(parent: &'a Value, name: &str) -> Result<&'a str, SceneError> {
    match field(parent, name) {
        None => Ok(""),
        Some(Value::String(s)) => Ok(s),
        Some(_) => Err(malformed(name, "is not text")),
    }
}

/// An array's items, or none when missing. Bytes are not items: use [`bytes`].
pub(crate) fn items<'a>(parent: &'a Value, name: &str) -> Result<&'a [Value], SceneError> {
    match field(parent, name) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(Value::Bytes(bytes)) if bytes.is_empty() => Ok(&[]),
        Some(_) => Err(malformed(name, "is not an array")),
    }
}

/// Bytes, borrowed from the message where it holds them as bytes, or empty when missing.
/// An array of numbers from 0 to 255 is taken as bytes, as Foxglove takes it.
pub(crate) fn bytes<'a>(parent: &'a Value, name: &str) -> Result<Cow<'a, [u8]>, SceneError> {
    match field(parent, name) {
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
            .ok_or_else(|| malformed(name, "is an array holding something that is not a byte")),
        Some(Value::String(_)) => Err(malformed(
            name,
            "is text, not bytes: a JSON channel needs a schema that marks it base64",
        )),
        Some(_) => Err(malformed(name, "is not bytes")),
    }
}

/// Signed bytes, as `int8[]` holds them: an array of whole numbers from −128 to 127, or
/// bytes read as two's complement. Each as the byte it is stored as (−1 is 255).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "for grids and poses, which are not drawn yet")
)]
pub(crate) fn signed_bytes<'a>(parent: &'a Value, name: &str) -> Result<Cow<'a, [u8]>, SceneError> {
    match field(parent, name) {
        None => Ok(Cow::Borrowed(&[])),
        Some(Value::Bytes(bytes)) => Ok(Cow::Borrowed(bytes)),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Int(i) => i8::try_from(*i).ok().map(|v| v as u8),
                Value::UInt(u) => i8::try_from(*u).ok().map(|v| v as u8),
                _ => None,
            })
            .collect::<Option<Vec<u8>>>()
            .map(Cow::Owned)
            .ok_or_else(|| {
                malformed(
                    name,
                    "is an array holding something that is not a signed byte",
                )
            }),
        Some(_) => Err(malformed(name, "is not an array of signed bytes")),
    }
}

/// An array of numbers, each as `f32`, as `float32[]` holds them.
pub(crate) fn floats(parent: &Value, name: &str) -> Result<Vec<f32>, SceneError> {
    items(parent, name)?
        .iter()
        .map(|item| {
            item.as_f64()
                .map(|v| v as f32)
                .ok_or_else(|| malformed(name, "holds something that is not a number"))
        })
        .collect()
}

/// A time or duration, `{sec, nsec}`, or 0 when missing.
pub(crate) fn time(value: Option<&Value>, name: &str) -> Result<Time, SceneError> {
    let Some(value) = present(value) else {
        return Ok(Time::default());
    };
    if !matches!(value, Value::Message(_)) {
        return Err(malformed(name, "is not a time"));
    }
    Ok(Time {
        sec: whole(value, "sec")?,
        nsec: whole(value, "nsec")?,
    })
}

/// Nanoseconds in a time, saturating far outside the years anything is recorded in.
pub(crate) fn nanoseconds(time: Time) -> i64 {
    time.sec
        .saturating_mul(1_000_000_000)
        .saturating_add(time.nsec)
}

/// A ROS header's frame and stamp, or empty and 0 when missing.
pub(crate) fn header(message: &Value) -> Result<(&str, Time), SceneError> {
    match field(message, "header") {
        None => Ok(("", Time::default())),
        Some(header) => Ok((
            text(header, "frame_id")?,
            time(header.get("stamp"), "header.stamp")?,
        )),
    }
}

/// `x`, `y` and `z`, each 0 when missing; all 0 when the whole is missing.
pub(crate) fn vector3(value: Option<&Value>) -> Result<[f64; 3], SceneError> {
    let Some(value) = present(value) else {
        return Ok([0.0; 3]);
    };
    Ok([
        number(value, "x")?,
        number(value, "y")?,
        number(value, "z")?,
    ])
}

/// A pose: at the origin and unturned when missing; a quaternion that is there has any
/// component it leaves out 0, as Foxglove's `normalizeQuaternion` has it.
pub(crate) fn pose(value: Option<&Value>) -> Result<Pose, SceneError> {
    let mut pose = Pose::default();
    let Some(value) = present(value) else {
        return Ok(pose);
    };
    pose.position = vector3(value.get("position"))?;
    if let Some(orientation) = field(value, "orientation") {
        for (slot, axis) in pose.orientation.iter_mut().zip(["x", "y", "z", "w"]) {
            *slot = number(orientation, axis)?;
        }
    }
    Ok(pose)
}

/// A colour of four numbers from 0 to 1: opaque black when missing, opaque when its
/// alpha is left out, as Foxglove's `normalizeColorRGBA` has it.
pub(crate) fn colour(value: Option<&Value>) -> Result<Rgba, SceneError> {
    let Some(value) = present(value) else {
        return Ok(Rgba([0, 0, 0, 255]));
    };
    Ok(Rgba::from_unit(
        number(value, "r")?,
        number(value, "g")?,
        number(value, "b")?,
        number_or(value, "a", 1.0)?,
    ))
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

    #[test]
    fn number_should_be_zero_when_missing_or_null() {
        let m = message(vec![("n", Value::Null)]);

        assert_eq!(number(&m, "n"), Ok(0.0));
        assert_eq!(number(&m, "absent"), Ok(0.0));
    }

    #[test]
    fn number_should_refuse_text() {
        let m = message(vec![("n", Value::String("1".into()))]);

        assert!(number(&m, "n").is_err());
    }

    #[test]
    fn whole_should_refuse_a_fraction() {
        let m = message(vec![("n", Value::Float(1.5))]);

        assert!(whole(&m, "n").is_err());
    }

    #[test]
    fn whole_should_read_a_whole_float() {
        let m = message(vec![("n", Value::Float(-3.0))]);

        assert_eq!(whole(&m, "n"), Ok(-3));
    }

    #[test]
    fn count_should_refuse_a_negative_number() {
        let m = message(vec![("n", Value::Int(-1))]);

        assert!(count(&m, "n").is_err());
    }

    #[test]
    fn pose_should_be_at_the_origin_unturned_when_missing() {
        assert_eq!(pose(None), Ok(Pose::default()));
    }

    // Foxglove's `normalizeQuaternion`: `w: quat.w ?? 0` once the quaternion is there.
    #[test]
    fn pose_should_leave_a_missing_w_zero_when_the_quaternion_is_there() {
        let p = message(vec![(
            "orientation",
            message(vec![("z", Value::Float(1.0))]),
        )]);

        assert_eq!(pose(Some(&p)).unwrap().orientation, [0.0, 0.0, 1.0, 0.0]);
    }

    // Foxglove's `normalizeColorRGBA`: `{r: 0, g: 0, b: 0, a: 1}` when missing.
    #[test]
    fn colour_should_be_opaque_black_when_missing() {
        assert_eq!(colour(None), Ok(Rgba([0, 0, 0, 255])));
    }

    #[test]
    fn colour_should_be_opaque_when_its_alpha_is_left_out() {
        let c = message(vec![("r", Value::Float(1.0))]);

        assert_eq!(colour(Some(&c)), Ok(Rgba([255, 0, 0, 255])));
    }

    #[test]
    fn from_unit_should_clamp_and_round() {
        assert_eq!(
            Rgba::from_unit(-1.0, 0.5, 2.0, f64::NAN),
            Rgba([0, 128, 255, 0])
        );
    }

    #[test]
    fn signed_bytes_should_keep_minus_one_as_255() {
        let m = message(vec![(
            "data",
            Value::Array(vec![Value::Int(-1), Value::Int(100), Value::Int(-128)]),
        )]);

        assert_eq!(&*signed_bytes(&m, "data").unwrap(), &[255, 100, 128]);
    }

    #[test]
    fn signed_bytes_should_refuse_a_number_out_of_range() {
        let m = message(vec![("data", Value::Array(vec![Value::Int(128)]))]);

        assert!(signed_bytes(&m, "data").is_err());
    }

    #[test]
    fn bytes_should_refuse_text() {
        let m = message(vec![("data", Value::String("AAAA".into()))]);

        assert!(bytes(&m, "data").is_err());
    }

    #[test]
    fn time_should_read_sec_and_nsec() {
        let t = message(vec![("sec", Value::UInt(5)), ("nsec", Value::UInt(7))]);

        assert_eq!(time(Some(&t), "t"), Ok(Time { sec: 5, nsec: 7 }));
    }

    #[test]
    fn nanoseconds_should_saturate_instead_of_overflowing() {
        let t = Time {
            sec: i64::MAX,
            nsec: 1,
        };

        assert_eq!(nanoseconds(t), i64::MAX);
    }
}
