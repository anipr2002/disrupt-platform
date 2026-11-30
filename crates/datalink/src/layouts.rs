//! Foxglove layouts in and out of a source's dashboards (`crates/layouts`): a layout
//! file's text imported as a new dashboard, kept beside it, and a dashboard exported as
//! a layout, written back into the one it was imported from so that what a dashboard
//! does not hold (variables, user scripts, playback, panels it cannot hold) comes back,
//! and the same bytes come back where nothing changed.
//!
//! Both read or write files, so neither belongs on an async thread.

use disrupt_dashboards::{Dashboard, DashboardError, Dashboards, Kept};
use disrupt_layouts::{Layout, open, save};

/// Why a layout could not be imported or exported.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum LayoutsError {
    /// The text is not a Foxglove layout, or a dashboard could not be made of it.
    #[error("{0}")]
    Layout(String),
    /// The dashboards could not be read or kept.
    #[error(transparent)]
    Dashboards(#[from] DashboardError),
}

/// A layout imported as a dashboard.
#[derive(Debug, PartialEq)]
pub(crate) struct Imported {
    /// The source's dashboards, the new one among them.
    pub kept: Kept,
    /// What of the layout the dashboard does not show, in words.
    pub unshown: Vec<String>,
}

/// Imports the layout `text` as the dashboard `id` called `name` among `machine`'s,
/// keeping `text` beside it for exporting. With `show`, it becomes the one shown.
pub(crate) fn import(
    dashboards: &Dashboards,
    machine: &str,
    id: &str,
    name: &str,
    text: String,
    show: bool,
) -> Result<Imported, LayoutsError> {
    let layout = Layout::read(&text).map_err(|e| LayoutsError::Layout(e.to_string()))?;
    let opened = open(&layout, id, name).map_err(|e| LayoutsError::Layout(e.to_string()))?;
    let unshown = opened.unshown.iter().map(ToString::to_string).collect();
    let kept = dashboards.import(machine, opened.dashboard, text, show)?;
    Ok(Imported { kept, unshown })
}

