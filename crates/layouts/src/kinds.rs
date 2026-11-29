//! Which Foxglove panels this app opens as which of its own, and how their settings
//! carry across in both directions.
//!
//! | Foxglove type | Opened here as |
//! |---|---|
//! | `disrupt.Control` | Control, of its `component` |
//! | `disrupt.Readings` | Readings, of its `signals` (at most 8) |
//! | `Tab` | a Tab panel, its tabs holding what they hold (see `open`) |
//! | anything else | a generic panel of that type, with its settings whole |
//!
//! So every panel of a layout keeps its tile and its settings, whether or not the app
//! draws its type yet: which types it draws is the UI's registry's to say, not this
//! crate's. A generic panel's settings are written back with only what changed rewritten
//! ([`crate::convert::merged`]).
//!
//! The dashboard's own kinds, which no layout opens as, are written the other way only:
//! a Scene as `3D`, a plot as `Plot` of its signals' paths, a camera as `Image` of its
//! camera, the log as `RosOut`, Raw Messages as `RawMessages` of its topic.
//!
//! `disrupt.Control` and `disrupt.Readings` are this app's own: a machine dashboard's
//! controls and readings have no Foxglove panel, so a dashboard saved as a Foxglove layout
//! keeps them under these types, which Foxglove shows as panels it does not know and
//! keeps.

use disrupt_dashboards::{LARGEST_CONFIG, LONGEST_TYPE, MOST_SIGNALS, Panel};

use crate::convert;
use crate::json::{Number, Object, Value};

const SCENE: &str = "3D";
const PLOT: &str = "Plot";
const IMAGE: &str = "Image";
const LOG: &str = "RosOut";
const RAW_MESSAGES: &str = "RawMessages";
const CONTROL: &str = "disrupt.Control";
const READINGS: &str = "disrupt.Readings";
/// The type of Foxglove's panel of tabs.
pub(crate) const TAB: &str = "Tab";

/// What this app makes of one Foxglove panel.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Read {
    /// Shown as `panel`, whose id is left empty for the caller to give.
    Shown {
        panel: Panel,
        /// Settings it does not use.
        unused: Vec<String>,
        /// Signals of readings past the most it shows.
        past_limit: Vec<String>,
    },
    /// Of one of this app's own kinds, but with nothing to show.
    Empty { missing: &'static str },
    /// Not something a dashboard can hold, such as settings that are not an object.
    Broken { reason: String },
}

/// The name Foxglove shows for panels of `panel_type`.
pub fn panel_name(panel_type: &str) -> String {
    let name = match panel_type {
        "3D" => "3D",
        "3D Panel" => "3D (legacy)",
        "Plot" => "Plot",
        "Image" => "Image",
        "ImageViewPanel" => "Image (legacy)",
        "RosOut" => "Log",
        "RawMessages" => "Raw Messages",
        "StateTransitions" => "State Transitions",
        "DiagnosticSummary" => "Diagnostics – Summary",
        "DiagnosticStatusPanel" => "Diagnostics – Detail",
        "SourceInfo" => "Data Source Info",
        "map" => "Map",
        "CallService" => "Service Call",
        "TopicGraph" => "Topic Graph",
        "NodePlayground" => "User Scripts",
        "GlobalVariableSliderPanel" => "Variable Slider",
        "TwoDimensionalPlot" => "2D Plot",
        "PlaybackPerformance" => "Playback Performance",
        "TransformTree" => "Transform Tree",
        CONTROL => "Control",
        READINGS => "Readings",
        other => match other.rsplit_once('.') {
            // An extension's panels are typed `<extension>.<panel>`.
            Some((extension, panel)) => {
                return format!("{panel} (from the extension {extension})");
            }
            None => other,
        },
    };
    name.to_owned()
}

/// What this app makes of a panel of `panel_type` with these settings. Not for `Tab`,
/// which `open` reads itself.
pub(crate) fn read(panel_type: &str, config: Option<&Value>) -> Read {
    let none = Object::new();
    let settings = config.and_then(Value::as_object).unwrap_or(&none);
    match panel_type {
        CONTROL => match text(settings.get("component")) {
            Some(component) => Read::Shown {
                panel: Panel::Control {
                    id: String::new(),
                    component: component.to_owned(),
                },
                unused: unused(settings, &["component"]),
                past_limit: Vec::new(),
            },
            None => Read::Empty {
                missing: "component",
            },
        },
        READINGS => {
            let mut signals = Vec::new();
            let mut past_limit = Vec::new();
            let listed = settings.get("signals").and_then(Value::as_array);
            for signal in listed
                .unwrap_or_default()
                .iter()
                .filter_map(|v| text(Some(v)))
            {
                if signals.len() < MOST_SIGNALS {
                    signals.push(signal.to_owned());
                } else {
                    past_limit.push(signal.to_owned());
                }
            }
            Read::Shown {
                panel: Panel::Readings {
                    id: String::new(),
                    signals,
                },
                unused: unused(settings, &["signals"]),
                past_limit,
            }
        }
        _ => generic(panel_type, config),
    }
}

