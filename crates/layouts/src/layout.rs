//! A Foxglove layout file, read whole and written back.
//!
//! The file is one JSON object. What Foxglove writes in it, as found in real files:
//!
//! - `configById`: each panel's settings, keyed by the panel's id, which is its type, `!`
//!   and a few random characters (`"Plot!3fg2a"`, `"3D Panel!1x"`,
//!   `"Joystick Panel.Joystick!1w5"` for a panel from an extension).
//! - `layout`: the tiling, as react-mosaic keeps it: a panel id, or a split of the room
//!   in two, `{"first", "second", "direction", "splitPercentage"}`, `direction` being
//!   `"row"` (side by side) or `"column"` (one above the other) and `splitPercentage` the
//!   first side's share, 50 when left out. Absent or null for an empty layout.
//! - Panels of type `Tab` hold their own tilings: `{"activeTabIdx", "tabs": [{"title",
//!   "layout"}]}`. The panels inside are in `configById` beside the rest.
//! - `globalVariables` (now shown as "variables"), `userNodes` (user scripts, by id:
//!   `{"name", "sourceCode"}`) and `playbackConfig` (`{"speed"}`, and `"messageOrder"` in
//!   older files).
//! - Older files: `linkedGlobalVariables`; some: `version`.
//!
//! [`Layout`] keeps the whole object, so nothing it does not understand is lost, and the
//! text it was read from, so that [`Layout::write`] gives that text back byte for byte
//! when nothing changed and rewrites only what did otherwise.

use disrupt_dashboards::{DashboardError, Direction};

use crate::json::{self, Document, JsonError, Object, Value};

/// Why a layout could not be read, or turned into a dashboard.
#[derive(Debug, PartialEq, thiserror::Error)]
pub enum LayoutError {
    /// The text is not JSON.
    #[error("the file is not JSON: {0}")]
    Json(#[from] JsonError),
    /// The text is JSON but not a layout.
    #[error("the file is not a Foxglove layout: {reason}")]
    NotALayout {
        /// What is missing or wrong.
        reason: String,
    },
    /// A tiling is not one Foxglove writes.
    #[error("the arrangement of panels at {at} is not one Foxglove writes: {reason}")]
    Arrangement {
        /// Where in the file, such as `layout.first.second`.
        at: String,
        /// What is wrong there.
        reason: String,
    },
    /// What was made is not a dashboard this app can show; or the dashboard given was not.
    #[error(transparent)]
    Dashboard(#[from] DashboardError),
}

/// A Foxglove layout.
#[derive(Debug, Clone)]
pub struct Layout {
    /// The text it was read from, to copy back what does not change.
    source: Option<Document>,
    /// The whole file as it now stands.
    root: Object,
    /// `layout`, read.
    tiling: Option<Mosaic>,
}

impl PartialEq for Layout {
    /// Two layouts are equal when their files hold the same, however they were written.
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
    }
}

impl Layout {
    /// Reads a layout from the text of its file.
    pub fn read(text: &str) -> Result<Self, LayoutError> {
        let source = Document::parse(text)?;
        let Value::Object(root) = source.value().clone() else {
            return Err(not_a_layout("its top level is not an object"));
        };
        Self::from_root(Some(source), root)
    }

    /// A layout with nothing in it, laid out as Foxglove writes a new one.
    pub(crate) fn empty() -> Self {
        let root = Object::from_iter([
            ("configById".to_owned(), Value::Object(Object::new())),
            ("globalVariables".to_owned(), Value::Object(Object::new())),
            ("userNodes".to_owned(), Value::Object(Object::new())),
            (
                "playbackConfig".to_owned(),
                Value::Object(Object::from_iter([(
                    "speed".to_owned(),
                    Value::Number(json::Number::from_usize(1)),
                )])),
            ),
        ]);
        Self {
            source: None,
            root,
            tiling: None,
        }
    }

