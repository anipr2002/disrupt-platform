//! A decoded message cut down to what Raw Messages can show, so that a 6 MB picture or a
//! 100,000-point cloud never crosses to the UI whole (rule 1 of `docs/plan.md`).
//!
//! Every field of a message is kept; what is cut is the length of arrays, byte arrays and
//! text. An array shows its length and its first few elements, and as many more as the
//! person opened it to ([`Opened`]), up to [`MOST_OPENED`]. However the message is made,
//! no summary holds more than [`MOST_NODES`] values: past that, arrays show their length
//! alone.
//!
//! The tree is JSON of a shape of its own, which keeps what JSON would lose:
//!
//! | Value | JSON |
//! |---|---|
//! | A message | `{"t":"message","fields":[["name",node],…]}`, in the schema's order |
//! | A whole number | `{"t":"int","v":"-3"}`: as text, since 64-bit numbers do not fit in a JavaScript number |
//! | A floating-point number | `{"t":"float","v":1.5}`; `"NaN"`, `"inf"` or `"-inf"` as text |
//! | A boolean | `{"t":"bool","v":true}` |
//! | Text | `{"t":"string","v":"…"}`, with `"len"` its length in characters when cut |
//! | Nothing | `{"t":"null"}` |
//! | An array | `{"t":"array","len":100000,"items":[node,…]}`, its first elements |
//! | Bytes | `{"t":"bytes","len":6220800,"items":[0,255,…]}`, its first bytes |

use disrupt_decode::Value;
use serde_json::{Value as Json, json};

/// Elements of an array shown before anyone opens it.
pub const FIRST_ITEMS: usize = 10;
/// Bytes of a byte array shown before anyone opens it.
pub const FIRST_BYTES: usize = 32;
/// The most elements an array may be opened to.
pub const MOST_OPENED: usize = 1000;
/// The most characters of text shown.
pub const MOST_TEXT: usize = 1000;
/// The most values one summary holds.
pub const MOST_NODES: usize = 20_000;

/// An array the person opened further: where it is in the message, by field names and
/// indexes (`["points", "3", "values"]`), and how many of its elements to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// Field names and array indexes from the message down to the array.
    pub path: Vec<String>,
    /// How many elements to show, at most [`MOST_OPENED`].
    pub count: usize,
}

/// `value` cut down for Raw Messages, with the arrays in `opened` shown further.
pub fn summarise(value: &Value, opened: &[Opened]) -> Json {
    let mut walk = Walk {
        opened,
        nodes: 0,
        path: Vec::new(),
    };
    walk.node(value)
}

struct Walk<'a> {
    opened: &'a [Opened],
    nodes: usize,
    path: Vec<String>,
}

