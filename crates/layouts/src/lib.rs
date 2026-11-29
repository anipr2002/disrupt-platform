//! Foxglove's layout files, read and written whole, and turned into this app's
//! dashboards and back (`docs/plan.md`, rule 11).
//!
//! The crate does no I/O and runs no async: text in, text out.

pub mod json;
mod kinds;
pub mod layout;
mod open;
mod unshown;

pub use disrupt_dashboards::Dashboard;
pub use kinds::panel_name;
pub use layout::{Layout, LayoutError, Mosaic, Split, Tab, TabPanel, UserScript, panel_type};
pub use open::{Opened, open};
pub use unshown::Unshown;
