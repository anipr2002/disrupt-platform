//! The machine connection: talks to a stock viam-server and feeds what it reports into
//! the engine.
//!
//! [`Connector`] is the whole interface for the rest of the app. Give it an address
//! and it connects, keeps a session alive, finds what is on the machine, reads every
//! number it can from it as often as [`READS_PER_SECOND`] allows, and keeps
//! reconnecting if the machine goes away. Each number becomes an engine signal named
//! `<component>/<reading>` whose source is the machine's address.
//!
//! [`Client`] is one plain connection, for calls the connector does not make itself.
//!
//! # What is read
//!
//! | Kind | Signals |
//! |---|---|
//! | sensor, movement sensor, power sensor | every number in its readings, nested ones named by path (`linear_velocity/x`) |
//! | motor | `position` in revolutions, `power` from -1 to 1 |
//! | servo | `position` in degrees |
//! | encoder | `position` in ticks or degrees, as the encoder says |
//! | arm | `joint0`, `joint1`, … from the base outwards |
//!
//! Times are taken on this computer, halfway between asking and hearing back, because
//! viam-server's API does not say when a value was measured. When a component stops
//! answering, or the machine is lost, its signals get a gap.
//!
//! # Limits
//!
//! Direct gRPC only, never WebRTC through Viam's cloud, so a machine must be reachable
//! on the network this computer is on. TLS is used when the machine offers it.

mod client;
mod connector;
mod proto;
mod readings;
mod watch;

pub use client::{ApiKey, Client, ResourceName};
pub use connector::{Connector, KeyProblem, READS_PER_SECOND, Resource, State, Status};

/// Why talking to a machine failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MachineError {
    /// Nothing answered at the address, or it was not a viam-server.
    #[error("could not reach {address}: {reason}")]
    Unreachable {
        /// The address tried.
        address: String,
        /// What the connection library said.
        reason: String,
    },
    /// The machine wants an API key and none was given.
    #[error("{address} needs an API key")]
    NeedsKey {
        /// The machine's address.
        address: String,
    },
    /// The machine refused the API key given.
    #[error("{address} refused the API key")]
    KeyRefused {
        /// The machine's address.
        address: String,
    },
    /// viam-server answered a call with an error.
    #[error("{method} failed: {reason}")]
    Call {
        /// The method called, such as `GetReadings`.
        method: String,
        /// What viam-server said.
        reason: String,
    },
    /// No answer came in time.
    #[error("timed out {what}")]
    TimedOut {
        /// What was being waited for.
        what: String,
    },
    /// viam-server sent something this app cannot use.
    #[error("viam-server sent something unexpected: {what}")]
    Protocol {
        /// What it was.
        what: String,
    },
    /// The request needs a connected machine and there is none.
    #[error("not connected to a machine")]
    NotConnected,
}
