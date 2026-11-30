//! A dashboard written back into the Foxglove layout it was opened from.
//!
//! Saving changes the original file in place rather than writing a new one, so that what
//! did not change is written as it was, byte for byte, and nothing the dashboard does not
//! show is lost:
//!
//! - A panel whose settings changed has only what the dashboard shows rewritten in its
//!   settings ([`crate::kinds`]); a new panel gets an id and settings of its own; a panel
//!   taken out of the dashboard has its settings taken out of the file.
//! - Any part of the dashboard that holds the same panels, arranged the same way, as a
//!   part opened from the file is written as that part of the file was, with only its
//!   shares and the tab shown brought up to date. So a dashboard that was resized, or
//!   whose plots changed, keeps everything else exactly.
//! - A part that was rearranged is written anew: a split of several as splits in two, a
//!   stack of several panels as a Tab panel. Panels the dashboard does not show that sat
//!   in such a part are put back beside the panel they were beside, as they were; when
//!   that panel is gone, they are gathered in a column at the right.
//! - A Tab panel's tabs are written from the dashboard's: their titles, what each holds
//!   (each tiling written as the top one is), and the tab shown, with the rest of its
//!   settings kept. A tab that holds nothing the dashboard shows gets back what it held.

use std::collections::{BTreeSet, HashMap, HashSet};

use disrupt_dashboards::{Dashboard, Direction, Node, Panel};

use crate::json::{Number, Object, Value};
use crate::kinds::{self, TAB};
use crate::layout::{Layout, LayoutError, panel_type};
use crate::open::{self, Anchor, Lever, Made, Place, Projection, Shown, Side};

/// `dashboard` as a Foxglove layout: written into `original`, the layout it was opened
/// from, when there is one, else into a layout of its own.
///
/// `dashboard` must be one the app can show ([`disrupt_dashboards::check`]); its id and
/// name are not written, since a layout file has neither.
pub fn save(dashboard: &Dashboard, original: Option<&Layout>) -> Result<Layout, LayoutError> {
    let dashboard = disrupt_dashboards::check(dashboard.clone())?;
    let empty = Layout::empty();
    let base = original.unwrap_or(&empty);
    let projection = open::project(base, &dashboard.id, &dashboard.name)?;
    let mut saver = Saver::new(base, &projection);
    saver.settings(&dashboard);
    saver.variables(&dashboard);
    saver.scripts(&dashboard);
    let top = dashboard.layout.as_ref().map(|node| saver.emit(node));
    saver.write_tabs();
    let top = saver.keep_groups(top);
    saver.finish(top)
}

/// A Tab panel's tabs as the dashboard has them, to write into its settings.
struct TabWrite {
    /// Its id in the file.
    id: String,
    /// Each tab's title and tiling.
    pages: Vec<(String, Option<Value>)>,
    active: usize,
}

struct Saver<'a> {
    base: &'a Layout,
    projection: &'a Projection,
    /// The file being written.
    work: Object,
    /// Each panel of the dashboard's id in the file.
    layout_ids: HashMap<String, String>,
    /// Every id the file names, so that a new one is new.
    taken: HashSet<String>,
    /// The ids of panels opened from the file that the dashboard no longer has, which
    /// saving takes out.
    leaving: HashSet<String>,
    /// The parts opened from the file, by the panels they hold and how.
    index: HashMap<String, &'a Made>,
    /// The splits opened from the file.
    splits: Vec<&'a Made>,
    /// The panels opened from the file, by their dashboard ids.
    shown: HashMap<&'a str, &'a Shown>,
    /// The Tab panels' tabs to write, once every tiling has been read from the file.
    tabs: Vec<TabWrite>,
}

impl<'a> Saver<'a> {
    fn new(base: &'a Layout, projection: &'a Projection) -> Self {
        let shown: HashMap<&str, &Shown> = projection
            .shown
            .iter()
            .map(|s| (s.dashboard.as_str(), s))
            .collect();
        let mut saver = Self {
            base,
            projection,
            work: base.json().clone(),
            layout_ids: HashMap::new(),
            taken: open::every_id(base),
            leaving: HashSet::new(),
            index: HashMap::new(),
            splits: Vec::new(),
            shown,
            tabs: Vec::new(),
        };
        let mut index = HashMap::new();
        let mut splits = Vec::new();
        let tops = projection.made.iter();
        let pages = projection
            .pages
            .values()
            .flat_map(|held| held.pages.iter().filter_map(|(_, made)| made.as_ref()));
        for made in tops.chain(pages) {
            made.walk(&mut |part| {
                index.insert(saver.made_key(part), part);
                if matches!(part, Made::Split { .. }) {
                    splits.push(part);
                }
            });
        }
        saver.index = index;
        saver.splits = splits;
        saver
    }

    /// What a part holds and how, by the panels' ids in the file: equal for a part of the
    /// dashboard and a part opened from the file when one stands for the other.
    fn made_key(&self, made: &Made) -> String {
        match made {
            Made::Split {
                direction,
                children,
                ..
            } => split_key(*direction, children.iter().map(|c| self.made_key(c))),
            Made::Stack { panels, .. } => stack_key(panels.iter().map(|p| {
                self.shown
                    .get(p.as_str())
                    .map_or("", |s| s.foxglove.as_str())
            })),
        }
    }

    fn node_key(&self, node: &Node) -> String {
        match node {
            Node::Split {
                direction,
                children,
                ..
            } => split_key(*direction, children.iter().map(|c| self.node_key(c))),
            Node::Tabs { panels, .. } => stack_key(
                panels
                    .iter()
                    .map(|p| self.layout_ids.get(p.id()).map_or("", String::as_str)),
            ),
        }
    }

    fn configs(&self) -> Option<&Object> {
        self.work.get("configById").and_then(Value::as_object)
    }

    /// The panels' settings, made if the file has none.
    fn configs_mut(&mut self) -> Option<&mut Object> {
        if self.configs().is_none() {
            self.work.insert("configById", Value::Object(Object::new()));
        }
        self.work
            .get_mut("configById")
            .and_then(Value::as_object_mut)
    }

    /// Gives each panel of `dashboard` its id in the file, and writes the settings of
    /// those that are new or changed.
    /// The dashboard's variables, as `globalVariables`: as the file wrote them where they
    /// did not change. A layout with no variables gets none written unless it has some.
    fn variables(&mut self, dashboard: &Dashboard) {
        let before = self.base.json().get("globalVariables");
        if dashboard.global_variables.is_empty() && before.is_none() {
            return;
        }
        let value = serde_json::Value::Object(dashboard.global_variables.clone());
        let written = crate::convert::merged(&value, before);
        self.work.insert("globalVariables", written);
    }

    /// The dashboard's user scripts, as `userNodes`: as the file wrote them where they did
    /// not change, and those the dashboard could not open (no name or no code) kept.
    fn scripts(&mut self, dashboard: &Dashboard) {
        let before = self.base.json().get("userNodes");
        let kept: Vec<(String, serde_json::Value)> = match before {
            Some(Value::Object(scripts)) => scripts
                .iter()
                .filter(|(id, script)| {
                    let runs = match script {
                        Value::Object(s) => {
                            matches!(s.get("name"), Some(Value::String(_)))
                                && matches!(s.get("sourceCode"), Some(Value::String(_)))
                        }
                        _ => false,
                    };
                    !runs && !dashboard.user_nodes.contains_key(*id)
                })
                .map(|(id, script)| (id.to_owned(), crate::convert::to_serde(script)))
                .collect(),
            _ => Vec::new(),
        };
        if dashboard.user_nodes.is_empty() && kept.is_empty() && before.is_none() {
            return;
        }
        let mut all = dashboard.user_nodes.clone();
        all.extend(kept);
        let value = serde_json::Value::Object(all);
        let written = crate::convert::merged(&value, before);
        self.work.insert("userNodes", written);
    }

