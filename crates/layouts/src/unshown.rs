//! What of a layout this app does not show, said plainly.

use std::fmt;

use disrupt_dashboards::{DEEPEST, MOST_PANELS, MOST_SIGNALS};

use crate::kinds::panel_name;
use crate::layout::panel_type;

/// Something in a Foxglove layout that the dashboard made from it does not show. All of
/// it is kept in the layout and written back when the dashboard is saved.
///
/// Every panel of a layout opens with its tile and its settings, whether or not the app
/// draws its type yet; which types it draws is the UI's registry's to say, so a panel of a
/// type not drawn yet is not listed here.
#[derive(Debug, Clone, PartialEq)]
pub enum Unshown {
    /// A panel of one of this app's own kinds whose settings name nothing to show, such
    /// as a Control panel with no component.
    Empty {
        /// Its id in the layout.
        panel: String,
        /// What it would need, such as "component".
        missing: &'static str,
    },
    /// A panel past the most a dashboard holds.
    TooMany {
        /// Its id in the layout.
        panel: String,
    },
    /// A panel a dashboard cannot hold: its settings are not an object or are too large,
    /// its type cannot be read, a Tab panel's settings are not what Foxglove writes, or it
    /// appears twice.
    Broken {
        /// Its id in the layout.
        panel: String,
        /// What is wrong.
        reason: String,
    },
    /// Settings of a panel of one of this app's own kinds that it does not use.
    Settings {
        /// Its id in the layout.
        panel: String,
        /// The settings, as named in the file.
        names: Vec<String>,
    },
    /// Signals of a Readings panel past the most it shows.
    PastLimit {
        /// Its id in the layout.
        panel: String,
        /// The signals not shown.
        signals: Vec<String>,
    },
    /// Splits nested deeper than a dashboard allows: the panels of the deepest are shown
    /// as tabs.
    TooDeep {
        /// Their ids in the layout.
        panels: Vec<String>,
    },
    /// Tabs of a Tab panel nested deeper than a dashboard allows: they are shown empty.
    DeepTabs {
        /// The Tab panel's id.
        panel: String,
        /// The tabs' titles.
        titles: Vec<String>,
    },
    /// The layout's variables. Not said any more: a dashboard opens with them
    /// (`globalVariables`). Kept so callers naming it still build.
    Variables {
        /// Their names.
        names: Vec<String>,
    },
    /// The layout's user scripts that cannot run here: those with no name or no code.
    /// The rest open with the dashboard (`userNodes`).
    UserScripts {
        /// Their names, or ids for those with none.
        names: Vec<String>,
    },
    /// The layout's playback settings, such as `speed 5`.
    Playback {
        /// Each with its value.
        settings: Vec<String>,
    },
    /// Anything else at the top of the file, such as `version`.
    Other {
        /// The keys.
        names: Vec<String>,
    },
}

/// A panel's id as a person reads it: the name Foxglove shows for its type, then the id.
fn named(id: &str) -> String {
    format!("{} panel {id}", panel_name(panel_type(id)))
}

fn list(items: &[String]) -> String {
    items.join(", ")
}

