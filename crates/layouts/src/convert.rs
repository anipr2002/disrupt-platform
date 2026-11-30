//! Panel settings carried between the layout's own JSON, which keeps the file's text, and
//! the `serde_json` values a dashboard keeps them as.
//!
//! A dashboard holds each panel's settings as `serde_json`, which reprints numbers and
//! merges keys written twice. Writing settings back into a layout must not reprint what
//! did not change, so [`merged`] keeps every part of the file's value that still means
//! the same, with its text, its key order and its spacing, and writes only what changed.

use crate::json::{Number, Object, Value};

/// `value` as `serde_json` holds it. A key written twice is read as its last, as
/// JavaScript reads it; a number too large for `serde_json` becomes null.
pub(crate) fn to_serde(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Number(n) => serde_json::from_str::<serde_json::Number>(n.as_str())
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::String(s) => serde_json::Value::String(s.clone()),
        Value::Array(items) => serde_json::Value::Array(items.iter().map(to_serde).collect()),
        Value::Object(object) => {
            let mut map = serde_json::Map::new();
            for (key, value) in object.iter() {
                map.insert(key.to_owned(), to_serde(value));
            }
            serde_json::Value::Object(map)
        }
    }
}

/// `value` written into a layout, where it stands in place of `before`: every part of
/// `before` that means what the same part of `value` means is kept as the file wrote it,
/// keys keep the file's order, and only what changed is new.
pub(crate) fn merged(value: &serde_json::Value, before: Option<&Value>) -> Value {
    if let Some(before) = before
        && same(&to_serde(before), value)
    {
        return before.clone();
    }
    match (value, before) {
        (serde_json::Value::Object(map), Some(Value::Object(old))) => {
            let mut object = Object::new();
            // The file's keys first, in its order, then the new ones in the dashboard's.
            for (key, old_value) in old.iter() {
                if object.contains_key(key) {
                    continue;
                }
                if let Some(new_value) = map.get(key) {
                    let last = old.get(key).unwrap_or(old_value);
                    object.insert(key, merged(new_value, Some(last)));
                }
            }
            for (key, new_value) in map {
                if !object.contains_key(key) {
                    object.insert(key.clone(), merged(new_value, None));
                }
            }
            Value::Object(object)
        }
        (serde_json::Value::Array(items), Some(Value::Array(old))) => Value::Array(
            items
                .iter()
                .enumerate()
                .map(|(n, item)| merged(item, old.get(n)))
                .collect(),
        ),
        _ => fresh(value),
    }
}

/// Whether `a` and `b` mean the same: numbers by their value, so that `1.0` in a file is
/// the `1` JavaScript writes back for it.
pub(crate) fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value as V;
    match (a, b) {
        (V::Number(x), V::Number(y)) => match (x.as_i64(), y.as_i64(), x.as_u64(), y.as_u64()) {
            (Some(x), Some(y), _, _) => x == y,
            (_, _, Some(x), Some(y)) => x == y,
            _ => x.as_f64() == y.as_f64(),
        },
        (V::Array(x), V::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (V::Object(x), V::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, value)| y.get(key).is_some_and(|other| same(value, other)))
        }
        _ => a == b,
    }
}

/// `value` as a layout writes a new value.
fn fresh(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            let number = if n.is_f64() {
                n.as_f64().and_then(Number::from_f64)
            } else {
                Number::parse(&n.to_string())
            };
            number.map_or(Value::Null, Value::Number)
        }
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(fresh).collect()),
        serde_json::Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| (key.clone(), fresh(value)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Document;

    fn json(text: &str) -> Value {
        Document::parse(text).expect("JSON").value().clone()
    }

    /// The value as written, without its layout's spaces.
    fn write(value: &Value) -> String {
        crate::json::write(value).split_whitespace().collect()
    }

    #[test]
    fn to_serde_should_read_numbers_as_written() {
        assert_eq!(
            to_serde(&json(r#"{"a": 1.0, "b": 1e2, "c": -3}"#)),
            serde_json::json!({"a": 1.0, "b": 100.0, "c": -3})
        );
    }

    #[test]
    fn to_serde_should_take_the_last_of_a_key_written_twice() {
        assert_eq!(
            to_serde(&json(r#"{"a": 1, "a": 2}"#)),
            serde_json::json!({"a": 2})
        );
    }

    #[test]
    fn merged_should_keep_a_value_that_means_the_same_as_written() {
        let before = json(r#"{"maxValue": 1.0, "path": "/a"}"#);

        let kept = merged(
            &serde_json::json!({"path": "/a", "maxValue": 1}),
            Some(&before),
        );

        assert_eq!(write(&kept), r#"{"maxValue":1.0,"path":"/a"}"#);
    }

    #[test]
    fn merged_should_rewrite_only_what_changed_in_the_files_order() {
        let before = json(r#"{"z": 1.50, "a": {"x": 2.0, "y": 3}}"#);

        let changed = merged(
            &serde_json::json!({"a": {"y": 4, "x": 2.0}, "z": 1.5, "new": true}),
            Some(&before),
        );

        assert_eq!(
            write(&changed),
            r#"{"z":1.50,"a":{"x":2.0,"y":4},"new":true}"#
        );
    }

    #[test]
    fn merged_should_drop_a_key_the_dashboard_took_out() {
        let before = json(r#"{"a": 1, "b": 2}"#);

        let changed = merged(&serde_json::json!({"b": 2}), Some(&before));

        assert_eq!(write(&changed), r#"{"b":2}"#);
    }

    #[test]
    fn merged_should_write_a_new_value_as_javascript_does() {
        // Keys in the order they sort, which is also the order written: serde_json keeps
        // insertion order when another crate of the workspace asks it to.
        let made = merged(&serde_json::json!({"big": 12345678901_u64, "n": 0.5}), None);

        assert_eq!(write(&made), r#"{"big":12345678901,"n":0.5}"#);
    }

    #[test]
    fn same_should_hold_for_numbers_of_one_value_written_two_ways() {
        assert!(same(
            &serde_json::json!({"a": [1.0]}),
            &serde_json::json!({"a": [1]})
        ));
        assert!(!same(&serde_json::json!(1.5), &serde_json::json!(1)));
        assert!(!same(
            &serde_json::json!({"a": 1}),
            &serde_json::json!({"a": 1, "b": 2})
        ));
    }

    #[test]
    fn merged_should_keep_items_of_an_array_that_did_not_change() {
        let before = json(r#"[{"v": 1.0}, {"v": 2.0}]"#);

        let changed = merged(&serde_json::json!([{"v": 1.0}, {"v": 3}]), Some(&before));

        assert_eq!(write(&changed), r#"[{"v":1.0},{"v":3}]"#);
    }
}