    fn from_root(source: Option<Document>, root: Object) -> Result<Self, LayoutError> {
        if !root.contains_key("configById") && !root.contains_key("layout") {
            return Err(not_a_layout("it has neither configById nor layout"));
        }
        if root
            .get("configById")
            .is_some_and(|c| c.as_object().is_none() && *c != Value::Null)
        {
            return Err(not_a_layout("its configById is not an object"));
        }
        let tiling = match root.get("layout") {
            None | Some(Value::Null) => None,
            Some(value) => Some(Mosaic::read(value, "layout")?),
        };
        Ok(Self {
            source,
            root,
            tiling,
        })
    }

    /// The text of its file: the text read, where nothing changed, byte for byte.
    pub fn write(&self) -> String {
        let value = Value::Object(self.root.clone());
        match &self.source {
            Some(source) => source.write(&value),
            None => json::write(&value),
        }
    }

    /// The whole file.
    pub fn json(&self) -> &Object {
        &self.root
    }

    /// Replaces the whole file, which must still be a layout. What did not change is still
    /// written as it was read.
    pub(crate) fn replace(&mut self, root: Object) -> Result<(), LayoutError> {
        let replaced = Self::from_root(self.source.take(), root)?;
        *self = replaced;
        Ok(())
    }

    /// How its panels are tiled; none for an empty layout.
    pub fn tiling(&self) -> Option<&Mosaic> {
        self.tiling.as_ref()
    }

    /// The ids of the panels it has settings for, in the file's order.
    pub fn panel_ids(&self) -> impl Iterator<Item = &str> {
        self.root
            .get("configById")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(Object::keys)
    }

    /// The settings of panel `id`, if the file has any. A panel in the tiling with none
    /// shows Foxglove's defaults.
    pub fn config(&self, id: &str) -> Option<&Value> {
        self.root
            .get("configById")
            .and_then(Value::as_object)
            .and_then(|configs| configs.get(id))
    }

    /// The tabs of the `Tab` panel `id`, or why its settings are not a Tab's.
    pub fn tab(&self, id: &str) -> Result<TabPanel, String> {
        TabPanel::read(id, self.config(id))
    }

    /// Its variables (`globalVariables`), by name, in the file's order.
    pub fn variables(&self) -> Vec<(&str, &Value)> {
        self.root
            .get("globalVariables")
            .and_then(Value::as_object)
            .map(|vars| vars.iter().collect())
            .unwrap_or_default()
    }

    /// Its user scripts (`userNodes`), in the file's order.
    pub fn user_scripts(&self) -> Vec<UserScript<'_>> {
        let Some(scripts) = self.root.get("userNodes").and_then(Value::as_object) else {
            return Vec::new();
        };
        scripts
            .iter()
            .map(|(id, script)| UserScript {
                id,
                name: script
                    .as_object()
                    .and_then(|s| s.get("name"))
                    .and_then(Value::as_str),
                source_code: script
                    .as_object()
                    .and_then(|s| s.get("sourceCode"))
                    .and_then(Value::as_str),
            })
            .collect()
    }

    /// How fast it plays recordings back (`playbackConfig.speed`), if it says.
    pub fn playback_speed(&self) -> Option<f64> {
        self.root
            .get("playbackConfig")
            .and_then(Value::as_object)
            .and_then(|playback| playback.get("speed"))
            .and_then(Value::as_f64)
    }
}

fn not_a_layout(reason: &str) -> LayoutError {
    LayoutError::NotALayout {
        reason: reason.to_owned(),
    }
}

/// The type of the panel with id `id`: what comes before its first `!`, as Foxglove
/// reads it.
pub fn panel_type(id: &str) -> &str {
    id.split_once('!').map_or(id, |(kind, _)| kind)
}

/// A user script kept in a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserScript<'a> {
    /// Its key in `userNodes`.
    pub id: &'a str,
    /// What its author called it.
    pub name: Option<&'a str>,
    /// Its TypeScript.
    pub source_code: Option<&'a str>,
}

/// A layout's tiling, as Foxglove keeps it: a panel, or a split of the room in two.
#[derive(Debug, Clone, PartialEq)]
pub enum Mosaic {
    /// The panel with this id.
    Panel(String),
    /// The room split in two.
    Split(Box<Split>),
}

/// The room split in two.
#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    /// `Row` puts `first` left of `second`; `Column` puts it above.
    pub direction: Direction,
    /// Left or above.
    pub first: Mosaic,
    /// Right or below.
    pub second: Mosaic,
    /// `first`'s share of the room in percent, as written; none means 50.
    pub percentage: Option<f64>,
}

