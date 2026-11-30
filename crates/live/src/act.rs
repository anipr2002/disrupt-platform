//! What acting on a live source gives back: publishing, calling services, parameters and
//! stopping (see [`crate::Sources::publish`] and the rest).
//!
//! Parameters travel as JSON whatever the source: a whole number, a number with a
//! fraction, `true` or `false`, text, a list, or an object of named values; `null` for
//! one that is not set. Bytes are a list of numbers. A number written with a fraction
//! (`1.0`) is set as a floating-point parameter, one without (`1`) as an integer, which
//! ROS 2 tells apart.

use serde_json::{Map, Value as Json};

use disrupt_foxglove_ws::ParameterValue;

/// A topic this app publishes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    /// The topic.
    pub topic: String,
    /// The type of its messages, as advertised.
    pub schema: String,
    /// How its messages are sent: `json`, `ros1` or `cdr`.
    pub encoding: String,
}

/// A service's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Called {
    /// The answer, as JSON with the response's field names.
    pub response: Json,
}

/// A parameter, by name.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    /// Its name: `/node/name` or `node.name` as the source names it.
    pub name: String,
    /// Its value; `None` when it is not set, or, when setting, to unset it.
    pub value: Option<Json>,
}

/// What a stop did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stopped {
    /// Topics a zero velocity was published on before they were let go of.
    pub zeroed: Vec<String>,
    /// Topics this app stopped publishing on.
    pub unadvertised: Vec<String>,
    /// What could not be done, by topic, with why.
    pub failed: Vec<(String, String)>,
}

/// A Foxglove WebSocket parameter's value as JSON.
pub(crate) fn json_of(value: &ParameterValue) -> Json {
    match value {
        ParameterValue::Integer(n) => Json::from(*n),
        ParameterValue::Float(f) => disrupt_decode::float_json(*f),
        ParameterValue::Bool(b) => Json::Bool(*b),
        ParameterValue::String(text) => Json::String(text.clone()),
        ParameterValue::Bytes(bytes) => Json::Array(bytes.iter().map(|b| Json::from(*b)).collect()),
        ParameterValue::Array(items) => Json::Array(items.iter().map(json_of).collect()),
        ParameterValue::Dict(fields) => Json::Object(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), json_of(value)))
                .collect::<Map<_, _>>(),
        ),
    }
}

/// JSON as a Foxglove WebSocket parameter's value; `None` for `null`.
pub(crate) fn value_of(json: &Json) -> Result<Option<ParameterValue>, String> {
    Ok(Some(match json {
        Json::Null => return Ok(None),
        Json::Bool(b) => ParameterValue::Bool(*b),
        Json::Number(number) => match number.as_i64() {
            Some(n) if !number.is_f64() => ParameterValue::Integer(n),
            _ => ParameterValue::Float(number.as_f64().ok_or("a number too large to set")?),
        },
        Json::String(text) => ParameterValue::String(text.clone()),
        Json::Array(items) => ParameterValue::Array(
            items
                .iter()
                .map(|item| value_of(item)?.ok_or_else(|| "a list cannot hold null".to_string()))
                .collect::<Result<_, _>>()?,
        ),
        Json::Object(fields) => ParameterValue::Dict(
            fields
                .iter()
                .map(|(name, value)| {
                    Ok((
                        name.clone(),
                        value_of(value)?.ok_or_else(|| format!("`{name}` cannot be null"))?,
                    ))
                })
                .collect::<Result<_, String>>()?,
        ),
    }))
}

/// Whether a type is a velocity a stop should zero.
pub(crate) fn is_velocity(schema: &str) -> bool {
    matches!(
        crate::encode::normalised(schema).as_str(),
        "geometry_msgs/Twist" | "geometry_msgs/TwistStamped"
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parameter_values_should_travel_as_json_and_back() {
        for json in [
            json!(3),
            json!(2.5),
            json!(true),
            json!("hello"),
            json!([1, 2]),
            json!({"a": 1, "b": "x"}),
        ] {
            let value = value_of(&json).expect("reads").expect("set");
            assert_eq!(json_of(&value), json);
        }
        assert_eq!(value_of(&Json::Null), Ok(None));
    }

    #[test]
    fn number_with_a_fraction_should_be_set_as_a_float_and_one_without_as_an_integer() {
        assert_eq!(value_of(&json!(1.0)), Ok(Some(ParameterValue::Float(1.0))));
        assert_eq!(value_of(&json!(1)), Ok(Some(ParameterValue::Integer(1))));
    }

    #[test]
    fn parameter_json_cannot_hold_should_be_named_as_javascript_does() {
        let value = ParameterValue::Array(vec![
            ParameterValue::Float(f64::INFINITY),
            ParameterValue::Float(f64::NEG_INFINITY),
            ParameterValue::Float(f64::NAN),
        ]);

        assert_eq!(json_of(&value), json!(["Infinity", "-Infinity", "NaN"]));
    }

    #[test]
    fn velocity_types_should_be_known_in_either_ros() {
        assert!(is_velocity("geometry_msgs/msg/Twist"));
        assert!(is_velocity("geometry_msgs/TwistStamped"));
        assert!(!is_velocity("std_msgs/String"));
    }
}
