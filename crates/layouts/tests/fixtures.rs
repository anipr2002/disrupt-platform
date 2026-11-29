//! Real layouts, made by Foxglove and by the people who use it (`fixtures/README.md`):
//! read, written back, opened as dashboards, and saved back unchanged and after the
//! changes a person makes to a dashboard.

use std::collections::{BTreeSet, HashSet};

use disrupt_dashboards::{Dashboard, Node, Panel};
use disrupt_layouts::json::Value;
use disrupt_layouts::{Layout, Opened, Unshown, open, save};

macro_rules! fixtures {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_str!(concat!("../fixtures/", $name)))),*]
    };
}

const FIXTURES: [(&str, &str); 15] = fixtures![
    "aos-camera-feeds.json",
    "aos-sent-too-fast-analysis.json",
    "bitbots-monitoring.json",
    "carlafox.json",
    "fleetwise-vision-system-data.json",
    "foxglove-diy-dvr-panel.json",
    "foxglove-sdk-lerobot-with-tf.json",
    "foxglove-sdk-lerobot.json",
    "foxglove-sdk-oak-camera.json",
    "jetracer-layout.json",
    "mrpt-mvsim-3d-nav.json",
    "nova-carter-virtual-joystick.json",
    "openmowernext-default.json",
    "viam-rover-ros-speed-debug.json",
    "zed-display.json",
];

