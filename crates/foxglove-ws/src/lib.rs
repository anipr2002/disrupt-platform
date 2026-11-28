//! A client for the Foxglove WebSocket protocol: how live robot data reaches this app
//! from foxglove_bridge (ROS 1 and ROS 2), from programs built on the Foxglove SDK, and
//! from anything else that serves the protocol.
//!
//! The protocol is not rosbridge's. rosbridge sends JSON (or CBOR) that a client must
//! ask `rosapi` to describe; this protocol sends each message in the encoding it was
//! written in (`cdr` for ROS 2, `ros1`, `protobuf`, `flatbuffer`, `json`), with its
//! schema advertised once per channel, framed in a few bytes of binary header. Nothing is
//! re-encoded on the robot, which is why foxglove_bridge is so much faster than
//! rosbridge. `docs/foxglove.md` has the background.
//!
//! [`protocol`] reads and writes every message of the protocol with no I/O, for all three
//! versions servers speak today (`foxglove.sdk.v1.1`, `foxglove.sdk.v1` and the original
//! `foxglove.websocket.v1`). [`client`] runs a connection on tokio: [`connect`] offers
//! every version, newest first, waits for the server to say who it is, and hands back a
//! [`Client`] to subscribe, publish, call services, get and set parameters, fetch files
//! and control playback, and a stream of [`Event`]s with everything the server sends.
//!
//! What a message means is not this crate's business. A [`Message`] carries its bytes
//! as they arrived, without a copy, with the [`Channel`] that says how to decode them.
//!
//! ```no_run
//! # async fn run() -> Result<(), disrupt_foxglove_ws::ClientError> {
//! use disrupt_foxglove_ws::{Event, Options, connect};
//!
//! let (client, mut events) = connect("ws://robot.local:8765", Options::default()).await?;
//! let wanted: Vec<_> = client
//!     .channels()
//!     .iter()
//!     .filter(|channel| channel.topic == "/joint_states")
//!     .map(|channel| channel.id)
//!     .collect();
//! client.subscribe(&wanted).await?;
//! while let Some(event) = events.recv().await {
//!     if let Event::Message(message) = event {
//!         println!("{} bytes on {}", message.data.len(), message.channel.topic);
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Channels usually arrive just after the server says who it is, so a program that wants
//! a topic waits for [`Event::Advertised`] rather than reading [`Client::channels`] at
//! once, as the example does for brevity.

pub mod client;
pub mod protocol;

pub use client::{
    Client, ClientError, Event, HELD_BACK_REPORTED, Message, Options, ServiceResponse, Stats,
    connect,
};
pub use protocol::{
    Capability, Channel, ChannelId, ClientChannelId, Level, Parameter, ParameterValue,
    PlaybackCommand, PlaybackState, PlaybackStatus, Schema, ServerInfo, Service, ServiceId, Status,
    Subprotocol, SubscriptionId,
};
