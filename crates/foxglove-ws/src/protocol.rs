//! The messages of the Foxglove WebSocket protocol, read and written with no I/O.
//!
//! [`Decoder`] turns what a server sends into [`ServerMessage`]s. It holds the one piece
//! of state needed to read a message: the schemas a `foxglove.sdk.v1.1` server has sent
//! on this connection, which its later advertisements name only by id. The functions
//! after it write what a client sends.
//!
//! Binary messages are little-endian, with a one-byte opcode first. A message's payload
//! is handed out as a slice of the frame it arrived in ([`Bytes`]), so reading one copies
//! nothing however large it is.
//!
//! The layouts follow the Foxglove SDK's own implementation (`foxglove` crate 0.31,
//! `src/protocol`), which is what foxglove_bridge now serves, and the original
//! specification in `foxglove/ws-protocol`, which older bridges serve.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use bytes::{Buf, Bytes};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// A server's id for one of its channels.
pub type ChannelId = u64;
/// This client's id for one of its subscriptions; message data names it, not the channel.
pub type SubscriptionId = u32;
/// A server's id for one of its services.
pub type ServiceId = u32;
/// This client's id for a channel it publishes on.
pub type ClientChannelId = u32;

/// A version of the protocol, as named in the WebSocket handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Subprotocol {
    /// `foxglove.sdk.v1.1`, the Foxglove SDK's current version: an advertisement sends
    /// each schema once per connection and names it by id after that.
    SdkV1_1,
    /// `foxglove.sdk.v1`, the Foxglove SDK's first version: every advertisement carries
    /// its channels' schemas whole.
    SdkV1,
    /// `foxglove.websocket.v1`, the original protocol, spoken by foxglove_bridge before it
    /// moved to the SDK and by the `ws-protocol` libraries.
    WebsocketV1,
}

impl Subprotocol {
    /// Every version this client speaks, newest first, which is how it offers them.
    pub const ALL: [Subprotocol; 3] = [
        Subprotocol::SdkV1_1,
        Subprotocol::SdkV1,
        Subprotocol::WebsocketV1,
    ];

    /// The name used in the `Sec-WebSocket-Protocol` header.
    pub fn name(self) -> &'static str {
        match self {
            Subprotocol::SdkV1_1 => "foxglove.sdk.v1.1",
            Subprotocol::SdkV1 => "foxglove.sdk.v1",
            Subprotocol::WebsocketV1 => "foxglove.websocket.v1",
        }
    }

    /// The version a header names. The match is exact: `foxglove.sdk.v1.1` is not
    /// `foxglove.sdk.v1`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name.trim())
    }
}

/// Something a server can do beyond sending messages, as its `serverInfo` lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Takes messages a client publishes.
    ClientPublish,
    /// Gets and sets parameters.
    Parameters,
    /// Says when parameters change.
    ParametersSubscribe,
    /// Sends its own clock, for data that is not on the wall clock (a simulation, a log).
    Time,
    /// Answers service calls.
    Services,
    /// Says which nodes publish, subscribe to and provide what.
    ConnectionGraph,
    /// Serves files by URI, such as a robot description's meshes.
    Assets,
    /// Plays recorded data back under the client's control.
    PlaybackControl,
}

impl Capability {
    /// The name in `serverInfo`.
    pub fn name(self) -> &'static str {
        match self {
            Capability::ClientPublish => "clientPublish",
            Capability::Parameters => "parameters",
            Capability::ParametersSubscribe => "parametersSubscribe",
            Capability::Time => "time",
            Capability::Services => "services",
            Capability::ConnectionGraph => "connectionGraph",
            Capability::Assets => "assets",
            Capability::PlaybackControl => "playbackControl",
        }
    }
}

/// What a server says about itself when a client connects.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ServerInfo {
    /// The server's name, for people.
    pub name: String,
    /// What it can do, by name, including names this client does not know.
    pub capabilities: Vec<String>,
    /// The message encodings it takes from clients, for publishing and service calls.
    pub supported_encodings: Vec<String>,
    /// Anything else it wants to say, such as the ROS distribution.
    pub metadata: BTreeMap<String, String>,
    /// Changes when the server starts over, so a client knows to drop what it kept.
    pub session_id: Option<String>,
    /// For a server playing data back: the first and last time it holds, in nanoseconds.
    pub data_range: Option<(u64, u64)>,
}

impl ServerInfo {
    /// Whether the server says it can do this.
    pub fn has(&self, capability: Capability) -> bool {
        self.capabilities.iter().any(|c| c == capability.name())
    }
}

/// What a channel's or a service's messages are, as the server described them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    /// The type's name, such as `foxglove.PointCloud` or `sensor_msgs/msg/Image`.
    pub name: String,
    /// How the schema is written: `protobuf` (a `FileDescriptorSet`), `flatbuffer` (a
    /// binary schema), `ros1msg`, `ros2msg`, `ros2idl`, `omgidl` or `jsonschema`. Empty
    /// when an older server did not say and it could not be told from the messages'
    /// encoding.
    pub encoding: String,
    /// The schema itself, already decoded from the base64 that binary schemas travel in.
    pub data: Bytes,
}

/// A stream of messages a server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The server's id for it.
    pub id: ChannelId,
    /// The topic, such as `/camera/image`.
    pub topic: String,
    /// How each message is written: `json`, `protobuf`, `flatbuffer`, `ros1`, `cdr`, or
    /// another the server names.
    pub encoding: String,
    /// What the messages are. Missing only for messages that describe themselves, such as
    /// JSON with no schema.
    pub schema: Option<Arc<Schema>>,
    /// Anything else the server says about it.
    pub metadata: BTreeMap<String, String>,
}

/// A channel in an advertisement that could not be read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// The id the server gave it.
    pub id: ChannelId,
    /// Its topic.
    pub topic: String,
    /// Why it could not be read.
    pub reason: String,
}

/// How serious a status is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// For information.
    Info,
    /// Something may be wrong.
    Warning,
    /// Something is wrong.
    Error,
}

/// A message from the server for the person using the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// How serious it is.
    pub level: Level,
    /// What it says.
    pub message: String,
    /// Set when the server may later take it back with `removeStatus`.
    pub id: Option<String>,
}

/// One side of a service: what its requests or its responses are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceMessage {
    /// How the messages are written. `None` from an older server, which takes and gives
    /// its own supported encoding.
    pub encoding: Option<String>,
    /// What the messages are.
    pub schema: Schema,
}

/// A service a server answers calls to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    /// The server's id for it.
    pub id: ServiceId,
    /// Its name, such as `/arm/set_mode`.
    pub name: String,
    /// Its type, such as `std_srvs/srv/SetBool`.
    pub service_type: String,
    /// What a request is, when the server says.
    pub request: Option<ServiceMessage>,
    /// What a response is, when the server says.
    pub response: Option<ServiceMessage>,
}

/// One topic or service in the connection graph, and who is on it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GraphEntry {
    /// The topic's or service's name.
    pub name: String,
    /// The publishers, subscribers or providers, by the server's ids for them.
    pub ids: Vec<String>,
}

