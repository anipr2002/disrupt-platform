//! Turning a sensor's readings into numbers that can be plotted.
//!
//! viam-server sends readings as a map of loosely typed values: numbers, but also
//! nested objects (a velocity as `{x, y, z}`), lists, true or false, and text. Every
//! number in there becomes its own signal, named by the path that leads to it.

use std::collections::HashMap;

use prost_types::value::Kind;

/// Every number in `readings` with the path that leads to it, in name order.
///
/// Nested objects and lists add a level to the name (`velocity/x`, `cells/0`). True
/// and false become 1 and 0, so a switch can be plotted. Text and empty values carry
/// no number and are left out.
pub(crate) fn flatten(readings: &HashMap<String, prost_types::Value>) -> Vec<(String, f64)> {
    let mut numbers = Vec::new();
    for (key, value) in readings {
        collect(key.clone(), value, &mut numbers);
    }
    numbers.sort_by(|a, b| a.0.cmp(&b.0));
    numbers
}

fn collect(path: String, value: &prost_types::Value, into: &mut Vec<(String, f64)>) {
    match &value.kind {
        Some(Kind::NumberValue(number)) => into.push((path, *number)),
        Some(Kind::BoolValue(on)) => into.push((path, if *on { 1.0 } else { 0.0 })),
        Some(Kind::StructValue(object)) => {
            for (key, inner) in &object.fields {
                collect(format!("{path}/{key}"), inner, into);
            }
        }
        Some(Kind::ListValue(list)) => {
            for (index, inner) in list.values.iter().enumerate() {
                collect(format!("{path}/{index}"), inner, into);
            }
        }
        Some(Kind::StringValue(_) | Kind::NullValue(_)) | None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(n: f64) -> prost_types::Value {
        prost_types::Value {
            kind: Some(Kind::NumberValue(n)),
        }
    }

    fn object(fields: &[(&str, prost_types::Value)]) -> prost_types::Value {
        prost_types::Value {
            kind: Some(Kind::StructValue(prost_types::Struct {
                fields: fields
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.clone()))
                    .collect(),
            })),
        }
    }

    fn readings(fields: &[(&str, prost_types::Value)]) -> HashMap<String, prost_types::Value> {
        fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn flat(fields: &[(&str, prost_types::Value)]) -> Vec<(String, f64)> {
        flatten(&readings(fields))
    }

    #[test]
    fn flatten_should_keep_a_number_under_its_own_name() {
        assert_eq!(
            flat(&[("temperature", number(21.5))]),
            [("temperature".to_owned(), 21.5)]
        );
    }

    #[test]
    fn flatten_should_name_a_nested_number_by_its_path() {
        let velocity = object(&[("x", number(1.0)), ("y", number(2.0))]);

        assert_eq!(
            flat(&[("velocity", velocity)]),
            [
                ("velocity/x".to_owned(), 1.0),
                ("velocity/y".to_owned(), 2.0)
            ]
        );
    }

    #[test]
    fn flatten_should_number_the_items_of_a_list() {
        let cells = prost_types::Value {
            kind: Some(Kind::ListValue(prost_types::ListValue {
                values: vec![number(3.7), number(3.6)],
            })),
        };

        assert_eq!(
            flat(&[("cells", cells)]),
            [("cells/0".to_owned(), 3.7), ("cells/1".to_owned(), 3.6)]
        );
    }

    #[test]
    fn flatten_should_turn_true_and_false_into_one_and_zero() {
        let on = prost_types::Value {
            kind: Some(Kind::BoolValue(true)),
        };
        let off = prost_types::Value {
            kind: Some(Kind::BoolValue(false)),
        };

        assert_eq!(
            flat(&[("on", on), ("off", off)]),
            [("off".to_owned(), 0.0), ("on".to_owned(), 1.0)]
        );
    }

    #[test]
    fn flatten_should_leave_out_text_and_empty_values() {
        let text = prost_types::Value {
            kind: Some(Kind::StringValue("ok".to_owned())),
        };
        let empty = prost_types::Value {
            kind: Some(Kind::NullValue(0)),
        };

        assert_eq!(flat(&[("state", text), ("nothing", empty)]), []);
    }

    #[test]
    fn flatten_should_put_names_in_order() {
        let names: Vec<String> =
            flat(&[("b", number(0.0)), ("a", number(0.0)), ("c", number(0.0))])
                .into_iter()
                .map(|(name, _)| name)
                .collect();

        assert_eq!(names, ["a", "b", "c"]);
    }
}
