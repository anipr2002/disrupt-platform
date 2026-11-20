//! Changing parts of a machine's configuration without touching the rest: a
//! component's frame, some of its attributes, a component added or taken out.
//!
//! The Scene's build mode writes frames and obstacles this way, and anything else that
//! changes one component (a camera's calibration, say) can do the same through
//! [`change_config`], or [`with_frame`] and [`with_attributes`] for one change. Every
//! field not named is kept as it was, in the order it was written, and the file is
//! laid out again with the indentation it had and the line break it ended with, so a
//! saved change shows in a diff as only what changed.
//!
//! [`crate::Connector::change_config`] reads the configuration, refuses when it is not
//! what the change was made against, makes the change and saves it through
//! [`crate::Connector::save_config`], which keeps the versions before and after.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::MachineError;
use crate::frames::WORLD;

/// One change to a machine's configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConfigChange {
    /// Sets the component's `frame` to `frame`, or takes it away with `None`.
    Frame {
        /// The component's name.
        component: String,
        /// The whole frame as the configuration writes it: `parent`, `translation`,
        /// `orientation`, `geometry`.
        frame: Option<Value>,
    },
    /// Sets each of `set`'s attributes on the component, leaving its others alone; an
    /// attribute set to null is taken away.
    Attributes {
        /// The component's name.
        component: String,
        /// Attributes by name.
        set: Map<String, Value>,
    },
    /// Adds a component, a whole entry of `components` with at least a `name`, after
    /// the others.
    Add {
        /// The entry.
        component: Value,
    },
    /// Takes the component out.
    Remove {
        /// The component's name.
        component: String,
    },
}

fn bad(reason: impl Into<String>) -> MachineError {
    MachineError::BadConfig {
        reason: reason.into(),
    }
}

/// `text` with every one of `changes` made, in order, or why one cannot be.
pub fn change_config(text: &str, changes: &[ConfigChange]) -> Result<String, MachineError> {
    let mut config: Value = serde_json::from_str(text)
        .map_err(|e| bad(format!("the configuration is not JSON: {e}")))?;
    if !config.is_object() {
        return Err(bad("a configuration is a JSON object, in { }"));
    }
    for change in changes {
        apply(&mut config, change)?;
    }
    check_frames(&config)?;
    write_like(&config, text)
}

/// `text` with `component`'s frame set to `frame`, or taken away with `None`.
pub fn with_frame(
    text: &str,
    component: &str,
    frame: Option<Value>,
) -> Result<String, MachineError> {
    change_config(
        text,
        &[ConfigChange::Frame {
            component: component.to_owned(),
            frame,
        }],
    )
}

/// `text` with each of `set`'s attributes set on `component`, null taking one away.
pub fn with_attributes(
    text: &str,
    component: &str,
    set: Map<String, Value>,
) -> Result<String, MachineError> {
    change_config(
        text,
        &[ConfigChange::Attributes {
            component: component.to_owned(),
            set,
        }],
    )
}

fn components(config: &mut Value) -> Result<&mut Vec<Value>, MachineError> {
    let object = config
        .as_object_mut()
        .ok_or_else(|| bad("a configuration is a JSON object, in { }"))?;
    object
        .entry("components")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| bad("components is not a list"))
}

fn name_of(entry: &Value) -> Option<&str> {
    entry.get("name").and_then(Value::as_str)
}

fn component<'a>(config: &'a mut Value, name: &str) -> Result<&'a mut Value, MachineError> {
    components(config)?
        .iter_mut()
        .find(|c| name_of(c) == Some(name))
        .ok_or_else(|| bad(format!("{name} is not in the configuration")))
}