/// A change to the connection graph: who publishes, subscribes to and provides what.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnectionGraphUpdate {
    /// Topics and their publishers, new or changed.
    pub published_topics: Vec<GraphEntry>,
    /// Topics and their subscribers, new or changed.
    pub subscribed_topics: Vec<GraphEntry>,
    /// Services and their providers, new or changed.
    pub advertised_services: Vec<GraphEntry>,
    /// Topics no longer in the graph.
    pub removed_topics: Vec<String>,
    /// Services no longer in the graph.
    pub removed_services: Vec<String>,
}

/// The value of a parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum ParameterValue {
    /// A whole number.
    Integer(i64),
    /// A floating-point number.
    Float(f64),
    /// True or false.
    Bool(bool),
    /// Text.
    String(String),
    /// Bytes, which travel as base64.
    Bytes(Bytes),
    /// A list of values.
    Array(Vec<ParameterValue>),
    /// Named values.
    Dict(BTreeMap<String, ParameterValue>),
}

/// A named parameter on the server.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    /// Its name, such as `/camera/exposure`.
    pub name: String,
    /// Its value; `None` when it is not set, or, when setting, to unset it.
    pub value: Option<ParameterValue>,
}

/// Whether a server playing data back is playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    /// Playing.
    Playing,
    /// Paused.
    Paused,
    /// Waiting for data.
    Buffering,
    /// At the end of the data.
    Ended,
}

/// Where a server playing data back is, and how fast it goes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackState {
    /// Whether it is playing.
    pub status: PlaybackStatus,
    /// The time it has reached, in nanoseconds.
    pub current_time: u64,
    /// How fast it plays, where 1 is as recorded.
    pub speed: f32,
    /// Whether it jumped to `current_time` rather than playing to it.
    pub did_seek: bool,
    /// The request this answers, if it answers one.
    pub request_id: Option<String>,
}

/// What a client asks a server playing data back to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackCommand {
    /// Play.
    Play,
    /// Pause.
    Pause,
}

/// Something a server sent.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    /// What the server is and can do. Sent first, and again when its session starts over.
    ServerInfo(ServerInfo),
    /// A message for the person using the client.
    Status(Status),
    /// Statuses taken back, by id.
    RemoveStatus(Vec<String>),
    /// Channels now offered.
    Advertise {
        /// Those that could be read.
        channels: Vec<Channel>,
        /// Those that could not, and why.
        unreadable: Vec<Unreadable>,
    },
    /// Channels no longer offered.
    Unadvertise(Vec<ChannelId>),
    /// Parameters' values, in answer to a request with that id or because they changed.
    ParameterValues {
        /// The parameters.
        parameters: Vec<Parameter>,
        /// The request answered, if any.
        id: Option<String>,
    },
    /// Services now answered.
    AdvertiseServices(Vec<Service>),
    /// Services no longer answered.
    UnadvertiseServices(Vec<ServiceId>),
    /// A change to the connection graph.
    ConnectionGraph(ConnectionGraphUpdate),
    /// A service call that failed.
    ServiceCallFailure {
        /// The service called.
        service_id: ServiceId,
        /// The call, as the client numbered it.
        call_id: u32,
        /// Why it failed.
        message: String,
    },
    /// A message on a channel the client subscribed to.
    MessageData {
        /// The subscription it came on.
        subscription_id: SubscriptionId,
        /// When it was logged, in nanoseconds.
        log_time: u64,
        /// The message, written in its channel's encoding.
        data: Bytes,
    },
    /// The server's clock, in nanoseconds.
    Time(u64),
    /// The answer to a service call.
    ServiceCallResponse {
        /// The service called.
        service_id: ServiceId,
        /// The call, as the client numbered it.
        call_id: u32,
        /// How the answer is written.
        encoding: String,
        /// The answer.
        payload: Bytes,
    },
    /// The answer to a request for a file.
    FetchAssetResponse {
        /// The request, as the client numbered it.
        request_id: u32,
        /// The file, or why the server could not give it.
        result: Result<Bytes, String>,
    },
    /// Where a server playing data back is.
    PlaybackState(PlaybackState),
    /// A message with an `op` this client does not know, which a newer server may send.
    Unknown {
        /// Its `op`.
        op: String,
    },
}

/// Why something a server sent could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// A binary message had no opcode.
    #[error("a binary message was empty")]
    EmptyBinary,
    /// A binary message had an opcode servers do not send.
    #[error("binary opcode {0} is not one a server sends")]
    UnknownOpcode(u8),
    /// A binary message ended before its header did.
    #[error("binary message with opcode {opcode} ended after {len} bytes, before its header did")]
    TooShort {
        /// The message's opcode.
        opcode: u8,
        /// How long it was.
        len: usize,
    },
    /// Text in a binary message was not UTF-8.
    #[error("text in binary message with opcode {0} is not UTF-8")]
    NotUtf8(u8),
    /// A playback state named a status the protocol does not have.
    #[error("playback status {0} is not one the protocol has")]
    PlaybackStatus(u8),
    /// A file's answer had a status the protocol does not have.
    #[error("fetch asset status {0} is not one the protocol has")]
    AssetStatus(u8),
    /// A text message was not what its `op` says it should be.
    #[error("`{op}` message could not be read: {source}")]
    Json {
        /// The message's `op`, or `?` when it had none.
        op: String,
        /// What was wrong.
        source: serde_json::Error,
    },
    /// A parameter's value did not match the type it said it had.
    #[error("parameter `{name}`: {reason}")]
    Parameter {
        /// The parameter's name.
        name: String,
        /// What was wrong.
        reason: String,
    },
}

/// Reads what a server sends on one connection.
#[derive(Debug, Default)]
pub struct Decoder {
    /// Schemas a `foxglove.sdk.v1.1` server has sent, which it names by id from then on.
    schemas: HashMap<u64, Arc<Schema>>,
}