/// Any other panel: generic, with its settings whole, unless a dashboard cannot hold it.
fn generic(panel_type: &str, config: Option<&Value>) -> Read {
    let broken = |reason: String| Read::Broken { reason };
    if panel_type.trim().is_empty() {
        return broken("its id names no type".to_owned());
    }
    if panel_type.chars().count() > LONGEST_TYPE {
        return broken(format!(
            "its type is longer than the {LONGEST_TYPE} characters a dashboard keeps"
        ));
    }
    if panel_type.chars().any(char::is_control) {
        return broken("its type holds a control character".to_owned());
    }
    let config = match config {
        None | Some(Value::Null) => serde_json::Value::Object(serde_json::Map::new()),
        Some(value @ Value::Object(_)) => convert::to_serde(value),
        Some(_) => return broken("its settings are not a JSON object".to_owned()),
    };
    let size = serde_json::to_string(&config).map_or(usize::MAX, |text| text.len());
    if size > LARGEST_CONFIG {
        return broken(format!(
            "its settings take {} KiB, more than the {} KiB a dashboard keeps for a panel",
            size.div_ceil(1024),
            LARGEST_CONFIG / 1024
        ));
    }
    Read::Shown {
        panel: Panel::Generic {
            id: String::new(),
            panel_type: panel_type.to_owned(),
            config,
        },
        unused: Vec::new(),
        past_limit: Vec::new(),
    }
}

/// The characters that end a topic in a message path, unless it is quoted: a field, an
/// index or a slice, a filter.
const PATH_SYNTAX: [char; 3] = ['.', '[', '{'];

/// `topic` as FoxQL writes it, quoted when its name holds the characters of a path.
fn topic_path(topic: &str) -> String {
    if topic.contains(PATH_SYNTAX) || topic.contains(char::is_whitespace) {
        format!("\"{topic}\"")
    } else {
        topic.to_owned()
    }
}

/// A string that says something.
fn text(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
}

/// The settings in `settings` other than `used` that say something, in the file's order.
fn unused(settings: &Object, used: &[&str]) -> Vec<String> {
    settings
        .iter()
        .filter(|(key, value)| !used.contains(key) && !value.is_blank())
        .map(|(key, _)| key.to_owned())
        .collect()
}

/// `panel` with the id `id`.
pub(crate) fn with_id(panel: Panel, id: String) -> Panel {
    match panel {
        Panel::Scene { .. } => Panel::Scene { id },
        Panel::Plot { signals, .. } => Panel::Plot { id, signals },
        Panel::Camera { camera, .. } => Panel::Camera { id, camera },
        Panel::Control { component, .. } => Panel::Control { id, component },
        Panel::Log { .. } => Panel::Log { id },
        Panel::Readings { signals, .. } => Panel::Readings { id, signals },
        Panel::RawMessages { topic, .. } => Panel::RawMessages { id, topic },
        Panel::Generic {
            panel_type, config, ..
        } => Panel::Generic {
            id,
            panel_type,
            config,
        },
        Panel::Tab { tabs, active, .. } => Panel::Tab { id, tabs, active },
    }
}

/// The type a new panel showing what `panel` shows gets in Foxglove.
pub(crate) fn foxglove_type(panel: &Panel) -> &str {
    match panel {
        Panel::Scene { .. } => SCENE,
        Panel::Plot { .. } => PLOT,
        Panel::Camera { .. } => IMAGE,
        Panel::Log { .. } => LOG,
        Panel::Control { .. } => CONTROL,
        Panel::Readings { .. } => READINGS,
        Panel::RawMessages { .. } => RAW_MESSAGES,
        Panel::Generic { panel_type, .. } => panel_type,
        Panel::Tab { .. } => TAB,
    }
}