    fn settings(&mut self, dashboard: &Dashboard) {
        let panels = dashboard
            .layout
            .as_ref()
            .map(disrupt_dashboards::panels)
            .unwrap_or_default();
        let staying: HashSet<&str> = panels
            .iter()
            .filter_map(|panel| {
                let shown = self.shown.get(panel.id())?;
                kinds::same_kind(panel_type(&shown.foxglove), panel)
                    .then_some(shown.foxglove.as_str())
            })
            .collect();
        self.leaving = self
            .projection
            .shown
            .iter()
            .map(|shown| shown.foxglove.clone())
            .filter(|id| !staying.contains(id.as_str()))
            .collect();
        for panel in panels {
            let id = panel.id().to_owned();
            let opened = self.shown.get(id.as_str()).copied();
            let tab = matches!(panel, Panel::Tab { .. });
            match opened {
                Some(shown) if kinds::same_kind(panel_type(&shown.foxglove), panel) => {
                    // A Tab panel's settings are its tabs, written once they are.
                    if shown.panel != *panel && !tab {
                        let config = self.configs().and_then(|c| c.get(&shown.foxglove));
                        let updated = kinds::update_config(config, panel);
                        if let Some(configs) = self.configs_mut() {
                            configs.insert(shown.foxglove.clone(), updated);
                        }
                    }
                    self.layout_ids.insert(id, shown.foxglove.clone());
                }
                _ => {
                    let layout_id = self.new_id(kinds::foxglove_type(panel), &id);
                    if !tab && let Some(configs) = self.configs_mut() {
                        configs.insert(layout_id.clone(), kinds::new_config(panel));
                    }
                    self.layout_ids.insert(id, layout_id);
                }
            }
        }
    }

    /// A new id for a panel of type `kind`, after `wanted`. What follows its `!` is
    /// shared by no other id, so that opening the layout again gives the panel `wanted`
    /// as its id in the dashboard ([`open::open`]).
    fn new_id(&mut self, kind: &str, wanted: &str) -> String {
        let free = |saver: &Self, suffix: &str| {
            !saver.taken.contains(&format!("{kind}!{suffix}"))
                && !saver.taken.iter().any(|id| {
                    !saver.leaving.contains(id)
                        && id.split_once('!').is_some_and(|(_, s)| s == suffix)
                })
        };
        let mut suffix = wanted.to_owned();
        let mut n = 2;
        while !free(self, &suffix) {
            suffix = format!("{wanted}-{n}");
            n += 1;
        }
        let id = format!("{kind}!{suffix}");
        self.taken.insert(id.clone());
        id
    }

    /// The tiling for `node`: the part of the file it stands for, brought up to date, or
    /// a new one.
    fn emit(&mut self, node: &Node) -> Value {
        // A part written as the file wrote it may still hold Tab panels whose tabs changed.
        self.read_tabs(node);
        if let Some(made) = self.index.get(&self.node_key(node)).copied() {
            self.patch(node, made);
            if let Some(part) = at(&self.work, made.origin()) {
                return part.clone();
            }
        }
        match node {
            Node::Split {
                direction,
                children,
                sizes,
            } => {
                let reused = self.same_children(node);
                if let Some(made) = reused {
                    self.patch_shares(sizes, made);
                }
                let parts: Vec<Value> = children.iter().map(|child| self.emit(child)).collect();
                match reused.and_then(|made| self.around(made, &parts)) {
                    Some(value) => value,
                    None => chain(*direction, parts, sizes),
                }
            }
            Node::Tabs { panels, active } => match panels.as_slice() {
                [only] => Value::string(self.layout_id(only)),
                _ => self.new_tab(panels, *active),
            },
        }
    }

