//! The dashboards a person arranges for each source: Scenes, plots, cameras, controls,
//! the log, readings and every panel Foxglove has, tiled on one page, rearranged and
//! resized.
//!
//! A dashboard is a tree. Its leaves are stacks of panels shown as tabs; its other
//! nodes split their room in a row or a column, in the shares `sizes` gives. The app
//! draws the tree and changes it; this crate only keeps it, so that it outlasts the
//! app and an agent can read and write it.
//!
//! A panel is one of two families. The Viam machine's own panels (Scene, Plot, Camera,
//! Control, Log, Readings) and the bridge's Raw Messages each have a kind of their own
//! with what they show as fields. Every other panel is [`Panel::Generic`]: the panel's
//! type as Foxglove names it (`"Image"`, `"3D"`, `"Gauge"`, `"Markdown"`, …) and its
//! settings as Foxglove's own settings for that type, kept as JSON this crate does not
//! read. So a Foxglove layout opens with nothing lost, a panel of a type the app does not
//! draw yet keeps its tile and its settings, and adding a panel to the app takes no
//! change here. Foxglove's Tab panel is [`Panel::Tab`], whose named tabs each hold an
//! arrangement of their own.
//!
//! Each machine's dashboards are one JSON file in a folder of this computer, named after
//! the machine's address ([`Dashboards::at`]), with which of them is shown. Every write
//! is checked ([`check`]) and replaces the file whole, so a reader never sees half of
//! one. Nothing here reaches a machine: a dashboard is how a person looks at one.
//!
//! Everything here reads or writes files, so none of it belongs on an async thread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The longest name a dashboard may have, in characters.
pub const LONGEST_NAME: usize = 64;
/// The longest id of a dashboard or a panel, in characters.
pub const LONGEST_ID: usize = 64;
/// The most dashboards one machine may have.
pub const MOST_DASHBOARDS: usize = 50;
/// The most panels one dashboard may hold, counting those inside Tab panels.
///
/// Every panel is kept alive while its dashboard is shown, in a hidden tab too, so a
/// Scene or a camera is not started again when its tab comes back; this bounds what that
/// costs. The fifteen real layouts in `crates/layouts/fixtures/` hold at most 22, Tab
/// panels counted.
pub const MOST_PANELS: usize = 100;
/// The longest panel type, in characters. An extension's panels are typed
/// `<extension>.<panel>`, and both parts may hold spaces.
pub const LONGEST_TYPE: usize = 128;
/// The most room one panel's settings may take, as JSON.
pub const LARGEST_CONFIG: usize = 256 * 1024;
/// The longest title of a tab of a Tab panel, in characters.
pub const LONGEST_TITLE: usize = 128;
/// The most room the Foxglove layout a dashboard was imported from may take.
pub const LARGEST_ORIGINAL: usize = 4 * 1024 * 1024;
/// How deep splits may nest.
pub const DEEPEST: usize = 8;
/// The most signals one plot or one list of readings may show: as many as a plot has
/// colours for.
pub const MOST_SIGNALS: usize = 8;
/// The version of the file's layout, written into every file.
pub const VERSION: u32 = 1;
/// The most room a dashboard's variables may take, as JSON.
pub const LARGEST_VARIABLES: usize = 64 * 1024;
/// The most room a dashboard's user scripts may take, as JSON.
pub const LARGEST_SCRIPTS: usize = 1024 * 1024;

/// One dashboard: a name and an arrangement of panels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dashboard {
    /// Identifies it among the machine's dashboards. Letters, digits, `-` and `_`.
    pub id: String,
    /// What the person calls it.
    pub name: String,
    /// How its panels are arranged; null for a dashboard with none yet.
    pub layout: Option<Node>,
    /// Its variables, by name, as Foxglove keeps a layout's: any JSON value (a number,
    /// text, a boolean, an array, an object), read by message paths that name them as
    /// `$name` and set by a Variable Slider or by hand. Kept under Foxglove's key, so a
    /// layout's open with it and save back.
    #[serde(
        rename = "globalVariables",
        default,
        skip_serializing_if = "serde_json::Map::is_empty"
    )]
    pub global_variables: serde_json::Map<String, serde_json::Value>,
    /// Its user scripts, by id, as Foxglove keeps a layout's (`userNodes`): each an
    /// object of `name` and `sourceCode`, TypeScript that turns input topics into an
    /// output topic. Kept under Foxglove's key, in the order written, so a layout's
    /// scripts open with it and save back.
    #[serde(
        rename = "userNodes",
        default,
        skip_serializing_if = "serde_json::Map::is_empty"
    )]
    pub user_nodes: serde_json::Map<String, serde_json::Value>,
}

/// Part of a dashboard: a split of its room, or a stack of panels shown as tabs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    /// Room shared out in a row (side by side) or a column (one above another).
    Split {
        /// Which way the room is shared.
        direction: Direction,
        /// What shares it, at least two, left to right or top to bottom.
        children: Vec<Node>,
        /// Each child's share of the room, one each, in the same order. Kept so they
        /// add up to 1.
        sizes: Vec<f64>,
    },
    /// Panels shown one at a time, as tabs.
    Tabs {
        /// At least one.
        panels: Vec<Panel>,
        /// The index of the panel shown.
        active: usize,
    },
}

/// Which way a split shares its room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Side by side.
    Row,
    /// One above another.
    Column,
}

/// One panel of a dashboard, and what it shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Panel {
    /// The machine in 3D, at the dashboard's moment, seen from its own place.
    Scene {
        /// Unique within the dashboard. Letters, digits, `-` and `_`.
        id: String,
    },
    /// A plot of signals over the dashboard's stretch of time.
    Plot {
        /// Unique within the dashboard.
        id: String,
        /// Signal names, such as `arm1/joint0`. At most 8.
        signals: Vec<String>,
    },
    /// What a camera sees, at the dashboard's moment.
    Camera {
        /// Unique within the dashboard.
        id: String,
        /// The camera's name.
        camera: String,
    },
    /// The controls of one component, such as an arm's joints or a base's drive.
    Control {
        /// Unique within the dashboard.
        id: String,
        /// The component's name.
        component: String,
    },
    /// The machine's log over the dashboard's stretch of time.
    Log {
        /// Unique within the dashboard.
        id: String,
    },
    /// Signals as exact numbers, at the dashboard's moment.
    Readings {
        /// Unique within the dashboard.
        id: String,
        /// Signal names. At most 8.
        signals: Vec<String>,
    },
    /// The latest message on one topic of a live source, such as a ROS bridge, decoded
    /// as a tree.
    RawMessages {
        /// Unique within the dashboard.
        id: String,
        /// The topic, such as `/odom`.
        topic: String,
    },
    /// Any other panel: its type as Foxglove names it and Foxglove's settings for it,
    /// such as `{"kind":"panel","id":"g1","type":"Gauge","config":{"path":"/speed.data",
    /// "maxValue":3}}`. The app draws the types it has and says of the rest that they are
    /// not available yet, keeping their tile and settings.
    #[serde(rename = "panel")]
    Generic {
        /// Unique within the dashboard.
        id: String,
        /// Foxglove's name for the type, such as `Image`, `3D`, `StateTransitions`,
        /// `Gauge`, `Indicator`, `Table`, `Teleop`, `Publish`, `CallService`,
        /// `Parameters`, `RosOut`, `DiagnosticSummary`, `SourceInfo` or `Markdown`; an
        /// extension's panel is `<extension>.<panel>`. Not `Tab`: that is a `tab` panel.
        #[serde(rename = "type")]
        panel_type: String,
        /// The panel's settings, as Foxglove keeps them for its type: a JSON object.
        #[serde(default = "empty_config")]
        #[schemars(with = "serde_json::Map<String, serde_json::Value>")]
        config: serde_json::Value,
    },
    /// Foxglove's Tab panel: named tabs, each holding an arrangement of panels of its
    /// own, one tab shown at a time.
    Tab {
        /// Unique within the dashboard.
        id: String,
        /// Its tabs, left to right.
        tabs: Vec<Page>,
        /// The index of the tab shown; 0 when it has none.
        #[serde(default)]
        active: usize,
    },
}

