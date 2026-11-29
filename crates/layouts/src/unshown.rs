//! What of a layout this app does not show, said plainly.

use std::fmt;

use disrupt_dashboards::{DEEPEST, MOST_PANELS, MOST_SIGNALS};

use crate::kinds::panel_name;
use crate::layout::panel_type;

/// Something in a Foxglove layout that the dashboard made from it does not show. All of
/// it is kept in the layout and written back when the dashboard is saved.
#[derive(Debug, Clone, PartialEq)]
pub enum Unshown {
    /// A panel of a type this app has no kind for yet.
    Panel {
        /// Its id in the layout.
        panel: String,
    },
    /// A panel of a kind shown here whose settings name nothing to show, such as an Image
    /// panel with no topic.
    Empty {
        /// Its id in the layout.
        panel: String,
        /// What it would need, such as "an image topic".
        missing: &'static str,
    },
    /// A panel past the most a dashboard holds.
    TooMany {
        /// Its id in the layout.
        panel: String,
    },
    /// A panel whose settings are not what its type takes, that is set to show what this
    /// app cannot show yet, or that appears twice.
    Broken {
        /// Its id in the layout.
        panel: String,
        /// What is wrong.
        reason: String,
    },
    /// Settings of a panel that is shown, which this app does not use yet.
    Settings {
        /// Its id in the layout.
        panel: String,
        /// The settings, as named in the file: `showLegend`, `imageMode.calibrationTopic`,
        /// `paths[].color` for a setting of a plot's series.
        names: Vec<String>,
    },
    /// Series of a plot that are not drawn.
    Series {
        /// Its id in the layout.
        panel: String,
        /// Series hidden in Foxglove, by their paths.
        hidden: Vec<String>,
        /// Series past the most a plot here draws.
        past_limit: Vec<String>,
    },
    /// Titles of a Tab panel's tabs, which a dashboard's tabs do not have.
    TabTitles {
        /// The Tab panel's id.
        panel: String,
        /// In order.
        titles: Vec<String>,
    },
    /// Tabs with nothing in them.
    EmptyTabs {
        /// The Tab panel's id.
        panel: String,
        /// How many.
        count: usize,
    },
    /// Tabs holding several panels side by side, which a dashboard's tabs cannot: their
    /// panels are shown one to a tab.
    Flattened {
        /// The Tab panel's id.
        panel: String,
        /// The titles of those tabs.
        titles: Vec<String>,
    },
    /// Splits nested deeper than a dashboard allows: the panels of the deepest are shown
    /// as tabs.
    TooDeep {
        /// Their ids in the layout.
        panels: Vec<String>,
    },
    /// The layout's variables.
    Variables {
        /// Their names.
        names: Vec<String>,
    },
    /// The layout's user scripts.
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
            Self::Panel { panel } => write!(
                f,
                "The {} is not shown: this app has no such panel yet. It is kept with its \
                 settings.",
                named(panel)
            ),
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
            Self::Series {
                panel,
                hidden,
                past_limit,
            } => {
                write!(f, "The {} does not draw", named(panel))?;
                if !hidden.is_empty() {
                    write!(f, " the series hidden in Foxglove ({})", list(hidden))?;
                }
                if !hidden.is_empty() && !past_limit.is_empty() {
                    write!(f, " or")?;
                }
                if !past_limit.is_empty() {
                    write!(
                        f,
                        " the series past the {MOST_SIGNALS} a plot here draws ({})",
                        list(past_limit)
                    )?;
                }
                write!(f, ". They are kept.")
            }
            Self::TabTitles { panel, titles } => write!(
                f,
                "The {} is shown without its tab titles: {}.",
                named(panel),
                list(titles)
            ),
            Self::EmptyTabs { panel, count } => write!(
                f,
                "The {} has {count} empty tab{} that {} not shown.",
                named(panel),
                if *count == 1 { "" } else { "s" },
                if *count == 1 { "is" } else { "are" }
            ),
            Self::Flattened { panel, titles } => write!(
                f,
                "The {} shows the panels of the tabs {} one to a tab; how they are arranged \
                 inside those tabs is kept but not shown.",
                named(panel),
                list(titles)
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
                "The layout's user scripts do not run here yet: {}.",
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
    fn display_should_name_a_panel_by_what_foxglove_calls_it() {
        let unshown = Unshown::Panel {
            panel: "CallService!2k".to_owned(),
        };

        assert_eq!(
            unshown.to_string(),
            "The Service Call panel CallService!2k is not shown: this app has no such panel \
             yet. It is kept with its settings."
        );
    }

    #[test]
    fn display_should_say_what_an_empty_panel_lacks() {
        let unshown = Unshown::Empty {
            panel: "Image!c".to_owned(),
            missing: "image topic",
        };

        assert_eq!(
            unshown.to_string(),
            "The Image panel Image!c is not shown: it has no image topic."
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
                panel: "Plot!p".to_owned(),
                names: strings(&["showLegend", "paths[].color"])
            }
            .to_string(),
            "The Plot panel Plot!p is shown without these settings, which are kept: \
             showLegend, paths[].color."
        );
    }

    #[test]
    fn display_should_say_which_series_are_hidden_and_which_past_the_limit() {
        let both = Unshown::Series {
            panel: "Plot!p".to_owned(),
            hidden: strings(&["/a.x"]),
            past_limit: strings(&["/b.y"]),
        };
        let hidden = Unshown::Series {
            panel: "Plot!p".to_owned(),
            hidden: strings(&["/a.x"]),
            past_limit: Vec::new(),
        };
        let past = Unshown::Series {
            panel: "Plot!p".to_owned(),
            hidden: Vec::new(),
            past_limit: strings(&["/b.y"]),
        };

        assert_eq!(
            [both, hidden, past].map(|u| u.to_string()),
            [
                "The Plot panel Plot!p does not draw the series hidden in Foxglove (/a.x) or \
                 the series past the 8 a plot here draws (/b.y). They are kept.",
                "The Plot panel Plot!p does not draw the series hidden in Foxglove (/a.x). They \
                 are kept.",
                "The Plot panel Plot!p does not draw the series past the 8 a plot here draws \
                 (/b.y). They are kept.",
            ]
        );
    }

    #[test]
    fn display_should_describe_what_a_tab_panel_loses() {
        let titles = Unshown::TabTitles {
            panel: "Tab!t".to_owned(),
            titles: strings(&["Arm", "Base"]),
        };
        let one_empty = Unshown::EmptyTabs {
            panel: "Tab!t".to_owned(),
            count: 1,
        };
        let two_empty = Unshown::EmptyTabs {
            panel: "Tab!t".to_owned(),
            count: 2,
        };
        let flattened = Unshown::Flattened {
            panel: "Tab!t".to_owned(),
            titles: strings(&["Arm"]),
        };

        assert_eq!(
            [titles, one_empty, two_empty, flattened].map(|u| u.to_string()),
            [
                "The Tab panel Tab!t is shown without its tab titles: Arm, Base.",
                "The Tab panel Tab!t has 1 empty tab that is not shown.",
                "The Tab panel Tab!t has 2 empty tabs that are not shown.",
                "The Tab panel Tab!t shows the panels of the tabs Arm one to a tab; how they \
                 are arranged inside those tabs is kept but not shown.",
            ]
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
                "The layout's user scripts do not run here yet: Filter.",
                "The layout's playback settings are not used here yet: speed 5.",
                "These parts of the layout are kept but not used here: version.",
            ]
        );
    }
}
