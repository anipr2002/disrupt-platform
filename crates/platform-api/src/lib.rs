//! The data platform's API, as the server (`disrupt-platform-server`) serves it and the
//! app reaches it: its resources, named and shaped as Foxglove's API names and shapes
//! them (<https://docs.foxglove.dev/api>), so scripts written against Foxglove's port with
//! little change; and [`Client`], which reaches a server from threads that may block.
//!
//! Times travel as Foxglove's do: RFC 3339 in UTC with up to nine digits of fractions,
//! `2023-04-06T18:27:45.876543210Z`. Only what the server serves so far is here:
//! recordings, devices, topics, uploads and the link a recording is read from. Every
//! route is under `/v1`, as Foxglove's are.
//!
//! A recording is read in place, by range requests, as `disrupt-files` reads any MCAP
//! file over HTTP: [`Client::stream_link`] asks the server where (Foxglove's
//! `POST /data/stream`), and the answer is opened like any URL of a recording.
//!
//! A server with no sign-in answers only programs on its own computer. One with sign-in
//! ([`SignIn`] says where) answers requests carrying a token from its sign-in service.

mod accounts;
mod client;
#[cfg(any(test, feature = "stand-in"))]
pub mod stand_in;
mod types;

#[cfg(feature = "keychain")]
pub use accounts::Keychain;
pub use accounts::{Accounts, MemoryVault, Reach, Standing, Vault};
pub use client::{
    Client, ClientError, Credential, DEVICE_CLIENT, DeviceCode, DevicePoll, Holder,
    normalise_address,
};
pub use types::{
    ApiError, AuditEntry, Device, DeviceSummary, ImportStatus, Link, NewDevice, Recording,
    RecordingQuery, SignIn, SortOrder, StreamRequest, Topic, TopicQuery, UploadRequest,
};

/// Where a server listens unless told otherwise.
pub const DEFAULT_ADDRESS: &str = "http://127.0.0.1:4890";

/// The most items one listing returns, as Foxglove's API allows; asking for more is an
/// error.
pub const MOST_LISTED: u32 = 2000;