    /// The split opened from the file whose children hold the same panels as `node`'s, in
    /// the same order, however each child arranges them.
    fn same_children(&self, node: &Node) -> Option<&'a Made> {
        let Node::Split {
            direction,
            children,
            ..
        } = node
        else {
            return None;
        };
        let wanted: Vec<BTreeSet<String>> = children
            .iter()
            .map(|child| {
                let mut panels = Vec::new();
                panels_of(child, &mut panels);
                panels.iter().map(|p| self.layout_id(p)).collect()
            })
            .collect();
        self.splits.iter().copied().find(|made| match made {
            Made::Split {
                direction: d,
                children: theirs,
                ..
            } => {
                d == direction
                    && theirs.len() == wanted.len()
                    && theirs.iter().zip(&wanted).all(|(child, panels)| {
                        child
                            .panels()
                            .iter()
                            .map(|p| self.shown.get(p.as_str()).map_or("", |s| &s.foxglove))
                            .map(str::to_owned)
                            .collect::<BTreeSet<String>>()
                            == *panels
                    })
            }
            Made::Stack { .. } => false,
        })
    }

    /// The part of the file `made` came from, with its children's parts replaced by
    /// `parts`; none if a child's part is not inside it.
    fn around(&self, made: &Made, parts: &[Value]) -> Option<Value> {
        let Made::Split {
            children, origin, ..
        } = made
        else {
            return None;
        };
        let mut whole = at(&self.work, origin)?.clone();
        for (child, part) in children.iter().zip(parts) {
            let path = within(origin, child.origin())?;
            *down_mut(&mut whole, &path)? = part.clone();
        }
        Some(whole)
    }

    fn layout_id(&self, panel: &Panel) -> String {
        self.layout_ids.get(panel.id()).cloned().unwrap_or_default()
    }

    /// Brings the part of the file `made` came from up to date with `node`, which holds
    /// the same panels the same way: its shares. (A stack opened from a file holds one
    /// panel, so it has no tab shown to bring up to date.)
    fn patch(&mut self, node: &Node, made: &Made) {
        if let (
            Node::Split {
                sizes, children, ..
            },
            Made::Split {
                sizes: before,
                children: made_children,
                levers,
                ..
            },
        ) = (node, made)
        {
            self.write_shares(sizes, before, levers);
            for (child, made_child) in children.iter().zip(made_children) {
                self.patch(child, made_child);
            }
        }
    }

    /// Brings the shares of the split `made` came from up to date with `sizes`.
    fn patch_shares(&mut self, sizes: &[f64], made: &Made) {
        if let Made::Split {
            sizes: before,
            levers,
            ..
        } = made
        {
            self.write_shares(sizes, before, levers);
        }
    }

    /// Writes the share of each binary split in `levers` that `sizes` changed from
    /// `before`.
    fn write_shares(&mut self, sizes: &[f64], before: &[f64], levers: &[Lever]) {
        for lever in levers {
            // Compared as written, so that the noise of floating point is no change.
            let now = percent(share(sizes, lever.start, lever.mid, lever.end));
            let then = percent(share(before, lever.start, lever.mid, lever.end));
            if now != then
                && let Some(Value::Object(split)) = at_mut(&mut self.work, &lever.at)
            {
                split.insert("splitPercentage", now);
            }
        }
    }

    /// A new Tab panel holding `panels` one to a tab.
    fn new_tab(&mut self, panels: &[Panel], active: usize) -> Value {
        let wanted = panels
            .first()
            .map_or("tabs".to_owned(), |p| format!("{}-tabs", p.id()));
        let id = self.new_id(TAB, &wanted);
        let tabs = panels
            .iter()
            .map(|panel| {
                let layout_id = self.layout_id(panel);
                let title = kinds::panel_name(panel_type(&layout_id));
                Value::Object(Object::from_iter([
                    ("title".to_owned(), Value::string(title)),
                    ("layout".to_owned(), Value::string(layout_id)),
                ]))
            })
            .collect();
        let config = Object::from_iter([
            ("activeTabIdx".to_owned(), kinds::count(active)),
            ("tabs".to_owned(), Value::Array(tabs)),
        ]);
        if let Some(configs) = self.configs_mut() {
            configs.insert(id.clone(), Value::Object(config));
        }
        Value::string(id)
    }

    /// `top` with every panel the dashboard does not show that it no longer reaches put
    /// back: beside the panel it was beside, or in a column at the right.
    fn keep_groups(&mut self, mut top: Option<Value>) -> Option<Value> {
        let mut reach = HashSet::new();
        if let Some(top) = &top {
            open::leaves(&self.work, top, &mut reach);
        }
        let mut gathered = Vec::new();
        // Outermost first, so that groups put back beside one panel nest as they did.
        for group in self.projection.groups.iter().rev() {
            let Some(part) = at(self.base.json(), &group.at).cloned() else {
                continue;
            };
            let mut inside = HashSet::new();
            open::leaves(self.base.json(), &part, &mut inside);
            if inside.iter().any(|id| reach.contains(id)) {
                continue;
            }
            let placed = match &group.anchor {
                Some(anchor) => self.put_beside(&mut top, anchor, &part, &reach),
                None => self.refill(&group.at, &part, &reach),
            };
            if !placed {
                gathered.push(part);
            }
            reach.extend(inside);
        }
        if gathered.is_empty() {
            return top;
        }
        gathered.reverse();
        let count = gathered.len();
        let column = chain(Direction::Column, gathered, &vec![1.0; count]);
        Some(match top {
            Some(top) => split(top, column, Direction::Row, Some(75.0)),
            None => column,
        })
    }

    /// Puts `part` back as all a Tab panel's tab holds, when `at` is a whole tab of a Tab
    /// panel the file still reaches and that tab now holds nothing; whether it did.
    fn refill(&mut self, at: &Place, part: &Value, reach: &HashSet<String>) -> bool {
        let Place::InTab { tab, index, path } = at else {
            return false;
        };
        if !path.is_empty() || !reach.contains(tab) {
            return false;
        }
        let Some(Value::Array(items)) = self
            .configs_mut()
            .and_then(|configs| configs.get_mut(tab))
            .and_then(Value::as_object_mut)
            .and_then(|config| config.get_mut("tabs"))
        else {
            return false;
        };
        let Some(item) = items.get_mut(*index).and_then(Value::as_object_mut) else {
            return false;
        };
        if item.get("layout").is_some_and(|l| *l != Value::Null) {
            return false;
        }
        item.insert("layout", part.clone());
        true
    }

    /// Puts `part` beside the panel `anchor` names, in `top` or in a tab of a Tab panel it
    /// reaches; whether that panel was found.
    fn put_beside(
        &mut self,
        top: &mut Option<Value>,
        anchor: &Anchor,
        part: &Value,
        reach: &HashSet<String>,
    ) -> bool {
        if top.as_mut().is_some_and(|top| wrap(top, anchor, part)) {
            return true;
        }
        let mut tabs: Vec<&String> = reach.iter().filter(|id| panel_type(id) == TAB).collect();
        tabs.sort();
        for tab in tabs {
            let Some(Value::Array(items)) = self
                .work
                .get_mut("configById")
                .and_then(Value::as_object_mut)
                .and_then(|configs| configs.get_mut(tab))
                .and_then(Value::as_object_mut)
                .and_then(|config| config.get_mut("tabs"))
            else {
                continue;
            };
            for item in items {
                if let Some(layout) = item.as_object_mut().and_then(|i| i.get_mut("layout"))
                    && wrap(layout, anchor, part)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Reads the tabs of every Tab panel in `node`'s stacks, as `tab_panel` does.
    fn read_tabs(&mut self, node: &Node) {
        match node {
            Node::Split { children, .. } => {
                for child in children {
                    self.read_tabs(child);
                }
            }
            Node::Tabs { panels, .. } => {
                for panel in panels {
                    self.tab_panel(panel);
                }
            }
        }
    }

    /// Reads the tabs of `panel`, if it is a Tab panel not read yet, to be written by
    /// `write_tabs`: each tab's tiling written as the top one is.
    fn tab_panel(&mut self, panel: &Panel) {
        let Panel::Tab { tabs, active, .. } = panel else {
            return;
        };
        let id = self.layout_id(panel);
        if self.tabs.iter().any(|write| write.id == id) {
            return;
        }
        // Claimed before its tabs are read, so a tab that holds it again cannot loop.
        self.tabs.push(TabWrite {
            id: id.clone(),
            pages: Vec::new(),
            active: *active,
        });
        let pages = tabs
            .iter()
            .map(|page| {
                let tiling = page.layout.as_ref().map(|node| self.emit(node));
                (page.title.clone(), tiling)
            })
            .collect();
        if let Some(write) = self.tabs.iter_mut().find(|write| write.id == id) {
            write.pages = pages;
        }
    }

    /// Writes every Tab panel's tabs into its settings, keeping what else they hold and,
    /// for each tab, what else its entry holds.
    fn write_tabs(&mut self) {
        for write in std::mem::take(&mut self.tabs) {
            let mut config = self
                .configs()
                .and_then(|c| c.get(&write.id))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let before = config
                .get("tabs")
                .and_then(Value::as_array)
                .map(<[Value]>::to_vec)
                .unwrap_or_default();
            let items = write
                .pages
                .into_iter()
                .enumerate()
                .map(|(n, (title, tiling))| {
                    let mut item = before
                        .get(n)
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    if item.get("title").and_then(Value::as_str) != Some(title.as_str()) {
                        item.insert("title", Value::string(title));
                    }
                    match tiling {
                        Some(tiling) => item.insert("layout", tiling),
                        // A tab written with no tiling at all stays so.
                        None if item.get("layout").is_none_or(|l| *l == Value::Null) => {}
                        None => item.insert("layout", Value::Null),
                    }
                    Value::Object(item)
                })
                .collect();
            config.insert("tabs", Value::Array(items));
            // Foxglove shows the first tab of one that names none.
            let shown = config
                .get("activeTabIdx")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            #[allow(clippy::cast_precision_loss)]
            let active = write.active as f64;
            if shown != active {
                config.insert("activeTabIdx", kinds::count(write.active));
            }
            if let Some(configs) = self.configs_mut() {
                configs.insert(write.id, Value::Object(config));
            }
        }
    }

    /// The file with `top` as its tiling, and without the settings of panels it no
    /// longer has.
    fn finish(mut self, top: Option<Value>) -> Result<Layout, LayoutError> {
        match top {
            Some(top) => self.work.insert("layout", top),
            None if self.work.contains_key("layout") => self.work.insert("layout", Value::Null),
            None => {}
        }
        let before = open::reachable(self.base.json());
        let now = open::reachable(&self.work);
        if let Some(configs) = self
            .work
            .get_mut("configById")
            .and_then(Value::as_object_mut)
        {
            for gone in before.difference(&now) {
                configs.remove(gone);
            }
        }
        let mut layout = self.base.clone();
        layout.replace(self.work)?;
        Ok(layout)
    }
}

fn split_key(direction: Direction, children: impl Iterator<Item = String>) -> String {
    let way = match direction {
        Direction::Row => 'r',
        Direction::Column => 'c',
    };
    format!("{way}({})", children.collect::<Vec<_>>().join(","))
}

fn stack_key<'k>(ids: impl Iterator<Item = &'k str>) -> String {
    // Quoted, so that no id can read as two.
    let quoted: Vec<String> = ids.map(|id| format!("{id:?}")).collect();
    format!("[{}]", quoted.join(","))
}

fn panels_of<'n>(node: &'n Node, panels: &mut Vec<&'n Panel>) {
    match node {
        Node::Split { children, .. } => {
            for child in children {
                panels_of(child, panels);
            }
        }
        Node::Tabs {
            panels: stacked, ..
        } => panels.extend(stacked),
    }
}

