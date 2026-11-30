//! Foxglove's layout files, read and written whole, and turned into this app's
//! dashboards and back, so that a layout made in Foxglove opens here and a dashboard
//! made here opens in Foxglove (`docs/plan.md`, rule 11).
//!
//! - [`Layout::read`] reads a layout from the text of its file and [`Layout::write`]
//!   gives the text back: byte for byte when nothing changed, and otherwise with only what
//!   changed rewritten. Nothing in the file is dropped, understood or not ([`layout`]
//!   describes the format as real files hold it).
//! - [`open`] turns a layout into a [`Dashboard`]: Foxglove's splits in two into splits
//!   of several children with their shares, `Tab` panels into the dashboard's Tab panels
//!   with their titled tabs, and every other panel into a panel of its type with
//!   Foxglove's settings for it, whole. It says, in [`Unshown`], what the dashboard does
//!   not show: panels it cannot hold (settings that are not an object, a Tab panel that
//!   holds itself, past 100 panels), user scripts, playback settings. Its variables
//!   (`globalVariables`) open with it, and [`save`] writes them back. Which
//!   panel types the app draws is the UI's registry's to say; a type it does not draw yet
//!   keeps its tile and settings.
//! - [`save`] writes a dashboard back into the layout it was opened from, changing only
//!   what the dashboard changed, and keeping everything it does not show, or into a layout
//!   of its own.
//!
//! | Foxglove panel | Opened as |
//! |---|---|
//! | `Tab` | a Tab panel: each tab's title, what it holds arranged as it was, the tab shown |
//! | `disrupt.Control`, `disrupt.Readings` | Control, Readings: this app's own, so that a machine dashboard saved as a layout keeps them |
//! | every other type, extension panels too | a generic panel of that type, with its settings whole |
//!
//! A dashboard's own kinds that no layout opens as are written as Foxglove's: a Scene as
//! `3D`, a plot as `Plot` of its signals' paths, a camera as `Image`, the log as `RosOut`,
//! Raw Messages as `RawMessages` of its topic.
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