/// One tab of a Tab panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page {
    /// What the tab is called; may be empty.
    #[serde(default)]
    pub title: String,
    /// What it holds; null for a tab with nothing in it yet.
    #[serde(default)]
    pub layout: Option<Node>,
}

fn empty_config() -> serde_json::Value {
    serde_json::Value::Object(serde_json::Map::new())
}

impl Panel {
    /// Its id.
    pub fn id(&self) -> &str {
        match self {
            Self::Scene { id }
            | Self::Plot { id, .. }
            | Self::Camera { id, .. }
            | Self::Control { id, .. }
            | Self::Log { id }
            | Self::Readings { id, .. }
            | Self::RawMessages { id, .. }
            | Self::Generic { id, .. }
            | Self::Tab { id, .. } => id,
        }
    }
}

/// Every panel under `node`, left to right and top to bottom, a Tab panel before the
/// panels its tabs hold.
pub fn panels(node: &Node) -> Vec<&Panel> {
    fn walk<'n>(node: &'n Node, found: &mut Vec<&'n Panel>) {
        match node {
            Node::Split { children, .. } => {
                for child in children {
                    walk(child, found);
                }
            }
            Node::Tabs { panels, .. } => {
                for panel in panels {
                    found.push(panel);
                    if let Panel::Tab { tabs, .. } = panel {
                        for page in tabs {
                            if let Some(layout) = &page.layout {
                                walk(layout, found);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(node, &mut found);
    found
}

/// A machine's dashboards, and which is shown.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Kept {
    /// The id of the dashboard shown, if any.
    pub shown: Option<String>,
    /// In the order they were made.
    pub dashboards: Vec<Dashboard>,
}

/// The file one machine's dashboards are kept in.
#[derive(Serialize, Deserialize)]
struct File {
    version: u32,
    machine: String,
    #[serde(flatten)]
    kept: Kept,
    /// The text of the Foxglove layout each dashboard imported from one was made from,
    /// by the dashboard's id, so exporting it writes back what the dashboard does not
    /// hold (variables, user scripts, playback) and, where nothing changed, the same
    /// bytes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    imported: BTreeMap<String, String>,
}

/// What one machine's file holds.
#[derive(Default)]
struct Held {
    kept: Kept,
    imported: BTreeMap<String, String>,
}

/// Why dashboards could not be read or kept.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DashboardError {
    /// The app was started with nowhere to keep dashboards.
    #[error("dashboards are not kept on this computer")]
    NoFolder,
    /// What was given is not a dashboard this app can show.
    #[error("{reason}")]
    Invalid {
        /// Says what is wrong, in words an agent can act on.
        reason: String,
    },
    /// No dashboard has that id.
    #[error("the machine has no dashboard {id}")]
    NotFound {
        /// The id asked for.
        id: String,
    },
    /// The machine has as many as it may.
    #[error("a machine may have at most {MOST_DASHBOARDS} dashboards")]
    TooMany,
    /// A file could not be read or written.
    #[error("could not {action} {path}: {reason}")]
    Files {
        /// `read` or `write`.
        action: &'static str,
        /// The file.
        path: String,
        /// What the system said.
        reason: String,
    },
}

/// Where dashboards are kept, or nowhere.
#[derive(Debug)]
pub struct Dashboards {
    folder: Option<PathBuf>,
    /// Moves on with every change, so a reader can tell when to read again.
    revision: AtomicU64,
    /// One change at a time, so two never read the same file and both write it.
    writing: Mutex<()>,
}

impl Default for Dashboards {
    fn default() -> Self {
        Self::off()
    }
}

impl Dashboards {
    /// Dashboards kept in `folder`, which is made when the first is written.
    pub fn at(folder: &Path) -> Self {
        Self {
            folder: Some(folder.to_owned()),
            revision: AtomicU64::new(1),
            writing: Mutex::new(()),
        }
    }

    /// Nowhere: every machine has none, and none can be kept.
    pub fn off() -> Self {
        Self {
            folder: None,
            revision: AtomicU64::new(1),
            writing: Mutex::new(()),
        }
    }

    /// Where dashboards are kept, if anywhere.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// A number that changes whenever any machine's dashboards do.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// The dashboards of the machine at `machine`, its address. A machine with none
    /// kept has none, and so does every machine when nothing is kept.
    pub fn of(&self, machine: &str) -> Result<Kept, DashboardError> {
        let Some(folder) = self.folder.as_deref() else {
            return Ok(Kept::default());
        };
        read(&file_for(folder, machine)).map(|held| held.kept)
    }

    /// The text of the Foxglove layout the dashboard `id` of `machine` was imported
    /// from, or none for a dashboard made here.
    pub fn imported(&self, machine: &str, id: &str) -> Result<Option<String>, DashboardError> {
        let Some(folder) = self.folder.as_deref() else {
            return Ok(None);
        };
        let held = read(&file_for(folder, machine))?;
        if !held.kept.dashboards.iter().any(|d| d.id == id) {
            return Err(DashboardError::NotFound { id: id.to_owned() });
        }
        Ok(held.imported.get(id).cloned())
    }

    /// Keeps `dashboard`, made from the Foxglove layout whose file held `original`, as
    /// [`Dashboards::save`] keeps one, and keeps `original` beside it for exporting.
    pub fn import(
        &self,
        machine: &str,
        dashboard: Dashboard,
        original: String,
        show: bool,
    ) -> Result<Kept, DashboardError> {
        if original.len() > LARGEST_ORIGINAL {
            return Err(invalid(format!(
                "a layout may take at most {} MiB",
                LARGEST_ORIGINAL / 1024 / 1024
            )));
        }
        let id = dashboard.id.clone();
        self.change_held(machine, move |held| {
            put(&mut held.kept, check(dashboard)?, show)?;
            held.imported.insert(id, original);
            Ok(())
        })
    }

    /// Keeps `dashboard` for `machine`: in place of the one with its id, or after the
    /// others. With `show`, or when the machine had none shown, it becomes the one
    /// shown.
    pub fn save(
        &self,
        machine: &str,
        dashboard: Dashboard,
        show: bool,
    ) -> Result<Kept, DashboardError> {
        let dashboard = check(dashboard)?;
        self.change(machine, move |kept| put(kept, dashboard, show))
    }

    /// Deletes the dashboard `id` of `machine`. When it was the one shown, the first
    /// left is shown instead.
    pub fn delete(&self, machine: &str, id: &str) -> Result<Kept, DashboardError> {
        self.change_held(machine, |held| {
            let kept = &mut held.kept;
            let before = kept.dashboards.len();
            kept.dashboards.retain(|d| d.id != id);
            if kept.dashboards.len() == before {
                return Err(DashboardError::NotFound { id: id.to_owned() });
            }
            if kept.shown.as_deref() == Some(id) {
                kept.shown = kept.dashboards.first().map(|d| d.id.clone());
            }
            held.imported.remove(id);
            Ok(())
        })
    }

    /// Shows the dashboard `id` of `machine`.
    pub fn show(&self, machine: &str, id: &str) -> Result<Kept, DashboardError> {
        self.change(machine, |kept| {
            if !kept.dashboards.iter().any(|d| d.id == id) {
                return Err(DashboardError::NotFound { id: id.to_owned() });
            }
            kept.shown = Some(id.to_owned());
            Ok(())
        })
    }

    /// Reads `machine`'s file, lets `edit` change its dashboards, and writes it back.
    fn change(
        &self,
        machine: &str,
        edit: impl FnOnce(&mut Kept) -> Result<(), DashboardError>,
    ) -> Result<Kept, DashboardError> {
        self.change_held(machine, |held| edit(&mut held.kept))
    }

    /// Reads `machine`'s file, lets `edit` change what it holds, and writes it back.
    fn change_held(
        &self,
        machine: &str,
        edit: impl FnOnce(&mut Held) -> Result<(), DashboardError>,
    ) -> Result<Kept, DashboardError> {
        let folder = self.folder.as_deref().ok_or(DashboardError::NoFolder)?;
        // A writer that panicked left the file whole: each write replaces it at once.
        let _one_at_a_time = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = file_for(folder, machine);
        let mut held = read(&path)?;
        edit(&mut held)?;
        write(folder, &path, machine, &held)?;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(held.kept)
    }
}

/// Puts `dashboard` in `kept`: in place of the one with its id, or after the others.
fn put(kept: &mut Kept, dashboard: Dashboard, show: bool) -> Result<(), DashboardError> {
    let count = kept.dashboards.len();
    let id = dashboard.id.clone();
    match kept.dashboards.iter_mut().find(|d| d.id == id) {
        Some(old) => *old = dashboard,
        None if count >= MOST_DASHBOARDS => return Err(DashboardError::TooMany),
        None => kept.dashboards.push(dashboard),
    }
    if show || kept.shown.is_none() {
        kept.shown = Some(id);
    }
    Ok(())
}

/// The file `machine`'s dashboards are kept in: its address, with everything but
/// letters, digits, `.` and `-` written as `%XX`, so no two addresses share a file and
/// none can name a file outside the folder.
fn file_for(folder: &Path, machine: &str) -> PathBuf {
    let mut name = String::with_capacity(machine.len() + 5);
    for byte in machine.bytes() {
        if byte.is_ascii_alphanumeric() || byte == b'-' || (byte == b'.' && !name.is_empty()) {
            name.push(char::from(byte));
        } else {
            name.push_str(&format!("%{byte:02X}"));
        }
    }
    folder.join(format!("{name}.json"))
}

fn read(path: &Path) -> Result<Held, DashboardError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Held::default());
        }
        Err(error) => return Err(files("read", path, &error)),
    };
    let file: File = serde_json::from_str(&text).map_err(|error| DashboardError::Files {
        action: "read",
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    // A dashboard taken out by an older app, which kept no layouts, leaves none behind.
    let mut imported = file.imported;
    imported.retain(|id, _| file.kept.dashboards.iter().any(|d| d.id == *id));
    Ok(Held {
        kept: file.kept,
        imported,
    })
}

/// Writes beside the file, then puts the new file in its place in one step.
fn write(folder: &Path, path: &Path, machine: &str, held: &Held) -> Result<(), DashboardError> {
    std::fs::create_dir_all(folder).map_err(|error| files("write", folder, &error))?;
    let file = File {
        version: VERSION,
        machine: machine.to_owned(),
        kept: held.kept.clone(),
        imported: held.imported.clone(),
    };
    let text = serde_json::to_string_pretty(&file).map_err(|error| DashboardError::Files {
        action: "write",
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    let fresh = path.with_extension("json.new");
    std::fs::write(&fresh, text).map_err(|error| files("write", &fresh, &error))?;
    std::fs::rename(&fresh, path).map_err(|error| files("write", path, &error))
}

fn files(action: &'static str, path: &Path, error: &std::io::Error) -> DashboardError {
    DashboardError::Files {
        action,
        path: path.display().to_string(),
        reason: error.to_string(),
    }
}

fn invalid(reason: impl Into<String>) -> DashboardError {
    DashboardError::Invalid {
        reason: reason.into(),
    }
}

/// Whether `id` is fit to be an id: letters, digits, `-` and `_`, not too long.
fn check_id(what: &str, id: &str) -> Result<(), DashboardError> {
    if id.is_empty() || id.chars().count() > LONGEST_ID {
        return Err(invalid(format!(
            "{what} needs an id of 1 to {LONGEST_ID} characters"
        )));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(invalid(format!(
            "{what} id {id:?} may hold only letters, digits, - and _"
        )));
    }
    Ok(())
}

/// `dashboard` if the app can show it, with its name trimmed and every split's sizes
/// made to add up to 1; otherwise why not.
pub fn check(mut dashboard: Dashboard) -> Result<Dashboard, DashboardError> {
    check_id("a dashboard", &dashboard.id)?;
    dashboard.name = dashboard.name.trim().to_owned();
    let length = dashboard.name.chars().count();
    if length == 0 || length > LONGEST_NAME {
        return Err(invalid(format!(
            "a dashboard needs a name of 1 to {LONGEST_NAME} characters"
        )));
    }
    if let Some(layout) = dashboard.layout.as_mut() {
        let mut ids = Vec::new();
        check_node(layout, 1, &mut ids)?;
    }
    if dashboard
        .global_variables
        .keys()
        .any(|name| name.is_empty())
    {
        return Err(invalid("a variable needs a name"));
    }
    let room = serde_json::to_string(&dashboard.global_variables).map_or(0, |text| text.len());
    if room > LARGEST_VARIABLES {
        return Err(invalid(format!(
            "a dashboard's variables may take at most {} KiB",
            LARGEST_VARIABLES / 1024
        )));
    }
    check_scripts(&dashboard.user_nodes)?;
    Ok(dashboard)
}

/// Each user script is an object with a `name` and its `sourceCode` as text, as
/// Foxglove writes them; anything else Foxglove wrote beside them is kept.
fn check_scripts(
    scripts: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), DashboardError> {
    for (id, script) in scripts {
        if id.is_empty() {
            return Err(invalid("a user script needs an id"));
        }
        let text = |key: &str| script.get(key).is_some_and(serde_json::Value::is_string);
        if !text("name") || !text("sourceCode") {
            return Err(invalid(format!(
                "user script `{id}` needs a `name` and its `sourceCode`, both text"
            )));
        }
    }
    let room = serde_json::to_string(scripts).map_or(0, |text| text.len());
    if room > LARGEST_SCRIPTS {
        return Err(invalid(format!(
            "a dashboard's user scripts may take at most {} KiB",
            LARGEST_SCRIPTS / 1024
        )));
    }
    Ok(())
}

fn check_node(node: &mut Node, depth: usize, ids: &mut Vec<String>) -> Result<(), DashboardError> {
    if depth > DEEPEST {
        return Err(invalid(format!(
            "splits and Tab panels may nest at most {DEEPEST} deep"
        )));
    }
    match node {
        Node::Split {
            children, sizes, ..
        } => {
            if children.len() < 2 {
                return Err(invalid("a split needs at least two children"));
            }
            if sizes.len() != children.len() {
                return Err(invalid(format!(
                    "a split of {} children needs {} sizes, not {}",
                    children.len(),
                    children.len(),
                    sizes.len()
                )));
            }
            if sizes.iter().any(|s| !s.is_finite() || *s <= 0.0) {
                return Err(invalid("every size must be a number above 0"));
            }
            let total: f64 = sizes.iter().sum();
            // Shares that already add up to one, to within rounding, are left as they are:
            // their sum is rarely exactly 1.0, and dividing by it again would change them
            // each time a dashboard is checked.
            if (total - 1.0).abs() > 1e-9 {
                for size in sizes.iter_mut() {
                    *size /= total;
                }
            }
            for child in children {
                check_node(child, depth + 1, ids)?;
            }
        }
        Node::Tabs { panels, active } => {
            if panels.is_empty() {
                return Err(invalid("a stack of tabs needs at least one panel"));
            }
            if *active >= panels.len() {
                return Err(invalid(format!(
                    "active is {active}, but the stack holds {} panels, counted from 0",
                    panels.len()
                )));
            }
            for panel in panels {
                check_panel(panel, depth, ids)?;
            }
        }
    }
    Ok(())
}

fn check_panel(
    panel: &mut Panel,
    depth: usize,
    ids: &mut Vec<String>,
) -> Result<(), DashboardError> {
    let id = panel.id().to_owned();
    check_id("a panel", &id)?;
    if ids.contains(&id) {
        return Err(invalid(format!("two panels have the id {id:?}")));
    }
    ids.push(id.clone());
    if ids.len() > MOST_PANELS {
        return Err(invalid(format!(
            "a dashboard may hold at most {MOST_PANELS} panels"
        )));
    }
    let named = |what: &str, name: &str| {
        if name.trim().is_empty() {
            Err(invalid(format!("panel {id:?} needs a {what}")))
        } else {
            Ok(())
        }
    };
    match panel {
        Panel::Plot { signals, .. } | Panel::Readings { signals, .. } => {
            if signals.len() > MOST_SIGNALS {
                return Err(invalid(format!(
                    "panel {id:?} shows {} signals; at most {MOST_SIGNALS}",
                    signals.len()
                )));
            }
            for signal in signals {
                named("signal name", signal)?;
            }
            Ok(())
        }
        Panel::Camera { camera, .. } => named("camera", camera),
        Panel::Control { component, .. } => named("component", component),
        Panel::RawMessages { topic, .. } => named("topic", topic),
        Panel::Scene { .. } | Panel::Log { .. } => Ok(()),
        Panel::Generic {
            panel_type, config, ..
        } => {
            named("type", panel_type)?;
            if panel_type.chars().count() > LONGEST_TYPE {
                return Err(invalid(format!(
                    "panel {id:?} has a type longer than {LONGEST_TYPE} characters"
                )));
            }
            if panel_type.chars().any(char::is_control) {
                return Err(invalid(format!(
                    "panel {id:?} has a type with a control character in it"
                )));
            }
            if panel_type == "Tab" {
                return Err(invalid(format!(
                    "panel {id:?} is a Tab panel, which is written {{\"kind\":\"tab\"}}"
                )));
            }
            if !config.is_object() {
                return Err(invalid(format!(
                    "panel {id:?} needs its config as a JSON object"
                )));
            }
            let size = serde_json::to_string(config).map_or(usize::MAX, |text| text.len());
            if size > LARGEST_CONFIG {
                return Err(invalid(format!(
                    "panel {id:?} has settings of {} KiB; at most {} KiB",
                    size.div_ceil(1024),
                    LARGEST_CONFIG / 1024
                )));
            }
            Ok(())
        }
        Panel::Tab { tabs, active, .. } => {
            if *active >= tabs.len().max(1) {
                return Err(invalid(format!(
                    "active is {active}, but Tab panel {id:?} has {} tabs, counted from 0",
                    tabs.len()
                )));
            }
            for page in tabs {
                if page.title.chars().count() > LONGEST_TITLE {
                    return Err(invalid(format!(
                        "a tab of panel {id:?} has a title longer than {LONGEST_TITLE} characters"
                    )));
                }
                if let Some(layout) = page.layout.as_mut() {
                    check_node(layout, depth + 1, ids)?;
                }
            }
            Ok(())
        }
    }
}

/// `panels` tiled in rows of equal panels, as near square as their count allows: what
/// an agent that names only its panels gets.
pub fn arranged(panels: Vec<Panel>) -> Option<Node> {
    let count = panels.len();
    if count == 0 {
        return None;
    }
    let columns = (count as f64).sqrt().ceil() as usize;
    let mut rows: Vec<Node> = Vec::new();
    let mut panels = panels.into_iter();
    loop {
        let row: Vec<Node> = panels
            .by_ref()
            .take(columns)
            .map(|panel| Node::Tabs {
                panels: vec![panel],
                active: 0,
            })
            .collect();
        if row.is_empty() {
            break;
        }
        rows.push(split(Direction::Row, row));
    }
    Some(split(Direction::Column, rows))
}

/// `children` sharing their room evenly, or the one child alone.
fn split(direction: Direction, mut children: Vec<Node>) -> Node {
    if children.len() == 1 {
        return children.remove(0);
    }
    let share = 1.0 / children.len() as f64;
    Node::Split {
        direction,
        sizes: vec![share; children.len()],
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot(id: &str) -> Panel {
        Panel::Plot {
            id: id.to_owned(),
            signals: vec!["arm1/joint0".to_owned()],
        }
    }

    fn tabs(panels: Vec<Panel>) -> Node {
        Node::Tabs { panels, active: 0 }
    }

    fn dashboard(id: &str, layout: Option<Node>) -> Dashboard {
        Dashboard {
            id: id.to_owned(),
            name: "Bench".to_owned(),
            layout,
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
        }
    }

    fn kept_in(folder: &Path) -> Dashboards {
        Dashboards::at(folder)
    }

    #[test]
    fn of_should_give_none_for_a_machine_with_nothing_kept() {
        let folder = tempfile::tempdir().expect("a temporary folder");

        let kept = kept_in(folder.path()).of("localhost:8080");

        assert_eq!(kept, Ok(Kept::default()));
    }

    #[test]
    fn save_should_keep_a_dashboard_that_a_new_store_reads_back() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let saved = dashboard("d1", Some(tabs(vec![plot("p1")])));
        kept_in(folder.path())
            .save("localhost:8080", saved.clone(), false)
            .expect("saved");

        let kept = kept_in(folder.path()).of("localhost:8080");

        assert_eq!(
            kept,
            Ok(Kept {
                shown: Some("d1".to_owned()),
                dashboards: vec![saved],
            })
        );
    }

    #[test]
    fn save_should_keep_each_machine_apart() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("localhost:8080", dashboard("d1", None), false)
            .expect("saved");

        assert_eq!(store.of("localhost:8081"), Ok(Kept::default()));
    }

    #[test]
    fn save_should_replace_the_dashboard_with_the_same_id() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");
        let mut renamed = dashboard("d1", None);
        renamed.name = "Arm".to_owned();

        let kept = store.save("m", renamed.clone(), false).expect("saved");

        assert_eq!(kept.dashboards, vec![renamed]);
    }

    #[test]
    fn save_should_show_a_new_dashboard_only_when_asked_or_none_is_shown() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");
        let quiet = store
            .save("m", dashboard("d2", None), false)
            .expect("saved");
        let shown = store.save("m", dashboard("d3", None), true).expect("saved");

        assert_eq!(
            (quiet.shown.as_deref(), shown.shown.as_deref()),
            (Some("d1"), Some("d3"))
        );
    }

    #[test]
    fn save_should_refuse_when_nothing_is_kept() {
        let saved = Dashboards::off().save("m", dashboard("d1", None), false);

        assert_eq!(saved, Err(DashboardError::NoFolder));
    }

    #[test]
    fn save_should_refuse_more_than_a_machine_may_have() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        for n in 0..MOST_DASHBOARDS {
            store
                .save("m", dashboard(&format!("d{n}"), None), false)
                .expect("saved");
        }

        let one_more = store.save("m", dashboard("extra", None), false);

        assert_eq!(one_more, Err(DashboardError::TooMany));
    }

    #[test]
    fn save_should_move_the_revision_on() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        let before = store.revision();
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");

        assert_ne!(store.revision(), before);
    }

    #[test]
    fn delete_should_show_the_first_left_when_the_shown_one_goes() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");
        store.save("m", dashboard("d2", None), true).expect("saved");
        store
            .save("m", dashboard("d3", None), false)
            .expect("saved");

        let kept = store.delete("m", "d2").expect("deleted");

        assert_eq!(
            (kept.shown.as_deref(), kept.dashboards.len()),
            (Some("d1"), 2)
        );
    }

    #[test]
    fn delete_should_say_when_there_is_no_such_dashboard() {
        let folder = tempfile::tempdir().expect("a temporary folder");

        let deleted = kept_in(folder.path()).delete("m", "nope");

        assert_eq!(
            deleted,
            Err(DashboardError::NotFound {
                id: "nope".to_owned()
            })
        );
    }

    #[test]
    fn show_should_refuse_a_dashboard_the_machine_has_not() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");

        assert!(matches!(
            store.show("m", "d9"),
            Err(DashboardError::NotFound { .. })
        ));
    }

    #[test]
    fn show_should_change_which_is_shown() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");
        store
            .save("m", dashboard("d2", None), false)
            .expect("saved");

        let kept = store.show("m", "d2").expect("shown");

        assert_eq!(kept.shown.as_deref(), Some("d2"));
    }

    #[test]
    fn file_for_should_keep_every_address_inside_the_folder_and_apart() {
        let folder = Path::new("/kept");

        let names: Vec<PathBuf> = ["localhost:8080", "../escape", "a/b", "a_b", "a%2Fb"]
            .iter()
            .map(|machine| file_for(folder, machine))
            .collect();

        assert_eq!(
            names,
            [
                "/kept/localhost%3A8080.json",
                "/kept/%2E.%2Fescape.json",
                "/kept/a%2Fb.json",
                "/kept/a%5Fb.json",
                "/kept/a%252Fb.json",
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn check_should_make_sizes_add_up_to_one() {
        let layout = Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![plot("a")]), tabs(vec![plot("b")])],
            sizes: vec![3.0, 1.0],
        };

        let checked = check(dashboard("d", Some(layout))).expect("valid");

        assert!(matches!(
            checked.layout,
            Some(Node::Split { sizes, .. }) if sizes == [0.75, 0.25]
        ));
    }

    #[test]
    fn check_should_leave_sizes_that_add_up_to_one_to_within_rounding() {
        // These add up to 0.9999999999999999; divided by that, each changes in its last digit.
        let sizes = vec![0.2736926094848468, 0.4144610080945897, 0.3118463824205634];
        let layout = Node::Split {
            direction: Direction::Row,
            children: vec![
                tabs(vec![plot("a")]),
                tabs(vec![plot("b")]),
                tabs(vec![plot("c")]),
            ],
            sizes: sizes.clone(),
        };

        let checked = check(dashboard("d", Some(layout))).expect("valid");

        assert!(
            matches!(&checked.layout, Some(Node::Split { sizes: s, .. }) if *s == sizes),
            "{:?}",
            checked.layout
        );
    }

    #[test]
    fn check_should_refuse_two_panels_with_one_id() {
        let layout = tabs(vec![plot("a"), plot("a")]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("two panels have the id \"a\""))
        );
    }

    #[test]
    fn check_should_refuse_a_split_with_one_child() {
        let layout = Node::Split {
            direction: Direction::Column,
            children: vec![tabs(vec![plot("a")])],
            sizes: vec![1.0],
        };

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("a split needs at least two children"))
        );
    }

    #[test]
    fn check_should_refuse_sizes_that_do_not_match_the_children() {
        let layout = Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![plot("a")]), tabs(vec![plot("b")])],
            sizes: vec![1.0],
        };

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { .. })
        ));
    }

    #[test]
    fn check_should_refuse_a_size_of_zero() {
        let layout = Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![plot("a")]), tabs(vec![plot("b")])],
            sizes: vec![1.0, 0.0],
        };

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("every size must be a number above 0"))
        );
    }

    #[test]
    fn check_should_refuse_an_active_tab_past_the_end() {
        let layout = Node::Tabs {
            panels: vec![plot("a")],
            active: 1,
        };

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { .. })
        ));
    }

    #[test]
    fn check_should_refuse_an_empty_stack_of_tabs() {
        assert_eq!(
            check(dashboard("d", Some(tabs(vec![])))),
            Err(invalid("a stack of tabs needs at least one panel"))
        );
    }

    #[test]
    fn check_should_refuse_a_plot_of_more_signals_than_it_has_colours() {
        let layout = tabs(vec![Panel::Plot {
            id: "p".to_owned(),
            signals: (0..=MOST_SIGNALS).map(|n| format!("s{n}")).collect(),
        }]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { .. })
        ));
    }

    #[test]
    fn check_should_refuse_more_panels_than_a_dashboard_may_hold() {
        let layout = tabs(
            (0..=MOST_PANELS)
                .map(|n| Panel::Log {
                    id: format!("p{n}"),
                })
                .collect(),
        );

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid(format!(
                "a dashboard may hold at most {MOST_PANELS} panels"
            )))
        );
    }

    #[test]
    fn check_should_refuse_splits_nested_too_deep() {
        let mut layout = tabs(vec![plot("leaf")]);
        for n in 0..DEEPEST {
            layout = Node::Split {
                direction: Direction::Row,
                children: vec![layout, tabs(vec![plot(&format!("p{n}"))])],
                sizes: vec![1.0, 1.0],
            };
        }

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid(format!(
                "splits and Tab panels may nest at most {DEEPEST} deep"
            )))
        );
    }

    #[test]
    fn check_should_refuse_an_id_with_a_slash() {
        assert!(matches!(
            check(dashboard("a/b", None)),
            Err(DashboardError::Invalid { .. })
        ));
    }

    #[test]
    fn check_should_refuse_a_blank_name_and_trim_others() {
        let mut blank = dashboard("d", None);
        blank.name = "   ".to_owned();
        let mut padded = dashboard("d", None);
        padded.name = "  Arm ".to_owned();

        assert!(check(blank).is_err());
        assert_eq!(check(padded).map(|d| d.name), Ok("Arm".to_owned()));
    }

    #[test]
    fn check_should_refuse_a_camera_panel_with_no_camera() {
        let layout = tabs(vec![Panel::Camera {
            id: "c".to_owned(),
            camera: " ".to_owned(),
        }]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("panel \"c\" needs a camera"))
        );
    }

    #[test]
    fn check_should_refuse_a_raw_messages_panel_with_no_topic() {
        let layout = tabs(vec![Panel::RawMessages {
            id: "r".to_owned(),
            topic: "".to_owned(),
        }]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("panel \"r\" needs a topic"))
        );
    }

    #[test]
    fn a_raw_messages_panel_should_read_from_the_json_the_app_writes() {
        let json = r#"{"id":"d","name":"Bridge","layout":{"kind":"tabs","active":0,
            "panels":[{"kind":"raw_messages","id":"raw","topic":"/fixture/pose"}]}}"#;

        let read: Result<Dashboard, _> = serde_json::from_str(json);

        let checked = read.map(check);
        assert!(
            matches!(&checked, Ok(Ok(d)) if d.layout == Some(tabs(vec![Panel::RawMessages {
                id: "raw".to_owned(),
                topic: "/fixture/pose".to_owned(),
            }]))),
            "{checked:?}"
        );
    }

    fn generic(id: &str, panel_type: &str, config: serde_json::Value) -> Panel {
        Panel::Generic {
            id: id.to_owned(),
            panel_type: panel_type.to_owned(),
            config,
        }
    }

    fn tab_panel(id: &str, pages: Vec<(&str, Option<Node>)>, active: usize) -> Panel {
        Panel::Tab {
            id: id.to_owned(),
            tabs: pages
                .into_iter()
                .map(|(title, layout)| Page {
                    title: title.to_owned(),
                    layout,
                })
                .collect(),
            active,
        }
    }

    #[test]
    fn a_generic_panel_should_read_from_the_json_the_app_writes() {
        let json = r#"{"id":"d","name":"Bridge","layout":{"kind":"tabs","active":0,
            "panels":[{"kind":"panel","id":"g","type":"Gauge","config":{"path":"/speed.data",
            "maxValue":3}}]}}"#;

        let read: Result<Dashboard, _> = serde_json::from_str(json);

        let checked = read.map(check);
        assert!(
            matches!(&checked, Ok(Ok(d)) if d.layout == Some(tabs(vec![generic("g", "Gauge",
                serde_json::json!({"path": "/speed.data", "maxValue": 3}))]))),
            "{checked:?}"
        );
    }

    #[test]
    fn a_generic_panel_should_read_with_empty_settings_when_it_has_none() {
        let json = r#"{"kind":"panel","id":"s","type":"SourceInfo"}"#;

        let read: Result<Panel, _> = serde_json::from_str(json);

        assert_eq!(
            read.ok(),
            Some(generic("s", "SourceInfo", serde_json::json!({})))
        );
    }

    #[test]
    fn a_generic_panel_should_write_its_type_under_foxgloves_name_for_it() {
        let panel = generic("m", "Markdown", serde_json::json!({"markdown": "# Hi"}));

        let written = serde_json::to_value(&panel).ok();

        assert_eq!(
            written,
            Some(
                serde_json::json!({"kind": "panel", "id": "m", "type": "Markdown",
                "config": {"markdown": "# Hi"}})
            )
        );
    }

    #[test]
    fn check_should_keep_a_generic_panel_of_a_type_the_app_does_not_know() {
        let panel = generic(
            "j",
            "virtual-joystick.Virtual Joystick",
            serde_json::json!({}),
        );

        let checked = check(dashboard("d", Some(tabs(vec![panel.clone()]))));

        assert_eq!(checked.map(|d| d.layout), Ok(Some(tabs(vec![panel]))));
    }

    #[test]
    fn check_should_refuse_a_generic_panel_with_no_type() {
        let layout = tabs(vec![generic("g", " ", serde_json::json!({}))]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("panel \"g\" needs a type"))
        );
    }

    #[test]
    fn check_should_refuse_a_generic_panel_whose_settings_are_not_an_object() {
        let layout = tabs(vec![generic("g", "Gauge", serde_json::json!([1, 2]))]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("panel \"g\" needs its config as a JSON object"))
        );
    }

    #[test]
    fn check_should_refuse_a_generic_panel_typed_tab() {
        let layout = tabs(vec![generic("t", "Tab", serde_json::json!({}))]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { reason }) if reason.contains("Tab panel")
        ));
    }

    #[test]
    fn check_should_refuse_a_generic_panel_type_too_long() {
        let long = "x".repeat(LONGEST_TYPE + 1);
        let layout = tabs(vec![generic("g", &long, serde_json::json!({}))]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { .. })
        ));
    }

    #[test]
    fn check_should_refuse_a_generic_panel_type_with_a_control_character() {
        let layout = tabs(vec![generic("g", "Gauge\n", serde_json::json!({}))]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { reason }) if reason.contains("control")
        ));
    }

    #[test]
    fn check_should_refuse_settings_larger_than_a_panel_may_keep() {
        let text = "x".repeat(LARGEST_CONFIG);
        let layout = tabs(vec![generic(
            "m",
            "Markdown",
            serde_json::json!({ "markdown": text }),
        )]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { reason }) if reason.contains("KiB")
        ));
    }

    #[test]
    fn a_tab_panel_should_read_from_the_json_the_app_writes() {
        let json = r#"{"kind":"tab","id":"t","active":1,"tabs":[{"title":"Arm","layout":
            {"kind":"tabs","active":0,"panels":[{"kind":"scene","id":"s"}]}},{"title":"",
            "layout":null}]}"#;

        let read: Result<Panel, _> = serde_json::from_str(json);

        assert_eq!(
            read.ok(),
            Some(tab_panel(
                "t",
                vec![
                    ("Arm", Some(tabs(vec![Panel::Scene { id: "s".to_owned() }]))),
                    ("", None)
                ],
                1
            ))
        );
    }

    #[test]
    fn check_should_refuse_a_panel_inside_a_tab_panel_with_an_id_outside_it() {
        let inner = tabs(vec![plot("a")]);
        let layout = tabs(vec![plot("a"), tab_panel("t", vec![("x", Some(inner))], 0)]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid("two panels have the id \"a\""))
        );
    }

    #[test]
    fn check_should_refuse_a_tab_panel_showing_a_tab_it_has_not() {
        let layout = tabs(vec![tab_panel("t", vec![("x", None)], 1)]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { reason }) if reason.contains("1 tabs")
        ));
    }

    #[test]
    fn check_should_keep_a_tab_panel_with_no_tabs() {
        let layout = tabs(vec![tab_panel("t", vec![], 0)]);

        assert!(check(dashboard("d", Some(layout))).is_ok());
    }

    #[test]
    fn check_should_refuse_a_tab_title_too_long() {
        let long = "t".repeat(LONGEST_TITLE + 1);
        let layout = tabs(vec![tab_panel("t", vec![(long.as_str(), None)], 0)]);

        assert!(matches!(
            check(dashboard("d", Some(layout))),
            Err(DashboardError::Invalid { reason }) if reason.contains("title")
        ));
    }

    #[test]
    fn check_should_make_sizes_inside_a_tab_panel_add_up_to_one() {
        let inner = Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![plot("a")]), tabs(vec![plot("b")])],
            sizes: vec![1.0, 3.0],
        };
        let layout = tabs(vec![tab_panel("t", vec![("x", Some(inner))], 0)]);

        let checked = check(dashboard("d", Some(layout))).expect("valid");

        let sizes = checked
            .layout
            .as_ref()
            .map(panels)
            .unwrap_or_default()
            .into_iter()
            .find_map(|p| match p {
                Panel::Tab { tabs, .. } => match &tabs[0].layout {
                    Some(Node::Split { sizes, .. }) => Some(sizes.clone()),
                    _ => None,
                },
                _ => None,
            });
        assert_eq!(sizes, Some(vec![0.25, 0.75]));
    }

    #[test]
    fn check_should_count_a_tab_panel_as_a_level_of_nesting() {
        let mut layout = tabs(vec![plot("leaf")]);
        for n in 0..DEEPEST - 1 {
            layout = tabs(vec![tab_panel(
                &format!("t{n}"),
                vec![("x", Some(layout))],
                0,
            )]);
        }
        let deepest = layout.clone();
        let deeper = tabs(vec![tab_panel("top", vec![("x", Some(layout))], 0)]);

        assert!(check(dashboard("d", Some(deepest))).is_ok());
        assert!(matches!(
            check(dashboard("d", Some(deeper))),
            Err(DashboardError::Invalid { reason }) if reason.contains("deep")
        ));
    }

    #[test]
    fn check_should_count_the_panels_inside_tab_panels_toward_the_most() {
        let inner = tabs(
            (0..MOST_PANELS)
                .map(|n| Panel::Log {
                    id: format!("p{n}"),
                })
                .collect(),
        );
        let layout = tabs(vec![tab_panel("t", vec![("x", Some(inner))], 0)]);

        assert_eq!(
            check(dashboard("d", Some(layout))),
            Err(invalid(format!(
                "a dashboard may hold at most {MOST_PANELS} panels"
            )))
        );
    }

    #[test]
    fn panels_should_list_a_tab_panel_before_what_its_tabs_hold() {
        let layout = Node::Split {
            direction: Direction::Row,
            children: vec![
                tabs(vec![tab_panel(
                    "t",
                    vec![
                        ("a", Some(tabs(vec![plot("x")]))),
                        ("b", Some(tabs(vec![plot("y")]))),
                    ],
                    0,
                )]),
                tabs(vec![plot("z")]),
            ],
            sizes: vec![0.5, 0.5],
        };

        let ids: Vec<&str> = panels(&layout).into_iter().map(Panel::id).collect();

        assert_eq!(ids, ["t", "x", "y", "z"]);
    }

    #[test]
    fn import_should_keep_the_layout_for_the_dashboard_made_from_it() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .import(
                "m",
                dashboard("d1", None),
                "{\"layout\": null}".to_owned(),
                true,
            )
            .expect("imported");

        let original = kept_in(folder.path()).imported("m", "d1");

        assert_eq!(original, Ok(Some("{\"layout\": null}".to_owned())));
    }

    #[test]
    fn import_should_show_the_dashboard_and_keep_it_like_any_other() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d0", None), false)
            .expect("saved");

        let kept = store
            .import("m", dashboard("d1", None), "{}".to_owned(), true)
            .expect("imported");

        assert_eq!(
            (kept.shown.as_deref(), kept.dashboards.len()),
            (Some("d1"), 2)
        );
    }

    #[test]
    fn imported_should_give_none_for_a_dashboard_made_here() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");

        assert_eq!(store.imported("m", "d1"), Ok(None));
    }

    #[test]
    fn imported_should_say_when_there_is_no_such_dashboard() {
        let folder = tempfile::tempdir().expect("a temporary folder");

        assert!(matches!(
            kept_in(folder.path()).imported("m", "nope"),
            Err(DashboardError::NotFound { .. })
        ));
    }

    #[test]
    fn save_should_keep_the_layout_an_imported_dashboard_was_made_from() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .import("m", dashboard("d1", None), "{}".to_owned(), true)
            .expect("imported");
        let mut renamed = dashboard("d1", None);
        renamed.name = "Renamed".to_owned();

        store.save("m", renamed, false).expect("saved");

        assert_eq!(store.imported("m", "d1"), Ok(Some("{}".to_owned())));
    }

    #[test]
    fn delete_should_drop_the_layout_an_imported_dashboard_was_made_from() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        store
            .import("m", dashboard("d1", None), "{}".to_owned(), true)
            .expect("imported");
        store.delete("m", "d1").expect("deleted");
        store
            .save("m", dashboard("d1", None), false)
            .expect("saved");

        assert_eq!(store.imported("m", "d1"), Ok(None));
    }

    #[test]
    fn import_should_refuse_a_layout_too_large_to_keep() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let huge = " ".repeat(LARGEST_ORIGINAL + 1);

        let imported = kept_in(folder.path()).import("m", dashboard("d1", None), huge, true);

        assert!(matches!(imported, Err(DashboardError::Invalid { .. })));
    }

    #[test]
    fn import_should_refuse_a_dashboard_the_app_cannot_show() {
        let folder = tempfile::tempdir().expect("a temporary folder");

        let imported =
            kept_in(folder.path()).import("m", dashboard("a/b", None), "{}".to_owned(), true);

        assert!(matches!(imported, Err(DashboardError::Invalid { .. })));
    }

    #[test]
    fn of_should_read_a_file_written_before_layouts_were_kept() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        std::fs::write(
            folder.path().join("m.json"),
            r#"{"version":1,"machine":"m","shown":"d1","dashboards":[{"id":"d1","name":"A","layout":null}]}"#,
        )
        .expect("written");

        let store = kept_in(folder.path());

        assert_eq!(
            (
                store.of("m").map(|k| k.dashboards.len()),
                store.imported("m", "d1")
            ),
            (Ok(1), Ok(None))
        );
    }

    #[test]
    fn arranged_should_put_one_panel_alone() {
        assert_eq!(arranged(vec![plot("a")]), Some(tabs(vec![plot("a")])));
    }

    #[test]
    fn arranged_should_tile_five_panels_in_rows_of_three_and_two() {
        let panels: Vec<Panel> = (0..5).map(|n| plot(&format!("p{n}"))).collect();

        let Some(Node::Split {
            direction: Direction::Column,
            children,
            sizes,
        }) = arranged(panels)
        else {
            panic!("a column of rows");
        };

        let widths: Vec<usize> = children
            .iter()
            .map(|row| match row {
                Node::Split { children, .. } => children.len(),
                Node::Tabs { .. } => 1,
            })
            .collect();
        assert_eq!((widths, sizes), (vec![3, 2], vec![0.5, 0.5]));
    }

    #[test]
    fn arranged_should_give_nothing_for_no_panels() {
        assert_eq!(arranged(Vec::new()), None);
    }

    #[test]
    fn a_dashboard_should_read_from_the_json_an_agent_writes() {
        let json = r#"{"id":"d","name":"Arm","layout":{"kind":"split","direction":"row",
            "sizes":[0.6,0.4],"children":[{"kind":"tabs","active":0,"panels":[{"kind":"scene","id":"s"}]},
            {"kind":"tabs","active":1,"panels":[{"kind":"camera","id":"c","camera":"cam"},
            {"kind":"control","id":"k","component":"arm1"}]}]}}"#;

        let read: Result<Dashboard, _> = serde_json::from_str(json);

        assert!(read.is_ok_and(|d| check(d).is_ok()));
    }

    fn with_variables(variables: serde_json::Value) -> Dashboard {
        let serde_json::Value::Object(global_variables) = variables else {
            panic!("variables are an object");
        };
        Dashboard {
            global_variables,
            ..dashboard("d1", None)
        }
    }

    #[test]
    fn save_should_keep_variables_of_every_kind_that_a_new_store_reads_back() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let saved = with_variables(serde_json::json!({
            "speed": 0.5,
            "robot": "arm1",
            "armed": false,
            "joints": [1, 2, 3],
            "goal": {"x": 1.0, "y": [2]},
        }));
        kept_in(folder.path())
            .save("m", saved.clone(), false)
            .expect("saved");

        let kept = kept_in(folder.path()).of("m").expect("read");

        assert_eq!(kept.dashboards, vec![saved]);
    }

    #[test]
    fn variables_should_be_kept_under_foxgloves_key_and_left_out_when_there_are_none() {
        let with = serde_json::to_value(with_variables(serde_json::json!({"speed": 1})))
            .expect("serialised");
        let without = serde_json::to_value(dashboard("d1", None)).expect("serialised");

        assert_eq!(with["globalVariables"], serde_json::json!({"speed": 1}));
        assert!(without.get("globalVariables").is_none(), "{without}");
    }

    #[test]
    fn dashboard_kept_before_variables_should_read_with_none() {
        let read: Dashboard =
            serde_json::from_str(r#"{"id": "d1", "name": "Bench", "layout": null}"#)
                .expect("reads");

        assert!(read.global_variables.is_empty());
    }

    fn with_scripts(scripts: serde_json::Value) -> Dashboard {
        let serde_json::Value::Object(user_nodes) = scripts else {
            panic!("scripts are an object");
        };
        Dashboard {
            user_nodes,
            ..dashboard("d1", None)
        }
    }

    #[test]
    fn save_should_keep_user_scripts_under_foxgloves_key() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let saved = with_scripts(serde_json::json!({
            "b": {"name": "Doubled", "sourceCode": "export const inputs = [];"},
            "a": {"name": "Echo", "sourceCode": "", "extra": 1},
        }));
        kept_in(folder.path())
            .save("m", saved.clone(), false)
            .expect("saved");

        let kept = kept_in(folder.path()).of("m").expect("read");
        let written = serde_json::to_value(&kept.dashboards[0]).expect("serialised");

        assert_eq!(kept.dashboards, vec![saved]);
        assert_eq!(written["userNodes"]["b"]["name"], "Doubled");
    }

    #[test]
    fn dashboard_without_scripts_should_write_no_user_nodes() {
        let without = serde_json::to_value(dashboard("d1", None)).expect("serialised");

        assert!(without.get("userNodes").is_none(), "{without}");
    }

    #[test]
    fn check_should_refuse_a_user_script_without_its_source_code() {
        let refused = check(with_scripts(serde_json::json!({"s1": {"name": "Echo"}})));

        assert!(
            refused.as_ref().is_err_and(|e| e
                .to_string()
                .contains("`s1` needs a `name` and its `sourceCode`")),
            "{refused:?}"
        );
    }

    #[test]
    fn check_should_refuse_user_scripts_past_their_room() {
        let code = "x".repeat(LARGEST_SCRIPTS);
        let refused = check(with_scripts(
            serde_json::json!({"s1": {"name": "Big", "sourceCode": code}}),
        ));

        assert!(refused.is_err_and(|e| e.to_string().contains("user scripts may take")));
    }

    #[test]
    fn check_should_refuse_a_variable_without_a_name() {
        let refused = check(with_variables(serde_json::json!({"": 1})));

        assert_eq!(refused, Err(invalid("a variable needs a name")));
    }

    #[test]
    fn check_should_refuse_variables_larger_than_their_room() {
        let fits = "x".repeat(LARGEST_VARIABLES - 16);
        let too_large = "x".repeat(LARGEST_VARIABLES);

        let kept = check(with_variables(serde_json::json!({ "a": fits })));
        let refused = check(with_variables(serde_json::json!({ "a": too_large })));

        assert!(kept.is_ok());
        assert_eq!(
            refused,
            Err(invalid("a dashboard's variables may take at most 64 KiB"))
        );
    }
}