/// Whether a Foxglove panel of `panel_type` is what `panel` was opened from, so that its
/// settings can be changed to `panel`'s. The dashboard's own kinds that no layout opens
/// as are never: a layout's `Plot` opens as a generic Plot, so a dashboard's own plot is
/// a new panel of the layout.
pub(crate) fn same_kind(panel_type: &str, panel: &Panel) -> bool {
    match panel {
        Panel::Control { .. } => panel_type == CONTROL,
        Panel::Readings { .. } => panel_type == READINGS,
        Panel::Generic { panel_type: t, .. } => panel_type == t,
        Panel::Tab { .. } => panel_type == TAB,
        Panel::Scene { .. }
        | Panel::Plot { .. }
        | Panel::Camera { .. }
        | Panel::Log { .. }
        | Panel::RawMessages { .. } => false,
    }
}

/// The settings of a new Foxglove panel showing what `panel` shows. Foxglove fills in
/// the rest with its defaults. A Tab panel's are written by `save`, from its tabs.
pub(crate) fn new_config(panel: &Panel) -> Value {
    update_config(None, panel)
}

fn new_series(path: &str) -> Value {
    Value::Object(Object::from_iter([
        ("value".to_owned(), Value::string(path)),
        ("enabled".to_owned(), Value::Bool(true)),
        ("timestampMethod".to_owned(), Value::string("receiveTime")),
    ]))
}

/// `config`, the settings of the Foxglove panel `panel` was opened from, changed to
/// show what `panel` shows; everything else in them kept where it was.
pub(crate) fn update_config(config: Option<&Value>, panel: &Panel) -> Value {
    if let Panel::Generic { config: new, .. } = panel {
        return convert::merged(new, config);
    }
    let mut settings = config
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    match panel {
        Panel::Scene { .. } | Panel::Log { .. } | Panel::Tab { .. } | Panel::Generic { .. } => {}
        Panel::Plot { signals, .. } => {
            let paths = signals.iter().map(|signal| new_series(signal)).collect();
            settings.insert("paths", Value::Array(paths));
        }
        Panel::Camera { camera, .. } => settings.insert(
            "imageMode",
            Value::Object(Object::from_iter([(
                "imageTopic".to_owned(),
                Value::string(camera),
            )])),
        ),
        Panel::Control { component, .. } => {
            settings.insert("component", Value::string(component));
        }
        Panel::RawMessages { topic, .. } => {
            settings.insert("topicPath", Value::string(topic_path(topic)));
        }
        Panel::Readings { signals, .. } => {
            let kept = match read(READINGS, Some(&Value::Object(settings.clone()))) {
                Read::Shown { past_limit, .. } => past_limit,
                _ => Vec::new(),
            };
            let all = signals.iter().chain(&kept).map(Value::string).collect();
            settings.insert("signals", Value::Array(all));
        }
    }
    Value::Object(settings)
}

