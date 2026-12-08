//! The source the app shows, whichever kind it is, and the Rust side of every panel that
//! shows it.
//!
//! [`Sources`] holds one source at a time, of three kinds:
//!
//! - **A Foxglove WebSocket server**: foxglove_bridge on ROS 1 or ROS 2, a program on the
//!   Foxglove SDK, anything else that speaks the protocol (`disrupt_foxglove_ws`).
//! - **rosbridge**, on ROS 1 or ROS 2 (`disrupt_rosbridge`), whose channels are described
//!   as foxglove_bridge's are, so everything past the connection is shared.
//! - **Recordings**: MCAP files, ROS 1 bags, ROS 2 bags in SQLite and PX4 ULog files, on
//!   this computer or over HTTP, one or several merged by log time (`disrupt_files`),
//!   played back at a clock with Foxglove's controls: play, pause, seek, speed from 0.01×
//!   to 5×, loop ([`Playback`], [`PlaybackChange`]).
//!
//! A live source is connected to on a task of its own and reached for again whenever it
//! is lost, saying so in [`Status`] and in the problems. Recordings are read on threads of
//! their own, never on an async one.
//!
//! # What panels stand on
//!
//! Every panel's Rust side is a [`processor::Processor`], registered by name in
//! [`processor::PROCESSORS`]. It is given every message of the topics panels want, in
//! log-time order, on a thread of its own; it is told when to start over (a seek, another
//! source, a connection made again), and after a seek it is given each wanted topic's
//! latest message before the new time; and it answers its panels through one request,
//! naming the processor and carrying a JSON body, with JSON or with bytes. The
//! [`processor`] module is the contract, with an example to follow; Raw Messages
//! (`raw_messages`) and Plot (`plot`) are built on it.
//!
//! Each renderer says what its panels want through its own [`Viewer`]: a panel's topics
//! ([`Viewer::want`]), replacing what it said before, and its questions
//! ([`Viewer::ask`]). A live source subscribes to a topic only while some panel wants it
//! (over Wi-Fi, subscribing to everything would pull every camera), and a renderer that
//! goes takes its panels' wants with it.
//!
//! # Acting on a live source
//!
//! [`Sources::advertise`], [`Sources::publish`] (JSON in, encoded as the channel requires:
//! JSON where the server takes it, otherwise `ros1` or `cdr` from the type's definition),
//! [`Sources::unadvertise`], [`Sources::call`] for services, [`Sources::parameters`] and
//! [`Sources::set_parameters`]. Each refusal says why, with the server's reason where it
//! gives one. [`Sources::stop`] stops everything this app publishes at once: a zero
//! velocity on each topic it advertised as one, then every topic unadvertised; it says
//! what it did and what it could not do, and that it cannot stop anything else.
//!
//! # Exporting
//!
//! [`Sources::export`] writes a stretch of the recordings open to a new MCAP file, with
//! every topic or those chosen, on a thread of its own ([`export`]).
//!
//! # Problems
//!
//! What the app knows is wrong is in [`Sources::problems`] ([`problems`]): a live
//! server's own statuses (rosbridge's refusals and warnings read from its log),
//! channels that cannot be read, messages that would not decode or be read, the
//! stretches without a connection, the times this app held the server back, a ROS 2
//! bridge set to keep one message per topic (asked once per bridge and remembered in
//! [`BridgeChecks`], since asking stops the bridge for everyone; asked again with
//! [`Sources::check_bridge`]), files that had to be read through, and panels that fell
//! behind. No count of what a server dropped is promised (rule 13 of
//! `docs/plan.md`).

mod act;
pub mod checks;
mod encode;
pub mod event_types;
pub mod events;
pub mod export;
mod files;
pub mod graph;
pub mod launch;
mod live;
pub mod path;
pub mod problems;
pub mod processor;
mod qos;
pub mod rate;
pub mod scripts;
mod source;
mod sources;
pub mod summary;
mod topic;

#[cfg(test)]
mod testing;

pub use act::{Called, Parameter, Published, Stopped};
pub use checks::{BridgeChecks, Checked};
pub use events::{Event, EventBook, EventError, EventFrom};
pub use export::{Export, ExportError, ExportState, Exported};
pub use files::{Compare, Playback, PlaybackChange, PlayerStats, SPEEDS};
pub use graph::{Graph, GraphState};
pub use live::{Protocol, normalise_url, port_of};
pub use path::{PathCheck, PathProblem, Suggestion};
pub use problems::{Action as ProblemAction, Kind as ProblemKind, Level, Problem};
pub use scripts::{ScriptMessage, ScriptOutput};
pub use source::{Compared, Recorded, SourceView};
pub use sources::{
    Kind, LiveError, RecordingEvents, ServerSummary, Sources, State, Status, TopicInfo, Viewer,
};
pub use summary::Opened;
pub use topic::{SchemaRef, Topic};