impl Walk<'_> {
    /// How many elements of the array here to show, of `len`.
    fn shown(&self, len: usize, first: usize) -> usize {
        let asked = self
            .opened
            .iter()
            .find(|opened| opened.path == self.path)
            .map_or(first, |opened| opened.count.min(MOST_OPENED));
        let left = MOST_NODES.saturating_sub(self.nodes);
        asked.min(len).min(left)
    }

    fn node(&mut self, value: &Value) -> Json {
        self.nodes += 1;
        match value {
            Value::Null => json!({"t": "null"}),
            Value::Bool(b) => json!({"t": "bool", "v": b}),
            Value::Int(i) => json!({"t": "int", "v": i.to_string()}),
            Value::UInt(u) => json!({"t": "int", "v": u.to_string()}),
            Value::Float(f) => {
                if f.is_finite() {
                    json!({"t": "float", "v": f})
                } else if f.is_nan() {
                    json!({"t": "float", "v": "NaN"})
                } else if *f > 0.0 {
                    json!({"t": "float", "v": "inf"})
                } else {
                    json!({"t": "float", "v": "-inf"})
                }
            }
            Value::String(text) => {
                let len = text.chars().count();
                if len > MOST_TEXT {
                    let cut: String = text.chars().take(MOST_TEXT).collect();
                    json!({"t": "string", "v": cut, "len": len})
                } else {
                    json!({"t": "string", "v": text})
                }
            }
            Value::Bytes(bytes) => {
                let shown = self.shown(bytes.len(), FIRST_BYTES);
                self.nodes += shown;
                json!({"t": "bytes", "len": bytes.len(), "items": &bytes[..shown]})
            }
            Value::Array(items) => {
                let shown = self.shown(items.len(), FIRST_ITEMS);
                let mut out = Vec::with_capacity(shown);
                for (index, item) in items.iter().take(shown).enumerate() {
                    // Elements already promised may hold more than the budget left.
                    if self.nodes >= MOST_NODES {
                        break;
                    }
                    self.path.push(index.to_string());
                    out.push(self.node(item));
                    self.path.pop();
                }
                json!({"t": "array", "len": items.len(), "items": out})
            }
            Value::Message(fields) => {
                let mut out = Vec::with_capacity(fields.len());
                for (name, field) in fields {
                    self.path.push(name.to_string());
                    out.push(json!([&**name, self.node(field)]));
                    self.path.pop();
                }
                json!({"t": "message", "fields": out})
            }
        }
    }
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
    fn summarise_should_keep_fields_in_order_with_whole_numbers_as_text() {
        let pose = message(vec![
            ("seq", Value::UInt(u64::MAX)),
            ("x", Value::Float(1.5)),
            ("ok", Value::Bool(true)),
            ("frame", Value::String("map".into())),
            ("nothing", Value::Null),
            ("delta", Value::Int(-3)),
        ]);

        assert_eq!(
            summarise(&pose, &[]),
            json!({"t": "message", "fields": [
                ["seq", {"t": "int", "v": "18446744073709551615"}],
                ["x", {"t": "float", "v": 1.5}],
                ["ok", {"t": "bool", "v": true}],
                ["frame", {"t": "string", "v": "map"}],
                ["nothing", {"t": "null"}],
                ["delta", {"t": "int", "v": "-3"}],
            ]})
        );
    }

    #[test]
    fn summarise_should_name_numbers_json_cannot_hold() {
        let odd = Value::Array(vec![
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
            Value::Float(f64::NEG_INFINITY),
        ]);

        assert_eq!(
            summarise(&odd, &[])["items"],
            json!([
                {"t": "float", "v": "NaN"},
                {"t": "float", "v": "inf"},
                {"t": "float", "v": "-inf"}
            ])
        );
    }

    #[test]
    fn summarise_should_show_a_picture_as_its_length_and_first_bytes() {
        let picture = message(vec![("data", Value::Bytes(vec![7; 6_220_800]))]);

        let summary = summarise(&picture, &[]);

        let data = &summary["fields"][0][1];
        assert_eq!(data["len"], 6_220_800);
        assert_eq!(data["items"].as_array().map(Vec::len), Some(FIRST_BYTES));
    }

    #[test]
    fn summarise_should_show_a_long_array_as_its_length_and_first_elements() {
        let cloud = Value::Array((0..100_000).map(Value::Int).collect());

        let summary = summarise(&cloud, &[]);

        assert_eq!(summary["len"], 100_000);
        assert_eq!(summary["items"].as_array().map(Vec::len), Some(FIRST_ITEMS));
    }

    #[test]
    fn summarise_should_show_an_opened_array_further_up_to_the_most() {
        let cloud = message(vec![(
            "points",
            Value::Array((0..100_000).map(Value::Int).collect()),
        )]);
        let opened = |count| {
            vec![Opened {
                path: vec!["points".into()],
                count,
            }]
        };

        let some = summarise(&cloud, &opened(200));
        let most = summarise(&cloud, &opened(1_000_000));

        let shown = |summary: &Json| summary["fields"][0][1]["items"].as_array().map(Vec::len);
        assert_eq!(shown(&some), Some(200));
        assert_eq!(shown(&most), Some(MOST_OPENED));
    }

    #[test]
    fn summarise_should_open_an_array_inside_an_array_by_its_index() {
        let rows = Value::Array(vec![
            Value::Array((0..50).map(Value::Int).collect()),
            Value::Array((0..50).map(Value::Int).collect()),
        ]);

        let summary = summarise(
            &rows,
            &[Opened {
                path: vec!["1".into()],
                count: 30,
            }],
        );

        let shown = |at: usize| summary["items"][at]["items"].as_array().map(Vec::len);
        assert_eq!((shown(0), shown(1)), (Some(FIRST_ITEMS), Some(30)));
    }

    #[test]
    fn summarise_should_cut_long_text_and_say_how_long_it_was() {
        let text = Value::String("é".repeat(MOST_TEXT + 5));

        let summary = summarise(&text, &[]);

        assert_eq!(summary["len"], MOST_TEXT + 5);
        assert_eq!(
            summary["v"].as_str().map(|v| v.chars().count()),
            Some(MOST_TEXT)
        );
    }

    #[test]
    fn summarise_should_hold_no_more_than_the_most_nodes() {
        // Arrays of arrays, each opened to the most: past the budget, lengths alone.
        let grid = Value::Array(
            (0..1000)
                .map(|_| Value::Array((0..1000).map(Value::Int).collect()))
                .collect(),
        );
        let opened: Vec<Opened> = std::iter::once(Opened {
            path: vec![],
            count: MOST_OPENED,
        })
        .chain((0..1000).map(|row| Opened {
            path: vec![row.to_string()],
            count: MOST_OPENED,
        }))
        .collect();

        let summary = summarise(&grid, &opened);

        fn count(node: &Json) -> usize {
            1 + node["items"]
                .as_array()
                .map_or(0, |items| items.iter().map(count).sum())
                + node["fields"]
                    .as_array()
                    .map_or(0, |fields| fields.iter().map(|f| count(&f[1])).sum())
        }
        assert!(count(&summary) <= MOST_NODES + 1, "{}", count(&summary));
        assert_eq!(summary["len"], 1000);
    }
}
