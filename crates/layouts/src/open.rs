//! A Foxglove layout turned into a dashboard.
//!
//! Foxglove splits the room in two at each step; a dashboard splits it among several. A
//! split whose side is split the same way again becomes one split of several children,
//! each with its share. Every panel becomes a stack of one tab, of its own kind or
//! generic (`kinds`). A `Tab` panel becomes the dashboard's Tab panel: each of its tabs
//! keeps its title and holds what it held, arranged the same way, and an empty tab stays
//! empty. A panel a dashboard cannot hold is left out and the split around it gives its
//! room to its sibling.
//!
//! Besides the dashboard, the pass remembers where in the file each part came from, so
//! that saving can change the file in place ([`crate::save`]).

use std::collections::{HashMap, HashSet};

use disrupt_dashboards::{DEEPEST, Dashboard, Direction, MOST_PANELS, Node, Page, Panel};

use crate::json::Value;
use crate::kinds::{self, Read, TAB};
use crate::layout::{Layout, LayoutError, Mosaic, Split, panel_type};
use crate::unshown::Unshown;

/// A Foxglove layout as a dashboard, and what of it the dashboard does not show.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// The dashboard, checked: the app can show it as it is.
    pub dashboard: Dashboard,
    /// For each panel of the dashboard, its id in the layout, in the dashboard's order.
    pub panels: Vec<(String, String)>,
    /// What the dashboard does not show, in the order met in the file. Empty when it shows
    /// everything.
    pub unshown: Vec<Unshown>,
}

/// Turns `layout` into a dashboard called `name` with the id `id`.
///
/// Panels get ids from their ids in the layout: the part after `!` when no other panel
/// shares it, else the whole id with `!` and anything else a dashboard id may not hold
/// written as `-` and `_`.
pub fn open(layout: &Layout, id: &str, name: &str) -> Result<Opened, LayoutError> {
    let projection = project(layout, id, name)?;
    let panels = projection
        .shown
        .iter()
        .map(|shown| (shown.dashboard.clone(), shown.foxglove.clone()))
        .collect();
    Ok(Opened {
        dashboard: projection.dashboard,
        panels,
        unshown: projection.unshown,
    })
}

/// Which side of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    First,
    Second,
}

impl Side {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Second => "second",
        }
    }
}

/// Where a part of a tiling is in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// In `layout`, down these sides from its root.
    Top(Vec<Side>),
    /// In `layout` of tab `index` of the Tab panel `tab`, down these sides.
    InTab {
        tab: String,
        index: usize,
        path: Vec<Side>,
    },
}

impl Place {
    fn child(&self, side: Side) -> Self {
        let mut place = self.clone();
        match &mut place {
            Self::Top(path) | Self::InTab { path, .. } => path.push(side),
        }
        place
    }
}

/// A share of the room to keep in step: the binary split at `at` divides the children
/// `start..end` of a dashboard's split at `mid`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lever {
    pub at: Place,
    pub start: usize,
    pub mid: usize,
    pub end: usize,
}

/// A part of the dashboard and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Made {
    Split {
        direction: Direction,
        children: Vec<Made>,
        sizes: Vec<f64>,
        /// The part of the file holding everything this split shows.
        origin: Place,
        levers: Vec<Lever>,
    },
    Stack {
        /// Dashboard ids.
        panels: Vec<String>,
        active: usize,
        origin: Place,
    },
}

impl Made {
    pub(crate) fn origin(&self) -> &Place {
        match self {
            Self::Split { origin, .. } | Self::Stack { origin, .. } => origin,
        }
    }

    fn widen(mut self, place: Place) -> Self {
        match &mut self {
            Self::Split { origin, .. } | Self::Stack { origin, .. } => *origin = place,
        }
        self
    }

    /// Its panels' dashboard ids, in order.
    pub(crate) fn panels(&self) -> Vec<String> {
        match self {
            Self::Stack { panels, .. } => panels.clone(),
            Self::Split { children, .. } => children.iter().flat_map(Self::panels).collect(),
        }
    }

    /// Itself and every part inside it.
    pub(crate) fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Self)) {
        visit(self);
        if let Self::Split { children, .. } = self {
            for child in children {
                child.walk(visit);
            }
        }
    }
}

/// Panels left out together, kept beside the panel they were beside.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Group {
    pub at: Place,
    pub anchor: Option<Anchor>,
}

/// Where a group was: on `side` of a split with the panel `panel` (a layout id) first on
/// the other side.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Anchor {
    pub panel: String,
    pub side: Side,
    pub direction: Direction,
    pub percentage: Option<f64>,
}

/// What a Tab panel's tabs hold, as opened.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pages {
    /// Each tab's title, and what it holds; none for a tab that shows nothing.
    pub pages: Vec<(String, Option<Made>)>,
    /// The tab shown.
    pub active: usize,
}

/// A panel the dashboard shows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub dashboard: String,
    pub foxglove: String,
    pub panel: Panel,
}

/// All the forward pass learns.
#[derive(Debug, Clone)]
pub(crate) struct Projection {
    pub dashboard: Dashboard,
    pub made: Option<Made>,
    pub unshown: Vec<Unshown>,
    pub shown: Vec<Shown>,
    pub groups: Vec<Group>,
    /// What each Tab panel's tabs hold, by the Tab panel's dashboard id.
    pub pages: HashMap<String, Pages>,
}