fn apply(config: &mut Value, change: &ConfigChange) -> Result<(), MachineError> {
    match change {
        ConfigChange::Frame {
            component: name,
            frame,
        } => {
            let entry = component(config, name)?
                .as_object_mut()
                .ok_or_else(|| bad(format!("{name} is not a component")))?;
            match frame {
                Some(frame) => {
                    if !frame.is_object() {
                        return Err(bad(format!("{name}'s frame must be an object")));
                    }
                    // Put in place, so a frame already written stays where it was.
                    if let Some(slot) = entry.get_mut("frame") {
                        *slot = frame.clone();
                    } else {
                        entry.insert("frame".to_owned(), frame.clone());
                    }
                }
                None => {
                    entry.shift_remove("frame");
                }
            }
        }
        ConfigChange::Attributes {
            component: name,
            set,
        } => {
            let entry = component(config, name)?
                .as_object_mut()
                .ok_or_else(|| bad(format!("{name} is not a component")))?;
            let attributes = entry
                .entry("attributes")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or_else(|| bad(format!("{name}'s attributes are not an object")))?;
            for (key, value) in set {
                if value.is_null() {
                    attributes.shift_remove(key);
                } else if let Some(slot) = attributes.get_mut(key) {
                    *slot = value.clone();
                } else {
                    attributes.insert(key.clone(), value.clone());
                }
            }
        }
        ConfigChange::Add { component: entry } => {
            let name = name_of(entry)
                .filter(|n| !n.trim().is_empty())
                .ok_or_else(|| bad("a component needs a name"))?
                .to_owned();
            if name == WORLD {
                return Err(bad(format!("{WORLD} is the name of the world's frame")));
            }
            let services = config
                .get("services")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let list = components(config)?;
            if list
                .iter()
                .chain(services.iter())
                .any(|c| name_of(c) == Some(&name))
            {
                return Err(bad(format!(
                    "{name} is already a name in the configuration"
                )));
            }
            list.push(entry.clone());
        }
        ConfigChange::Remove { component: name } => {
            let list = components(config)?;
            let before = list.len();
            list.retain(|c| name_of(c) != Some(name.as_str()));
            if list.len() == before {
                return Err(bad(format!("{name} is not in the configuration")));
            }
        }
    }
    Ok(())
}

/// Refuses frames that hang from themselves, by way of others or not, which
/// viam-server could not place.
fn check_frames(config: &Value) -> Result<(), MachineError> {
    let parents: std::collections::HashMap<&str, &str> = config
        .get("components")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let parent = c.pointer("/frame/parent").and_then(Value::as_str)?;
            Some((name_of(c)?, parent))
        })
        .collect();
    for start in parents.keys() {
        let mut at = *start;
        for _ in 0..=parents.len() {
            match parents.get(at) {
                Some(parent) if parent == start => {
                    return Err(bad(format!("{start}'s frame would hang from itself")));
                }
                Some(parent) => at = parent,
                None => break,
            }
        }
    }
    Ok(())
}

/// `config` written out as `text` was: the same indentation, and a last line break if
/// it had one.
fn write_like(config: &Value, text: &str) -> Result<String, MachineError> {
    let indent = indentation(text);
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    config
        .serialize(&mut serializer)
        .map_err(|e| bad(e.to_string()))?;
    let mut written = String::from_utf8(out).map_err(|e| bad(e.to_string()))?;
    if text.ends_with('\n') {
        written.push('\n');
    }
    Ok(written)
}