impl Mosaic {
    /// Reads a tiling from its JSON; `at` says where it is, for errors.
    pub(crate) fn read(value: &Value, at: &str) -> Result<Self, LayoutError> {
        let wrong = |reason: &str| LayoutError::Arrangement {
            at: at.to_owned(),
            reason: reason.to_owned(),
        };
        match value {
            Value::String(id) => Ok(Self::Panel(id.clone())),
            Value::Object(split) => {
                let direction = match split.get("direction").and_then(Value::as_str) {
                    Some("row") => Direction::Row,
                    Some("column") => Direction::Column,
                    Some(_) => return Err(wrong("its direction is neither row nor column")),
                    None => return Err(wrong("a split needs a direction")),
                };
                let side = |name: &str| match split.get(name) {
                    Some(value) => Self::read(value, &format!("{at}.{name}")),
                    None => Err(wrong(&format!("a split needs a {name}"))),
                };
                let percentage = match split.get("splitPercentage") {
                    None | Some(Value::Null) => None,
                    Some(Value::Number(n)) => Some(n.as_f64()),
                    Some(_) => return Err(wrong("its splitPercentage is not a number")),
                };
                Ok(Self::Split(Box::new(Split {
                    direction,
                    first: side("first")?,
                    second: side("second")?,
                    percentage,
                })))
            }
            _ => Err(wrong("expected a panel id or a split")),
        }
    }

    /// The ids of its panels, left to right and top to bottom.
    pub fn panels(&self) -> Vec<&str> {
        let mut ids = Vec::new();
        self.collect(&mut ids);
        ids
    }

    fn collect<'a>(&'a self, ids: &mut Vec<&'a str>) {
        match self {
            Self::Panel(id) => ids.push(id),
            Self::Split(split) => {
                split.first.collect(ids);
                split.second.collect(ids);
            }
        }
    }
}

/// The settings of a `Tab` panel: tabs, each with a tiling of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct TabPanel {
    /// The tab shown, counted from 0; 0 when the file names none that exists.
    pub active: usize,
    /// In order.
    pub tabs: Vec<Tab>,
}

/// One tab of a `Tab` panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    /// Its title; empty when it has none.
    pub title: String,
    /// What it holds; none for an empty tab.
    pub layout: Option<Mosaic>,
}