pub(crate) fn project(layout: &Layout, id: &str, name: &str) -> Result<Projection, LayoutError> {
    let mut builder = Builder::new(layout);
    let made = layout.tiling().and_then(|mosaic| {
        let top = Place::Top(Vec::new());
        let made = builder.node(mosaic, &top);
        if made.is_none() {
            builder.groups.push(Group {
                at: top,
                anchor: None,
            });
        }
        made
    });
    let made = made.map(|made| builder.limit(made, 1));
    builder.whole_layout();
    let panels: HashMap<&str, &Panel> = builder
        .shown
        .iter()
        .map(|s| (s.dashboard.as_str(), &s.panel))
        .collect();
    let global_variables = match layout.json().get("globalVariables") {
        Some(variables @ Value::Object(_)) => match crate::convert::to_serde(variables) {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        },
        _ => serde_json::Map::new(),
    };
    let user_nodes = user_nodes(layout);
    let dashboard = disrupt_dashboards::check(Dashboard {
        id: id.to_owned(),
        name: name.to_owned(),
        layout: made
            .as_ref()
            .map(|made| node_of(made, &panels, &builder.pages)),
        global_variables,
        user_nodes,
    })?;
    // A Tab panel is shown as what its tabs came to hold.
    let mut shown = builder.shown;
    if let Some(layout) = &dashboard.layout {
        let made_panels: HashMap<&str, &Panel> = disrupt_dashboards::panels(layout)
            .into_iter()
            .map(|p| (p.id(), p))
            .collect();
        for s in &mut shown {
            if matches!(s.panel, Panel::Tab { .. })
                && let Some(panel) = made_panels.get(s.dashboard.as_str())
            {
                s.panel = (*panel).clone();
            }
        }
    }
    Ok(Projection {
        dashboard,
        made,
        unshown: builder.unshown,
        shown,
        groups: builder.groups,
        pages: builder.pages,
    })
}

/// The layout's user scripts (`userNodes`) that can run: each with a name and its code,
/// with whatever else Foxglove wrote beside them. The rest stay in the layout's text and
/// are said to be unshown.
fn user_nodes(layout: &Layout) -> serde_json::Map<String, serde_json::Value> {
    let Some(Value::Object(scripts)) = layout.json().get("userNodes") else {
        return serde_json::Map::new();
    };
    let runs = |script: &Value| {
        let Value::Object(script) = script else {
            return false;
        };
        matches!(script.get("name"), Some(Value::String(_)))
            && matches!(script.get("sourceCode"), Some(Value::String(_)))
    };
    scripts
        .iter()
        .filter(|(id, script)| !id.is_empty() && runs(script))
        .map(|(id, script)| (id.to_owned(), crate::convert::to_serde(script)))
        .collect()
}

fn node_of(made: &Made, panels: &HashMap<&str, &Panel>, pages: &HashMap<String, Pages>) -> Node {
    match made {
        Made::Split {
            direction,
            children,
            sizes,
            ..
        } => Node::Split {
            direction: *direction,
            children: children.iter().map(|c| node_of(c, panels, pages)).collect(),
            sizes: sizes.clone(),
        },
        Made::Stack {
            panels: ids,
            active,
            ..
        } => Node::Tabs {
            panels: ids
                .iter()
                .filter_map(|id| {
                    let panel = panels.get(id.as_str())?;
                    Some(match (panel, pages.get(id)) {
                        (Panel::Tab { id, .. }, Some(held)) => Panel::Tab {
                            id: id.clone(),
                            tabs: held
                                .pages
                                .iter()
                                .map(|(title, made)| Page {
                                    title: title.clone(),
                                    layout: made.as_ref().map(|m| node_of(m, panels, pages)),
                                })
                                .collect(),
                            active: held.active,
                        },
                        (panel, _) => (*panel).clone(),
                    })
                })
                .collect(),
            active: *active,
        },
    }
}

/// Every id a layout names: its panels' settings and the panels in its tilings.
pub(crate) fn every_id(layout: &Layout) -> HashSet<String> {
    let mut ids: HashSet<String> = layout.panel_ids().map(str::to_owned).collect();
    ids.extend(reachable(layout.json()));
    ids
}

/// The ids of the panels a layout's tiling reaches, through its Tab panels.
pub(crate) fn reachable(root: &crate::json::Object) -> HashSet<String> {
    let mut found = HashSet::new();
    if let Some(top) = root.get("layout") {
        leaves(root, top, &mut found);
    }
    found
}

/// Adds the panels `tiling` reaches to `found`, through Tab panels' settings in `root`.
pub(crate) fn leaves(root: &crate::json::Object, tiling: &Value, found: &mut HashSet<String>) {
    match tiling {
        Value::String(id) => {
            if !found.insert(id.clone()) || panel_type(id) != TAB {
                return;
            }
            let tabs = root
                .get("configById")
                .and_then(Value::as_object)
                .and_then(|configs| configs.get(id))
                .and_then(Value::as_object)
                .and_then(|tab| tab.get("tabs"))
                .and_then(Value::as_array);
            for tab in tabs.unwrap_or_default() {
                if let Some(layout) = tab.as_object().and_then(|t| t.get("layout")) {
                    leaves(root, layout, found);
                }
            }
        }
        Value::Object(split) => {
            for side in ["first", "second"] {
                if let Some(part) = split.get(side) {
                    leaves(root, part, found);
                }
            }
        }
        _ => {}
    }
}