fn read(name: &str, text: &str) -> Layout {
    Layout::read(text).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn opened(name: &str, layout: &Layout) -> Opened {
    open(layout, "layout", "Layout").unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn saved(name: &str, dashboard: &Dashboard, original: &Layout) -> Layout {
    save(dashboard, Some(original)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// The panels a layout's tiling reaches, through its Tab panels.
fn reached(layout: &Layout) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut tabs_seen = HashSet::new();
    if let Some(tiling) = layout.tiling() {
        walk(layout, &tiling.panels(), &mut found, &mut tabs_seen);
    }
    found
}

fn walk(layout: &Layout, ids: &[&str], found: &mut BTreeSet<String>, seen: &mut HashSet<String>) {
    for id in ids {
        found.insert((*id).to_owned());
        if disrupt_layouts::panel_type(id) == "Tab"
            && seen.insert((*id).to_owned())
            && let Ok(tab) = layout.tab(id)
        {
            for item in tab.tabs.iter().filter_map(|t| t.layout.as_ref()) {
                walk(layout, &item.panels(), found, seen);
            }
        }
    }
}

/// The panels a dashboard opened from a layout leaves out, by their ids in the layout.
fn left_out(opened: &Opened) -> BTreeSet<String> {
    opened
        .unshown
        .iter()
        .filter_map(|unshown| match unshown {
            Unshown::Empty { panel, .. }
            | Unshown::TooMany { panel }
            | Unshown::Broken { panel, .. } => Some(panel.clone()),
            _ => None,
        })
        .collect()
}

/// A dashboard's tiling with its shares rounded, to compare two that went through
/// floating point by different roads.
fn rounded(node: &Option<Node>) -> Option<Node> {
    fn round(node: &Node) -> Node {
        match node {
            Node::Split {
                direction,
                children,
                sizes,
            } => Node::Split {
                direction: *direction,
                children: children.iter().map(round).collect(),
                sizes: sizes.iter().map(|s| (s * 1e6).round() / 1e6).collect(),
            },
            tabs => tabs.clone(),
        }
    }
    node.as_ref().map(round)
}

/// Every split's children in the opposite order, each keeping its share, and every
/// stack's panels in the opposite order, keeping the one shown: every part of the
/// dashboard rearranged.
fn reversed(node: &Node) -> Node {
    match node {
        Node::Split {
            direction,
            children,
            sizes,
        } => Node::Split {
            direction: *direction,
            children: children.iter().rev().map(reversed).collect(),
            sizes: sizes.iter().rev().copied().collect(),
        },
        Node::Tabs { panels, active } => Node::Tabs {
            panels: panels.iter().rev().cloned().collect(),
            active: panels.len() - 1 - active,
        },
    }
}

/// Every split's shares changed.
fn resized(node: &Node) -> Node {
    match node {
        Node::Split {
            direction,
            children,
            sizes,
        } => {
            let mut sizes = sizes.clone();
            sizes[0] *= 1.5;
            Node::Split {
                direction: *direction,
                children: children.iter().map(resized).collect(),
                sizes,
            }
        }
        tabs => tabs.clone(),
    }
}

/// The tiling without its first panel.
fn without_first(node: &Node) -> Option<Node> {
    match node {
        Node::Tabs { panels, active } if panels.len() > 1 => Some(Node::Tabs {
            panels: panels[1..].to_vec(),
            active: active.saturating_sub(1),
        }),
        Node::Tabs { .. } => None,
        Node::Split {
            direction,
            children,
            sizes,
        } => {
            let mut children = children.clone();
            let mut sizes = sizes.clone();
            match without_first(&children[0]) {
                Some(first) => children[0] = first,
                None => {
                    children.remove(0);
                    sizes.remove(0);
                }
            }
            if children.len() == 1 {
                children.pop()
            } else {
                Some(Node::Split {
                    direction: *direction,
                    children,
                    sizes,
                })
            }
        }
    }
}

fn first_panel(node: &Node) -> &Panel {
    match node {
        Node::Tabs { panels, .. } => &panels[0],
        Node::Split { children, .. } => first_panel(&children[0]),
    }
}

/// `config` with one more series, as a person adds one in a plot's settings.
fn with_series(config: &serde_json::Value) -> serde_json::Value {
    let mut config = config.clone();
    if let Some(settings) = config.as_object_mut() {
        let paths = settings
            .entry("paths")
            .or_insert_with(|| serde_json::json!([]));
        if let Some(paths) = paths.as_array_mut() {
            paths.push(serde_json::json!({"value": "/disrupt/test.value", "enabled": true}));
        }
    }
    config
}

/// `config` showing another topic, as a person picks one in an Image panel's settings.
fn with_topic(config: &serde_json::Value) -> serde_json::Value {
    let mut config = config.clone();
    if let Some(settings) = config.as_object_mut() {
        let mode = settings
            .entry("imageMode")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(mode) = mode.as_object_mut() {
            mode.insert(
                "imageTopic".to_owned(),
                serde_json::json!("/disrupt/camera"),
            );
        }
    }
    config
}

/// Every plot given one more series and every Image panel another topic, in Tab panels'
/// tabs too.
fn retuned(node: &Node) -> Node {
    match node {
        Node::Split {
            direction,
            children,
            sizes,
        } => Node::Split {
            direction: *direction,
            children: children.iter().map(retuned).collect(),
            sizes: sizes.clone(),
        },
        Node::Tabs { panels, active } => Node::Tabs {
            panels: panels
                .iter()
                .map(|panel| match panel {
                    Panel::Generic {
                        id,
                        panel_type,
                        config,
                    } if panel_type == "Plot" || panel_type == "Image" => Panel::Generic {
                        id: id.clone(),
                        panel_type: panel_type.clone(),
                        config: if panel_type == "Plot" {
                            with_series(config)
                        } else {
                            with_topic(config)
                        },
                    },
                    Panel::Tab { id, tabs, active } => Panel::Tab {
                        id: id.clone(),
                        tabs: tabs
                            .iter()
                            .map(|page| disrupt_dashboards::Page {
                                title: page.title.clone(),
                                layout: page.layout.as_ref().map(retuned),
                            })
                            .collect(),
                        active: *active,
                    },
                    other => other.clone(),
                })
                .collect(),
            active: *active,
        },
    }
}

fn with_layout(dashboard: &Dashboard, layout: Option<Node>) -> Dashboard {
    Dashboard {
        layout,
        ..dashboard.clone()
    }
}

/// Every tab title in a layout's Tab panels.
fn tab_titles(layout: &Layout) -> BTreeSet<String> {
    layout
        .panel_ids()
        .filter(|id| disrupt_layouts::panel_type(id) == "Tab")
        .filter_map(|id| layout.tab(id).ok())
        .flat_map(|tab| tab.tabs.into_iter().map(|t| t.title))
        .collect()
}

/// Checks that `after`, saved from a changed dashboard, kept from `before` every panel
/// the dashboard does not show with its settings exactly, and everything at the top of
/// the file besides the panels and their tiling.
fn kept_everything_not_shown(name: &str, before: &Layout, after: &Layout) {
    let opened_before = opened(name, before);
    let opened_after = opened(name, after);
    assert_eq!(
        left_out(&opened_after),
        left_out(&opened_before),
        "{name}: the panels left out"
    );
    for id in left_out(&opened_before) {
        assert_eq!(after.config(&id), before.config(&id), "{name}: {id}");
    }
    for (key, value) in before.json().iter() {
        if key != "configById" && key != "layout" {
            assert_eq!(after.json().get(key), Some(value), "{name}: {key}");
        }
    }
}

#[test]
fn every_fixture_should_be_read() {
    let unread: Vec<&str> = FIXTURES
        .iter()
        .filter(|(_, text)| Layout::read(text).is_err())
        .map(|(name, _)| *name)
        .collect();

    assert_eq!(unread, Vec::<&str>::new());
}

#[test]
fn every_fixture_should_be_written_back_byte_for_byte() {
    for (name, text) in FIXTURES {
        assert_eq!(read(name, text).write(), text, "{name}");
    }
}

#[test]
fn every_fixture_should_open_as_a_dashboard_the_app_can_show() {
    for (name, text) in FIXTURES {
        let dashboard = opened(name, &read(name, text)).dashboard;

        assert_eq!(
            disrupt_dashboards::check(dashboard.clone()),
            Ok(dashboard),
            "{name}"
        );
    }
}

#[test]
fn every_fixture_should_show_or_say_it_leaves_out_every_panel() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let opened = opened(name, &layout);

        let mut accounted: BTreeSet<String> = left_out(&opened);
        accounted.extend(opened.panels.iter().map(|(_, layout_id)| layout_id.clone()));
        assert_eq!(accounted, reached(&layout), "{name}");
    }
}

#[test]
fn every_fixture_should_save_back_byte_for_byte_when_nothing_changed() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let dashboard = opened(name, &layout).dashboard;

        assert_eq!(saved(name, &dashboard, &layout).write(), text, "{name}");
    }
}

