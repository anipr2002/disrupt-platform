//! A live source: a connection to foxglove_bridge (ROS 1 and ROS 2), to a program built on
//! the Foxglove SDK, or to anything else that serves the Foxglove WebSocket protocol, and
//! what the app shows of it.
//!
//! [`Bridges`] holds the one source the app has at a time. Connecting returns at once; a
//! task on tokio makes the connection (`disrupt_foxglove_ws`) and keeps it, and reaches
//! for the server again whenever it is lost, saying so in [`Status`] and in the
//! problems. While connected it keeps, for every topic the server offers:
//!
//! - its channel and a [`disrupt_decode::Decoder`] made from the channel's schema, or why
//!   none could be made;
//! - how often its messages arrive ([`rate`]), while it is subscribed to;
//! - its latest message, as the bytes that arrived, so a Raw Messages panel can be shown
//!   it at once. It is decoded only when asked for, on a blocking thread, and cut down to
//!   what a screen can show ([`summary`]) before it leaves: a 6 MB picture or a
//!   100,000-point cloud never reaches the UI whole.
//!
//! Topics are subscribed to only while something wants them. Each renderer says what it
//! shows through its own [`Viewer`] ([`Wants`]): the topics of its Raw Messages panels,
//! the message paths it plots, and whether its topic list is open, which shows every
//! topic's rate and so takes every readable topic. What no renderer wants any more is
//! unsubscribed, and a renderer that goes takes its wants with it.
//!
//! A message path to plot ([`path`]) is checked and completed against the topics as it is
//! typed, then compiled to a reader that takes the number straight from each message's
//! bytes (ROS 1 and CDR) or from the decoded message (the other encodings). Messages of a
//! plotted topic go to a thread of their own, which reads them and appends the numbers to
//! an engine signal named by the path, with the bridge's address as its source; the
//! plots draw it like any other signal, with min/max per pixel.
//!
//! What the app knows is wrong is in [`Bridges::problems`] ([`problems`]): the server's
//! own statuses, channels that cannot be read, messages that would not decode or be read,
//! the stretches without a connection, the times this app held the server back
//! (`Event::HeldBack`), and a ROS 2 bridge set to keep one message per topic, read from
//! its `get_parameters` service on connecting. No count of what the server dropped is
//! promised (rule 13 of `docs/plan.md`).

mod bridge;
pub mod path;
mod plot;
pub mod problems;
mod qos;
pub mod rate;
pub mod summary;

pub use bridge::{
    Bridges, DEFAULT_PORT, LATEST_WAIT, Latest, LiveError, PLOT_CAPACITY, PlotStatus,
    ServerSummary, State, Status, TopicInfo, Viewer, Wants, normalise_url, port_of,
};
pub use path::{PathCheck, PathProblem, Suggestion};
pub use problems::{Kind, Level, Problem};
pub use summary::Opened;
