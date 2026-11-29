//! Which Foxglove panels this app shows, as which of its own, and how their settings
//! carry across in both directions.
//!
//! | Foxglove type | Shown here as | What it takes from the settings |
//! |---|---|---|
//! | `3D`, `3D Panel` (before 2022) | Scene | nothing yet |
//! | `Plot` | Plot | the paths of its series that are not hidden, at most 8, as signals |
//! | `Image`, `ImageViewPanel` (before 2023) | Camera | the image topic, as the camera |
//! | `RosOut` (the Log panel) | Log | nothing yet |
//! | `RawMessages` | Raw Messages | `topicPath`, when it names a whole topic; a field or a filter of one is not shown yet |
//! | `disrupt.Control` | Control | `component` |
//! | `disrupt.Readings` | Readings | `signals` |
//! | `Tab` | tab stacks, or what its one tab holds | see `open` |
//! | anything else | not shown, kept | |
//!
//! `disrupt.Control` and `disrupt.Readings` are this app's own: a dashboard's controls
//! and readings have no Foxglove panel, so a dashboard saved as a Foxglove layout keeps
//! them under these types, which Foxglove shows as panels it does not know and keeps.

use disrupt_dashboards::{MOST_SIGNALS, Panel};

use crate::json::{Number, Object, Value};