/// `dashboard`, one of `machine`'s, as the text of a Foxglove layout: written into the
/// layout it was imported from when it was, else into a layout of its own.
pub(crate) fn export(
    dashboards: &Dashboards,
    machine: &str,
    dashboard: &Dashboard,
) -> Result<String, LayoutsError> {
    let original = match dashboards.imported(machine, &dashboard.id) {
        Ok(original) => original,
        // One the source does not keep, as when nothing is kept, has none.
        Err(DashboardError::NotFound { .. }) => None,
        Err(e) => return Err(e.into()),
    };
    // A kept layout was read once already; one that no longer reads is left out.
    let original = original.and_then(|text| Layout::read(&text).ok());
    let layout =
        save(dashboard, original.as_ref()).map_err(|e| LayoutsError::Layout(e.to_string()))?;
    Ok(layout.write())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: &str = r#"{"configById": {"Gauge!g": {"path": "/speed.data", "maxValue": 3.0},
  "Teleop!t": [1]}, "globalVariables": {"steer": 1}, "layout": {"first": "Gauge!g",
  "second": "Teleop!t", "direction": "row", "splitPercentage": 30}}"#;

    fn kept_in(folder: &std::path::Path) -> Dashboards {
        Dashboards::at(folder)
    }

    #[test]
    fn import_should_keep_a_dashboard_of_the_layout_and_show_it() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());

        let imported =
            import(&store, "ws://b", "d1", "Bench", LAYOUT.to_owned(), true).expect("imported");

        let panel = imported.kept.dashboards[0]
            .layout
            .as_ref()
            .map(|l| serde_json::to_value(disrupt_dashboards::panels(l)[0]).ok());
        assert_eq!(imported.kept.shown.as_deref(), Some("d1"));
        assert_eq!(
            panel,
            Some(Some(
                serde_json::json!({"kind": "panel", "id": "g", "type": "Gauge",
                "config": {"path": "/speed.data", "maxValue": 3.0}})
            ))
        );
    }

    #[test]
    fn import_should_say_in_words_what_the_dashboard_does_not_show() {
        let folder = tempfile::tempdir().expect("a temporary folder");

        let imported = import(
            &kept_in(folder.path()),
            "ws://b",
            "d1",
            "Bench",
            LAYOUT.to_owned(),
            true,
        )
        .expect("imported");

        assert_eq!(
            imported.unshown,
            ["The Teleop panel Teleop!t is not shown: its settings are not a JSON object."]
        );
    }

    #[test]
    fn import_should_refuse_text_that_is_not_a_layout() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());

        let refused = import(&store, "ws://b", "d1", "Bench", "[1, 2]".to_owned(), true);

        assert!(
            matches!(refused, Err(LayoutsError::Layout(_))),
            "{refused:?}"
        );
        assert_eq!(store.of("ws://b").map(|k| k.dashboards.len()), Ok(0));
    }

    #[test]
    fn export_should_give_back_the_layout_byte_for_byte_when_nothing_changed() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        let imported =
            import(&store, "ws://b", "d1", "Bench", LAYOUT.to_owned(), true).expect("imported");

        let text = export(&store, "ws://b", &imported.kept.dashboards[0]);

        assert_eq!(text.as_deref(), Ok(LAYOUT));
    }

    #[test]
    fn import_should_keep_the_layouts_variables_with_the_dashboard() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());

        import(&store, "ws://b", "d1", "Bench", LAYOUT.to_owned(), true).expect("imported");

        let kept = store.of("ws://b").expect("read");
        assert_eq!(
            kept.dashboards[0].global_variables.get("steer"),
            Some(&serde_json::json!(1))
        );
    }

    #[test]
    fn export_should_write_a_variable_changed_since_the_import() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        let imported =
            import(&store, "ws://b", "d1", "Bench", LAYOUT.to_owned(), true).expect("imported");
        let mut dashboard = imported.kept.dashboards[0].clone();
        dashboard
            .global_variables
            .insert("steer".to_owned(), serde_json::json!(-0.5));

        let text = export(&store, "ws://b", &dashboard);

        assert_eq!(
            text.as_deref(),
            Ok(LAYOUT.replace("\"steer\": 1", "\"steer\": -0.5").as_str())
        );
    }

    #[test]
    fn export_should_keep_what_the_dashboard_does_not_hold_when_it_changed() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let store = kept_in(folder.path());
        let imported =
            import(&store, "ws://b", "d1", "Bench", LAYOUT.to_owned(), true).expect("imported");
        let mut dashboard = imported.kept.dashboards[0].clone();
        if let Some(disrupt_dashboards::Node::Tabs { panels, .. }) = &mut dashboard.layout
            && let disrupt_dashboards::Panel::Generic { config, .. } = &mut panels[0]
        {
            config["maxValue"] = serde_json::json!(5);
        }

        let text = export(&store, "ws://b", &dashboard).expect("exported");

        let written: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(
            (
                &written["configById"]["Gauge!g"]["maxValue"],
                &written["configById"]["Teleop!t"],
                &written["globalVariables"],
                &written["layout"]["second"]
            ),
            (
                &serde_json::json!(5),
                &serde_json::json!([1]),
                &serde_json::json!({"steer": 1}),
                &serde_json::json!("Teleop!t")
            )
        );
    }

    #[test]
    fn export_should_write_a_dashboard_made_here_as_a_layout_of_its_own() {
        let dashboard: Dashboard = serde_json::from_str(
            r#"{"id": "d", "name": "Bridge", "layout": {"kind": "tabs", "active": 0,
            "panels": [{"kind": "panel", "id": "m", "type": "Markdown", "config":
            {"markdown": "Hi"}}]}}"#,
        )
        .expect("a dashboard");

        let text = export(&Dashboards::off(), "ws://b", &dashboard).expect("exported");

        let written: serde_json::Value = serde_json::from_str(&text).expect("JSON");
        assert_eq!(
            (&written["layout"], &written["configById"]["Markdown!m"]),
            (
                &serde_json::json!("Markdown!m"),
                &serde_json::json!({"markdown": "Hi"})
            )
        );
    }
}