#[test]
fn every_fixture_should_keep_new_shares_and_everything_else_when_resized() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let dashboard = opened(name, &layout).dashboard;
        let changed = with_layout(&dashboard, dashboard.layout.as_ref().map(resized));
        let changed = disrupt_dashboards::check(changed).expect("a dashboard");

        let after = saved(name, &changed, &layout);

        assert_eq!(
            rounded(&opened(name, &after).dashboard.layout),
            rounded(&changed.layout),
            "{name}"
        );
        // A Tab panel holds tilings, whose shares change; no other panel's settings do.
        for id in layout.panel_ids() {
            if disrupt_layouts::panel_type(id) != "Tab" {
                assert_eq!(after.config(id), layout.config(id), "{name}: {id}");
            }
        }
        kept_everything_not_shown(name, &layout, &after);
    }
}

#[test]
fn every_fixture_should_keep_a_rearranged_dashboard_and_everything_not_shown() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let dashboard = opened(name, &layout).dashboard;
        let changed = with_layout(&dashboard, dashboard.layout.as_ref().map(reversed));

        let after = saved(name, &changed, &layout);

        assert_eq!(
            rounded(&opened(name, &after).dashboard.layout),
            rounded(&changed.layout),
            "{name}"
        );
        kept_everything_not_shown(name, &layout, &after);
        assert!(
            tab_titles(&after).is_superset(&tab_titles(&layout)),
            "{name}: {:?} lost tab titles of {:?}",
            tab_titles(&after),
            tab_titles(&layout)
        );
    }
}