impl Decoder {
    /// A decoder for a new connection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads a text message.
    ///
    /// A message with an `op` this client does not know is [`ServerMessage::Unknown`],
    /// not an error, so a newer server does not break an older client.
    pub fn read_text(&mut self, text: &str) -> Result<ServerMessage, ProtocolError> {
        #[derive(Deserialize)]
        struct Op<'a> {
            #[serde(borrow)]
            op: std::borrow::Cow<'a, str>,
        }
        let op = serde_json::from_str::<Op<'_>>(text)
            .map_err(|source| ProtocolError::Json {
                op: "?".into(),
                source,
            })?
            .op;
        let parse = |source| ProtocolError::Json {
            op: op.to_string(),
            source,
        };
        Ok(match op.as_ref() {
            "serverInfo" => {
                // The server starts its schema table over whenever it says who it is.
                self.schemas.clear();
                ServerMessage::ServerInfo(
                    serde_json::from_str::<wire::ServerInfo>(text)
                        .map_err(parse)?
                        .into(),
                )
            }
            "status" => {
                let status: wire::Status = serde_json::from_str(text).map_err(parse)?;
                ServerMessage::Status(Status {
                    level: match status.level {
                        0 => Level::Info,
                        1 => Level::Warning,
                        _ => Level::Error,
                    },
                    message: status.message,
                    id: status.id,
                })
            }
            "removeStatus" => ServerMessage::RemoveStatus(
                serde_json::from_str::<wire::RemoveStatus>(text)
                    .map_err(parse)?
                    .status_ids,
            ),
            "advertise" => {
                let advertise: wire::Advertise = serde_json::from_str(text).map_err(parse)?;
                self.advertise(advertise)
            }
            "unadvertise" => ServerMessage::Unadvertise(
                serde_json::from_str::<wire::Unadvertise>(text)
                    .map_err(parse)?
                    .channel_ids,
            ),
            "parameterValues" => {
                let values: wire::ParameterValues = serde_json::from_str(text).map_err(parse)?;
                ServerMessage::ParameterValues {
                    parameters: values
                        .parameters
                        .into_iter()
                        .map(read_parameter)
                        .collect::<Result<_, _>>()?,
                    id: values.id,
                }
            }
            "advertiseServices" => {
                let services: wire::AdvertiseServices =
                    serde_json::from_str(text).map_err(parse)?;
                ServerMessage::AdvertiseServices(
                    services.services.into_iter().map(read_service).collect(),
                )
            }
            "unadvertiseServices" => ServerMessage::UnadvertiseServices(
                serde_json::from_str::<wire::UnadvertiseServices>(text)
                    .map_err(parse)?
                    .service_ids,
            ),
            "connectionGraphUpdate" => {
                let graph: wire::ConnectionGraphUpdate =
                    serde_json::from_str(text).map_err(parse)?;
                ServerMessage::ConnectionGraph(graph.into())
            }
            "serviceCallFailure" => {
                let failure: wire::ServiceCallFailure =
                    serde_json::from_str(text).map_err(parse)?;
                ServerMessage::ServiceCallFailure {
                    service_id: failure.service_id,
                    call_id: failure.call_id,
                    message: failure.message,
                }
            }
            other => ServerMessage::Unknown {
                op: other.to_string(),
            },
        })
    }

    /// Reads a binary message. The payload it hands out shares `frame`'s memory.
    pub fn read_binary(&self, frame: Bytes) -> Result<ServerMessage, ProtocolError> {
        let Some(&opcode) = frame.first() else {
            return Err(ProtocolError::EmptyBinary);
        };
        let len = frame.len();
        let mut body = frame.slice(1..);
        let need = |body: &Bytes, bytes: usize| {
            if body.len() < bytes {
                Err(ProtocolError::TooShort { opcode, len })
            } else {
                Ok(())
            }
        };
        let text = |bytes: Bytes| {
            String::from_utf8(bytes.to_vec()).map_err(|_| ProtocolError::NotUtf8(opcode))
        };
        match opcode {
            1 => {
                need(&body, 4 + 8)?;
                let subscription_id = body.get_u32_le();
                let log_time = body.get_u64_le();
                Ok(ServerMessage::MessageData {
                    subscription_id,
                    log_time,
                    data: body,
                })
            }
            2 => {
                need(&body, 8)?;
                Ok(ServerMessage::Time(body.get_u64_le()))
            }
            3 => {
                need(&body, 4 + 4 + 4)?;
                let service_id = body.get_u32_le();
                let call_id = body.get_u32_le();
                let encoding_len = body.get_u32_le() as usize;
                need(&body, encoding_len)?;
                let encoding = text(body.split_to(encoding_len))?;
                Ok(ServerMessage::ServiceCallResponse {
                    service_id,
                    call_id,
                    encoding,
                    payload: body,
                })
            }
            4 => {
                need(&body, 4 + 1 + 4)?;
                let request_id = body.get_u32_le();
                let status = body.get_u8();
                let message_len = body.get_u32_le() as usize;
                need(&body, message_len)?;
                let message = body.split_to(message_len);
                let result = match status {
                    0 => Ok(body),
                    1 => Err(text(message)?),
                    other => return Err(ProtocolError::AssetStatus(other)),
                };
                Ok(ServerMessage::FetchAssetResponse { request_id, result })
            }
            5 => {
                need(&body, 1 + 8 + 4 + 1 + 4)?;
                let status = match body.get_u8() {
                    0 => PlaybackStatus::Playing,
                    1 => PlaybackStatus::Paused,
                    2 => PlaybackStatus::Buffering,
                    3 => PlaybackStatus::Ended,
                    other => return Err(ProtocolError::PlaybackStatus(other)),
                };
                let current_time = body.get_u64_le();
                let speed = body.get_f32_le();
                let did_seek = body.get_u8() != 0;
                let id_len = body.get_u32_le() as usize;
                need(&body, id_len)?;
                let request_id = match id_len {
                    0 => None,
                    _ => Some(text(body.split_to(id_len))?),
                };
                Ok(ServerMessage::PlaybackState(PlaybackState {
                    status,
                    current_time,
                    speed,
                    did_seek,
                    request_id,
                }))
            }
            other => Err(ProtocolError::UnknownOpcode(other)),
        }
    }

    fn advertise(&mut self, advertise: wire::Advertise) -> ServerMessage {
        for schema in advertise.schemas {
            // A schema that cannot be read is left out of the table; the channels that
            // name it are then reported as unreadable, which says which ones suffer.
            if let Ok(data) = schema_data(&schema.encoding, &schema.data) {
                self.schemas.insert(
                    schema.id,
                    Arc::new(Schema {
                        name: schema.name,
                        encoding: schema.encoding,
                        data,
                    }),
                );
            }
        }
        let mut channels = Vec::with_capacity(advertise.channels.len());
        let mut unreadable = Vec::new();
        for channel in advertise.channels {
            match self.channel_schema(&channel) {
                Ok(schema) => channels.push(Channel {
                    id: channel.id,
                    topic: channel.topic,
                    encoding: channel.encoding,
                    schema,
                    metadata: channel.metadata,
                }),
                Err(reason) => unreadable.push(Unreadable {
                    id: channel.id,
                    topic: channel.topic,
                    reason,
                }),
            }
        }
        ServerMessage::Advertise {
            channels,
            unreadable,
        }
    }

    fn channel_schema(&self, channel: &wire::Channel) -> Result<Option<Arc<Schema>>, String> {
        if let Some(id) = channel.schema_id {
            return self
                .schemas
                .get(&id)
                .cloned()
                .map(Some)
                .ok_or_else(|| format!("its schema, {id}, was never sent or could not be read"));
        }
        let name = channel.schema_name.as_deref().unwrap_or_default();
        let data = channel.schema.as_deref().unwrap_or_default();
        if channel.schema_encoding.is_none() && name.is_empty() && data.is_empty() {
            return Ok(None);
        }
        let encoding = channel
            .schema_encoding
            .clone()
            .unwrap_or_else(|| implied_schema_encoding(&channel.encoding).to_string());
        let data = schema_data(&encoding, data)
            .map_err(|error| format!("its schema is not valid base64: {error}"))?;
        Ok(Some(Arc::new(Schema {
            name: name.to_string(),
            encoding,
            data,
        })))
    }
}

/// The schema encoding that goes with a message encoding, for older servers that leave
/// `schemaEncoding` out. Foxglove's app makes the same guess.
fn implied_schema_encoding(message_encoding: &str) -> &'static str {
    match message_encoding {
        "json" => "jsonschema",
        "protobuf" => "protobuf",
        "flatbuffer" => "flatbuffer",
        "ros1" => "ros1msg",
        "cdr" => "ros2msg",
        _ => "",
    }
}

/// Binary schemas travel as base64 inside JSON; text schemas travel as themselves.
fn is_binary_schema(encoding: &str) -> bool {
    encoding == "protobuf" || encoding == "flatbuffer"
}