/// The share in percent the children `start..mid` have of the children `start..end`.
fn share(sizes: &[f64], start: usize, mid: usize, end: usize) -> f64 {
    let sum = |range: std::ops::Range<usize>| -> f64 {
        sizes.get(range).unwrap_or_default().iter().sum()
    };
    let whole = sum(start..end);
    if whole > 0.0 {
        sum(start..mid) / whole * 100.0
    } else {
        50.0
    }
}

/// A share in percent as a number, without the noise of floating point past the ninth
/// decimal place.
fn percent(value: f64) -> Value {
    let rounded = (value * 1e9).round() / 1e9;
    Value::Number(Number::from_f64(rounded).unwrap_or_else(|| Number::from_usize(50)))
}

/// A split in two as Foxglove writes one.
fn split(first: Value, second: Value, direction: Direction, percentage: Option<f64>) -> Value {
    let way = match direction {
        Direction::Row => "row",
        Direction::Column => "column",
    };
    let mut object = Object::from_iter([
        ("first".to_owned(), first),
        ("second".to_owned(), second),
        ("direction".to_owned(), Value::string(way)),
    ]);
    if let Some(percentage) = percentage {
        object.insert("splitPercentage", percent(percentage));
    }
    Value::Object(object)
}

/// `parts` sharing the room `direction`'s way by `sizes`, as splits in two: the first
/// part, then the rest.
fn chain(direction: Direction, mut parts: Vec<Value>, sizes: &[f64]) -> Value {
    if parts.len() < 2 {
        return parts.pop().unwrap_or(Value::Null);
    }
    let first = parts.remove(0);
    let rest = sizes.get(1..).unwrap_or_default();
    let percentage = share(sizes, 0, 1, sizes.len());
    split(
        first,
        chain(direction, parts, rest),
        direction,
        Some(percentage),
    )
}

/// Puts `part` beside the panel `anchor` names in `tiling`; whether it was there.
fn wrap(tiling: &mut Value, anchor: &Anchor, part: &Value) -> bool {
    match tiling {
        Value::String(id) if *id == anchor.panel => {
            let panel = std::mem::replace(tiling, Value::Null);
            let (first, second) = match anchor.side {
                Side::First => (part.clone(), panel),
                Side::Second => (panel, part.clone()),
            };
            *tiling = split(first, second, anchor.direction, anchor.percentage);
            true
        }
        Value::Object(halves) => ["first", "second"].into_iter().any(|side| {
            halves
                .get_mut(side)
                .is_some_and(|half| wrap(half, anchor, part))
        }),
        _ => false,
    }
}

/// The sides from `outer` down to `inner`, when `inner` is inside it.
fn within(outer: &Place, inner: &Place) -> Option<Vec<Side>> {
    let (outer_tiling, outer_path) = tiling_of(outer);
    let (inner_tiling, inner_path) = tiling_of(inner);
    if outer_tiling != inner_tiling {
        return None;
    }
    inner_path.strip_prefix(outer_path).map(<[Side]>::to_vec)
}

/// Which tiling `place` is in (the top one, or a tab of a Tab panel), and where in it.
fn tiling_of(place: &Place) -> (Option<(&str, usize)>, &[Side]) {
    match place {
        Place::Top(path) => (None, path),
        Place::InTab { tab, index, path } => (Some((tab, *index)), path),
    }
}

/// The part of `tiling` down these sides.
fn down_mut<'v>(tiling: &'v mut Value, path: &[Side]) -> Option<&'v mut Value> {
    let mut part = tiling;
    for side in path {
        part = part.as_object_mut()?.get_mut(side.key())?;
    }
    Some(part)
}

/// The part of the tiling at `place` in the file `root`.
fn at<'v>(root: &'v Object, place: &Place) -> Option<&'v Value> {
    let (mut part, path) = match place {
        Place::Top(path) => (root.get("layout")?, path),
        Place::InTab { tab, index, path } => {
            let config = root.get("configById")?.as_object()?.get(tab)?.as_object()?;
            let item = config.get("tabs")?.as_array()?.get(*index)?.as_object()?;
            (item.get("layout")?, path)
        }
    };
    for side in path {
        part = part.as_object()?.get(side.key())?;
    }
    Some(part)
}