struct Builder<'a> {
    layout: &'a Layout,
    unshown: Vec<Unshown>,
    shown: Vec<Shown>,
    groups: Vec<Group>,
    pages: HashMap<String, Pages>,
    /// How many panels share each part after `!`.
    suffixes: HashMap<String, usize>,
    taken: HashSet<String>,
    seen: HashSet<String>,
    /// The Tab panels being opened, outermost first.
    opening: Vec<String>,
}

impl<'a> Builder<'a> {
    fn new(layout: &'a Layout) -> Self {
        let mut suffixes: HashMap<String, usize> = HashMap::new();
        for id in every_id(layout) {
            if let Some((_, suffix)) = id.split_once('!') {
                *suffixes.entry(suffix.to_owned()).or_default() += 1;
            }
        }
        Self {
            layout,
            unshown: Vec::new(),
            shown: Vec::new(),
            groups: Vec::new(),
            pages: HashMap::new(),
            suffixes,
            taken: HashSet::new(),
            seen: HashSet::new(),
            opening: Vec::new(),
        }
    }

    fn node(&mut self, mosaic: &Mosaic, at: &Place) -> Option<Made> {
        match mosaic {
            Mosaic::Panel(id) if panel_type(id) == TAB => self.tab_panel(id, at),
            Mosaic::Panel(id) => self.panel(id, at),
            Mosaic::Split(split) => {
                let first = self.node(&split.first, &at.child(Side::First));
                let second = self.node(&split.second, &at.child(Side::Second));
                match (first, second) {
                    (None, None) => None,
                    (Some(kept), None) => Some(self.collapse(kept, Side::Second, split, at)),
                    (None, Some(kept)) => Some(self.collapse(kept, Side::First, split, at)),
                    (Some(first), Some(second)) => {
                        Some(merge(split.direction, split.percentage, first, second, at))
                    }
                }
            }
        }
    }

    /// The side of the split at `at` that is shown, `kept`, given the whole room: the side
    /// `gone` showed nothing, and is remembered beside `kept`'s first panel.
    fn collapse(&mut self, kept: Made, gone: Side, split: &Split, at: &Place) -> Made {
        let beside = kept
            .panels()
            .first()
            .map(|p| self.layout_id(p))
            .unwrap_or_default();
        self.groups.push(Group {
            at: at.child(gone),
            anchor: Some(Anchor {
                panel: beside,
                side: gone,
                direction: split.direction,
                percentage: split.percentage,
            }),
        });
        kept.widen(at.clone())
    }

    fn layout_id(&self, dashboard: &str) -> String {
        self.shown
            .iter()
            .find(|s| s.dashboard == dashboard)
            .map(|s| s.foxglove.clone())
            .unwrap_or_default()
    }

    fn panel(&mut self, id: &str, at: &Place) -> Option<Made> {
        if !self.seen.insert(id.to_owned()) {
            self.unshown.push(Unshown::Broken {
                panel: id.to_owned(),
                reason: "it appears twice in the arrangement".to_owned(),
            });
            return None;
        }
        match kinds::read(panel_type(id), self.layout.config(id)) {
            Read::Empty { missing } => {
                self.unshown.push(Unshown::Empty {
                    panel: id.to_owned(),
                    missing,
                });
                None
            }
            Read::Broken { reason } => {
                self.unshown.push(Unshown::Broken {
                    panel: id.to_owned(),
                    reason,
                });
                None
            }
            Read::Shown { .. } if self.shown.len() >= MOST_PANELS => {
                self.unshown.push(Unshown::TooMany {
                    panel: id.to_owned(),
                });
                None
            }
            Read::Shown {
                panel,
                unused,
                past_limit,
            } => {
                if !unused.is_empty() {
                    self.unshown.push(Unshown::Settings {
                        panel: id.to_owned(),
                        names: unused,
                    });
                }
                if !past_limit.is_empty() {
                    self.unshown.push(Unshown::PastLimit {
                        panel: id.to_owned(),
                        signals: past_limit,
                    });
                }
                Some(self.stack_of(id, panel, at))
            }
        }
    }

    /// A stack of the one panel `panel`, opened from the layout's panel `id` at `at`.
    fn stack_of(&mut self, id: &str, panel: Panel, at: &Place) -> Made {
        let dashboard = self.dashboard_id(id);
        self.shown.push(Shown {
            dashboard: dashboard.clone(),
            foxglove: id.to_owned(),
            panel: kinds::with_id(panel, dashboard.clone()),
        });
        Made::Stack {
            panels: vec![dashboard],
            active: 0,
            origin: at.clone(),
        }
    }