/// A count as Foxglove writes it.
pub(crate) fn count(n: usize) -> Value {
    Value::Number(Number::from_usize(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Document;

    fn json(text: &str) -> Value {
        Document::parse(text).expect("JSON").value().clone()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    fn shown(panel: Panel, unused: &[&str]) -> Read {
        Read::Shown {
            panel,
            unused: strings(unused),
            past_limit: Vec::new(),
        }
    }

    fn generic(panel_type: &str, config: serde_json::Value) -> Panel {
        Panel::Generic {
            id: String::new(),
            panel_type: panel_type.to_owned(),
            config,
        }
    }

    #[test]
    fn read_should_open_every_foxglove_panel_as_its_type_with_its_settings_whole() {
        let plot = json(
            r##"{"paths": [{"value": "/a.x", "enabled": false, "color": "#fff"}],
            "showLegend": true, "xAxisVal": "timestamp"}"##,
        );
        let image = json(r#"{"imageMode": {"imageTopic": "/cam", "calibrationTopic": "/info"}}"#);

        assert_eq!(
            [
                read("Plot", Some(&plot)),
                read("Image", Some(&image)),
                read("3D", None),
                read("Teleop", Some(&json(r#"{"topic": "/cmd_vel"}"#))),
            ],
            [
                shown(
                    generic(
                        "Plot",
                        serde_json::json!({"paths": [{"value": "/a.x", "enabled": false,
                        "color": "#fff"}], "showLegend": true, "xAxisVal": "timestamp"})
                    ),
                    &[]
                ),
                shown(
                    generic(
                        "Image",
                        serde_json::json!({"imageMode": {"imageTopic": "/cam",
                        "calibrationTopic": "/info"}})
                    ),
                    &[]
                ),
                shown(generic("3D", serde_json::json!({})), &[]),
                shown(
                    generic("Teleop", serde_json::json!({"topic": "/cmd_vel"})),
                    &[]
                ),
            ]
        );
    }

    #[test]
    fn read_should_open_an_extensions_panel_as_its_type() {
        assert_eq!(
            read("virtual-joystick.Virtual Joystick", None),
            shown(
                generic("virtual-joystick.Virtual Joystick", serde_json::json!({})),
                &[]
            )
        );
    }

    #[test]
    fn read_should_open_a_raw_messages_panel_of_part_of_a_message_too() {
        let config = json(r#"{"topicPath": "/send_errors.channels[:]{type==\"a\"}"}"#);

        assert_eq!(
            read("RawMessages", Some(&config)),
            shown(
                generic(
                    "RawMessages",
                    serde_json::json!({"topicPath": "/send_errors.channels[:]{type==\"a\"}"})
                ),
                &[]
            )
        );
    }

    #[test]
    fn read_should_refuse_a_panel_a_dashboard_cannot_hold() {
        let big = json(&format!(
            r#"{{"markdown": "{}"}}"#,
            "x".repeat(LARGEST_CONFIG)
        ));
        let cases = [
            read("Plot", Some(&json("[1, 2]"))),
            read("", None),
            read(&"T".repeat(LONGEST_TYPE + 1), None),
            read("Gauge\u{7}", None),
            read("Markdown", Some(&big)),
        ];

        let reasons: Vec<String> = cases
            .into_iter()
            .map(|case| match case {
                Read::Broken { reason } => reason,
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(reasons[0].contains("not a JSON object"), "{reasons:?}");
        assert!(reasons[1].contains("no type"), "{reasons:?}");
        assert!(reasons[2].contains("longer"), "{reasons:?}");
        assert!(reasons[3].contains("control"), "{reasons:?}");
        assert!(reasons[4].contains("KiB"), "{reasons:?}");
    }

    #[test]
    fn read_should_show_this_apps_own_controls_and_readings() {
        let control = json(r#"{"component": "arm1"}"#);
        let readings = json(r#"{"signals": ["arm1/joint0", 3, "arm1/joint1"]}"#);

        assert_eq!(
            [
                read("disrupt.Control", Some(&control)),
                read("disrupt.Readings", Some(&readings)),
                read("disrupt.Control", None),
            ],
            [
                shown(
                    Panel::Control {
                        id: String::new(),
                        component: "arm1".to_owned()
                    },
                    &[]
                ),
                shown(
                    Panel::Readings {
                        id: String::new(),
                        signals: strings(&["arm1/joint0", "arm1/joint1"])
                    },
                    &[]
                ),
                Read::Empty {
                    missing: "component"
                },
            ]
        );
    }

    #[test]
    fn read_should_keep_readings_past_the_limit_aside() {
        let signals: Vec<String> = (0..=MOST_SIGNALS).map(|n| format!("\"s{n}\"")).collect();
        let config = json(&format!(r#"{{"signals": [{}]}}"#, signals.join(",")));

        let Read::Shown { past_limit, .. } = read("disrupt.Readings", Some(&config)) else {
            panic!("shown");
        };
        assert_eq!(past_limit, strings(&["s8"]));
    }

    #[test]
    fn panel_name_should_give_foxgloves_names() {
        assert_eq!(
            [
                "RosOut",
                "DiagnosticStatusPanel",
                "map",
                "virtual-joystick.Virtual Joystick",
                "Teleop"
            ]
            .map(panel_name),
            [
                "Log",
                "Diagnostics – Detail",
                "Map",
                "Virtual Joystick (from the extension virtual-joystick)",
                "Teleop"
            ]
        );
    }

    #[test]
    fn update_config_should_rewrite_only_what_changed_in_a_generic_panels_settings() {
        let before = json(r#"{"maxValue": 1.0, "path": "/a"}"#);
        let panel = generic(
            "Gauge",
            serde_json::json!({"maxValue": 1, "path": "/b", "minValue": -1}),
        );

        let written = crate::json::write(&update_config(Some(&before), &panel));

        assert_eq!(
            written.split_whitespace().collect::<String>(),
            r#"{"maxValue":1.0,"path":"/b","minValue":-1}"#
        );
    }

    #[test]
    fn update_config_should_set_a_controls_component_and_keep_readings_past_the_limit() {
        let control = json(r#"{"component": "arm", "extra": 1}"#);
        let readings =
            json(r#"{"signals": ["a", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"]}"#);

        assert_eq!(
            [
                update_config(
                    Some(&control),
                    &Panel::Control {
                        id: "k".to_owned(),
                        component: "base".to_owned()
                    }
                ),
                update_config(
                    Some(&readings),
                    &Panel::Readings {
                        id: "r".to_owned(),
                        signals: strings(&["x"])
                    }
                ),
            ],
            [
                json(r#"{"component": "base", "extra": 1}"#),
                json(r#"{"signals": ["x", "s8"]}"#)
            ]
        );
    }

    #[test]
    fn new_config_should_give_the_least_foxglove_needs() {
        let panels = [
            Panel::Scene { id: "s".to_owned() },
            Panel::Plot {
                id: "p".to_owned(),
                signals: strings(&["/a"]),
            },
            Panel::Camera {
                id: "c".to_owned(),
                camera: "/cam".to_owned(),
            },
            Panel::Log { id: "l".to_owned() },
        ];

        assert_eq!(
            panels
                .iter()
                .map(|p| (foxglove_type(p), new_config(p)))
                .collect::<Vec<_>>(),
            [
                ("3D", json("{}")),
                (
                    "Plot",
                    json(
                        r#"{"paths": [{"value": "/a", "enabled": true, "timestampMethod": "receiveTime"}]}"#
                    )
                ),
                ("Image", json(r#"{"imageMode": {"imageTopic": "/cam"}}"#)),
                ("RosOut", json("{}")),
            ]
        );
    }

    #[test]
    fn new_config_should_quote_a_raw_messages_topic_only_when_its_name_needs_it() {
        let configs = ["/gps/fix", "/aos aos.timing.Report", "/a.b"].map(|topic| {
            new_config(&Panel::RawMessages {
                id: String::new(),
                topic: topic.to_owned(),
            })
        });

        assert_eq!(
            configs,
            [
                json(r#"{"topicPath": "/gps/fix"}"#),
                json(r#"{"topicPath": "\"/aos aos.timing.Report\""}"#),
                json(r#"{"topicPath": "\"/a.b\""}"#),
            ]
        );
    }

    #[test]
    fn same_kind_should_hold_only_for_what_a_layout_opens_as() {
        let types = [
            "3D",
            "Plot",
            "disrupt.Control",
            "disrupt.Readings",
            "Gauge",
            "Tab",
        ];
        let panels = [
            Panel::Scene { id: "s".to_owned() },
            Panel::Plot {
                id: "p".to_owned(),
                signals: Vec::new(),
            },
            Panel::Control {
                id: "k".to_owned(),
                component: "arm".to_owned(),
            },
            Panel::Readings {
                id: "r".to_owned(),
                signals: Vec::new(),
            },
            generic("Gauge", serde_json::json!({})),
            Panel::Tab {
                id: "t".to_owned(),
                tabs: Vec::new(),
                active: 0,
            },
        ];

        let matching: Vec<Vec<&str>> = panels
            .iter()
            .map(|panel| {
                types
                    .iter()
                    .copied()
                    .filter(|t| same_kind(t, panel))
                    .collect()
            })
            .collect();
        assert_eq!(
            matching,
            [
                vec![],
                vec![],
                vec!["disrupt.Control"],
                vec!["disrupt.Readings"],
                vec!["Gauge"],
                vec!["Tab"],
            ]
        );
    }

    #[test]
    fn with_id_should_give_every_kind_its_id() {
        let panels = [
            Panel::Scene { id: String::new() },
            Panel::Plot {
                id: String::new(),
                signals: Vec::new(),
            },
            Panel::Camera {
                id: String::new(),
                camera: "c".to_owned(),
            },
            Panel::Control {
                id: String::new(),
                component: "k".to_owned(),
            },
            Panel::Log { id: String::new() },
            Panel::Readings {
                id: String::new(),
                signals: Vec::new(),
            },
            Panel::RawMessages {
                id: String::new(),
                topic: "/t".to_owned(),
            },
            generic("Gauge", serde_json::json!({})),
            Panel::Tab {
                id: String::new(),
                tabs: Vec::new(),
                active: 0,
            },
        ];

        let ids: Vec<String> = panels
            .into_iter()
            .map(|p| with_id(p, "x".to_owned()).id().to_owned())
            .collect();
        assert_eq!(ids, ["x"; 9]);
    }
}
