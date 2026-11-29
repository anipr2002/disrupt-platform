//! Opens a Foxglove layout file as a dashboard and prints what the dashboard shows, what
//! it does not, and whether saving it back gives the file back unchanged.
//!
//! ```sh
//! cargo run -p disrupt-layouts --example open -- crates/layouts/fixtures/bitbots-monitoring.json
//! ```

use std::process::ExitCode;

use disrupt_dashboards::{Direction, Node, Panel};
use disrupt_layouts::{Layout, open, panel_name, save};

fn main() -> ExitCode {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: open <layout.json>");
        return ExitCode::FAILURE;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("could not read {path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let layout = match Layout::read(&text) {
        Ok(layout) => layout,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let opened = match open(&layout, "layout", "Layout") {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match &opened.dashboard.layout {
        Some(node) => print(node, 0),
        None => println!("(an empty dashboard)"),
    }
    println!();
    for (dashboard, foxglove) in &opened.panels {
        println!("{dashboard} is {foxglove}");
    }
    println!();
    for unshown in &opened.unshown {
        println!("- {unshown}");
    }
    let same = save(&opened.dashboard, Some(&layout)).map(|saved| saved.write() == text);
    println!();
    println!("saved back unchanged: {same:?}");
    ExitCode::SUCCESS
}

fn print(node: &Node, depth: usize) {
    let indent = "  ".repeat(depth);
    match node {
        Node::Split {
            direction,
            children,
            sizes,
        } => {
            let way = match direction {
                Direction::Row => "side by side",
                Direction::Column => "one above another",
            };
            println!("{indent}split, {way}:");
            for (child, size) in children.iter().zip(sizes) {
                println!("{indent}  {:.1} %", size * 100.0);
                print(child, depth + 2);
            }
        }
        Node::Tabs { panels, active } => {
            for (n, panel) in panels.iter().enumerate() {
                let mark = if panels.len() > 1 && n == *active {
                    "* "
                } else if panels.len() > 1 {
                    "  "
                } else {
                    ""
                };
                println!("{indent}{mark}{}", describe(panel));
                if let Panel::Tab { tabs, active, .. } = panel {
                    for (n, page) in tabs.iter().enumerate() {
                        let shown = if n == *active { " (shown)" } else { "" };
                        println!("{indent}  tab {:?}{shown}:", page.title);
                        match &page.layout {
                            Some(layout) => print(layout, depth + 2),
                            None => println!("{indent}    (empty)"),
                        }
                    }
                }
            }
        }
    }
}

fn describe(panel: &Panel) -> String {
    match panel {
        Panel::Scene { id } => format!("scene {id}"),
        Panel::Plot { id, signals } => format!("plot {id}: {}", signals.join(", ")),
        Panel::Camera { id, camera } => format!("camera {id}: {camera}"),
        Panel::Control { id, component } => format!("control {id}: {component}"),
        Panel::Log { id } => format!("log {id}"),
        Panel::Readings { id, signals } => format!("readings {id}: {}", signals.join(", ")),
        Panel::RawMessages { id, topic } => format!("raw messages {id}: {topic}"),
        Panel::Generic {
            id,
            panel_type,
            config,
        } => {
            let size = serde_json::to_string(config).map_or(0, |text| text.len());
            format!("{} {id} ({size} bytes of settings)", panel_name(panel_type))
        }
        Panel::Tab { id, tabs, .. } => format!("Tab {id}, {} tabs", tabs.len()),
    }
}