fn schema_data(encoding: &str, data: &str) -> Result<Bytes, base64::DecodeError> {
    if is_binary_schema(encoding) {
        BASE64.decode(data).map(Bytes::from)
    } else {
        Ok(Bytes::copy_from_slice(data.as_bytes()))
    }
}

fn schema_text(encoding: &str, data: &[u8]) -> String {
    if is_binary_schema(encoding) {
        BASE64.encode(data)
    } else {
        String::from_utf8_lossy(data).into_owned()
    }
}

fn read_service(service: wire::Service) -> Service {
    let side = |described: Option<wire::MessageSchema>, legacy: Option<String>, suffix: &str| match (
        described, legacy,
    ) {
        (Some(message), _) => Some(ServiceMessage {
            schema: Schema {
                data: schema_data(&message.schema_encoding, &message.schema).unwrap_or_default(),
                name: message.schema_name,
                encoding: message.schema_encoding,
            },
            encoding: Some(message.encoding),
        }),
        (None, Some(definition)) if !definition.is_empty() => Some(ServiceMessage {
            encoding: None,
            schema: Schema {
                name: format!("{}{suffix}", service.r#type),
                encoding: String::new(),
                data: Bytes::from(definition),
            },
        }),
        _ => None,
    };
    Service {
        request: side(service.request, service.request_schema, "_Request"),
        response: side(service.response, service.response_schema, "_Response"),
        id: service.id,
        name: service.name,
        service_type: service.r#type,
    }
}

fn read_parameter(parameter: wire::Parameter) -> Result<Parameter, ProtocolError> {
    let name = parameter.name;
    let wrong = |reason: &str| ProtocolError::Parameter {
        name: name.clone(),
        reason: reason.to_string(),
    };
    let value = match (parameter.r#type.as_deref(), parameter.value) {
        (_, None | Some(Value::Null)) => None,
        (Some("byte_array"), Some(Value::String(text))) => Some(ParameterValue::Bytes(
            BASE64
                .decode(text)
                .map(Bytes::from)
                .map_err(|_| wrong("its byte_array value is not valid base64"))?,
        )),
        (Some("byte_array"), Some(_)) => return Err(wrong("its byte_array value is not text")),
        (Some("float64"), Some(Value::Number(n))) => Some(ParameterValue::Float(
            n.as_f64()
                .ok_or_else(|| wrong("its float64 value is not a number"))?,
        )),
        (Some("float64_array"), Some(Value::Array(items))) => Some(ParameterValue::Array(
            items
                .iter()
                .map(|item| item.as_f64().map(ParameterValue::Float))
                .collect::<Option<_>>()
                .ok_or_else(|| wrong("its float64_array value holds something not a number"))?,
        )),
        (Some("float64" | "float64_array"), Some(_)) => {
            return Err(wrong("its value does not match its type"));
        }
        (_, Some(value)) => plain_value(value),
    };
    Ok(Parameter { name, value })
}

fn plain_value(value: Value) -> Option<ParameterValue> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(b) => ParameterValue::Bool(b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => ParameterValue::Integer(i),
            None => ParameterValue::Float(n.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(s) => ParameterValue::String(s),
        Value::Array(items) => {
            ParameterValue::Array(items.into_iter().filter_map(plain_value).collect())
        }
        Value::Object(map) => ParameterValue::Dict(
            map.into_iter()
                .filter_map(|(k, v)| plain_value(v).map(|v| (k, v)))
                .collect(),
        ),
    })
}

/// A channel this client publishes on, as it advertises it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientChannel {
    /// This client's id for it.
    pub id: ClientChannelId,
    /// The topic.
    pub topic: String,
    /// How each message is written; one of the server's supported encodings.
    pub encoding: String,
    /// What the messages are, when the encoding needs a schema.
    pub schema: Option<Schema>,
}

/// `subscribe`: send the messages of these channels, each under its subscription id.
pub fn subscribe(subscriptions: &[(SubscriptionId, ChannelId)]) -> String {
    let subscriptions: Vec<Value> = subscriptions
        .iter()
        .map(|(id, channel)| json!({ "id": id, "channelId": channel }))
        .collect();
    json!({ "op": "subscribe", "subscriptions": subscriptions }).to_string()
}

/// `unsubscribe`: stop these subscriptions.
pub fn unsubscribe(subscriptions: &[SubscriptionId]) -> String {
    json!({ "op": "unsubscribe", "subscriptionIds": subscriptions }).to_string()
}

/// `advertise`: this client will publish on these channels.
pub fn advertise(channels: &[ClientChannel]) -> String {
    let channels: Vec<Value> = channels
        .iter()
        .map(|channel| {
            let mut fields = Map::new();
            fields.insert("id".into(), channel.id.into());
            fields.insert("topic".into(), channel.topic.clone().into());
            fields.insert("encoding".into(), channel.encoding.clone().into());
            match &channel.schema {
                Some(schema) => {
                    fields.insert("schemaName".into(), schema.name.clone().into());
                    fields.insert("schemaEncoding".into(), schema.encoding.clone().into());
                    fields.insert(
                        "schema".into(),
                        schema_text(&schema.encoding, &schema.data).into(),
                    );
                }
                None => {
                    fields.insert("schemaName".into(), "".into());
                }
            }
            Value::Object(fields)
        })
        .collect();
    json!({ "op": "advertise", "channels": channels }).to_string()
}

/// `unadvertise`: this client no longer publishes on these channels.
pub fn unadvertise(channels: &[ClientChannelId]) -> String {
    json!({ "op": "unadvertise", "channelIds": channels }).to_string()
}

/// `getParameters`: send these parameters' values, answering with `id`. No names means
/// every parameter.
pub fn get_parameters(names: &[String], id: &str) -> String {
    json!({ "op": "getParameters", "parameterNames": names, "id": id }).to_string()
}

/// `setParameters`: set these parameters, answering with their new values under `id` if
/// one is given.
pub fn set_parameters(parameters: &[Parameter], id: Option<&str>) -> String {
    let parameters: Vec<Value> = parameters.iter().map(write_parameter).collect();
    let mut message = json!({ "op": "setParameters", "parameters": parameters });
    if let (Some(id), Some(fields)) = (id, message.as_object_mut()) {
        fields.insert("id".into(), id.into());
    }
    message.to_string()
}

/// `subscribeParameterUpdates`: say when these parameters change.
pub fn subscribe_parameter_updates(names: &[String]) -> String {
    json!({ "op": "subscribeParameterUpdates", "parameterNames": names }).to_string()
}

/// `unsubscribeParameterUpdates`: stop saying when these parameters change.
pub fn unsubscribe_parameter_updates(names: &[String]) -> String {
    json!({ "op": "unsubscribeParameterUpdates", "parameterNames": names }).to_string()
}

/// `subscribeConnectionGraph`: send the connection graph and its changes.
pub fn subscribe_connection_graph() -> String {
    json!({ "op": "subscribeConnectionGraph" }).to_string()
}

/// `unsubscribeConnectionGraph`: stop sending the connection graph.
pub fn unsubscribe_connection_graph() -> String {
    json!({ "op": "unsubscribeConnectionGraph" }).to_string()
}

