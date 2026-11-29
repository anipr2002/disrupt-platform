//! The dashboards a person arranges for each machine: Scenes, plots, cameras, controls,
//! the log and readings, tiled on one page, rearranged and resized.
//!
//! A dashboard is a tree. Its leaves are stacks of panels shown as tabs; its other
//! nodes split their room in a row or a column, in the shares `sizes` gives. The app
//! draws the tree and changes it; this crate only keeps it, so that it outlasts the
//! app and an agent can read and write it.
//!
//! Each machine's dashboards are one JSON file in a folder of this computer, named after
//! the machine's address ([`Dashboards::at`]), with which of them is shown. Every write
//! is checked ([`check`]) and replaces the file whole, so a reader never sees half of
//! one. Nothing here reaches a machine: a dashboard is how a person looks at one.
//!
//! Everything here reads or writes files, so none of it belongs on an async thread.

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
/// The most panels one dashboard may hold.
pub const MOST_PANELS: usize = 32;
/// How deep splits may nest.
pub const DEEPEST: usize = 8;
/// The most signals one plot or one list of readings may show: as many as a plot has
/// colours for.
pub const MOST_SIGNALS: usize = 8;
/// The version of the file's layout, written into every file.
pub const VERSION: u32 = 1;

/// One dashboard: a name and an arrangement of panels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Dashboard {
    /// Identifies it among the machine's dashboards. Letters, digits, `-` and `_`.
    pub id: String,
    /// What the person calls it.
    pub name: String,
    /// How its panels are arranged; null for a dashboard with none yet.
    pub layout: Option<Node>,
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
            | Self::RawMessages { id, .. } => id,
        }
    }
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
        read(&file_for(folder, machine))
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
        self.change(machine, move |kept| {
            let count = kept.dashboards.len();
            match kept.dashboards.iter_mut().find(|d| d.id == dashboard.id) {
                Some(old) => *old = dashboard.clone(),
                None if count >= MOST_DASHBOARDS => return Err(DashboardError::TooMany),
                None => kept.dashboards.push(dashboard.clone()),
            }
            if show || kept.shown.is_none() {
                kept.shown = Some(dashboard.id);
            }
            Ok(())
        })
    }

    /// Deletes the dashboard `id` of `machine`. When it was the one shown, the first
    /// left is shown instead.
    pub fn delete(&self, machine: &str, id: &str) -> Result<Kept, DashboardError> {
        self.change(machine, |kept| {
            let before = kept.dashboards.len();
            kept.dashboards.retain(|d| d.id != id);
            if kept.dashboards.len() == before {
                return Err(DashboardError::NotFound { id: id.to_owned() });
            }
            if kept.shown.as_deref() == Some(id) {
                kept.shown = kept.dashboards.first().map(|d| d.id.clone());
            }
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

    /// Reads `machine`'s file, lets `edit` change what it holds, and writes it back.
    fn change(
        &self,
        machine: &str,
        edit: impl FnOnce(&mut Kept) -> Result<(), DashboardError>,
    ) -> Result<Kept, DashboardError> {
        let folder = self.folder.as_deref().ok_or(DashboardError::NoFolder)?;
        // A writer that panicked left the file whole: each write replaces it at once.
        let _one_at_a_time = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = file_for(folder, machine);
        let mut kept = read(&path)?;
        edit(&mut kept)?;
        write(folder, &path, machine, &kept)?;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(kept)
    }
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

fn read(path: &Path) -> Result<Kept, DashboardError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Kept::default());
        }
        Err(error) => return Err(files("read", path, &error)),
    };
    let file: File = serde_json::from_str(&text).map_err(|error| DashboardError::Files {
        action: "read",
        path: path.display().to_string(),
        reason: error.to_string(),
    })?;
    Ok(file.kept)
}

/// Writes beside the file, then puts the new file in its place in one step.
fn write(folder: &Path, path: &Path, machine: &str, kept: &Kept) -> Result<(), DashboardError> {
    std::fs::create_dir_all(folder).map_err(|error| files("write", folder, &error))?;
    let file = File {
        version: VERSION,
        machine: machine.to_owned(),
        kept: kept.clone(),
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
    Ok(dashboard)
}

fn check_node(node: &mut Node, depth: usize, ids: &mut Vec<String>) -> Result<(), DashboardError> {
    if depth > DEEPEST {
        return Err(invalid(format!("splits may nest at most {DEEPEST} deep")));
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
                check_panel(panel, ids)?;
            }
        }
    }
    Ok(())
}

fn check_panel(panel: &Panel, ids: &mut Vec<String>) -> Result<(), DashboardError> {
    let id = panel.id();
    check_id("a panel", id)?;
    if ids.iter().any(|seen| seen == id) {
        return Err(invalid(format!("two panels have the id {id:?}")));
    }
    ids.push(id.to_owned());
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
            Err(invalid(format!("splits may nest at most {DEEPEST} deep")))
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
}