    fn dashboard_id(&mut self, foxglove: &str) -> String {
        let fits = |id: &str| {
            !id.is_empty()
                && id.chars().count() <= disrupt_dashboards::LONGEST_ID
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        let base = match foxglove.split_once('!') {
            Some((_, suffix)) if fits(suffix) && self.suffixes.get(suffix) == Some(&1) => {
                suffix.to_owned()
            }
            _ => {
                let written: String = foxglove
                    .chars()
                    .map(|c| match c {
                        '!' => '-',
                        c if c.is_ascii_alphanumeric() || c == '-' || c == '_' => c,
                        _ => '_',
                    })
                    .take(disrupt_dashboards::LONGEST_ID)
                    .collect();
                if written.is_empty() {
                    "panel".to_owned()
                } else {
                    written
                }
            }
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.taken.contains(&id) {
            let tail = format!("-{n}");
            let room = disrupt_dashboards::LONGEST_ID - tail.len();
            id = format!("{}{tail}", base.chars().take(room).collect::<String>());
            n += 1;
        }
        self.taken.insert(id.clone());
        id
    }

    fn tab_panel(&mut self, id: &str, at: &Place) -> Option<Made> {
        if self.opening.iter().any(|open| open == id) {
            self.unshown.push(Unshown::Broken {
                panel: id.to_owned(),
                reason: "it holds itself".to_owned(),
            });
            return None;
        }
        if !self.seen.insert(id.to_owned()) {
            self.unshown.push(Unshown::Broken {
                panel: id.to_owned(),
                reason: "it appears twice in the arrangement".to_owned(),
            });
            return None;
        }
        let tab = match self.layout.tab(id) {
            Ok(tab) => tab,
            Err(reason) => {
                self.unshown.push(Unshown::Broken {
                    panel: id.to_owned(),
                    reason,
                });
                return None;
            }
        };
        if self.shown.len() >= MOST_PANELS {
            self.unshown.push(Unshown::TooMany {
                panel: id.to_owned(),
            });
            return None;
        }
        // Before what its tabs hold, as a dashboard lists them; what they hold is filled in
        // once the whole layout is opened.
        let placeholder = Panel::Tab {
            id: String::new(),
            tabs: Vec::new(),
            active: 0,
        };
        let made = self.stack_of(id, placeholder, at);
        let dashboard = made.panels().remove(0);
        self.opening.push(id.to_owned());
        let mut pages = Vec::new();
        for (index, item) in tab.tabs.iter().enumerate() {
            let held = item.layout.as_ref().and_then(|mosaic| {
                let place = Place::InTab {
                    tab: id.to_owned(),
                    index,
                    path: Vec::new(),
                };
                let made = self.node(mosaic, &place);
                if made.is_none() {
                    self.groups.push(Group {
                        at: place,
                        anchor: None,
                    });
                }
                made
            });
            pages.push((item.title.clone(), held));
        }
        self.opening.pop();
        let active = tab.active.min(pages.len().saturating_sub(1));
        self.pages.insert(dashboard, Pages { pages, active });
        Some(made)
    }

    /// `made` with every split that would nest deeper than a dashboard allows made a
    /// stack of its panels, and every tab of a Tab panel that would nest deeper shown
    /// empty, its tiling kept in the file.
    fn limit(&mut self, made: Made, depth: usize) -> Made {
        if depth >= DEEPEST && matches!(made, Made::Split { .. }) {
            let panels = made.panels();
            let ids = panels.iter().map(|p| self.layout_id(p)).collect();
            self.unshown.push(Unshown::TooDeep { panels: ids });
            for panel in &panels {
                self.limit_pages(panel, depth);
            }
            return Made::Stack {
                panels,
                active: 0,
                origin: made.origin().clone(),
            };
        }
        match made {
            Made::Split {
                direction,
                children,
                sizes,
                origin,
                levers,
            } => Made::Split {
                direction,
                children: children
                    .into_iter()
                    .map(|child| self.limit(child, depth + 1))
                    .collect(),
                sizes,
                origin,
                levers,
            },
            Made::Stack {
                panels,
                active,
                origin,
            } => {
                for panel in &panels {
                    self.limit_pages(panel, depth);
                }
                Made::Stack {
                    panels,
                    active,
                    origin,
                }
            }
        }
    }

    /// The tabs of the Tab panel `panel`, in a stack at `depth`, limited as `limit` says.
    fn limit_pages(&mut self, panel: &str, depth: usize) {
        let Some(mut held) = self.pages.remove(panel) else {
            return;
        };
        let tab = self.layout_id(panel);
        let mut deep = Vec::new();
        for (index, (title, made)) in held.pages.iter_mut().enumerate() {
            let Some(inside) = made.take() else {
                continue;
            };
            if depth + 1 > DEEPEST {
                deep.push(title.clone());
                self.groups.push(Group {
                    at: Place::InTab {
                        tab: tab.clone(),
                        index,
                        path: Vec::new(),
                    },
                    anchor: None,
                });
                self.forget(&inside);
            } else {
                *made = Some(self.limit(inside, depth + 1));
            }
        }
        if !deep.is_empty() {
            self.unshown.push(Unshown::DeepTabs {
                panel: tab,
                titles: deep,
            });
        }
        self.pages.insert(panel.to_owned(), held);
    }

    /// Takes the panels of `made`, which is not shown after all, out of those shown.
    fn forget(&mut self, made: &Made) {
        for panel in made.panels() {
            if let Some(held) = self.pages.remove(&panel) {
                for inside in held.pages.iter().filter_map(|(_, m)| m.as_ref()) {
                    self.forget(inside);
                }
            }
            self.shown.retain(|s| s.dashboard != panel);
        }
    }

    /// What the layout holds beside its panels that the dashboard does not show.
    fn whole_layout(&mut self) {
        let layout = self.layout;
        let root = layout.json();
        // Variables (`globalVariables`) and user scripts (`userNodes`) open with the
        // dashboard, so are shown; a script missing its name or its code is not.
        let scripts: Vec<String> = layout
            .user_scripts()
            .into_iter()
            .filter(|s| s.name.is_none() || s.source_code.is_none())
            .map(|s| s.name.filter(|n| !n.is_empty()).unwrap_or(s.id).to_owned())
            .collect();
        if !scripts.is_empty() {
            self.unshown.push(Unshown::UserScripts { names: scripts });
        }
        let playback: Vec<String> = root
            .get("playbackConfig")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|p| p.iter())
            .filter(|(key, value)| {
                // Foxglove's defaults change nothing.
                !value.is_blank()
                    && !(*key == "speed" && value.as_f64() == Some(1.0))
                    && !(*key == "messageOrder" && value.as_str() == Some("receiveTime"))
            })
            .map(|(key, value)| match value {
                Value::Number(n) => format!("{key} {}", n.as_str()),
                Value::String(s) => format!("{key} {s}"),
                _ => key.to_owned(),
            })
            .collect();
        if !playback.is_empty() {
            self.unshown.push(Unshown::Playback { settings: playback });
        }
        let known = [
            "configById",
            "layout",
            "globalVariables",
            "userNodes",
            "playbackConfig",
        ];
        let other: Vec<String> = root
            .iter()
            .filter(|(key, value)| !known.contains(key) && !value.is_blank())
            .map(|(key, _)| key.to_owned())
            .collect();
        if !other.is_empty() {
            self.unshown.push(Unshown::Other { names: other });
        }
    }
}

/// A binary split of two shown sides as one split of several children: a side split the
/// same way gives its children, with their shares scaled.
fn merge(
    direction: Direction,
    percentage: Option<f64>,
    first: Made,
    second: Made,
    at: &Place,
) -> Made {
    // Foxglove draws a side squeezed to nothing as a sliver; a dashboard needs a share.
    let share = percentage.unwrap_or(50.0).clamp(1.0, 99.0) / 100.0;
    let mut split = (Vec::new(), Vec::new(), Vec::new());
    absorb(&mut split, direction, first, share);
    let mid = split.0.len();
    absorb(&mut split, direction, second, 1.0 - share);
    let (children, sizes, mut levers) = split;
    levers.push(Lever {
        at: at.clone(),
        start: 0,
        mid,
        end: children.len(),
    });
    Made::Split {
        direction,
        children,
        sizes,
        origin: at.clone(),
        levers,
    }
}

/// Adds `made` to the children, shares and levers of a split being merged, with `part` of
/// its room.
fn absorb(
    (children, sizes, levers): &mut (Vec<Made>, Vec<f64>, Vec<Lever>),
    direction: Direction,
    made: Made,
    part: f64,
) {
    let offset = children.len();
    match made {
        Made::Split {
            direction: inner,
            children: theirs,
            sizes: their_sizes,
            levers: their_levers,
            ..
        } if inner == direction => {
            children.extend(theirs);
            sizes.extend(their_sizes.iter().map(|s| s * part));
            levers.extend(their_levers.into_iter().map(|lever| Lever {
                start: lever.start + offset,
                mid: lever.mid + offset,
                end: lever.end + offset,
                ..lever
            }));
        }
        other => {
            children.push(other);
            sizes.push(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened(text: &str) -> Opened {
        open(&Layout::read(text).expect("a layout"), "d", "Bench").expect("opened")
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

    fn tab(id: &str, pages: Vec<(&str, Option<Node>)>, active: usize) -> Panel {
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

    fn tabs(panels: Vec<Panel>, active: usize) -> Node {
        Node::Tabs { panels, active }
    }

    fn sizes_of(node: &Node) -> Vec<f64> {
        match node {
            Node::Split { sizes, .. } => sizes.iter().map(|s| (s * 1e9).round() / 1e9).collect(),
            Node::Tabs { .. } => Vec::new(),
        }
    }

    #[test]
    fn open_should_show_one_panel_as_a_stack_of_one() {
        let opened = opened(r#"{"configById": {}, "layout": "3D!a"}"#);

        assert_eq!(opened.dashboard.layout, Some(tabs(vec![scene("a")], 0)));
    }

    #[test]
    fn open_should_give_an_empty_dashboard_for_an_empty_layout() {
        assert_eq!(opened(r#"{"configById": {}}"#).dashboard.layout, None);
    }

    #[test]
    fn open_should_make_splits_the_same_way_one_split_of_several() {
        let opened = opened(
            r#"{"layout": {"first": "3D!a", "second": {"first": "3D!b", "second": "3D!c",
            "direction": "row", "splitPercentage": 25}, "direction": "row",
            "splitPercentage": 60}}"#,
        );

        let layout = opened.dashboard.layout.expect("a layout");
        assert_eq!(
            (
                matches!(&layout, Node::Split { children, direction: Direction::Row, .. }
                    if children.len() == 3),
                sizes_of(&layout)
            ),
            (true, vec![0.6, 0.1, 0.3])
        );
    }

    #[test]
    fn open_should_keep_splits_the_other_way_nested() {
        let opened = opened(
            r#"{"layout": {"first": "3D!a", "second": {"first": "3D!b", "second": "3D!c",
            "direction": "column"}, "direction": "row"}}"#,
        );

        assert_eq!(
            opened.dashboard.layout,
            Some(Node::Split {
                direction: Direction::Row,
                children: vec![
                    tabs(vec![scene("a")], 0),
                    Node::Split {
                        direction: Direction::Column,
                        children: vec![tabs(vec![scene("b")], 0), tabs(vec![scene("c")], 0)],
                        sizes: vec![0.5, 0.5],
                    }
                ],
                sizes: vec![0.5, 0.5],
            })
        );
    }

    #[test]
    fn open_should_give_a_panel_not_shown_its_room_to_its_sibling() {
        let opened = opened(
            r#"{"configById": {"Teleop!t": [1]}, "layout": {"first": "Teleop!t", "second":
            "3D!a", "direction": "row"}}"#,
        );

        assert_eq!(
            (opened.dashboard.layout, opened.unshown),
            (
                Some(tabs(vec![scene("a")], 0)),
                vec![Unshown::Broken {
                    panel: "Teleop!t".to_owned(),
                    reason: "its settings are not a JSON object".to_owned()
                }]
            )
        );
    }

    #[test]
    fn open_should_squeeze_a_side_foxglove_squeezed_to_nothing_to_a_sliver() {
        let opened = opened(
            r#"{"layout": {"first": "3D!a", "second": "3D!b", "direction": "row",
            "splitPercentage": 0}}"#,
        );