#[test]
fn every_fixture_should_drop_only_the_panel_taken_out() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let opened_before = opened(name, &layout);
        let dashboard = opened_before.dashboard.clone();
        let Some(tiling) = &dashboard.layout else {
            continue;
        };
        let gone = first_panel(tiling).id().to_owned();
        let gone_in_layout = opened_before
            .panels
            .iter()
            .find(|(id, _)| *id == gone)
            .map(|(_, layout_id)| layout_id.clone())
            .expect("the panel's id in the layout");
        let changed = with_layout(&dashboard, without_first(tiling));
        let changed = disrupt_dashboards::check(changed).expect("a dashboard");

        let after = saved(name, &changed, &layout);

        assert_eq!(
            rounded(&opened(name, &after).dashboard.layout),
            rounded(&changed.layout),
            "{name}"
        );
        assert_eq!(after.config(&gone_in_layout), None, "{name}");
        kept_everything_not_shown(name, &layout, &after);
    }
}

#[test]
fn every_fixture_should_keep_what_its_plots_and_cameras_were_changed_to_show() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let opened_before = opened(name, &layout);
        let dashboard = opened_before.dashboard.clone();
        let changed = with_layout(&dashboard, dashboard.layout.as_ref().map(retuned));

        let after = saved(name, &changed, &layout);

        assert_eq!(opened(name, &after).dashboard, changed, "{name}");
        // Only the settings of the plots and cameras changed.
        let mut restored = after.json().clone();
        if let (Some(Value::Object(configs)), Some(Value::Object(originals))) = (
            restored.get_mut("configById"),
            layout.json().get("configById"),
        ) {
            for (_, layout_id) in &opened_before.panels {
                if let Some(original) = originals.get(layout_id) {
                    configs.insert(layout_id.clone(), original.clone());
                }
            }
        }
        assert_eq!(&restored, layout.json(), "{name}");
    }
}

#[test]
fn every_fixture_should_open_as_the_same_dashboard_after_a_save() {
    for (name, text) in FIXTURES {
        let layout = read(name, text);
        let dashboard = opened(name, &layout).dashboard;
        let rearranged = with_layout(&dashboard, dashboard.layout.as_ref().map(reversed));
        let after = saved(name, &rearranged, &layout);

        let again = saved(name, &opened(name, &after).dashboard, &after);

        assert_eq!(again.write(), after.write(), "{name}");
    }
}

/// What each layout opens as: every panel it reaches, Tab panels included, with nothing
/// left out, counted off the files by hand. Before panels were generic, 44 of these 76
/// were left out for having no kind here.
#[test]
fn each_fixture_should_open_every_panel_it_reaches() {
    let expected: [(&str, usize, usize); 15] = [
        ("aos-camera-feeds.json", 5, 0),
        ("aos-sent-too-fast-analysis.json", 6, 0),
        ("bitbots-monitoring.json", 22, 0),
        ("carlafox.json", 8, 0),
        ("fleetwise-vision-system-data.json", 3, 0),
        ("foxglove-diy-dvr-panel.json", 5, 0),
        ("foxglove-sdk-lerobot-with-tf.json", 4, 0),
        ("foxglove-sdk-lerobot.json", 4, 0),
        ("foxglove-sdk-oak-camera.json", 5, 0),
        ("jetracer-layout.json", 3, 0),
        ("mrpt-mvsim-3d-nav.json", 6, 0),
        ("nova-carter-virtual-joystick.json", 2, 0),
        ("openmowernext-default.json", 13, 0),
        ("viam-rover-ros-speed-debug.json", 1, 0),
        ("zed-display.json", 4, 0),
    ];

    let found: Vec<(&str, usize, usize)> = FIXTURES
        .iter()
        .map(|(name, text)| {
            let opened = opened(name, &read(name, text));
            (*name, opened.panels.len(), left_out(&opened).len())
        })
        .collect();
    assert_eq!(found, expected);
}