const SCENE: &[&str] = &["3D", "3D Panel"];
const PLOT: &str = "Plot";
const IMAGE: &str = "Image";
const LEGACY_IMAGE: &str = "ImageViewPanel";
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
        /// Series of a plot, or signals of readings, it does not show.
        hidden: Vec<String>,
        past_limit: Vec<String>,
    },
    /// Of a kind shown here, but with nothing to show.
    Empty { missing: &'static str },
    /// Of a kind shown here, but set to show something this app cannot show yet.
    Unsupported { reason: &'static str },
    /// Of no kind shown here.
    NoKind,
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

/// What this app makes of a panel of `panel_type` with these settings.
pub(crate) fn read(panel_type: &str, config: Option<&Value>) -> Read {
    let none = Object::new();
    let settings = config.and_then(Value::as_object).unwrap_or(&none);
    let plain = |panel: Panel| Read::Shown {
        panel,
        unused: unused(settings, &[]),
        hidden: Vec::new(),
        past_limit: Vec::new(),
    };
    match panel_type {
        t if SCENE.contains(&t) => plain(Panel::Scene { id: String::new() }),
        LOG => plain(Panel::Log { id: String::new() }),
        RAW_MESSAGES => match text(settings.get("topicPath")) {
            None => Read::Empty { missing: "topic" },
            Some(path) => match whole_topic(path) {
                Some(topic) => Read::Shown {
                    panel: Panel::RawMessages {
                        id: String::new(),
                        topic: topic.to_owned(),
                    },
                    unused: unused(settings, &["topicPath"]),
                    hidden: Vec::new(),
                    past_limit: Vec::new(),
                },
                None => Read::Unsupported {
                    reason: "it shows part of a message, a field or a filter of one, and Raw \
                             Messages here shows whole messages only",
                },
            },
        },
        PLOT => plot(settings),
        IMAGE => {
            let mode = settings.get("imageMode").and_then(Value::as_object);
            let topic = mode.and_then(|m| m.get("imageTopic"));
            camera(topic, || {
                let mut names = unused(settings, &["imageMode"]);
                if let Some(mode) = mode {
                    names.extend(
                        unused(mode, &["imageTopic"])
                            .into_iter()
                            .map(|name| format!("imageMode.{name}")),
                    );
                }
                names
            })
        }
        LEGACY_IMAGE => camera(settings.get("cameraTopic"), || {
            unused(settings, &["cameraTopic"])
        }),
        CONTROL => match text(settings.get("component")) {
            Some(component) => Read::Shown {
                panel: Panel::Control {
                    id: String::new(),
                    component: component.to_owned(),
                },
                unused: unused(settings, &["component"]),
                hidden: Vec::new(),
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
                hidden: Vec::new(),
                past_limit,
            }
        }
        _ => Read::NoKind,
    }
}

/// The characters that end a topic in a message path, unless it is quoted: a field, an
/// index or a slice, a filter.
const PATH_SYNTAX: [char; 3] = ['.', '[', '{'];

/// The topic `path` names, when it names a whole message rather than part of one.
/// FoxQL quotes a topic whose name holds the characters of a path.
fn whole_topic(path: &str) -> Option<&str> {
    match path.strip_prefix('"') {
        Some(quoted) => quoted
            .strip_suffix('"')
            .filter(|topic| !topic.is_empty() && !topic.contains(['"', '\\'])),
        None => (!path.contains(PATH_SYNTAX) && !path.contains('"')).then_some(path),
    }
}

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

fn camera(topic: Option<&Value>, unused: impl FnOnce() -> Vec<String>) -> Read {
    match text(topic) {
        Some(topic) => Read::Shown {
            panel: Panel::Camera {
                id: String::new(),
                camera: topic.to_owned(),
            },
            unused: unused(),
            hidden: Vec::new(),
            past_limit: Vec::new(),
        },
        None => Read::Empty {
            missing: "image topic",
        },
    }
}

/// How a plot's series are shown here.
#[derive(Debug, Default, PartialEq)]
struct Series {
    /// The paths drawn, in order.
    signals: Vec<String>,
    /// Which entries of `paths` those are.
    drawn: Vec<usize>,
    /// Paths of series Foxglove hides.
    hidden: Vec<String>,
    /// Paths past the most a plot draws here.
    past_limit: Vec<String>,
}

/// The path of a series, and whether Foxglove draws it.
fn series_path(series: &Value) -> Option<(&str, bool)> {
    match series {
        Value::String(path) => Some((path, true)),
        Value::Object(series) => {
            let path = series.get("value").and_then(Value::as_str)?;
            let enabled = series.get("enabled").and_then(Value::as_bool) != Some(false);
            Some((path, enabled))
        }
        _ => None,
    }
}

fn series_of(settings: &Object) -> Series {
    let mut series = Series::default();
    let paths = settings.get("paths").and_then(Value::as_array);
    for (n, entry) in paths.unwrap_or_default().iter().enumerate() {
        // A series with no path draws nothing in Foxglove either.
        let Some((path, enabled)) = series_path(entry).filter(|(p, _)| !p.trim().is_empty()) else {
            continue;
        };
        if !enabled {
            series.hidden.push(path.to_owned());
        } else if series.signals.len() < MOST_SIGNALS {
            series.signals.push(path.to_owned());
            series.drawn.push(n);
        } else {
            series.past_limit.push(path.to_owned());
        }
    }
    series
}

fn plot(settings: &Object) -> Read {
    let series = series_of(settings);
    let mut names = unused(settings, &["paths"]);
    let paths = settings
        .get("paths")
        .and_then(Value::as_array)
        .unwrap_or_default();
    for n in &series.drawn {
        let Some(entry) = paths.get(*n).and_then(Value::as_object) else {
            continue;
        };
        for (key, value) in entry.iter() {
            // `id` names the series; it is not a setting. Plots here are against the time
            // a sample arrives, which is Foxglove's `receiveTime`.
            let quiet = matches!(key, "value" | "enabled" | "id")
                || value.is_blank()
                || (key == "timestampMethod" && value.as_str() == Some("receiveTime"));
            let name = format!("paths[].{key}");
            if !quiet && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Read::Shown {
        panel: Panel::Plot {
            id: String::new(),
            signals: series.signals,
        },
        unused: names,
        hidden: series.hidden,
        past_limit: series.past_limit,
    }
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
        Panel::Scene { .. } => SCENE[0],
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

/// Whether a Foxglove panel of `panel_type` shows what `panel` shows, so that its settings
/// can be changed to `panel`'s.
pub(crate) fn same_kind(panel_type: &str, panel: &Panel) -> bool {
    match panel {
        Panel::Scene { .. } => SCENE.contains(&panel_type),
        Panel::Plot { .. } => panel_type == PLOT,
        Panel::Camera { .. } => panel_type == IMAGE || panel_type == LEGACY_IMAGE,
        Panel::Log { .. } => panel_type == LOG,
        Panel::Control { .. } => panel_type == CONTROL,
        Panel::Readings { .. } => panel_type == READINGS,
        Panel::RawMessages { .. } => panel_type == RAW_MESSAGES,
        Panel::Generic { panel_type: t, .. } => panel_type == t,
        Panel::Tab { .. } => panel_type == TAB,
    }
}

/// The settings of a new Foxglove panel showing what `panel` shows. Foxglove fills in
/// the rest with its defaults.
pub(crate) fn new_config(panel: &Panel) -> Value {
    update_config(foxglove_type(panel), None, panel)
}

fn new_series(path: &str) -> Value {
    Value::Object(Object::from_iter([
        ("value".to_owned(), Value::string(path)),
        ("enabled".to_owned(), Value::Bool(true)),
        ("timestampMethod".to_owned(), Value::string("receiveTime")),
    ]))
}

/// `config`, the settings of a Foxglove panel of `panel_type`, changed to show what
/// `panel` shows; everything else in them kept where it was.
pub(crate) fn update_config(panel_type: &str, config: Option<&Value>, panel: &Panel) -> Value {
    let mut settings = config
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    match panel {
        Panel::Scene { .. } | Panel::Log { .. } | Panel::Tab { .. } => {}
        Panel::Generic { config: new, .. } => {
            return crate::convert::merged(new, config);
        }
        Panel::Plot { signals, .. } => {
            let old = settings
                .get("paths")
                .and_then(Value::as_array)
                .map(<[Value]>::to_vec)
                .unwrap_or_default();
            let drawn = series_of(&settings).drawn;
            let mut free: Vec<usize> = drawn.clone();
            let mut paths: Vec<Value> = signals
                .iter()
                .map(|signal| {
                    // A series still drawn keeps its colour, label and the rest.
                    let same = free.iter().position(|n| {
                        old.get(*n).and_then(series_path).map(|(p, _)| p) == Some(signal)
                    });
                    match same {
                        Some(at) => old[free.remove(at)].clone(),
                        None => new_series(signal),
                    }
                })
                .collect();
            // Series this app never drew are kept, after the ones it draws.
            paths.extend(
                old.iter()
                    .enumerate()
                    .filter(|(n, _)| !drawn.contains(n))
                    .map(|(_, series)| series.clone()),
            );
            settings.insert("paths", Value::Array(paths));
        }
        Panel::Camera { camera, .. } if panel_type == LEGACY_IMAGE => {
            settings.insert("cameraTopic", Value::string(camera));
        }
        Panel::Camera { camera, .. } => match settings.get_mut("imageMode") {
            Some(Value::Object(mode)) => mode.insert("imageTopic", Value::string(camera)),
            _ => settings.insert(
                "imageMode",
                Value::Object(Object::from_iter([(
                    "imageTopic".to_owned(),
                    Value::string(camera),
                )])),
            ),
        },
        Panel::Control { component, .. } => {
            settings.insert("component", Value::string(component));
        }
        Panel::RawMessages { topic, .. } => {
            // A path that already names this topic is kept as written, quoted or not.
            let same = text(settings.get("topicPath")).and_then(whole_topic) == Some(topic);
            if !same {
                settings.insert("topicPath", Value::string(topic_path(topic)));
            }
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
            hidden: Vec::new(),
            past_limit: Vec::new(),
        }
    }

    #[test]
    fn read_should_show_a_3d_panel_as_the_scene_with_its_settings_unused() {
        let config = json(r#"{"followTf": "base", "layers": {}, "scene": {"x": 1}}"#);

        assert_eq!(
            read("3D", Some(&config)),
            shown(Panel::Scene { id: String::new() }, &["followTf", "scene"])
        );
    }

    #[test]
    fn read_should_show_the_legacy_3d_panel_as_the_scene() {
        assert_eq!(
            read("3D Panel", None),
            shown(Panel::Scene { id: String::new() }, &[])
        );
    }

    #[test]
    fn read_should_show_the_log_panel_as_the_log() {
        let config = json(r#"{"searchTerms": [], "minLogLevel": 2}"#);

        assert_eq!(
            read("RosOut", Some(&config)),
            shown(Panel::Log { id: String::new() }, &["minLogLevel"])
        );
    }

    #[test]
    fn read_should_draw_a_plots_series_that_foxglove_draws() {
        let config = json(
            r#"{"paths": [{"value": "/a.x", "enabled": true, "timestampMethod": "receiveTime",
            "id": "u1"}, {"value": "/b.y", "enabled": false}, {"value": "", "enabled": true},
            "/c.z"], "showLegend": true}"#,
        );

        assert_eq!(
            read("Plot", Some(&config)),
            Read::Shown {
                panel: Panel::Plot {
                    id: String::new(),
                    signals: strings(&["/a.x", "/c.z"])
                },
                unused: strings(&["showLegend"]),
                hidden: strings(&["/b.y"]),
                past_limit: Vec::new(),
            }
        );
    }

    #[test]
    fn read_should_name_the_settings_of_drawn_series_that_are_not_used() {
        let config = json(
            r##"{"paths": [{"value": "/a.x", "color": "#fff", "timestampMethod": "headerStamp"},
            {"value": "/b.y", "color": "#000", "label": ""}]}"##,
        );

        let Read::Shown { unused, .. } = read("Plot", Some(&config)) else {
            panic!("shown");
        };
        assert_eq!(
            unused,
            strings(&["paths[].color", "paths[].timestampMethod"])
        );
    }

    #[test]
    fn read_should_leave_out_series_past_what_a_plot_draws() {
        let paths: Vec<String> = (0..=MOST_SIGNALS)
            .map(|n| format!(r#"{{"value": "/s.v{n}"}}"#))
            .collect();
        let config = json(&format!(r#"{{"paths": [{}]}}"#, paths.join(",")));

        let Read::Shown {
            panel: Panel::Plot { signals, .. },
            past_limit,
            ..
        } = read("Plot", Some(&config))
        else {
            panic!("a plot");
        };
        assert_eq!(
            (signals.len(), past_limit),
            (MOST_SIGNALS, strings(&["/s.v8"]))
        );
    }

    #[test]
    fn read_should_show_an_image_panel_as_its_topics_camera() {
        let config = json(
            r#"{"imageMode": {"imageTopic": "/cam/image", "calibrationTopic": "/cam/info"},
            "cameraState": {"distance": 1}}"#,
        );

        assert_eq!(
            read("Image", Some(&config)),
            shown(
                Panel::Camera {
                    id: String::new(),
                    camera: "/cam/image".to_owned()
                },
                &["cameraState", "imageMode.calibrationTopic"]
            )
        );
    }

    #[test]
    fn read_should_show_the_legacy_image_panel_as_its_topics_camera() {
        let config = json(r#"{"cameraTopic": "/cam", "zoom": 1}"#);

        assert_eq!(
            read("ImageViewPanel", Some(&config)),
            shown(
                Panel::Camera {
                    id: String::new(),
                    camera: "/cam".to_owned()
                },
                &["zoom"]
            )
        );
    }

    #[test]
    fn read_should_say_an_image_panel_with_no_topic_is_empty() {
        let blank = json(r#"{"imageMode": {"imageTopic": " "}}"#);

        assert_eq!(
            [read("Image", Some(&blank)), read("ImageViewPanel", None)],
            [
                Read::Empty {
                    missing: "image topic"
                },
                Read::Empty {
                    missing: "image topic"
                }
            ]
        );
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
    fn read_should_know_no_kind_for_other_panels() {
        assert_eq!(
            [
                read("Teleop", None),
                read("Joystick Panel.Joystick", None),
                read("Tab", None)
            ],
            [Read::NoKind, Read::NoKind, Read::NoKind]
        );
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
    fn update_config_should_keep_drawn_series_and_add_new_ones_before_those_never_drawn() {
        let config = json(
            r##"{"paths": [{"value": "/hidden", "enabled": false}, {"value": "/a.x", "color":
            "#fff"}, {"value": "/b.y"}], "showLegend": false}"##,
        );
        let panel = Panel::Plot {
            id: "p".to_owned(),
            signals: strings(&["/b.y", "/new"]),
        };

        let updated = update_config("Plot", Some(&config), &panel);

        assert_eq!(
            updated,
            json(
                r#"{"paths": [{"value": "/b.y"}, {"value": "/new", "enabled": true,
                "timestampMethod": "receiveTime"}, {"value": "/hidden", "enabled": false}],
                "showLegend": false}"#
            )
        );
    }

    #[test]
    fn update_config_should_set_the_topic_where_each_image_panel_keeps_it() {
        let image = json(r#"{"imageMode": {"calibrationTopic": "/i", "imageTopic": "/old"}}"#);
        let legacy = json(r#"{"cameraTopic": "/old", "zoom": 2}"#);
        let panel = Panel::Camera {
            id: "c".to_owned(),
            camera: "/new".to_owned(),
        };

        assert_eq!(
            [
                update_config("Image", Some(&image), &panel),
                update_config("ImageViewPanel", Some(&legacy), &panel),
                update_config("Image", Some(&json(r#"{"imageMode": 1}"#)), &panel),
            ],
            [
                json(r#"{"imageMode": {"calibrationTopic": "/i", "imageTopic": "/new"}}"#),
                json(r#"{"cameraTopic": "/new", "zoom": 2}"#),
                json(r#"{"imageMode": {"imageTopic": "/new"}}"#),
            ]
        );
    }

    #[test]
    fn update_config_should_set_a_controls_component_and_keep_readings_past_the_limit() {
        let signals: Vec<String> = (0..=MOST_SIGNALS).map(|n| format!("\"s{n}\"")).collect();
        let readings = json(&format!(r#"{{"signals": [{}]}}"#, signals.join(",")));

        assert_eq!(
            [
                update_config(
                    "disrupt.Control",
                    None,
                    &Panel::Control {
                        id: "k".to_owned(),
                        component: "base".to_owned()
                    }
                ),
                update_config(
                    "disrupt.Readings",
                    Some(&readings),
                    &Panel::Readings {
                        id: "r".to_owned(),
                        signals: strings(&["x"])
                    }
                ),
            ],
            [
                json(r#"{"component": "base"}"#),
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
                ("RosOut", json("{}")),
            ]
        );
    }

    #[test]
    fn same_kind_should_hold_only_for_types_that_show_the_same() {
        let types = [
            "3D",
            "3D Panel",
            "Plot",
            "Image",
            "ImageViewPanel",
            "RosOut",
            "disrupt.Control",
            "disrupt.Readings",
            "RawMessages",
            "Teleop",
        ];
        let panels = [
            Panel::Scene { id: "s".to_owned() },
            Panel::Plot {
                id: "p".to_owned(),
                signals: Vec::new(),
            },
            Panel::Camera {
                id: "c".to_owned(),
                camera: "/c".to_owned(),
            },
            Panel::Log { id: "l".to_owned() },
            Panel::Control {
                id: "k".to_owned(),
                component: "arm".to_owned(),
            },
            Panel::Readings {
                id: "r".to_owned(),
                signals: Vec::new(),
            },
            Panel::RawMessages {
                id: "m".to_owned(),
                topic: "/t".to_owned(),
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
                vec!["3D", "3D Panel"],
                vec!["Plot"],
                vec!["Image", "ImageViewPanel"],
                vec!["RosOut"],
                vec!["disrupt.Control"],
                vec!["disrupt.Readings"],
                vec!["RawMessages"],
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
        ];

        let ids: Vec<String> = panels
            .into_iter()
            .map(|p| with_id(p, "x".to_owned()).id().to_owned())
            .collect();
        assert_eq!(ids, ["x"; 7]);
    }

    fn raw_messages(topic: &str) -> Panel {
        Panel::RawMessages {
            id: String::new(),
            topic: topic.to_owned(),
        }
    }

    #[test]
    fn read_should_show_a_raw_messages_panel_of_a_whole_topic() {
        let config = json(
            r#"{"topicPath": "/gps/fix", "diffTopicPath": "", "diffEnabled": false,
                "expansion": {"fix": "e"}}"#,
        );

        assert_eq!(
            read("RawMessages", Some(&config)),
            shown(raw_messages("/gps/fix"), &["diffEnabled", "expansion"])
        );
    }

    #[test]
    fn read_should_take_a_quoted_topic_of_a_raw_messages_panel_without_its_quotes() {
        let config = json(r#"{"topicPath": "\"/aos aos.timing.Report\""}"#);

        assert_eq!(
            read("RawMessages", Some(&config)),
            shown(raw_messages("/aos aos.timing.Report"), &[])
        );
    }

    #[test]
    fn read_should_not_show_a_raw_messages_panel_of_part_of_a_message() {
        let paths = [
            r#"{"topicPath": "/hcm/dsd_current_action.data"}"#,
            r#"{"topicPath": "/send_errors.channels[:]{type==\"a\"}"}"#,
            r#"{"topicPath": "/joy[0]"}"#,
            r#"{"topicPath": "\"/a\".\"b\""}"#,
            r#"{"topicPath": "\"/aos aos.timing.Report\"{name==\"aos_send\"}"}"#,
        ];

        for path in paths {
            assert!(
                matches!(
                    read("RawMessages", Some(&json(path))),
                    Read::Unsupported { .. }
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn read_should_say_a_raw_messages_panel_with_no_topic_has_none() {
        assert_eq!(
            read("RawMessages", Some(&json(r#"{"topicPath": ""}"#))),
            Read::Empty { missing: "topic" }
        );
    }

    #[test]
    fn new_config_should_quote_a_raw_messages_topic_only_when_its_name_needs_it() {
        let configs = ["/gps/fix", "/aos aos.timing.Report", "/a.b"]
            .map(|topic| new_config(&raw_messages(topic)));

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
    fn update_config_should_keep_a_raw_messages_path_that_names_the_same_topic() {
        let quoted = json(r#"{"topicPath": "\"/x\"", "diffEnabled": true}"#);

        assert_eq!(
            [
                update_config("RawMessages", Some(&quoted), &raw_messages("/x")),
                update_config("RawMessages", Some(&quoted), &raw_messages("/y")),
            ],
            [
                json(r#"{"topicPath": "\"/x\"", "diffEnabled": true}"#),
                json(r#"{"topicPath": "/y", "diffEnabled": true}"#),
            ]
        );
    }
}