/// The indentation of the first indented key in `text`, or two spaces.
fn indentation(text: &str) -> String {
    text.lines()
        .find_map(|line| {
            let rest = line.trim_start_matches([' ', '\t']);
            let indent = &line[..line.len() - rest.len()];
            (!indent.is_empty() && rest.starts_with('"')).then(|| indent.to_owned())
        })
        .unwrap_or_else(|| "  ".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CONFIG: &str = r#"{
  "network": {
    "bind_address": "localhost:8080"
  },
  "components": [
    {
      "name": "arm1",
      "model": "rdk:builtin:fake",
      "api": "rdk:component:arm",
      "attributes": {
        "arm-model": "ur5e",
        "speed": 20
      },
      "frame": {
        "parent": "world",
        "translation": {
          "x": 0,
          "y": 0,
          "z": 0
        },
        "orientation": {
          "type": "ov_degrees",
          "value": {
            "x": 0,
            "y": 0,
            "z": 1,
            "th": 0
          }
        }
      },
      "service_configs": []
    },
    {
      "name": "cam1",
      "api": "rdk:component:camera",
      "model": "rdk:builtin:fake"
    }
  ],
  "services": [
    {
      "name": "motion",
      "api": "rdk:service:motion",
      "model": "rdk:builtin:builtin"
    }
  ]
}
"#;

    fn frame_at(x: i64) -> Value {
        json!({
            "parent": "world",
            "translation": { "x": x, "y": 0, "z": 0 },
            "orientation": { "type": "ov_degrees", "value": { "x": 0, "y": 0, "z": 1, "th": 0 } }
        })
    }

    #[test]
    fn change_config_should_give_the_same_text_back_when_nothing_changes() {
        assert_eq!(change_config(CONFIG, &[]).expect("changes"), CONFIG);
    }

    #[test]
    fn with_frame_should_change_only_the_frame() {
        let changed = with_frame(CONFIG, "arm1", Some(frame_at(250))).expect("changes");

        let expected = CONFIG.replacen(
            "\"translation\": {\n          \"x\": 0,",
            "\"translation\": {\n          \"x\": 250,",
            1,
        );
        assert_eq!(changed, expected);
    }

    #[test]
    fn with_frame_should_keep_the_frame_where_it_was_among_the_fields() {
        let changed = with_frame(CONFIG, "arm1", Some(frame_at(1))).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        let keys: Vec<&String> = value["components"][0]
            .as_object()
            .expect("an object")
            .keys()
            .collect();
        assert_eq!(
            keys,
            [
                "name",
                "model",
                "api",
                "attributes",
                "frame",
                "service_configs"
            ]
        );
    }

    #[test]
    fn with_frame_should_add_a_frame_after_the_fields_a_component_has() {
        let changed = with_frame(CONFIG, "cam1", Some(frame_at(5))).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        let keys: Vec<&String> = value["components"][1]
            .as_object()
            .expect("an object")
            .keys()
            .collect();
        assert_eq!(keys, ["name", "api", "model", "frame"]);
        assert_eq!(value["components"][1]["frame"], frame_at(5));
    }

    #[test]
    fn with_frame_should_take_a_frame_away_given_none() {
        let changed = with_frame(CONFIG, "arm1", None).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        assert!(value["components"][0].get("frame").is_none());
        assert_eq!(value["components"][0]["service_configs"], json!([]));
    }

    #[test]
    fn with_frame_should_refuse_a_component_not_in_the_configuration() {
        let refused = with_frame(CONFIG, "nobody", Some(frame_at(0)));

        assert!(
            matches!(refused, Err(MachineError::BadConfig { ref reason }) if reason.contains("nobody"))
        );
    }

    #[test]
    fn with_frame_should_refuse_a_frame_that_would_hang_from_itself() {
        let changed = with_frame(
            CONFIG,
            "cam1",
            Some(json!({ "parent": "arm1", "translation": { "x": 0, "y": 0, "z": 0 } })),
        )
        .expect("changes");

        let refused = with_frame(
            &changed,
            "arm1",
            Some(json!({ "parent": "cam1", "translation": { "x": 0, "y": 0, "z": 0 } })),
        );

        assert!(
            matches!(refused, Err(MachineError::BadConfig { ref reason }) if reason.contains("hang from itself"))
        );
    }

    #[test]
    fn with_attributes_should_set_some_and_keep_the_others_in_order() {
        let mut set = Map::new();
        set.insert("speed".to_owned(), json!(45));
        set.insert("intrinsic_parameters".to_owned(), json!({ "fx": 800.5 }));

        let changed = with_attributes(CONFIG, "arm1", set).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        let attributes = value["components"][0]["attributes"]
            .as_object()
            .expect("an object");
        assert_eq!(
            attributes.keys().collect::<Vec<_>>(),
            ["arm-model", "speed", "intrinsic_parameters"]
        );
        assert_eq!(attributes["speed"], json!(45));
        assert_eq!(attributes["intrinsic_parameters"]["fx"], json!(800.5));
    }

    #[test]
    fn with_attributes_should_replace_an_object_attribute_whole() {
        // A calibration sets a camera's intrinsics as one object; a key the old one
        // had and the new one does not must not survive in it.
        let mut first = Map::new();
        first.insert(
            "intrinsic_parameters".to_owned(),
            json!({ "fx": 500, "fy": 500, "skew": 0.1 }),
        );
        let once = with_attributes(CONFIG, "cam1", first).expect("changes");
        let mut second = Map::new();
        second.insert(
            "intrinsic_parameters".to_owned(),
            json!({ "fx": 604.27, "fy": 602.13 }),
        );

        let twice = with_attributes(&once, "cam1", second).expect("changes");
        let value: Value = serde_json::from_str(&twice).expect("JSON");

        assert_eq!(
            value["components"][1]["attributes"]["intrinsic_parameters"],
            json!({ "fx": 604.27, "fy": 602.13 })
        );
        assert_eq!(
            value["components"][0],
            serde_json::from_str::<Value>(CONFIG).expect("JSON")["components"][0]
        );
    }

    #[test]
    fn with_attributes_should_take_away_an_attribute_set_to_null() {
        let mut set = Map::new();
        set.insert("speed".to_owned(), Value::Null);

        let changed = with_attributes(CONFIG, "arm1", set).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        assert!(value["components"][0]["attributes"].get("speed").is_none());
    }

    #[test]
    fn with_attributes_should_give_attributes_to_a_component_with_none() {
        let mut set = Map::new();
        set.insert("width_px".to_owned(), json!(640));

        let changed = with_attributes(CONFIG, "cam1", set).expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        assert_eq!(
            value["components"][1]["attributes"],
            json!({ "width_px": 640 })
        );
    }

    #[test]
    fn change_config_should_add_a_component_after_the_others() {
        let crate_ = json!({
            "name": "crate1",
            "api": "rdk:component:generic",
            "model": "rdk:builtin:obstacle",
            "attributes": { "geometries": [{ "type": "box", "x": 100, "y": 100, "z": 100 }] },
            "frame": frame_at(300)
        });

        let changed = change_config(
            CONFIG,
            &[ConfigChange::Add {
                component: crate_.clone(),
            }],
        )
        .expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        assert_eq!(value["components"][2], crate_);
        assert_eq!(value["components"].as_array().map(Vec::len), Some(3));
    }

    #[test]
    fn change_config_should_refuse_to_add_a_name_already_used() {
        for taken in ["cam1", "motion", "world"] {
            let refused = change_config(
                CONFIG,
                &[ConfigChange::Add {
                    component: json!({ "name": taken, "api": "rdk:component:generic" }),
                }],
            );

            assert!(refused.is_err(), "{taken} was added again");
        }
    }

    #[test]
    fn change_config_should_take_a_component_out() {
        let changed = change_config(
            CONFIG,
            &[ConfigChange::Remove {
                component: "cam1".to_owned(),
            }],
        )
        .expect("changes");
        let value: Value = serde_json::from_str(&changed).expect("JSON");

        assert_eq!(value["components"].as_array().map(Vec::len), Some(1));
        assert_eq!(value["components"][0]["name"], json!("arm1"));
    }

    #[test]
    fn change_config_should_refuse_to_take_out_what_is_not_there() {
        let refused = change_config(
            CONFIG,
            &[ConfigChange::Remove {
                component: "nobody".to_owned(),
            }],
        );

        assert!(refused.is_err());
    }

    #[test]
    fn change_config_should_make_every_change_or_none() {
        let refused = change_config(
            CONFIG,
            &[
                ConfigChange::Frame {
                    component: "arm1".to_owned(),
                    frame: Some(frame_at(9)),
                },
                ConfigChange::Remove {
                    component: "nobody".to_owned(),
                },
            ],
        );

        assert!(refused.is_err());
    }

    #[test]
    fn change_config_should_keep_four_spaces_and_no_last_line_break() {
        let text =
            "{\n    \"components\": [\n        {\n            \"name\": \"a\"\n        }\n    ]\n}";

        let changed = with_frame(text, "a", Some(json!({ "parent": "world" }))).expect("changes");

        assert_eq!(
            changed,
            "{\n    \"components\": [\n        {\n            \"name\": \"a\",\n            \"frame\": {\n                \"parent\": \"world\"\n            }\n        }\n    ]\n}"
        );
    }

    #[test]
    fn change_config_should_refuse_what_is_not_a_configuration() {
        assert!(change_config("[1, 2]", &[]).is_err());
        assert!(change_config("{ nope", &[]).is_err());
    }

    #[test]
    fn config_change_should_travel_as_its_kind() {
        let change: ConfigChange = serde_json::from_value(json!({
            "kind": "frame", "component": "arm1", "frame": { "parent": "world" }
        }))
        .expect("reads");

        assert_eq!(
            change,
            ConfigChange::Frame {
                component: "arm1".to_owned(),
                frame: Some(json!({ "parent": "world" })),
            }
        );
    }
}