        assert_eq!(
            opened.dashboard.layout.as_ref().map(sizes_of),
            Some(vec![0.01, 0.99])
        );
    }

    #[test]
    fn open_should_name_panels_by_the_part_after_the_bang_when_no_other_shares_it() {
        let opened = opened(
            r#"{"layout": {"first": {"first": "3D!cam", "second": "Image!cam",
            "direction": "row"}, "second": {"first": "3D!x y", "second": "RosOut!log",
            "direction": "row"}, "direction": "column"}, "configById": {"Image!cam":
            {"imageMode": {"imageTopic": "/c"}}}}"#,
        );

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        assert_eq!(ids, ["3D-cam", "Image-cam", "3D-x_y", "log"]);
    }

    #[test]
    fn open_should_keep_dashes_and_underscores_after_the_bang() {
        let opened = opened(
            r#"{"layout": {"first": "3D!a-b", "second": "RosOut!c_d", "direction": "row"}}"#,
        );

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        assert_eq!(ids, ["a-b", "c_d"]);
    }

    #[test]
    fn open_should_keep_every_panels_settings_whole_and_say_nothing_is_missing() {
        let opened = opened(
            r#"{"configById": {"Plot!p": {"paths": [{"value": "/a", "enabled": false}],
            "showLegend": true}}, "layout": {"first": "Plot!p", "second": "Teleop!t",
            "direction": "row"}}"#,
        );

        assert_eq!(
            (opened.dashboard.layout, opened.unshown),
            (
                Some(Node::Split {
                    direction: Direction::Row,
                    children: vec![
                        tabs(
                            vec![generic(
                                "p",
                                "Plot",
                                serde_json::json!({"paths": [{"value": "/a",
                                "enabled": false}], "showLegend": true})
                            )],
                            0
                        ),
                        tabs(vec![generic("t", "Teleop", serde_json::json!({}))], 0),
                    ],
                    sizes: vec![0.5, 0.5],
                }),
                vec![]
            )
        );
    }

    #[test]
    fn open_should_give_panels_whose_ids_read_the_same_ids_of_their_own() {
        let opened = opened(
            r#"{"layout": {"first": "3D!a b", "second": {"first": "3D!a?b", "second":
            "3D!a#b", "direction": "row"}, "direction": "row"}}"#,
        );

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        assert_eq!(ids, ["3D-a_b", "3D-a_b-2", "3D-a_b-3"]);
    }

    #[test]
    fn open_should_keep_dashes_and_underscores_in_an_id_it_rewrites() {
        let opened = opened(r#"{"layout": "3D!a b-c_d"}"#);

        assert_eq!(opened.panels[0].0, "3D-a_b-c_d");
    }

    #[test]
    fn open_should_shorten_ids_too_long_for_a_dashboard() {
        let long = "x".repeat(70);
        let opened = opened(&format!(
            r#"{{"layout": {{"first": "3D!{long} a", "second": "3D!{long} b",
            "direction": "row"}}}}"#
        ));

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        let expected = format!("3D-{}", "x".repeat(61));
        assert_eq!(ids, [expected.clone(), format!("{}-2", &expected[..62])]);
    }

    #[test]
    fn open_should_name_a_panel_with_no_bang_by_its_whole_id() {
        let opened = opened(r#"{"layout": "RosOut"}"#);

        assert_eq!(
            opened.panels,
            vec![("RosOut".to_owned(), "RosOut".to_owned())]
        );
    }

    #[test]
    fn open_should_open_a_tab_panel_with_its_tabs_titles_and_what_each_holds() {
        let opened = opened(
            r#"{"configById": {"Tab!t": {"activeTabIdx": 1, "tabs": [{"title": "Arm", "layout":
            "3D!a"}, {"title": "Base", "layout": {"first": "3D!b", "second": "RosOut!c",
            "direction": "column", "splitPercentage": 30}}]}}, "layout": "Tab!t"}"#,
        );

        assert_eq!(
            (opened.dashboard.layout, opened.unshown),
            (
                Some(tabs(
                    vec![tab(
                        "t",
                        vec![
                            ("Arm", Some(tabs(vec![scene("a")], 0))),
                            (
                                "Base",
                                Some(Node::Split {
                                    direction: Direction::Column,
                                    children: vec![
                                        tabs(vec![scene("b")], 0),
                                        tabs(vec![log("c")], 0)
                                    ],
                                    sizes: vec![0.3, 0.7],
                                })
                            ),
                        ],
                        1
                    )],
                    0
                )),
                vec![]
            )
        );
    }

    #[test]
    fn open_should_list_a_tab_panel_before_what_its_tabs_hold() {
        let opened = opened(
            r#"{"configById": {"Tab!t": {"tabs": [{"title": "A", "layout": "3D!a"}]}},
            "layout": {"first": "Tab!t", "second": "RosOut!b", "direction": "row"}}"#,
        );

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        assert_eq!(ids, ["t", "a", "b"]);
    }

    #[test]
    fn open_should_keep_a_tab_panels_empty_tabs_and_show_the_first_for_one_not_there() {
        let opened = opened(
            r#"{"configById": {"Tab!t": {"activeTabIdx": 4, "tabs": [{"title": "Cams"},
            {"title": "Spare", "layout": null}]}}, "layout": "Tab!t"}"#,
        );

        assert_eq!(
            (opened.dashboard.layout, opened.unshown),
            (
                Some(tabs(
                    vec![tab("t", vec![("Cams", None), ("Spare", None)], 0)],
                    0
                )),
                vec![]
            )
        );
    }

    #[test]
    fn open_should_show_tabs_nested_deeper_than_a_dashboard_allows_empty() {
        let mut configs = Vec::new();
        for n in 0..DEEPEST {
            let inside = if n + 1 == DEEPEST {
                "\"3D!leaf\"".to_owned()
            } else {
                format!("\"Tab!t{}\"", n + 1)
            };
            configs.push(format!(
                r#""Tab!t{n}": {{"tabs": [{{"title": "x{n}", "layout": {inside}}}]}}"#
            ));
        }
        let opened = opened(&format!(
            r#"{{"configById": {{{}}}, "layout": "Tab!t0"}}"#,
            configs.join(",")
        ));

        let ids: Vec<&str> = opened.panels.iter().map(|(d, _)| d.as_str()).collect();
        assert!(!ids.contains(&"leaf"), "{ids:?}");
        assert_eq!(
            opened.unshown,
            vec![Unshown::DeepTabs {
                panel: format!("Tab!t{}", DEEPEST - 1),
                titles: vec![format!("x{}", DEEPEST - 1)]
            }]
        );
    }

    #[test]
    fn open_should_refuse_a_tab_panel_that_holds_itself() {
        let opened = opened(
            r#"{"configById": {"Tab!t": {"tabs": [{"layout": "Tab!t"}, {"layout": "3D!a"}]}},
            "layout": "Tab!t"}"#,
        );

        assert_eq!(
            (opened.dashboard.layout, opened.unshown.first()),
            (
                Some(tabs(
                    vec![tab(
                        "t",
                        vec![("", None), ("", Some(tabs(vec![scene("a")], 0)))],
                        0
                    )],
                    0
                )),
                Some(&Unshown::Broken {
                    panel: "Tab!t".to_owned(),
                    reason: "it holds itself".to_owned()
                })
            )
        );
    }

    #[test]
    fn open_should_show_a_panel_that_appears_twice_once() {
        let opened =
            opened(r#"{"layout": {"first": "3D!a", "second": "3D!a", "direction": "row"}}"#);

        assert_eq!(
            (opened.dashboard.layout, opened.unshown),
            (
                Some(tabs(vec![scene("a")], 0)),
                vec![Unshown::Broken {
                    panel: "3D!a".to_owned(),
                    reason: "it appears twice in the arrangement".to_owned()
                }]
            )
        );
    }

    #[test]
    fn open_should_say_why_a_tab_panels_settings_cannot_be_read() {
        let opened = opened(
            r#"{"configById": {"Tab!t": {"tabs": 1}}, "layout": {"first": "Tab!t", "second":
            "3D!a", "direction": "row"}}"#,
        );

        assert_eq!(
            opened.unshown,
            vec![Unshown::Broken {
                panel: "Tab!t".to_owned(),
                reason: "its tabs are not a list".to_owned()
            }]
        );
    }

    #[test]
    fn open_should_leave_out_panels_past_the_most_a_dashboard_holds() {
        let mut tiling = "\"RosOut!p0\"".to_owned();
        for n in 1..=MOST_PANELS {
            tiling =
                format!(r#"{{"first": {tiling}, "second": "RosOut!p{n}", "direction": "row"}}"#);
        }
        let opened = opened(&format!(r#"{{"layout": {tiling}}}"#));

        assert_eq!(
            (opened.panels.len(), opened.unshown),
            (
                MOST_PANELS,
                vec![Unshown::TooMany {
                    panel: format!("RosOut!p{MOST_PANELS}")
                }]
            )
        );
    }

    #[test]
    fn open_should_stack_the_panels_of_splits_nested_too_deep() {
        let mut tiling = "\"RosOut!p0\"".to_owned();
        for n in 1..=DEEPEST {
            let direction = if n % 2 == 0 { "row" } else { "column" };
            tiling = format!(
                r#"{{"first": "RosOut!p{n}", "second": {tiling}, "direction": "{direction}"}}"#
            );
        }
        let opened = opened(&format!(r#"{{"layout": {tiling}}}"#));

        assert_eq!(
            opened.unshown,
            vec![Unshown::TooDeep {
                panels: vec!["RosOut!p1".to_owned(), "RosOut!p0".to_owned()]
            }]
        );
    }

    #[test]
    fn open_should_say_what_the_layout_holds_beside_its_panels() {
        let opened = opened(
            r#"{"configById": {}, "globalVariables": {"steer": "n"}, "userNodes": {"u1":
            {"name": "", "sourceCode": "x"}, "u2": {"name": "Filter"}}, "playbackConfig": {"speed": 5, "messageOrder":
            "receiveTime"}, "linkedGlobalVariables": [], "version": 1}"#,
        );

        assert_eq!(
            opened.unshown,
            vec![
                Unshown::UserScripts {
                    names: vec!["Filter".to_owned()]
                },
                Unshown::Playback {
                    settings: vec!["speed 5".to_owned()]
                },
                Unshown::Other {
                    names: vec!["version".to_owned()]
                },
            ]
        );
    }

    #[test]
    fn open_should_say_which_playback_settings_are_not_foxgloves_defaults() {
        let opened = opened(
            r#"{"configById": {}, "playbackConfig": {"speed": 1, "messageOrder":
            "headerStamp", "loop": 1, "repeat": true}}"#,
        );

        assert_eq!(
            opened.unshown,
            vec![Unshown::Playback {
                settings: vec![
                    "messageOrder headerStamp".to_owned(),
                    "loop 1".to_owned(),
                    "repeat".to_owned()
                ]
            }]
        );
    }

    #[test]
    fn open_should_say_nothing_of_foxgloves_default_playback() {
        let opened = opened(r#"{"configById": {}, "playbackConfig": {"speed": 1}}"#);

        assert_eq!(opened.unshown, vec![]);
    }

    #[test]
    fn open_should_refuse_a_name_a_dashboard_cannot_have() {
        let layout = Layout::read(r#"{"layout": "3D!a"}"#).expect("a layout");

        assert!(matches!(
            open(&layout, "d", " "),
            Err(LayoutError::Dashboard(_))
        ));
    }

    #[test]
    fn reachable_should_follow_tab_panels_into_their_tabs() {
        let layout = Layout::read(
            r#"{"configById": {"Tab!t": {"tabs": [{"layout": {"first": "A!1", "second":
            "B!2", "direction": "row"}}]}, "C!3": {}}, "layout": "Tab!t"}"#,
        )
        .expect("a layout");

        let mut found: Vec<String> = reachable(layout.json()).into_iter().collect();
        found.sort();
        assert_eq!(found, ["A!1", "B!2", "Tab!t"]);
    }

    #[test]
    fn open_should_give_the_dashboard_the_layouts_variables() {
        let opened = opened(
            r#"{"configById": {}, "globalVariables": {"steer": "n", "speed": 0.5,
            "goal": {"x": [1, 2]}, "armed": false}}"#,
        );

        assert_eq!(
            serde_json::Value::Object(opened.dashboard.global_variables),
            serde_json::json!({"steer": "n", "speed": 0.5, "goal": {"x": [1, 2]}, "armed": false})
        );
    }

    #[test]
    fn open_should_give_the_dashboard_the_layouts_user_scripts_that_can_run() {
        let opened = opened(
            r#"{"configById": {}, "userNodes": {"b": {"name": "Doubled", "sourceCode":
            "export const inputs = [];"}, "a": {"name": "Echo", "sourceCode": ""},
            "c": {"name": "No code"}, "d": 5}}"#,
        );

        assert_eq!(
            serde_json::Value::Object(opened.dashboard.user_nodes),
            serde_json::json!({
                "b": {"name": "Doubled", "sourceCode": "export const inputs = [];"},
                "a": {"name": "Echo", "sourceCode": ""},
            })
        );
    }

    #[test]
    fn open_should_run_every_script_of_the_real_layouts_that_have_them() {
        for (file, count) in [
            ("aos-camera-feeds.json", 4),
            ("aos-sent-too-fast-analysis.json", 1),
            ("openmowernext-default.json", 1),
        ] {
            let text = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("fixtures")
                    .join(file),
            )
            .expect("fixture");
            let opened = opened(&text);

            assert_eq!(opened.dashboard.user_nodes.len(), count, "{file}");
            assert!(
                !opened
                    .unshown
                    .iter()
                    .any(|u| matches!(u, Unshown::UserScripts { .. })),
                "{file}"
            );
        }
    }

    #[test]
    fn open_should_give_no_variables_when_the_layout_has_none_or_not_an_object() {
        let none = opened(r#"{"configById": {}}"#);
        let odd = opened(r#"{"configById": {}, "globalVariables": [1]}"#);

        assert!(none.dashboard.global_variables.is_empty());
        assert!(odd.dashboard.global_variables.is_empty());
    }
}