impl fmt::Display for Unshown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { panel, missing } => {
                write!(f, "The {} is not shown: it has no {missing}.", named(panel))
            }
            Self::TooMany { panel } => write!(
                f,
                "The {} is not shown: a dashboard holds at most {MOST_PANELS} panels.",
                named(panel)
            ),
            Self::Broken { panel, reason } => {
                write!(f, "The {} is not shown: {reason}.", named(panel))
            }
            Self::Settings { panel, names } => write!(
                f,
                "The {} is shown without these settings, which are kept: {}.",
                named(panel),
                list(names)
            ),
            Self::PastLimit { panel, signals } => write!(
                f,
                "The {} does not show the signals past the {MOST_SIGNALS} it shows ({}). \
                 They are kept.",
                named(panel),
                list(signals)
            ),
            Self::DeepTabs { panel, titles } => write!(
                f,
                "The tabs {} of the {} nest deeper than the {DEEPEST} a dashboard allows, so \
                 they are shown empty; what they hold is kept.",
                list(titles),
                named(panel)
            ),
            Self::TooDeep { panels } => write!(
                f,
                "Splits nest deeper than the {DEEPEST} a dashboard allows, so these panels are \
                 shown as tabs: {}.",
                list(panels)
            ),
            Self::Variables { names } => write!(
                f,
                "The layout's variables are not used here yet: {}.",
                list(names)
            ),
            Self::UserScripts { names } => write!(
                f,
                "These user scripts of the layout have no name or no code, so are kept but not \
                 run: {}.",
                list(names)
            ),
            Self::Playback { settings } => write!(
                f,
                "The layout's playback settings are not used here yet: {}.",
                list(settings)
            ),
            Self::Other { names } => write!(
                f,
                "These parts of the layout are kept but not used here: {}.",
                list(names)
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn display_should_say_what_an_empty_panel_lacks() {
        let unshown = Unshown::Empty {
            panel: "disrupt.Control!c".to_owned(),
            missing: "component",
        };

        assert_eq!(
            unshown.to_string(),
            "The Control panel disrupt.Control!c is not shown: it has no component."
        );
    }

    #[test]
    fn display_should_give_the_limit_a_panel_is_past() {
        assert_eq!(
            Unshown::TooMany {
                panel: "Plot!p".to_owned()
            }
            .to_string(),
            "The Plot panel Plot!p is not shown: a dashboard holds at most 100 panels."
        );
    }

    #[test]
    fn display_should_say_why_a_panel_is_broken() {
        assert_eq!(
            Unshown::Broken {
                panel: "Tab!t".to_owned(),
                reason: "it holds itself".to_owned()
            }
            .to_string(),
            "The Tab panel Tab!t is not shown: it holds itself."
        );
    }

    #[test]
    fn display_should_list_settings_kept() {
        assert_eq!(
            Unshown::Settings {
                panel: "disrupt.Control!k".to_owned(),
                names: strings(&["showLegend"])
            }
            .to_string(),
            "The Control panel disrupt.Control!k is shown without these settings, which are \
             kept: showLegend."
        );
    }

    #[test]
    fn display_should_say_which_readings_are_past_the_limit() {
        assert_eq!(
            Unshown::PastLimit {
                panel: "disrupt.Readings!r".to_owned(),
                signals: strings(&["s8", "s9"]),
            }
            .to_string(),
            "The Readings panel disrupt.Readings!r does not show the signals past the 8 it \
             shows (s8, s9). They are kept."
        );
    }

    #[test]
    fn display_should_say_which_tabs_nest_too_deep() {
        assert_eq!(
            Unshown::DeepTabs {
                panel: "Tab!t".to_owned(),
                titles: strings(&["Arm", "Base"]),
            }
            .to_string(),
            "The tabs Arm, Base of the Tab panel Tab!t nest deeper than the 8 a dashboard \
             allows, so they are shown empty; what they hold is kept."
        );
    }

    #[test]
    fn display_should_describe_what_the_layout_as_a_whole_loses() {
        let shown = [
            Unshown::TooDeep {
                panels: strings(&["Plot!a", "Plot!b"]),
            },
            Unshown::Variables {
                names: strings(&["steer"]),
            },
            Unshown::UserScripts {
                names: strings(&["Filter"]),
            },
            Unshown::Playback {
                settings: strings(&["speed 5"]),
            },
            Unshown::Other {
                names: strings(&["version"]),
            },
        ]
        .map(|u| u.to_string());

        assert_eq!(
            shown,
            [
                "Splits nest deeper than the 8 a dashboard allows, so these panels are shown \
                 as tabs: Plot!a, Plot!b.",
                "The layout's variables are not used here yet: steer.",
                "These user scripts of the layout have no name or no code, so are kept but not \
                 run: Filter.",
                "The layout's playback settings are not used here yet: speed 5.",
                "These parts of the layout are kept but not used here: version.",
            ]
        );
    }
}
