//! Agent access: the door an AI agent on this computer comes through to use the
//! machine and the engine.
//!
//! Agents speak MCP. The app serves the tools in [`tools`] on a Unix socket only its
//! user can open ([`socket::listen`], [`socket::serve`]); an agent starts this app's
//! binary with the argument `mcp`, which bridges its standard input and output to that
//! socket ([`socket::bridge`]).
//!
//! What an agent may do is decided here, not in anything it is told (rule 9 of
//! `docs/plan.md`). Tools are grouped by risk ([`Group`]); the operator sets a [`Rule`]
//! for each, and by default every move is put to them. Stopping is always allowed.
//! Once the operator presses Stop, every move is refused until they allow agents again
//! ([`Desk::hold`]); looking goes on.
//! Every call, allowed or not, is recorded on the [`Desk`] with its arguments, its
//! outcome and its times, and the operator's window shows it on the timeline beside
//! the robot's data (rule 10).

mod desk;
mod episodes;
mod moves;
pub mod socket;
mod source;
pub mod tools;

pub use desk::{
    ASK_PATIENCE, Call, CallKind, CallState, DROPS_ROBOT, Decider, Desk, FIRST_RUN, Group,
    JOURNAL_CAPACITY, OPERATOR, Policy, Present, Refusal, Rule,
};
pub use episodes::{BookedEpisode, EpisodeBook, EpisodeMark};
pub use moves::{Move, words};
pub use socket::{
    AgentError, bridge, default_socket, launch_command, listen, open, run_bridge, serve,
    socket_from_args,
};
pub use source::{Latest, MESSAGE_PATIENCE_S, MOST_MESSAGE_PATIENCE_S, SourceLook};
pub use tools::{INSTRUCTIONS, Tools};
