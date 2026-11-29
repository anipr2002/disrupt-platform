//! A client for rosbridge's v2 protocol: how live data reaches this app from a robot that
//! runs rosbridge (`rosbridge_server`, ROS 1 or ROS 2) rather than foxglove_bridge.
//!
//! It works the way Foxglove's own rosbridge source did. The robot's topics and their full
//! definitions come from `/rosapi/topics_and_raw_types`, asked for again every few seconds.
//! ROS 1 is told from ROS 2 by which log type is among the topics, or failing that by
//! `/rosapi/get_ros_version`. Every subscription asks for `compression: "cbor-raw"`, so each
//! message arrives as the bytes ROS serialized (CDR with its header on ROS 2, ROS 1's own
//! serialization on ROS 1), wrapped in a little CBOR, and is handed on as those bytes with a
//! [`Channel`] that describes it exactly as `crates/foxglove-ws` describes its channels:
//! topic, message encoding (`cdr` or `ros1`), schema name, schema encoding (`ros2msg` or
//! `ros1msg`) and the definition. The decoders in `crates/decode` read them unchanged.
//!
//! rosbridge takes from a client only JSON: messages to publish and service arguments are
//! written with the type's field names, and service answers come back as JSON.
//!
//! rosbridge sends no `status` messages, on ROS 2 or ROS 1, so what it refuses shows up
//! only in its own log. The client reads that log on `/rosout` and reports a refusal of one
//! of its requests as [`Event::Refused`] (see [`client`]).
//!
//! [`protocol`] reads and writes the protocol with no I/O; [`client`] runs a connection on
//! tokio.
//!
//! ```no_run
//! # async fn run() -> Result<(), disrupt_rosbridge::ClientError> {
//! use disrupt_rosbridge::{Event, Options, connect};
//!
//! let (client, mut events) = connect("ws://robot.local:9090", Options::default()).await?;
//! let wanted: Vec<_> = client
//!     .channels()
//!     .iter()
//!     .filter(|channel| channel.topic == "/joint_states")
//!     .map(|channel| channel.id)
//!     .collect();
//! client.subscribe(&wanted).await?;
//! while let Some(event) = events.recv().await {
//!     match event {
//!         Event::Message(message) => {
//!             println!("{} bytes on {}", message.data.len(), message.channel.topic)
//!         }
//!         Event::Refused { request, reason } => println!("refused {request:?}: {reason}"),
//!         Event::Closed(_) => break,
//!         _ => {}
//!     }
//! }
//! # Ok(())
//! # }
//! ```

mod cbor;
pub mod client;
pub mod protocol;

pub use cbor::CborError;
pub use client::{
    Client, ClientError, Event, HELD_BACK_REPORTED, Message, Options, Request, Stats, connect,
};
pub use protocol::{
    Channel, ChannelId, Level, ProtocolError, PublicationId, Qos, RosVersion, Schema,
    SubscribeOptions, SubscriptionId, Unreadable,
};
