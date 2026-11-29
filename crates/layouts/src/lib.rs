//! Foxglove's layout files, read and written whole, and turned into this app's
//! dashboards and back, so that a layout made in Foxglove opens here and a dashboard
//! made here opens in Foxglove (`docs/plan.md`, rule 11).
//!
//! - [`Layout::read`] reads a layout from the text of its file and [`Layout::write`]
//!   gives the text back: byte for byte when nothing changed, and otherwise with only what
//!   changed rewritten. Nothing in the file is dropped, understood or not ([`layout`]
//!   describes the format as real files hold it).
//! - [`open`] turns a layout into a [`Dashboard`]: Foxglove's splits in two into splits
//!   of several children with their shares, `Tab` panels into stacks of tabs, and each
//!   panel into this app's kind for it where there is one. It says, in [`Unshown`], what
//!   the dashboard does not show: panels of kinds this app does not have yet, settings
//!   it does not use, plot series it does not draw, tab titles, variables, user scripts.
//! - [`save`] writes a dashboard back into the layout it was opened from, changing only
//!   what the dashboard changed, and keeping everything it does not show, or into a layout
//!   of its own.
//!
//! | Foxglove panel | Shown as |
//! |---|---|
//! | `3D`, `3D Panel` | Scene |
//! | `Plot` | Plot, of the paths of the series Foxglove draws (at most 8) |
//! | `Image`, `ImageViewPanel` | Camera, of the image topic |
//! | `RosOut` (Log) | Log |
//! | `RawMessages` | Raw Messages, of a whole topic; one showing a field or a filter of a message is not shown yet |
//! | `Tab` | Stacks of tabs |
//! | `disrupt.Control`, `disrupt.Readings` | Control, Readings: this app's own, so that a dashboard saved as a layout keeps them |
//! | State Transitions, Map, Gauge, Indicator, Table, Teleop, Publish, Service Call, Parameters, Diagnostics, Data Source Info, User Scripts, Variable Slider, Markdown, Audio, Topic Graph, Transform Tree, extension panels | not shown yet; kept with their settings |
//!
//! A plot's series and a camera's topic are message paths and topics, which the app does
//! not plot or show from yet; they are carried across as the signal names and camera
//! names the dashboard holds.
//!
//! The crate does no I/O and runs no async: text in, text out.

mod convert;
pub mod json;
mod kinds;
pub mod layout;
mod open;
mod save;
mod unshown;

pub use disrupt_dashboards::Dashboard;
pub use kinds::panel_name;
pub use layout::{Layout, LayoutError, Mosaic, Split, Tab, TabPanel, UserScript, panel_type};
pub use open::{Opened, open};
pub use save::save;
pub use unshown::Unshown;