/// `fetchAsset`: send the file at this URI, answering with `request_id`.
pub fn fetch_asset(request_id: u32, uri: &str) -> String {
    json!({ "op": "fetchAsset", "requestId": request_id, "uri": uri }).to_string()
}

fn write_parameter(parameter: &Parameter) -> Value {
    let mut fields = Map::new();
    fields.insert("name".into(), parameter.name.clone().into());
    match &parameter.value {
        None => {}
        // A float is typed so that 2.0 stays a float on a server that guesses from the
        // JSON, as the SDK's own client does.
        Some(ParameterValue::Float(f)) => {
            fields.insert("type".into(), "float64".into());
            fields.insert("value".into(), json!(f));
        }
        Some(ParameterValue::Bytes(bytes)) => {
            fields.insert("type".into(), "byte_array".into());
            fields.insert("value".into(), BASE64.encode(bytes).into());
        }
        Some(ParameterValue::Array(items))
            if !items.is_empty() && items.iter().all(|i| matches!(i, ParameterValue::Float(_))) =>
        {
            fields.insert("type".into(), "float64_array".into());
            fields.insert(
                "value".into(),
                plain_json(&ParameterValue::Array(items.clone())),
            );
        }
        Some(value) => {
            fields.insert("value".into(), plain_json(value));
        }
    }
    Value::Object(fields)
}

fn plain_json(value: &ParameterValue) -> Value {
    match value {
        ParameterValue::Integer(i) => json!(i),
        ParameterValue::Float(f) => json!(f),
        ParameterValue::Bool(b) => json!(b),
        ParameterValue::String(s) => json!(s),
        ParameterValue::Bytes(bytes) => json!(BASE64.encode(bytes)),
        ParameterValue::Array(items) => Value::Array(items.iter().map(plain_json).collect()),
        ParameterValue::Dict(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), plain_json(v)))
                .collect(),
        ),
    }
}

/// Binary opcode 1 from a client: a message on a channel it advertised.
pub fn client_message_data(channel: ClientChannelId, data: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(1 + 4 + data.len());
    frame.push(1);
    frame.extend_from_slice(&channel.to_le_bytes());
    frame.extend_from_slice(data);
    frame
}