/// A tree as text: `[Type id]` a stack, `row(…)` and `col(…)` splits, a Tab panel's tabs
/// as `Tab id{"title": …}`.
fn shape(node: &Node) -> String {
    match node {
        Node::Tabs { panels, .. } => {
            let panels: Vec<String> = panels
                .iter()
                .map(|panel| match panel {
                    Panel::Generic { id, panel_type, .. } => format!("{panel_type} {id}"),
                    Panel::Tab { id, tabs, .. } => {
                        let tabs: Vec<String> = tabs
                            .iter()
                            .map(|page| {
                                let held = page.layout.as_ref().map_or("∅".to_owned(), shape);
                                format!("{:?}: {held}", page.title)
                            })
                            .collect();
                        format!("Tab {id}{{{}}}", tabs.join(", "))
                    }
                    other => format!("{other:?}"),
                })
                .collect();
            format!("[{}]", panels.join(" "))
        }
        Node::Split {
            direction,
            children,
            ..
        } => {
            let way = match direction {
                disrupt_dashboards::Direction::Row => "row",
                disrupt_dashboards::Direction::Column => "col",
            };
            let children: Vec<String> = children.iter().map(shape).collect();
            format!("{way}({})", children.join(", "))
        }
    }
}

#[test]
fn foxglove_sdk_lerobot_should_open_as_foxglove_shows_it() {
    let (name, text) = FIXTURES[7];
    let opened = opened(name, &read(name, text));
    let layout = opened.dashboard.layout.expect("a layout");

    assert_eq!(
        shape(&layout),
        "row(col([Plot l295fh], [Plot 15ur4re]), col([Image 1ein5c3], [RawMessages 33bjzas]))"
    );
    // The picture over the latest state, at the file's 76.51…%.
    let Node::Split { children, .. } = &layout else {
        panic!("a split");
    };
    let Node::Split { sizes, .. } = &children[1] else {
        panic!("a split");
    };
    assert_eq!(sizes, &[0.7651006711409396, 0.2348993288590604]);
    let image = disrupt_dashboards::panels(&layout)
        .into_iter()
        .find_map(|panel| match panel {
            Panel::Generic {
                panel_type, config, ..
            } if panel_type == "Image" => Some(config.clone()),
            _ => None,
        });
    assert_eq!(
        image.and_then(|c| c.pointer("/imageMode/imageTopic").cloned()),
        Some(serde_json::json!("/observation/images/front"))
    );
}

#[test]
fn openmowernext_should_open_its_tab_panel_with_its_tabs_as_foxglove_shows_them() {
    let (name, text) = FIXTURES[12];
    let opened = opened(name, &read(name, text));
    let layout = opened.dashboard.layout.expect("a layout");

    assert_eq!(
        shape(&layout),
        concat!(
            r#"[Tab 3h75d6h{"settings": row([Parameters 2tk0ho3], col([SourceInfo f2w7h8], "#,
            r#"[RosOut 1anfqcv])), "3D": col(row([3D 2gz3kf4], [map 3i1j9xz]), "#,
            r#"row([virtual-joystick.Virtual Joystick 1bz242v], col([Gauge 1nkddo2], "#,
            r#"row([Indicator 1otv6hv], [Plot 1rdecvu])), [DiagnosticSummary dqya88], "#,
            r#"[DiagnosticStatusPanel 42w5qw9], [RawMessages 28hnlsl]))}]"#
        )
    );
    // The file shows its second tab, "3D".
    let shown = match disrupt_dashboards::panels(&layout).first() {
        Some(Panel::Tab { active, .. }) => Some(*active),
        _ => None,
    };
    assert_eq!(shown, Some(1));
}

#[test]
fn every_fixture_should_say_in_words_what_it_does_not_show() {
    for (name, text) in FIXTURES {
        let opened = opened(name, &read(name, text));

        let silent: Vec<String> = opened
            .unshown
            .iter()
            .map(ToString::to_string)
            .filter(|words| words.trim().is_empty())
            .collect();
        assert_eq!(silent, Vec::<String>::new(), "{name}");
    }
}