impl TabPanel {
    fn read(id: &str, config: Option<&Value>) -> Result<Self, String> {
        let Some(config) = config else {
            return Ok(Self {
                active: 0,
                tabs: Vec::new(),
            });
        };
        let config = config
            .as_object()
            .ok_or_else(|| "its settings are not an object".to_owned())?;
        let tabs = match config.get("tabs") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(tabs)) => tabs.as_slice(),
            Some(_) => return Err("its tabs are not a list".to_owned()),
        };
        let tabs = tabs
            .iter()
            .enumerate()
            .map(|(n, tab)| {
                let tab = tab
                    .as_object()
                    .ok_or_else(|| format!("its tab {} is not an object", n + 1))?;
                let layout = match tab.get("layout") {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(
                        Mosaic::read(value, &format!("{id} tab {} layout", n + 1))
                            .map_err(|error| error.to_string())?,
                    ),
                };
                Ok(Tab {
                    title: tab
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    layout,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let active = config
            .get("activeTabIdx")
            .and_then(Value::as_f64)
            .filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n < tabs.len() as f64)
            .map_or(0, |n| n as usize);
        Ok(Self { active, tabs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Layout {
        Layout::read(text).expect("a layout")
    }

    fn panel(id: &str) -> Mosaic {
        Mosaic::Panel(id.to_owned())
    }

    #[test]
    fn read_should_take_the_smallest_layout_foxglove_serves() {
        let layout = read(r#"{"configById": {"3D!a": {}}, "layout": "3D!a"}"#);

        assert_eq!(
            (layout.tiling(), layout.panel_ids().collect::<Vec<_>>()),
            (Some(&panel("3D!a")), vec!["3D!a"])
        );
    }

    #[test]
    fn read_should_read_a_split_and_its_share() {
        let layout = read(
            r#"{"configById": {}, "layout": {"first": "A!1", "second": {"first": "B!2",
            "second": "C!3", "direction": "column"}, "direction": "row", "splitPercentage": 30}}"#,
        );

        let expected = Mosaic::Split(Box::new(Split {
            direction: Direction::Row,
            first: panel("A!1"),
            second: Mosaic::Split(Box::new(Split {
                direction: Direction::Column,
                first: panel("B!2"),
                second: panel("C!3"),
                percentage: None,
            })),
            percentage: Some(30.0),
        }));
        assert_eq!(layout.tiling(), Some(&expected));
    }

    #[test]
    fn read_should_take_a_null_layout_as_empty() {
        assert_eq!(read(r#"{"configById": {}, "layout": null}"#).tiling(), None);
    }

    #[test]
    fn read_should_refuse_json_that_is_not_an_object() {
        assert_eq!(
            Layout::read("[]"),
            Err(not_a_layout("its top level is not an object"))
        );
    }

    #[test]
    fn read_should_refuse_an_object_with_neither_panels_nor_tiling() {
        assert_eq!(
            Layout::read(r#"{"name": "x"}"#),
            Err(not_a_layout("it has neither configById nor layout"))
        );
    }

    #[test]
    fn read_should_refuse_panel_settings_that_are_not_an_object() {
        assert_eq!(
            Layout::read(r#"{"configById": [], "layout": null}"#),
            Err(not_a_layout("its configById is not an object"))
        );
    }

    #[test]
    fn read_should_say_where_a_split_is_wrong() {
        let refused = Layout::read(
            r#"{"configById": {}, "layout": {"first": "A!1", "second": {"first": "B!2",
            "second": "C!3", "direction": "diagonal"}, "direction": "row"}}"#,
        );

        assert_eq!(
            refused,
            Err(LayoutError::Arrangement {
                at: "layout.second".to_owned(),
                reason: "its direction is neither row nor column".to_owned()
            })
        );
    }

    #[test]
    fn read_should_refuse_a_split_with_a_side_missing() {
        assert!(matches!(
            Layout::read(r#"{"layout": {"first": "A!1", "direction": "row"}}"#),
            Err(LayoutError::Arrangement { reason, .. }) if reason == "a split needs a second"
        ));
    }

    #[test]
    fn read_should_refuse_a_share_that_is_not_a_number() {
        assert!(matches!(
            Layout::read(
                r#"{"layout": {"first": "A!1", "second": "B!2", "direction": "row",
                "splitPercentage": "30"}}"#
            ),
            Err(LayoutError::Arrangement { reason, .. })
                if reason == "its splitPercentage is not a number"
        ));
    }

    #[test]
    fn read_should_refuse_a_tiling_that_is_neither_an_id_nor_a_split() {
        assert!(matches!(
            Layout::read(r#"{"layout": 3}"#),
            Err(LayoutError::Arrangement { at, .. }) if at == "layout"
        ));
    }

    #[test]
    fn read_should_say_when_the_text_is_not_json() {
        assert!(matches!(Layout::read("{"), Err(LayoutError::Json(_))));
    }

    #[test]
    fn layouts_should_be_equal_when_their_files_hold_the_same_however_written() {
        let one = read(r#"{"layout": "3D!a"}"#);
        let spaced = read("{\n  \"layout\" : \"3D!a\"\n}");
        let other = read(r#"{"layout": "3D!b"}"#);

        assert_eq!((one == spaced, one == other), (true, false));
    }

    #[test]
    fn write_should_give_back_the_text_read() {
        let text = "{\n  \"configById\": {\n    \"3D!a\": {}\n  },\n  \"layout\": \"3D!a\"\n}\n";

        assert_eq!(read(text).write(), text);
    }

    #[test]
    fn write_should_lay_out_an_empty_layout_as_foxglove_exports_one() {
        assert_eq!(
            Layout::empty().write(),
            "{\n  \"configById\": {},\n  \"globalVariables\": {},\n  \"userNodes\": {},\n  \
             \"playbackConfig\": {\n    \"speed\": 1\n  }\n}"
        );
    }

    #[test]
    fn replace_should_refuse_what_is_no_longer_a_layout() {
        let mut layout = read(r#"{"layout": "3D!a"}"#);

        assert!(layout.replace(Object::new()).is_err());
    }

    #[test]
    fn panel_type_should_be_what_comes_before_the_first_bang() {
        assert_eq!(
            [
                "Plot!3fg2a",
                "Joystick Panel.Joystick!1w5",
                "3D Panel!a!b",
                "NoBang"
            ]
            .map(panel_type),
            ["Plot", "Joystick Panel.Joystick", "3D Panel", "NoBang"]
        );
    }

    #[test]
    fn tab_should_read_tabs_titles_and_the_active_one() {
        let layout = read(
            r#"{"configById": {"Tab!t": {"activeTabIdx": 1, "tabs": [{"title": "Arm",
            "layout": "Plot!a"}, {"title": "Base", "layout": null}]}}, "layout": "Tab!t"}"#,
        );

        assert_eq!(
            layout.tab("Tab!t"),
            Ok(TabPanel {
                active: 1,
                tabs: vec![
                    Tab {
                        title: "Arm".to_owned(),
                        layout: Some(panel("Plot!a"))
                    },
                    Tab {
                        title: "Base".to_owned(),
                        layout: None
                    },
                ]
            })
        );
    }

    #[test]
    fn tab_should_show_the_first_tab_when_the_active_one_does_not_exist() {
        let active = |index: &str| {
            let layout = read(&format!(
                r#"{{"configById": {{"Tab!t": {{"activeTabIdx": {index}, "tabs": [{{"title":
                "A"}}, {{"title": "B"}}]}}}}, "layout": "Tab!t"}}"#
            ));
            layout.tab("Tab!t").map(|t| t.active)
        };

        assert_eq!(
            ["1", "2", "5", "-1", "0.5", "\"1\""].map(active),
            [Ok(1), Ok(0), Ok(0), Ok(0), Ok(0), Ok(0)]
        );
    }

    #[test]
    fn tab_should_say_why_settings_are_not_a_tabs() {
        let layout = read(
            r#"{"configById": {"Tab!t": {"tabs": [{"layout": {"first": "A!1"}}]}},
            "layout": "Tab!t"}"#,
        );

        assert_eq!(
            layout.tab("Tab!t"),
            Err(
                "the arrangement of panels at Tab!t tab 1 layout is not one Foxglove writes: \
                 a split needs a direction"
                    .to_owned()
            )
        );
    }

    #[test]
    fn tab_should_refuse_tabs_that_are_not_a_list() {
        let layout = read(r#"{"configById": {"Tab!t": {"tabs": {}}}, "layout": "Tab!t"}"#);

        assert_eq!(
            layout.tab("Tab!t"),
            Err("its tabs are not a list".to_owned())
        );
    }

    #[test]
    fn tab_should_give_no_tabs_for_a_tab_panel_with_no_settings() {
        let layout = read(r#"{"configById": {}, "layout": "Tab!t"}"#);

        assert_eq!(layout.tab("Tab!t").map(|t| t.tabs.len()), Ok(0));
    }

    #[test]
    fn variables_scripts_and_speed_should_read_from_the_file() {
        let layout = read(
            r#"{"configById": {}, "globalVariables": {"steer": "n"}, "userNodes": {"u1":
            {"name": "Filter", "sourceCode": "export default 1"}}, "playbackConfig":
            {"speed": 5}}"#,
        );

        assert_eq!(
            (
                layout.variables(),
                layout.user_scripts(),
                layout.playback_speed()
            ),
            (
                vec![("steer", &Value::string("n"))],
                vec![UserScript {
                    id: "u1",
                    name: Some("Filter"),
                    source_code: Some("export default 1")
                }],
                Some(5.0)
            )
        );
    }

    #[test]
    fn mosaic_panels_should_list_ids_left_to_right_and_top_to_bottom() {
        let layout = read(
            r#"{"layout": {"first": {"first": "A!1", "second": "B!2", "direction": "column"},
            "second": "C!3", "direction": "row"}}"#,
        );

        assert_eq!(
            layout.tiling().map(Mosaic::panels),
            Some(vec!["A!1", "B!2", "C!3"])
        );
    }
}