fn at_mut<'v>(root: &'v mut Object, place: &Place) -> Option<&'v mut Value> {
    let (mut part, path) = match place {
        Place::Top(path) => (root.get_mut("layout")?, path),
        Place::InTab { tab, index, path } => {
            let config = root
                .get_mut("configById")?
                .as_object_mut()?
                .get_mut(tab)?
                .as_object_mut()?;
            let Value::Array(items) = config.get_mut("tabs")? else {
                return None;
            };
            (
                items.get_mut(*index)?.as_object_mut()?.get_mut("layout")?,
                path,
            )
        }
    };
    for side in path {
        part = part.as_object_mut()?.get_mut(side.key())?;
    }
    Some(part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open::open;

    fn layout(text: &str) -> Layout {
        Layout::read(text).expect("a layout")
    }

    fn dashboard_of(layout: &Layout) -> Dashboard {
        open(layout, "d", "Bench").expect("opened").dashboard
    }

    fn saved(dashboard: &Dashboard, original: &Layout) -> String {
        save(dashboard, Some(original)).expect("saved").write()
    }

    fn generic(id: &str, panel_type: &str, config: serde_json::Value) -> Panel {
        Panel::Generic {
            id: id.to_owned(),
            panel_type: panel_type.to_owned(),
            config,
        }
    }

    fn scene(id: &str) -> Panel {
        generic(id, "3D", serde_json::json!({}))
    }

    fn log(id: &str) -> Panel {
        generic(id, "RosOut", serde_json::json!({}))
    }

    /// The Tab panel at the top of `dashboard`, to change.
    fn top_tab(dashboard: &mut Dashboard) -> &mut Panel {
        match &mut dashboard.layout {
            Some(Node::Tabs { panels, .. }) => &mut panels[0],
            _ => panic!("a stack at the top"),
        }
    }

    /// What tab `page` of the Tab panel `panel` holds, to change.
    fn page_of(panel: &mut Panel, page: usize) -> &mut Node {
        match panel {
            Panel::Tab { tabs, .. } => tabs[page].layout.as_mut().expect("a full tab"),
            _ => panic!("a Tab panel"),
        }
    }

    fn tabs(panels: Vec<Panel>, active: usize) -> Node {
        Node::Tabs { panels, active }
    }

    const SPLIT: &str = r#"{
  "configById": {
    "Plot!p": {
      "paths": [
        {
          "value": "/a.x",
          "enabled": true
        }
      ],
      "showLegend": false
    },
    "Teleop!t": [
      "/cmd_vel"
    ]
  },
  "layout": {
    "first": "3D!s",
    "second": {
      "first": "Plot!p",
      "second": "Teleop!t",
      "direction": "column",
      "splitPercentage": 40
    },
    "direction": "row",
    "splitPercentage": 66.6
  }
}"#;

    #[test]
    fn save_should_give_back_the_file_when_nothing_changed() {
        let original = layout(SPLIT);

        assert_eq!(saved(&dashboard_of(&original), &original), SPLIT);
    }

    #[test]
    fn save_should_write_a_new_share_and_nothing_else() {
        let original = layout(SPLIT);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { sizes, .. }) = &mut dashboard.layout {
            *sizes = vec![0.5, 0.5];
        }

        assert_eq!(
            saved(&dashboard, &original),
            SPLIT.replace("\"splitPercentage\": 66.6", "\"splitPercentage\": 50")
        );
    }

    #[test]
    fn save_should_write_the_share_of_a_split_merged_from_the_second_side() {
        let text = r#"{
  "layout": {
    "first": "3D!a",
    "second": {
      "first": "3D!b",
      "second": "3D!c",
      "direction": "row",
      "splitPercentage": 25
    },
    "direction": "row",
    "splitPercentage": 60
  }
}"#;
        let original = layout(text);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { sizes, .. }) = &mut dashboard.layout {
            *sizes = vec![0.6, 0.2, 0.2];
        }

        assert_eq!(
            saved(&dashboard, &original),
            text.replace("\"splitPercentage\": 25", "\"splitPercentage\": 50")
        );
    }

    #[test]
    fn save_should_rewrite_only_what_a_plot_shows() {
        let original = layout(SPLIT);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { children, .. }) = &mut dashboard.layout
            && let Some(Node::Tabs { panels, .. }) = children.get_mut(1)
        {
            panels[0] = generic(
                "p",
                "Plot",
                serde_json::json!({"paths": [{"value": "/b.y", "enabled": true}],
                "showLegend": false}),
            );
        }

        let written = saved(&dashboard, &original);

        assert_eq!(written, SPLIT.replace("/a.x", "/b.y"));
    }

    #[test]
    fn save_should_put_a_panel_not_shown_back_beside_the_panel_it_was_beside() {
        let original = layout(SPLIT);
        let mut dashboard = dashboard_of(&original);
        // The plot moves to the left of the scene, keeping its share: the split is
        // rearranged.
        if let Some(Node::Split { children, .. }) = &mut dashboard.layout {
            children.swap(0, 1);
        }

        let written = layout(&saved(&dashboard, &original));

        let plot_beside_teleop = r#"{"first": "Plot!p", "second": "Teleop!t", "direction":
            "column", "splitPercentage": 40}"#;
        let expected = format!(
            r#"{{"first": {plot_beside_teleop}, "second": "3D!s", "direction": "row",
            "splitPercentage": 66.6}}"#
        );
        assert_eq!(
            written.json().get("layout"),
            layout(&format!(r#"{{"layout": {expected}}}"#))
                .json()
                .get("layout")
        );
    }

    #[test]
    fn save_should_put_a_panel_not_shown_back_beside_its_neighbour_in_a_new_tab_panel() {
        let original = layout(SPLIT);
        let mut dashboard = dashboard_of(&original);
        let plot = dashboard
            .layout
            .as_ref()
            .and_then(|l| {
                disrupt_dashboards::panels(l)
                    .into_iter()
                    .find(|p| p.id() == "p")
            })
            .cloned()
            .expect("the plot");
        dashboard.layout = Some(tabs(vec![scene("s"), plot], 0));

        let written = save(&dashboard, Some(&original)).expect("saved");

        let tab = written.tab("Tab!s-tabs").expect("a new Tab panel");
        assert_eq!(
            tab.tabs.get(1).and_then(|t| t.layout.clone()),
            layout(
                r#"{"layout": {"first": "Plot!p", "second": "Teleop!t", "direction":
                "column", "splitPercentage": 40}}"#
            )
            .tiling()
            .cloned()
        );
    }

    #[test]
    fn save_should_put_a_panel_not_shown_back_beside_its_neighbour_taken_out_of_a_tab() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"tabs": [{"title": "A", "layout": "3D!a"},
            {"title": "B", "layout": {"first": "3D!b", "second": "Teleop!x", "direction":
            "row", "splitPercentage": 70}}]}, "Teleop!x": []}, "layout": "Tab!t"}"#,
        );
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(Node::Split {
            direction: Direction::Column,
            children: vec![tabs(vec![scene("a")], 0), tabs(vec![scene("b")], 0)],
            sizes: vec![0.5, 0.5],
        });

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Teleop!x": []}, "layout": {"first": "3D!a", "second":
                {"first": "3D!b", "second": "Teleop!x", "direction": "row",
                "splitPercentage": 70}, "direction": "column", "splitPercentage": 50}}"#
            )
        );
    }

    #[test]
    fn save_should_add_no_tiling_to_a_layout_that_had_none() {
        let text = r#"{"configById": {"3D!a": {}}}"#;
        let original = layout(text);

        assert_eq!(saved(&dashboard_of(&original), &original), text);
    }

    #[test]
    fn save_should_gather_panels_not_shown_whose_neighbour_is_gone() {
        let original = layout(SPLIT);
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(tabs(vec![scene("s")], 0));

        let written = layout(&saved(&dashboard, &original));

        assert_eq!(
            (
                written.json().get("layout"),
                written.panel_ids().collect::<Vec<_>>()
            ),
            (
                layout(
                    r#"{"layout": {"first": "3D!s", "second": "Teleop!t", "direction": "row",
                    "splitPercentage": 75}}"#
                )
                .json()
                .get("layout"),
                vec!["Teleop!t"]
            )
        );
    }

    #[test]
    fn save_should_give_a_new_panel_an_id_and_settings_of_its_own() {
        let original = layout(r#"{"configById": {}, "layout": "3D!s"}"#);
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(Node::Split {
            direction: Direction::Column,
            children: vec![
                tabs(vec![scene("s")], 0),
                tabs(
                    vec![Panel::Camera {
                        id: "cam".to_owned(),
                        camera: "/image".to_owned(),
                    }],
                    0,
                ),
            ],
            sizes: vec![0.25, 0.75],
        });

        let written = layout(&saved(&dashboard, &original));

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Image!cam": {"imageMode": {"imageTopic": "/image"}}},
                "layout": {"first": "3D!s", "second": "Image!cam", "direction": "column",
                "splitPercentage": 25}}"#
            )
        );
    }

    #[test]
    fn save_should_not_reuse_an_id_the_file_already_names() {
        let original = layout(r#"{"configById": {"3D!n": {}}, "layout": "RosOut!l"}"#);
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
            layout: Some(tabs(vec![log("l"), scene("n")], 0)),
        };

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written.panel_ids().collect::<Vec<_>>(),
            ["3D!n", "3D!n-2", "Tab!l-tabs"]
        );
    }

    #[test]
    fn save_should_not_give_a_new_panel_what_follows_the_bang_of_another() {
        let original = layout(
            r#"{"configById": {"Gauge!x-2": {}, "Teleop!x": []}, "layout": {"first":
            "Teleop!x", "second": "RosOut!l", "direction": "row"}}"#,
        );
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![log("l")], 0), tabs(vec![scene("x")], 0)],
            sizes: vec![0.5, 0.5],
        });

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written.panel_ids().collect::<Vec<_>>(),
            ["Gauge!x-2", "Teleop!x", "3D!x-3"]
        );
    }

    #[test]
    fn save_should_take_out_the_settings_of_a_panel_taken_out() {
        let original = layout(
            r#"{"configById": {"3D!s": {"followTf": "a"}, "RosOut!l": {}, "Orphan!o": {}},
            "layout": {"first": "3D!s", "second": "RosOut!l", "direction": "row"}}"#,
        );
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(tabs(vec![log("l")], 0));

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written.panel_ids().collect::<Vec<_>>(),
            ["RosOut!l", "Orphan!o"]
        );
    }

    #[test]
    fn save_should_treat_a_panel_of_another_kind_under_an_old_id_as_new() {
        let original = layout(r#"{"configById": {"3D!s": {"followTf": "a"}}, "layout": "3D!s"}"#);
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(tabs(vec![log("s")], 0));

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(r#"{"configById": {"RosOut!s": {}}, "layout": "RosOut!s"}"#)
        );
    }

    #[test]
    fn save_should_set_the_tab_shown_in_a_tab_panel() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title": "A", "layout":
            "3D!a"}, {"title": "B", "layout": "3D!b"}]}}, "layout": "Tab!t"}"#,
        );
        let mut dashboard = dashboard_of(&original);
        if let Panel::Tab { active, .. } = top_tab(&mut dashboard) {
            *active = 1;
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written.write(),
            original
                .write()
                .replace("\"activeTabIdx\": 0", "\"activeTabIdx\": 1")
        );
    }

    #[test]
    fn save_should_leave_a_tab_panel_that_names_no_tab_shown_as_it_was() {
        let text = r#"{"configById": {"Tab!t": {"tabs": [{"title": "A", "layout": "3D!a"},
            {"title": "B", "layout": "3D!b"}]}}, "layout": "Tab!t"}"#;
        let original = layout(text);

        assert_eq!(saved(&dashboard_of(&original), &original), text);
    }

    #[test]
    fn save_should_make_a_stack_of_several_a_new_tab_panel_titled_by_its_panels() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title": "Arm",
            "layout": "3D!a"}, {"title": "Base", "layout": "3D!b"}]}}, "layout": "Tab!t"}"#,
        );
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(tabs(vec![scene("b"), scene("a"), log("l")], 2));

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"RosOut!l": {}, "Tab!b-tabs": {"activeTabIdx": 2, "tabs":
                [{"title": "3D", "layout": "3D!b"}, {"title": "3D", "layout": "3D!a"},
                {"title": "Log", "layout": "RosOut!l"}]}}, "layout": "Tab!b-tabs"}"#
            )
        );
    }

    #[test]
    fn save_should_keep_a_tab_panels_arrangement_when_its_panels_stay() {
        let text = r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title": "A",
            "layout": {"first": "3D!a", "second": "Teleop!x", "direction": "row"}}, {"title":
            "B", "layout": "3D!b"}]}}, "layout": {"first": "Tab!t", "second": "RosOut!l",
            "direction": "column"}}"#;
        let original = layout(text);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { sizes, .. }) = &mut dashboard.layout {
            *sizes = vec![0.3, 0.7];
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        let mut expected = original.json().clone();
        if let Some(Value::Object(top)) = expected.get_mut("layout") {
            top.insert("splitPercentage", percent(30.0));
        }
        assert_eq!(written.json(), &expected);
    }

    const IN_PLACE: &str = r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title":
        "Cams", "layout": {"first": "3D!a", "second": "RosOut!b", "direction": "row"}},
        {"title": "Spare"}]}}, "layout": {"first": "Tab!t", "second": "3D!c", "direction":
        "column"}}"#;

    #[test]
    fn save_should_rewrite_only_the_tab_whose_panels_were_rearranged() {
        let original = layout(IN_PLACE);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { children, .. }) = &mut dashboard.layout
            && let Some(Node::Tabs { panels, .. }) = children.get_mut(0)
            && let Node::Split { children, .. } = page_of(&mut panels[0], 0)
        {
            children.swap(0, 1);
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title": "Cams",
                "layout": {"first": "RosOut!b", "second": "3D!a", "direction": "row",
                "splitPercentage": 50}}, {"title": "Spare"}]}}, "layout": {"first": "Tab!t",
                "second": "3D!c", "direction": "column"}}"#
            )
        );
    }

    #[test]
    fn save_should_keep_a_split_inside_a_tab_as_written_when_only_a_child_moved() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"tabs": [{"title": "T", "layout": {"first": "3D!a",
            "second": {"first": "3D!b", "second": {"first": "3D!c", "second": "3D!d",
            "direction": "row"}, "direction": "column"}, "direction": "row"}}]}},
            "layout": "Tab!t"}"#,
        );
        let mut dashboard = dashboard_of(&original);
        if let Node::Split { children, .. } = page_of(top_tab(&mut dashboard), 0)
            && let Some(Node::Split { children, .. }) = children.get_mut(1)
            && let Some(Node::Split { children, .. }) = children.get_mut(1)
        {
            children.swap(0, 1);
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Tab!t": {"tabs": [{"title": "T", "layout": {"first":
                "3D!a", "second": {"first": "3D!b", "second": {"first": "3D!d", "second":
                "3D!c", "direction": "row", "splitPercentage": 50}, "direction": "column"},
                "direction": "row"}}]}}, "layout": "Tab!t"}"#
            )
        );
    }

    #[test]
    fn save_should_gather_a_panel_not_shown_from_a_tab_panel_taken_out() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"tabs": [{"title": "T", "layout": {"first": "3D!a",
            "second": "Teleop!x", "direction": "row"}}]}, "3D!a": {}, "Teleop!x": []},
            "layout": {"first": "Tab!t", "second": "3D!b", "direction": "column"}}"#,
        );
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(tabs(vec![scene("b")], 0));

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Teleop!x": []}, "layout": {"first": "3D!b", "second":
                "Teleop!x", "direction": "row", "splitPercentage": 75}}"#
            )
        );
    }

    #[test]
    fn save_should_take_out_a_tab_panel_taken_out_of_the_dashboard() {
        let original = layout(IN_PLACE);
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = Some(Node::Split {
            direction: Direction::Row,
            children: vec![
                tabs(vec![scene("a")], 0),
                tabs(vec![scene("c")], 0),
                tabs(vec![log("b")], 0),
            ],
            sizes: vec![1.0, 1.0, 1.0],
        });

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            (
                written.panel_ids().any(|id| id == "Tab!t"),
                written.tiling().map(|t| t.panels())
            ),
            (false, Some(vec!["3D!a", "3D!c", "RosOut!b"]))
        );
    }

    const NESTED: &str = r#"{
  "configById": {},
  "layout": {
    "direction": "row",
    "splitPercentage": 30,
    "first": "3D!a",
    "second": {
      "first": "RosOut!b",
      "second": "3D!c",
      "direction": "column"
    }
  }
}"#;

    #[test]
    fn save_should_rewrite_only_the_split_whose_children_moved() {
        let original = layout(NESTED);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split { children, .. }) = &mut dashboard.layout
            && let Some(Node::Split { children, .. }) = children.get_mut(1)
        {
            children.swap(0, 1);
        }

        assert_eq!(
            saved(&dashboard, &original),
            NESTED.replace(
                "\"first\": \"RosOut!b\",\n      \"second\": \"3D!c\",\n      \"direction\": \
                 \"column\"",
                "\"first\": \"3D!c\",\n      \"second\": \"RosOut!b\",\n      \"direction\": \
                 \"column\",\n      \"splitPercentage\": 50"
            )
        );
    }

    #[test]
    fn save_should_write_the_share_of_a_split_whose_children_moved_and_resized() {
        let original = layout(NESTED);
        let mut dashboard = dashboard_of(&original);
        if let Some(Node::Split {
            children, sizes, ..
        }) = &mut dashboard.layout
        {
            *sizes = vec![0.5, 0.5];
            if let Some(Node::Split { children, .. }) = children.get_mut(1) {
                children.swap(0, 1);
            }
        }

        let written = saved(&dashboard, &original);

        assert_eq!(
            layout(&written).json().get("layout"),
            layout(
                r#"{"layout": {"direction": "row", "splitPercentage": 50, "first": "3D!a",
                "second": {"first": "3D!c", "second": "RosOut!b", "direction": "column",
                "splitPercentage": 50}}}"#
            )
            .json()
            .get("layout")
        );
    }

    #[test]
    fn save_should_rewrite_only_the_split_inside_a_tab_whose_children_moved() {
        let original = layout(
            r#"{"configById": {"Tab!t": {"tabs": [{"title": "All", "layout": {"first": "3D!a",
            "second": {"first": "3D!b", "second": "3D!c", "direction": "column"}, "direction":
            "row"}}]}}, "layout": "Tab!t"}"#,
        );
        let mut dashboard = dashboard_of(&original);
        if let Node::Split { children, .. } = page_of(top_tab(&mut dashboard), 0)
            && let Some(Node::Split { children, .. }) = children.get_mut(1)
        {
            children.swap(0, 1);
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Tab!t": {"tabs": [{"title": "All", "layout": {"first":
                "3D!a", "second": {"first": "3D!c", "second": "3D!b", "direction": "column",
                "splitPercentage": 50}, "direction": "row"}}]}}, "layout": "Tab!t"}"#
            )
        );
    }

    #[test]
    fn save_should_split_several_children_in_two_from_the_left() {
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
            layout: Some(Node::Split {
                direction: Direction::Row,
                children: vec![
                    tabs(vec![scene("a")], 0),
                    tabs(vec![scene("b")], 0),
                    tabs(vec![scene("c")], 0),
                ],
                sizes: vec![0.5, 0.25, 0.25],
            }),
        };

        let written = save(&dashboard, None).expect("saved");

        assert_eq!(
            written.json().get("layout"),
            layout(
                r#"{"layout": {"first": "3D!a", "second": {"first": "3D!b", "second": "3D!c",
                "direction": "row", "splitPercentage": 50}, "direction": "row",
                "splitPercentage": 50}}"#
            )
            .json()
            .get("layout")
        );
    }

    #[test]
    fn save_should_write_a_new_layout_as_foxglove_exports_one() {
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
            layout: Some(tabs(vec![scene("a")], 0)),
        };

        assert_eq!(
            save(&dashboard, None).expect("saved").write(),
            "{\n  \"configById\": {\n    \"3D!a\": {}\n  },\n  \"globalVariables\": {},\n  \
             \"userNodes\": {},\n  \"playbackConfig\": {\n    \"speed\": 1\n  },\n  \
             \"layout\": \"3D!a\"\n}"
        );
    }

    #[test]
    fn save_should_empty_the_tiling_of_an_emptied_dashboard() {
        let original = layout(r#"{"configById": {"3D!a": {}}, "layout": "3D!a"}"#);
        let mut dashboard = dashboard_of(&original);
        dashboard.layout = None;

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(written, layout(r#"{"configById": {}, "layout": null}"#));
    }

    #[test]
    fn save_should_keep_a_layout_of_panels_none_shown_when_the_dashboard_is_empty() {
        let text = r#"{"configById": {"Teleop!a": [], "Gauge!b": 7}, "layout": {"first":
            "Teleop!a", "second": "Gauge!b", "direction": "row", "splitPercentage": 30}}"#;
        let original = layout(text);

        let written = save(&dashboard_of(&original), Some(&original)).expect("saved");

        assert_eq!(written.write(), text);
    }

    #[test]
    fn save_should_refuse_a_dashboard_the_app_could_not_show() {
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
            layout: Some(tabs(vec![scene("a"), scene("a")], 0)),
        };

        assert!(matches!(
            save(&dashboard, None),
            Err(LayoutError::Dashboard(_))
        ));
    }

    #[test]
    fn save_should_write_a_tabs_new_title_and_a_tab_added_and_keep_the_rest() {
        let text = r#"{"configById": {"Tab!t": {"activeTabIdx": 0, "tabs": [{"title": "A",
            "layout": "3D!a", "note": "kept"}], "extra": 1}}, "layout": "Tab!t"}"#;
        let original = layout(text);
        let mut dashboard = dashboard_of(&original);
        if let Panel::Tab { tabs, active, .. } = top_tab(&mut dashboard) {
            tabs[0].title = "Arm".to_owned();
            tabs.push(disrupt_dashboards::Page {
                title: "Wrist".to_owned(),
                layout: None,
            });
            *active = 1;
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written,
            layout(
                r#"{"configById": {"Tab!t": {"activeTabIdx": 1, "tabs": [{"title": "Arm",
                "layout": "3D!a", "note": "kept"}, {"title": "Wrist"}], "extra": 1}},
                "layout": "Tab!t"}"#
            )
        );
    }

    #[test]
    fn save_should_write_a_new_tab_panel_with_what_its_tabs_hold() {
        let inside = Node::Split {
            direction: Direction::Row,
            children: vec![tabs(vec![scene("a")], 0), tabs(vec![log("b")], 0)],
            sizes: vec![0.25, 0.75],
        };
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
            layout: Some(tabs(
                vec![Panel::Tab {
                    id: "t".to_owned(),
                    tabs: vec![
                        disrupt_dashboards::Page {
                            title: "Arm".to_owned(),
                            layout: Some(inside),
                        },
                        disrupt_dashboards::Page {
                            title: "Empty".to_owned(),
                            layout: None,
                        },
                    ],
                    active: 0,
                }],
                0,
            )),
        };

        let written = save(&dashboard, None).expect("saved");

        assert_eq!(
            written.json().get("configById"),
            layout(
                r#"{"configById": {"3D!a": {}, "RosOut!b": {}, "Tab!t": {"tabs": [{"title":
                "Arm", "layout": {"first": "3D!a", "second": "RosOut!b", "direction": "row",
                "splitPercentage": 25}}, {"title": "Empty"}]}}}"#
            )
            .json()
            .get("configById")
        );
        assert_eq!(dashboard_of(&written).layout, dashboard.layout);
    }

    #[test]
    fn save_should_give_a_tab_back_what_it_held_when_none_of_it_is_shown() {
        let text = r#"{"configById": {"Tab!t": {"tabs": [{"title": "A", "layout": "3D!a"},
            {"title": "B", "layout": {"first": "Gauge!x", "second": "Gauge!y", "direction":
            "row"}}]}, "Gauge!x": [], "Gauge!y": []}, "layout": "Tab!t"}"#;
        let original = layout(text);
        let mut dashboard = dashboard_of(&original);
        if let Panel::Tab { tabs, .. } = top_tab(&mut dashboard) {
            tabs[0].title = "Arm".to_owned();
        }

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written.json(),
            layout(&text.replace("\"A\"", "\"Arm\"")).json()
        );
    }

    #[test]
    fn save_should_write_only_the_setting_a_generic_panel_changed() {
        let text = r#"{"configById": {"Gauge!g": {"path": "/speed.data", "maxValue": 3.0,
            "colorMode": "colormap"}}, "layout": "Gauge!g"}"#;
        let original = layout(text);
        let mut dashboard = dashboard_of(&original);
        if let Panel::Generic { config, .. } = top_tab(&mut dashboard) {
            config["path"] = serde_json::json!("/speed.value");
        }

        // The settings changed are laid out again; the number keeps the file's `3.0`.
        assert_eq!(
            saved(&dashboard, &original),
            r#"{"configById": {"Gauge!g": {"path": "/speed.value", "maxValue": 3.0, "colorMode": "colormap"}}, "layout": "Gauge!g"}"#
        );
    }

    #[test]
    fn share_should_give_half_when_there_is_no_room_to_share() {
        assert_eq!(
            (share(&[0.5, 0.75, 0.25], 1, 2, 3), share(&[], 0, 1, 2)),
            (75.0, 50.0)
        );
    }

    const VARIABLES: &str = r#"{
  "configById": {
    "3D!a": {}
  },
  "globalVariables": {
    "speed": 1.0,
    "robot": "arm1",
    "goal": {
      "x": 2,
      "joints": [1e0, 2]
    }
  },
  "layout": "3D!a"
}"#;

    #[test]
    fn save_should_write_variables_back_as_the_file_wrote_them_when_unchanged() {
        let original = layout(VARIABLES);

        assert_eq!(saved(&dashboard_of(&original), &original), VARIABLES);
    }

    #[test]
    fn save_should_write_a_changed_variable_and_keep_the_rest_as_written() {
        let original = layout(VARIABLES);
        let mut dashboard = dashboard_of(&original);
        dashboard
            .global_variables
            .insert("speed".to_owned(), serde_json::json!(0.25));

        assert_eq!(
            saved(&dashboard, &original),
            VARIABLES.replace("\"speed\": 1.0", "\"speed\": 0.25")
        );
    }

    #[test]
    fn save_should_add_a_variable_after_those_the_file_wrote() {
        let original = layout(VARIABLES);
        let mut dashboard = dashboard_of(&original);
        dashboard
            .global_variables
            .insert("armed".to_owned(), serde_json::json!(true));

        let written = save(&dashboard, Some(&original)).expect("saved");

        let names: Vec<String> = written
            .variables()
            .into_iter()
            .map(|(name, _)| name.to_owned())
            .collect();
        assert_eq!(names, ["speed", "robot", "goal", "armed"]);
    }

    #[test]
    fn save_should_take_out_a_variable_the_dashboard_no_longer_has() {
        let original = layout(VARIABLES);
        let mut dashboard = dashboard_of(&original);
        dashboard.global_variables.remove("robot");

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written
                .json()
                .get("globalVariables")
                .map(crate::convert::to_serde),
            Some(serde_json::json!({"speed": 1.0, "goal": {"x": 2, "joints": [1.0, 2]}}))
        );
    }

    #[test]
    fn save_should_write_no_variables_into_a_layout_that_had_none_and_has_none() {
        let text = r#"{"configById": {"3D!a": {}}, "layout": "3D!a"}"#;
        let original = layout(text);

        assert_eq!(saved(&dashboard_of(&original), &original), text);
    }

    #[test]
    fn save_should_write_the_variables_of_a_new_layout() {
        let dashboard = Dashboard {
            id: "d".to_owned(),
            name: "Bench".to_owned(),
            global_variables: serde_json::json!({"speed": 2})
                .as_object()
                .cloned()
                .expect("an object"),
            user_nodes: serde_json::Map::new(),
            layout: Some(tabs(vec![scene("a")], 0)),
        };

        let written = save(&dashboard, None).expect("saved");

        assert_eq!(
            written
                .json()
                .get("globalVariables")
                .map(crate::convert::to_serde),
            Some(serde_json::json!({"speed": 2}))
        );
    }

    const SCRIPTS: &str = r#"{
  "configById": {
    "3D!a": {}
  },
  "userNodes": {
    "s1": {
      "name": "Doubled",
      "sourceCode": "export const output = \"/doubled\";"
    },
    "s2": {
      "name": "Broken"
    }
  },
  "layout": "3D!a"
}"#;

    #[test]
    fn save_should_write_user_scripts_back_as_the_file_wrote_them_when_unchanged() {
        let original = layout(SCRIPTS);

        assert_eq!(saved(&dashboard_of(&original), &original), SCRIPTS);
    }

    #[test]
    fn save_should_write_a_changed_script_and_keep_one_that_cannot_run() {
        let original = layout(SCRIPTS);
        let mut dashboard = dashboard_of(&original);
        dashboard.user_nodes.insert(
            "s1".to_owned(),
            serde_json::json!({"name": "Tripled", "sourceCode": "x"}),
        );

        assert_eq!(
            saved(&dashboard, &original),
            SCRIPTS
                .replace("\"Doubled\"", "\"Tripled\"")
                .replace("\"export const output = \\\"/doubled\\\";\"", "\"x\"")
        );
    }

    #[test]
    fn save_should_take_out_a_script_the_dashboard_deleted_and_add_a_new_one() {
        let original = layout(SCRIPTS);
        let mut dashboard = dashboard_of(&original);
        dashboard.user_nodes.remove("s1");
        dashboard.user_nodes.insert(
            "s3".to_owned(),
            serde_json::json!({"name": "New", "sourceCode": ""}),
        );

        let written = save(&dashboard, Some(&original)).expect("saved");

        assert_eq!(
            written
                .json()
                .get("userNodes")
                .map(crate::convert::to_serde),
            Some(serde_json::json!({
                "s3": {"name": "New", "sourceCode": ""},
                "s2": {"name": "Broken"},
            }))
        );
    }

    #[test]
    fn save_should_write_the_scripts_of_a_new_layout() {
        let mut dashboard =
            dashboard_of(&layout(r#"{"configById": {"3D!a": {}}, "layout": "3D!a"}"#));
        dashboard.user_nodes.insert(
            "s1".to_owned(),
            serde_json::json!({"name": "Doubled", "sourceCode": "y"}),
        );

        let written = save(&dashboard, None).expect("saved");

        assert_eq!(
            written
                .json()
                .get("userNodes")
                .map(crate::convert::to_serde),
            Some(serde_json::json!({"s1": {"name": "Doubled", "sourceCode": "y"}}))
        );
    }
}