/// Binary opcode 2 from a client: a call to a service, numbered by the client.
pub fn service_call_request(
    service: ServiceId,
    call: u32,
    encoding: &str,
    payload: &[u8],
) -> Vec<u8> {
    let mut frame = Vec::with_capacity(1 + 12 + encoding.len() + payload.len());
    frame.push(2);
    frame.extend_from_slice(&service.to_le_bytes());
    frame.extend_from_slice(&call.to_le_bytes());
    frame.extend_from_slice(&(encoding.len() as u32).to_le_bytes());
    frame.extend_from_slice(encoding.as_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// Binary opcode 3 from a client: play or pause a server playing data back, at a speed,
/// from a time if `seek_to` is given.
pub fn playback_control_request(
    command: PlaybackCommand,
    speed: f32,
    seek_to: Option<u64>,
    request_id: &str,
) -> Vec<u8> {
    let mut frame = Vec::with_capacity(1 + 1 + 4 + 1 + 8 + 4 + request_id.len());
    frame.push(3);
    frame.push(match command {
        PlaybackCommand::Play => 0,
        PlaybackCommand::Pause => 1,
    });
    frame.extend_from_slice(&speed.to_le_bytes());
    frame.push(u8::from(seek_to.is_some()));
    // The time is always there; it is read only when the flag before it is set.
    frame.extend_from_slice(&seek_to.unwrap_or(0).to_le_bytes());
    frame.extend_from_slice(&(request_id.len() as u32).to_le_bytes());
    frame.extend_from_slice(request_id.as_bytes());
    frame
}

/// The JSON as servers write it. Every field a server may leave out has a default, so
/// older and newer servers both read.
mod wire {
    use std::collections::BTreeMap;

    use serde::Deserialize;
    use serde_json::Value;

    #[derive(Deserialize)]
    pub struct Time {
        pub sec: u64,
        pub nsec: u64,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ServerInfo {
        #[serde(default)]
        pub name: String,
        #[serde(default)]
        pub capabilities: Vec<String>,
        #[serde(default)]
        pub supported_encodings: Vec<String>,
        #[serde(default)]
        pub metadata: BTreeMap<String, String>,
        #[serde(default)]
        pub session_id: Option<String>,
        #[serde(default)]
        pub data_start_time: Option<Time>,
        #[serde(default)]
        pub data_end_time: Option<Time>,
    }

    impl From<ServerInfo> for super::ServerInfo {
        fn from(info: ServerInfo) -> Self {
            let ns = |t: Time| t.sec.saturating_mul(1_000_000_000).saturating_add(t.nsec);
            Self {
                name: info.name,
                capabilities: info.capabilities,
                supported_encodings: info.supported_encodings,
                metadata: info.metadata,
                session_id: info.session_id,
                data_range: info
                    .data_start_time
                    .zip(info.data_end_time)
                    .map(|(start, end)| (ns(start), ns(end))),
            }
        }
    }

    #[derive(Deserialize)]
    pub struct Status {
        pub level: u8,
        pub message: String,
        #[serde(default)]
        pub id: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RemoveStatus {
        pub status_ids: Vec<String>,
    }

    #[derive(Deserialize)]
    pub struct Advertise {
        #[serde(default)]
        pub schemas: Vec<Schema>,
        pub channels: Vec<Channel>,
    }

    #[derive(Deserialize)]
    pub struct Schema {
        pub id: u64,
        pub name: String,
        pub encoding: String,
        pub data: String,
    }

    /// Both forms of a channel: with its schema inline, or naming one by id.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Channel {
        pub id: u64,
        pub topic: String,
        pub encoding: String,
        #[serde(default)]
        pub schema_name: Option<String>,
        #[serde(default)]
        pub schema_encoding: Option<String>,
        #[serde(default)]
        pub schema: Option<String>,
        #[serde(default)]
        pub schema_id: Option<u64>,
        #[serde(default)]
        pub metadata: BTreeMap<String, String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Unadvertise {
        pub channel_ids: Vec<u64>,
    }

    #[derive(Deserialize)]
    pub struct ParameterValues {
        pub parameters: Vec<Parameter>,
        #[serde(default)]
        pub id: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Parameter {
        pub name: String,
        #[serde(default)]
        pub r#type: Option<String>,
        #[serde(default)]
        pub value: Option<Value>,
    }

    #[derive(Deserialize)]
    pub struct AdvertiseServices {
        pub services: Vec<Service>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Service {
        pub id: u32,
        pub name: String,
        pub r#type: String,
        #[serde(default)]
        pub request: Option<MessageSchema>,
        #[serde(default)]
        pub response: Option<MessageSchema>,
        #[serde(default)]
        pub request_schema: Option<String>,
        #[serde(default)]
        pub response_schema: Option<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct MessageSchema {
        pub encoding: String,
        pub schema_name: String,
        pub schema_encoding: String,
        pub schema: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UnadvertiseServices {
        pub service_ids: Vec<u32>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ServiceCallFailure {
        pub service_id: u32,
        pub call_id: u32,
        pub message: String,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ConnectionGraphUpdate {
        #[serde(default)]
        pub published_topics: Vec<Published>,
        #[serde(default)]
        pub subscribed_topics: Vec<Subscribed>,
        #[serde(default)]
        pub advertised_services: Vec<Provided>,
        #[serde(default)]
        pub removed_topics: Vec<String>,
        #[serde(default)]
        pub removed_services: Vec<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Published {
        pub name: String,
        pub publisher_ids: Vec<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Subscribed {
        pub name: String,
        pub subscriber_ids: Vec<String>,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Provided {
        pub name: String,
        pub provider_ids: Vec<String>,
    }

    impl From<ConnectionGraphUpdate> for super::ConnectionGraphUpdate {
        fn from(graph: ConnectionGraphUpdate) -> Self {
            use super::GraphEntry;
            Self {
                published_topics: graph
                    .published_topics
                    .into_iter()
                    .map(|t| GraphEntry {
                        name: t.name,
                        ids: t.publisher_ids,
                    })
                    .collect(),
                subscribed_topics: graph
                    .subscribed_topics
                    .into_iter()
                    .map(|t| GraphEntry {
                        name: t.name,
                        ids: t.subscriber_ids,
                    })
                    .collect(),
                advertised_services: graph
                    .advertised_services
                    .into_iter()
                    .map(|s| GraphEntry {
                        name: s.name,
                        ids: s.provider_ids,
                    })
                    .collect(),
                removed_topics: graph.removed_topics,
                removed_services: graph.removed_services,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(decoder: &mut Decoder, value: Value) -> ServerMessage {
        decoder.read_text(&value.to_string()).unwrap()
    }

    fn advertised(message: ServerMessage) -> (Vec<Channel>, Vec<Unreadable>) {
        match message {
            ServerMessage::Advertise {
                channels,
                unreadable,
            } => (channels, unreadable),
            other => panic!("expected an advertisement, got {other:?}"),
        }
    }

    #[test]
    fn subprotocol_should_match_names_exactly() {
        assert_eq!(
            Subprotocol::from_name("foxglove.sdk.v1.1"),
            Some(Subprotocol::SdkV1_1)
        );
        assert_eq!(
            Subprotocol::from_name(" foxglove.websocket.v1"),
            Some(Subprotocol::WebsocketV1)
        );
        assert_eq!(Subprotocol::from_name("foxglove.sdk.v1.2"), None);
        assert_eq!(Subprotocol::from_name("foxglove.sdk"), None);
    }

    #[test]
    fn read_text_should_read_server_info_with_its_capabilities_and_data_range() {
        let message = text(
            &mut Decoder::new(),
            json!({
                "op": "serverInfo", "name": "bridge", "capabilities": ["time", "services", "somethingNew"],
                "supportedEncodings": ["cdr"], "metadata": {"ROS_DISTRO": "jazzy"},
                "sessionId": "s1", "dataStartTime": {"sec": 1, "nsec": 5}, "dataEndTime": {"sec": 2, "nsec": 0}
            }),
        );
        let ServerMessage::ServerInfo(info) = message else {
            panic!("expected serverInfo, got {message:?}");
        };
        assert!(info.has(Capability::Time) && info.has(Capability::Services));
        assert!(!info.has(Capability::ClientPublish));
        assert_eq!(info.capabilities.len(), 3);
        assert_eq!(info.metadata["ROS_DISTRO"], "jazzy");
        assert_eq!(info.data_range, Some((1_000_000_005, 2_000_000_000)));
    }

    #[test]
    fn read_text_should_decode_a_binary_schema_given_inline() {
        let descriptor = [0x0a, 0x03, b'a', 0x00, 0xff];
        let (channels, unreadable) = advertised(text(
            &mut Decoder::new(),
            json!({"op": "advertise", "channels": [{
                "id": 7, "topic": "/pose", "encoding": "protobuf", "schemaName": "foxglove.Pose",
                "schemaEncoding": "protobuf", "schema": BASE64.encode(descriptor),
                "metadata": {"frame": "map"}
            }]}),
        ));
        assert!(unreadable.is_empty());
        let schema = channels[0].schema.as_ref().unwrap();
        assert_eq!(
            (schema.name.as_str(), schema.encoding.as_str()),
            ("foxglove.Pose", "protobuf")
        );
        assert_eq!(&schema.data[..], &descriptor);
        assert_eq!(channels[0].metadata["frame"], "map");
    }

    #[test]
    fn read_text_should_keep_a_text_schema_as_written() {
        let (channels, _) = advertised(text(
            &mut Decoder::new(),
            json!({"op": "advertise", "channels": [{
                "id": 1, "topic": "/chatter", "encoding": "cdr", "schemaName": "std_msgs/msg/String",
                "schemaEncoding": "ros2msg", "schema": "string data"
            }]}),
        ));
        assert_eq!(
            &channels[0].schema.as_ref().unwrap().data[..],
            b"string data"
        );
    }

    #[test]
    fn read_text_should_infer_the_schema_encoding_an_older_server_leaves_out() {
        let (channels, _) = advertised(text(
            &mut Decoder::new(),
            json!({"op": "advertise", "channels": [
                {"id": 1, "topic": "/a", "encoding": "ros1", "schemaName": "std_msgs/String", "schema": "string data"},
                {"id": 2, "topic": "/b", "encoding": "cdr", "schemaName": "std_msgs/msg/String", "schema": "string data"}
            ]}),
        ));
        let encodings: Vec<_> = channels
            .iter()
            .map(|c| c.schema.as_ref().unwrap().encoding.as_str())
            .collect();
        assert_eq!(encodings, ["ros1msg", "ros2msg"]);
    }

    #[test]
    fn read_text_should_give_no_schema_to_a_channel_that_has_none() {
        let (channels, _) = advertised(text(
            &mut Decoder::new(),
            json!({"op": "advertise", "channels": [
                {"id": 1, "topic": "/free", "encoding": "json", "schemaName": "", "schema": ""}
            ]}),
        ));
        assert_eq!(channels[0].schema, None);
    }

    #[test]
    fn read_text_should_resolve_schema_ids_sent_in_an_earlier_advertisement() {
        let mut decoder = Decoder::new();
        text(
            &mut decoder,
            json!({"op": "advertise",
                "schemas": [{"id": 1, "name": "Pose", "encoding": "jsonschema", "data": "{}"}],
                "channels": [{"id": 1, "topic": "/a", "encoding": "json", "schemaId": 1}]}),
        );
        let (channels, unreadable) = advertised(text(
            &mut decoder,
            json!({"op": "advertise", "channels": [{"id": 2, "topic": "/b", "encoding": "json", "schemaId": 1}]}),
        ));
        assert!(unreadable.is_empty());
        assert_eq!(channels[0].schema.as_ref().unwrap().name, "Pose");
    }

    #[test]
    fn read_text_should_forget_schema_ids_when_the_server_says_who_it_is_again() {
        let mut decoder = Decoder::new();
        text(
            &mut decoder,
            json!({"op": "advertise",
                "schemas": [{"id": 1, "name": "Pose", "encoding": "jsonschema", "data": "{}"}],
                "channels": []}),
        );
        text(
            &mut decoder,
            json!({"op": "serverInfo", "name": "s", "capabilities": []}),
        );
        let (channels, unreadable) = advertised(text(
            &mut decoder,
            json!({"op": "advertise", "channels": [{"id": 2, "topic": "/b", "encoding": "json", "schemaId": 1}]}),
        ));
        assert!(channels.is_empty());
        assert_eq!(unreadable[0].topic, "/b");
    }

    #[test]
    fn read_text_should_report_a_channel_it_cannot_read_and_keep_the_rest() {
        let (channels, unreadable) = advertised(text(
            &mut Decoder::new(),
            json!({"op": "advertise", "channels": [
                {"id": 1, "topic": "/bad", "encoding": "protobuf", "schemaName": "X", "schemaEncoding": "protobuf", "schema": "not base64!"},
                {"id": 2, "topic": "/missing", "encoding": "json", "schemaId": 9},
                {"id": 3, "topic": "/good", "encoding": "json"}
            ]}),
        ));
        assert_eq!(channels.iter().map(|c| c.id).collect::<Vec<_>>(), vec![3]);
        assert_eq!(
            unreadable.iter().map(|u| u.id).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert!(unreadable[0].reason.contains("base64"));
    }

    #[test]
    fn read_text_should_read_services_described_both_ways() {
        let message = text(
            &mut Decoder::new(),
            json!({"op": "advertiseServices", "services": [
                {"id": 1, "name": "/new", "type": "pkg/srv/Set",
                 "request": {"encoding": "json", "schemaName": "Req", "schemaEncoding": "jsonschema", "schema": "{}"},
                 "response": {"encoding": "json", "schemaName": "Res", "schemaEncoding": "jsonschema", "schema": "{}"}},
                {"id": 2, "name": "/old", "type": "std_srvs/SetBool", "requestSchema": "bool data", "responseSchema": "bool success"}
            ]}),
        );
        let ServerMessage::AdvertiseServices(services) = message else {
            panic!("expected services, got {message:?}");
        };
        let new = services[0].request.as_ref().unwrap();
        assert_eq!(
            (new.encoding.as_deref(), new.schema.name.as_str()),
            (Some("json"), "Req")
        );
        let old = services[1].response.as_ref().unwrap();
        assert_eq!(old.encoding, None);
        assert_eq!(old.schema.name, "std_srvs/SetBool_Response");
        assert_eq!(&old.schema.data[..], b"bool success");
    }

    #[test]
    fn read_text_should_read_parameters_by_their_types() {
        let message = text(
            &mut Decoder::new(),
            json!({"op": "parameterValues", "id": "r1", "parameters": [
                {"name": "bytes", "type": "byte_array", "value": BASE64.encode([1, 2, 3])},
                {"name": "float", "type": "float64", "value": 2},
                {"name": "floats", "type": "float64_array", "value": [1, 2.5]},
                {"name": "int", "value": 4},
                {"name": "dict", "value": {"on": true, "label": "x"}},
                {"name": "unset"}
            ]}),
        );
        let ServerMessage::ParameterValues { parameters, id } = message else {
            panic!("expected parameters, got {message:?}");
        };
        assert_eq!(id.as_deref(), Some("r1"));
        let values: Vec<_> = parameters.into_iter().map(|p| p.value).collect();
        assert_eq!(
            values,
            vec![
                Some(ParameterValue::Bytes(Bytes::from_static(&[1, 2, 3]))),
                Some(ParameterValue::Float(2.0)),
                Some(ParameterValue::Array(vec![
                    ParameterValue::Float(1.0),
                    ParameterValue::Float(2.5)
                ])),
                Some(ParameterValue::Integer(4)),
                Some(ParameterValue::Dict(BTreeMap::from([
                    ("label".to_string(), ParameterValue::String("x".into())),
                    ("on".to_string(), ParameterValue::Bool(true)),
                ]))),
                None,
            ]
        );
    }

    #[test]
    fn read_text_should_refuse_a_parameter_whose_value_does_not_match_its_type() {
        let error = Decoder::new()
            .read_text(
                &json!({"op": "parameterValues", "parameters": [{"name": "p", "type": "float64", "value": "x"}]})
                    .to_string(),
            )
            .unwrap_err();
        assert!(matches!(error, ProtocolError::Parameter { name, .. } if name == "p"));
    }

    #[test]
    fn read_text_should_pass_an_unknown_op_through() {
        assert_eq!(
            text(&mut Decoder::new(), json!({"op": "somethingNew", "x": 1})),
            ServerMessage::Unknown {
                op: "somethingNew".into()
            }
        );
    }

    #[test]
    fn read_text_should_name_the_op_of_a_message_it_cannot_read() {
        let error = Decoder::new()
            .read_text(r#"{"op":"unadvertise","channelIds":"nope"}"#)
            .unwrap_err();
        assert!(matches!(error, ProtocolError::Json { op, .. } if op == "unadvertise"));
    }

    #[test]
    fn read_text_should_read_the_connection_graph_status_and_failures() {
        let mut decoder = Decoder::new();
        let graph = text(
            &mut decoder,
            json!({"op": "connectionGraphUpdate",
                "publishedTopics": [{"name": "/a", "publisherIds": ["n1"]}],
                "removedServices": ["/s"]}),
        );
        assert_eq!(
            graph,
            ServerMessage::ConnectionGraph(ConnectionGraphUpdate {
                published_topics: vec![GraphEntry {
                    name: "/a".into(),
                    ids: vec!["n1".into()]
                }],
                removed_services: vec!["/s".into()],
                ..Default::default()
            })
        );
        assert_eq!(
            text(
                &mut decoder,
                json!({"op": "status", "level": 1, "message": "slow", "id": "w"})
            ),
            ServerMessage::Status(Status {
                level: Level::Warning,
                message: "slow".into(),
                id: Some("w".into())
            })
        );
        assert_eq!(
            text(
                &mut decoder,
                json!({"op": "serviceCallFailure", "serviceId": 3, "callId": 4, "message": "no"})
            ),
            ServerMessage::ServiceCallFailure {
                service_id: 3,
                call_id: 4,
                message: "no".into()
            }
        );
    }

    #[test]
    fn read_binary_should_hand_out_message_data_without_copying_it() {
        let mut frame = vec![1];
        frame.extend_from_slice(&7u32.to_le_bytes());
        frame.extend_from_slice(&123_456_789_000u64.to_le_bytes());
        frame.extend_from_slice(b"payload");
        let frame = Bytes::from(frame);
        let start = frame.as_ptr() as usize;

        let message = Decoder::new().read_binary(frame).unwrap();

        let ServerMessage::MessageData {
            subscription_id,
            log_time,
            data,
        } = message
        else {
            panic!("expected message data, got {message:?}");
        };
        assert_eq!((subscription_id, log_time), (7, 123_456_789_000));
        assert_eq!(&data[..], b"payload");
        assert_eq!(data.as_ptr() as usize, start + 13);
    }

    #[test]
    fn read_binary_should_read_the_server_clock() {
        let mut frame = vec![2];
        frame.extend_from_slice(&42u64.to_le_bytes());
        assert_eq!(
            Decoder::new().read_binary(frame.into()).unwrap(),
            ServerMessage::Time(42)
        );
    }

    #[test]
    fn read_binary_should_read_a_service_call_response() {
        let mut frame = vec![3];
        frame.extend_from_slice(&10u32.to_le_bytes());
        frame.extend_from_slice(&12u32.to_le_bytes());
        frame.extend_from_slice(&4u32.to_le_bytes());
        frame.extend_from_slice(b"json{}");
        assert_eq!(
            Decoder::new().read_binary(frame.into()).unwrap(),
            ServerMessage::ServiceCallResponse {
                service_id: 10,
                call_id: 12,
                encoding: "json".into(),
                payload: Bytes::from_static(b"{}"),
            }
        );
    }

    #[test]
    fn read_binary_should_read_a_file_and_a_refusal_to_give_one() {
        let mut found = vec![4];
        found.extend_from_slice(&5u32.to_le_bytes());
        found.push(0);
        found.extend_from_slice(&0u32.to_le_bytes());
        found.extend_from_slice(b"mesh");
        let mut missing = vec![4];
        missing.extend_from_slice(&6u32.to_le_bytes());
        missing.push(1);
        missing.extend_from_slice(&5u32.to_le_bytes());
        missing.extend_from_slice(b"oh no");

        let decoder = Decoder::new();
        assert_eq!(
            decoder.read_binary(found.into()).unwrap(),
            ServerMessage::FetchAssetResponse {
                request_id: 5,
                result: Ok(Bytes::from_static(b"mesh"))
            }
        );
        assert_eq!(
            decoder.read_binary(missing.into()).unwrap(),
            ServerMessage::FetchAssetResponse {
                request_id: 6,
                result: Err("oh no".into())
            }
        );
    }

    #[test]
    fn read_binary_should_read_a_playback_state_with_and_without_a_request() {
        let state = |id: &str| {
            let mut frame = vec![5, 1];
            frame.extend_from_slice(&99u64.to_le_bytes());
            frame.extend_from_slice(&2.0f32.to_le_bytes());
            frame.push(1);
            frame.extend_from_slice(&(id.len() as u32).to_le_bytes());
            frame.extend_from_slice(id.as_bytes());
            Bytes::from(frame)
        };
        let decoder = Decoder::new();
        let expected = |request_id: Option<&str>| {
            ServerMessage::PlaybackState(PlaybackState {
                status: PlaybackStatus::Paused,
                current_time: 99,
                speed: 2.0,
                did_seek: true,
                request_id: request_id.map(str::to_string),
            })
        };
        assert_eq!(decoder.read_binary(state("")).unwrap(), expected(None));
        assert_eq!(
            decoder.read_binary(state("r7")).unwrap(),
            expected(Some("r7"))
        );
    }

    #[test]
    fn read_binary_should_refuse_a_frame_shorter_than_its_header() {
        let decoder = Decoder::new();
        for (opcode, header) in [(1u8, 12), (2, 8), (3, 12), (4, 9), (5, 18)] {
            let frame = Bytes::from([vec![opcode], vec![0; header - 1]].concat());
            assert!(
                matches!(
                    decoder.read_binary(frame),
                    Err(ProtocolError::TooShort { opcode: o, .. }) if o == opcode
                ),
                "opcode {opcode}"
            );
        }
        // A length inside the header that runs past the end.
        let mut frame = vec![3];
        frame.extend_from_slice(&[0; 8]);
        frame.extend_from_slice(&100u32.to_le_bytes());
        assert!(matches!(
            decoder.read_binary(frame.into()),
            Err(ProtocolError::TooShort { opcode: 3, .. })
        ));
    }

    #[test]
    fn read_binary_should_refuse_an_empty_frame_and_an_unknown_opcode() {
        let decoder = Decoder::new();
        assert!(matches!(
            decoder.read_binary(Bytes::new()),
            Err(ProtocolError::EmptyBinary)
        ));
        assert!(matches!(
            decoder.read_binary(Bytes::from_static(&[9, 0, 0])),
            Err(ProtocolError::UnknownOpcode(9))
        ));
    }

    #[test]
    fn client_message_data_should_put_the_channel_before_the_message() {
        assert_eq!(
            client_message_data(0x0102_0304, b"hi"),
            vec![1, 0x04, 0x03, 0x02, 0x01, b'h', b'i']
        );
    }

    #[test]
    fn service_call_request_should_lay_out_ids_then_encoding_then_payload() {
        assert_eq!(
            service_call_request(1, 2, "json", b"{}"),
            vec![
                2, 1, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0, b'j', b's', b'o', b'n', b'{', b'}'
            ]
        );
    }

    #[test]
    fn playback_control_request_should_carry_the_seek_time_only_when_flagged() {
        let mut expected = vec![3, 0];
        expected.extend_from_slice(&1.5f32.to_le_bytes());
        expected.push(1);
        expected.extend_from_slice(&77u64.to_le_bytes());
        expected.extend_from_slice(&2u32.to_le_bytes());
        expected.extend_from_slice(b"r1");
        assert_eq!(
            playback_control_request(PlaybackCommand::Play, 1.5, Some(77), "r1"),
            expected
        );
        let paused = playback_control_request(PlaybackCommand::Pause, 1.0, None, "");
        assert_eq!((paused[1], paused[6]), (1, 0));
        assert_eq!(&paused[7..15], &[0; 8]);
    }

    #[test]
    fn set_parameters_should_type_floats_and_bytes() {
        let message: Value = serde_json::from_str(&set_parameters(
            &[
                Parameter {
                    name: "f".into(),
                    value: Some(ParameterValue::Float(2.0)),
                },
                Parameter {
                    name: "b".into(),
                    value: Some(ParameterValue::Bytes(Bytes::from_static(&[255]))),
                },
                Parameter {
                    name: "fs".into(),
                    value: Some(ParameterValue::Array(vec![ParameterValue::Float(1.0)])),
                },
                Parameter {
                    name: "i".into(),
                    value: Some(ParameterValue::Integer(3)),
                },
                Parameter {
                    name: "unset".into(),
                    value: None,
                },
            ],
            Some("s1"),
        ))
        .unwrap();
        assert_eq!(
            message,
            json!({"op": "setParameters", "id": "s1", "parameters": [
                {"name": "f", "type": "float64", "value": 2.0},
                {"name": "b", "type": "byte_array", "value": "/w=="},
                {"name": "fs", "type": "float64_array", "value": [1.0]},
                {"name": "i", "value": 3},
                {"name": "unset"}
            ]})
        );
    }

    #[test]
    fn advertise_should_send_a_binary_schema_as_base64() {
        let message: Value = serde_json::from_str(&advertise(&[ClientChannel {
            id: 3,
            topic: "/cmd".into(),
            encoding: "protobuf".into(),
            schema: Some(Schema {
                name: "foxglove.Twist".into(),
                encoding: "protobuf".into(),
                data: Bytes::from_static(&[0, 1, 2]),
            }),
        }]))
        .unwrap();
        assert_eq!(
            message,
            json!({"op": "advertise", "channels": [{
                "id": 3, "topic": "/cmd", "encoding": "protobuf",
                "schemaName": "foxglove.Twist", "schemaEncoding": "protobuf", "schema": "AAEC"
            }]})
        );
    }

    #[test]
    fn subscribe_should_pair_each_subscription_with_its_channel() {
        let message: Value = serde_json::from_str(&subscribe(&[(1, 10), (2, 20)])).unwrap();
        assert_eq!(
            message,
            json!({"op": "subscribe", "subscriptions": [{"id": 1, "channelId": 10}, {"id": 2, "channelId": 20}]})
        );
    }
}
