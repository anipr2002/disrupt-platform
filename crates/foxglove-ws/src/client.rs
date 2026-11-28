//! A connection to a server that speaks the Foxglove WebSocket protocol.
//!
//! [`connect`] opens one and waits for the server to say who it is. It hands back a
//! [`Client`], to ask the server for things, and a receiver of [`Event`]s, everything the
//! server sends in the order it sent it. Two tasks run the connection: one reads, one
//! writes. Neither decodes a message's contents; that is CPU work and belongs elsewhere.
//!
//! Events go through a bounded queue. When whoever reads them falls behind, the reading
//! task waits, the socket stops being read, and the server sees its own send buffer fill,
//! which is where the protocol expects a slow client to be dealt with. Nothing is dropped
//! here. But servers drop then, and do not say so exactly: the Foxglove SDK (and so the
//! ROS 2 bridge) drops the oldest messages for a slow client and tells it nothing, and the
//! ROS 1 bridge sends one warning with no count at most every 2.5 s. So every time the
//! reading task has to wait, it is counted in [`Stats`], and a wait long enough to matter
//! is reported as [`Event::HeldBack`], with when it began, so a loss the server keeps to
//! itself can be put at a time. Counting what each topic delivered and lost
//! (`crates/ledger`) is the reader's job, since it needs sequence numbers from inside the
//! messages.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message as Frame};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::protocol::{
    self, Capability, Channel, ChannelId, ClientChannel, ClientChannelId, ConnectionGraphUpdate,
    Decoder, Parameter, PlaybackCommand, PlaybackState, ProtocolError, Schema, ServerInfo,
    ServerMessage, Service, ServiceId, Status, Subprotocol, SubscriptionId, Unreadable,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// The versions of the protocol to offer, newest first.
    pub subprotocols: Vec<Subprotocol>,
    /// How many events may wait to be read before the connection stops reading.
    pub event_capacity: usize,
    /// How long to wait for the server to say who it is.
    pub hello_timeout: Duration,
    /// The largest message to take. A point cloud or an uncompressed picture can be
    /// large; WebSocket libraries' usual limit of 16 MiB a frame is too small for them.
    pub max_message_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            subprotocols: Subprotocol::ALL.to_vec(),
            event_capacity: 4096,
            hello_timeout: Duration::from_secs(10),
            max_message_bytes: 1 << 30,
        }
    }
}

/// A message on a channel this client subscribed to.
#[derive(Debug, Clone)]
pub struct Message {
    /// The channel it came on, with its topic and schema.
    pub channel: Arc<Channel>,
    /// The subscription it came on.
    pub subscription: SubscriptionId,
    /// When it was logged, in nanoseconds.
    pub log_time: u64,
    /// The message, written in the channel's encoding. It shares the memory of the frame
    /// it arrived in.
    pub data: Bytes,
}

/// Something the server sent, or something that happened to the connection.
#[derive(Debug, Clone)]
pub enum Event {
    /// The server said who it is again, because its session started over.
    ServerInfo(Arc<ServerInfo>),
    /// Channels now offered.
    Advertised {
        /// Those that could be read.
        channels: Vec<Arc<Channel>>,
        /// Those that could not, and why.
        unreadable: Vec<Unreadable>,
    },
    /// Channels no longer offered. Subscriptions to them have ended.
    Unadvertised(Vec<ChannelId>),
    /// A message on a subscribed channel.
    Message(Message),
    /// The server's clock, in nanoseconds.
    Time(u64),
    /// A message from the server for the person using the client.
    Status(Status),
    /// Statuses the server took back, by id.
    StatusRemoved(Vec<String>),
    /// Services now answered.
    ServicesAdvertised(Vec<Arc<Service>>),
    /// Services no longer answered.
    ServicesUnadvertised(Vec<ServiceId>),
    /// A change to the connection graph.
    ConnectionGraph(ConnectionGraphUpdate),
    /// Parameters that changed, for a client subscribed to them.
    ParametersChanged(Vec<Parameter>),
    /// Where a server playing data back is.
    PlaybackState(PlaybackState),
    /// Something the server sent that could not be read. The connection carries on.
    Problem(String),
    /// Whoever reads these events fell behind, so the connection stopped reading the socket
    /// for `waited`, starting at `from_ns` (this computer's clock, nanoseconds since 1970).
    /// A server may have dropped messages in that time without saying so. Sent for waits of
    /// [`HELD_BACK_REPORTED`] or more; every wait is counted in [`Stats`].
    HeldBack {
        /// When the wait began.
        from_ns: u64,
        /// How long it lasted.
        waited: Duration,
    },
    /// The connection ended, with why when that is known. Nothing follows it.
    Closed(Option<String>),
}

/// The shortest wait reported as [`Event::HeldBack`]. Shorter ones are only counted: the
/// SDK's server holds 1,024 messages and the ROS 1 bridge 10 MB before dropping, which
/// only a high-rate topic fills that quickly.
pub const HELD_BACK_REPORTED: Duration = Duration::from_millis(10);

/// Everything a connection received, and every time it had to stop reading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames read from the socket.
    pub frames: u64,
    /// Messages handed on, on live subscriptions.
    pub messages: u64,
    /// Their bytes.
    pub message_bytes: u64,
    /// Messages for a subscription that had just ended, dropped here on purpose.
    pub after_unsubscribe: u64,
    /// Frames that could not be read, each also sent as [`Event::Problem`].
    pub unreadable: u64,
    /// Times the connection stopped reading because the events were not read fast enough.
    pub held_back: u64,
    /// How long, in all.
    pub held_back_for: Duration,
    /// The longest single wait.
    pub longest_hold: Duration,
}

/// A service's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceResponse {
    /// How the answer is written.
    pub encoding: String,
    /// The answer.
    pub payload: Bytes,
}

/// Why something asked of a connection did not happen.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The address could not be reached or the handshake failed.
    #[error("could not connect: {0}")]
    Connect(#[from] tungstenite::Error),
    /// The server took none of the versions of the protocol offered.
    #[error("the server speaks none of {offered}")]
    NoSubprotocol {
        /// The versions offered.
        offered: String,
    },
    /// The server did not say who it is in time, or closed first.
    #[error("the server did not say who it is within {0:?}")]
    NoServerInfo(Duration),
    /// Something the server sent first could not be read.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// The server does not do this.
    #[error("the server does not offer `{}`", .0.name())]
    NotSupported(Capability),
    /// No channel has this id.
    #[error("the server offers no channel {0}")]
    UnknownChannel(ChannelId),
    /// No service has this id.
    #[error("the server offers no service {0}")]
    UnknownService(ServiceId),
    /// This client publishes on no channel with this id.
    #[error("this client advertised no channel {0}")]
    UnknownClientChannel(ClientChannelId),
    /// The service said the call failed.
    #[error("the service call failed: {0}")]
    ServiceFailed(String),
    /// The server would not give the file.
    #[error("the server would not give the file: {0}")]
    AssetRefused(String),
    /// The connection has ended.
    #[error("the connection has ended{}", .0.as_deref().map(|why| format!(": {why}")).unwrap_or_default())]
    Closed(Option<String>),
}

/// Asks the server for things. Cheap to clone; every clone is the same connection.
#[derive(Clone, Debug)]
pub struct Client {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    subprotocol: Subprotocol,
    outgoing: mpsc::Sender<Frame>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    info: Arc<ServerInfo>,
    channels: HashMap<ChannelId, Arc<Channel>>,
    services: HashMap<ServiceId, Arc<Service>>,
    subscriptions: HashMap<SubscriptionId, Arc<Channel>>,
    client_channels: HashMap<ClientChannelId, ClientChannel>,
    calls: HashMap<u32, oneshot::Sender<Result<ServiceResponse, ClientError>>>,
    parameter_requests: HashMap<String, oneshot::Sender<Vec<Parameter>>>,
    assets: HashMap<u32, oneshot::Sender<Result<Bytes, ClientError>>>,
    next_id: u32,
    closed: Option<Option<String>>,
    stats: Stats,
}

impl State {
    fn next(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }
}

/// Connects to a server at `url` (`ws://host:port`) and waits for it to say who it is.
pub async fn connect(
    url: &str,
    options: Options,
) -> Result<(Client, mpsc::Receiver<Event>), ClientError> {
    let offered = options
        .subprotocols
        .iter()
        .map(|s| s.name())
        .collect::<Vec<_>>()
        .join(", ");
    let mut request = url.into_client_request()?;
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&offered).map_err(|_| ClientError::NoSubprotocol {
            offered: offered.clone(),
        })?,
    );
    let config = WebSocketConfig::default()
        .max_message_size(Some(options.max_message_bytes))
        .max_frame_size(Some(options.max_message_bytes));
    // Nagle's algorithm would hold small control messages back to batch them.
    let (socket, response) =
        tokio_tungstenite::connect_async_with_config(request, Some(config), true).await?;
    let subprotocol = response
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .and_then(Subprotocol::from_name)
        .ok_or(ClientError::NoSubprotocol { offered })?;

    let (sink, mut stream) = socket.split();
    let mut decoder = Decoder::new();
    let (info, early) =
        tokio::time::timeout(options.hello_timeout, hello(&mut stream, &mut decoder))
            .await
            .map_err(|_| ClientError::NoServerInfo(options.hello_timeout))??;

    let (outgoing, to_send) = mpsc::channel(1024);
    let (events, received) = mpsc::channel(options.event_capacity.max(1));
    let inner = Arc::new(Inner {
        subprotocol,
        outgoing,
        state: Mutex::new(State {
            info: Arc::new(info),
            ..State::default()
        }),
    });
    tokio::spawn(write(sink, to_send));
    tokio::spawn(read(Arc::clone(&inner), stream, decoder, early, events));
    Ok((Client { inner }, received))
}

/// Reads until `serverInfo`, keeping anything a server sent before it.
async fn hello(
    stream: &mut SplitStream<Socket>,
    decoder: &mut Decoder,
) -> Result<(ServerInfo, Vec<ServerMessage>), ClientError> {
    let mut early = Vec::new();
    while let Some(frame) = stream.next().await {
        let message = match frame? {
            Frame::Text(text) => decoder.read_text(&text)?,
            Frame::Binary(bytes) => decoder.read_binary(bytes)?,
            Frame::Close(_) => break,
            _ => continue,
        };
        match message {
            ServerMessage::ServerInfo(info) => return Ok((info, early)),
            other => early.push(other),
        }
    }
    Err(ClientError::Closed(Some(
        "the server closed the connection before saying who it is".into(),
    )))
}

async fn write(mut sink: SplitSink<Socket, Frame>, mut to_send: mpsc::Receiver<Frame>) {
    while let Some(frame) = to_send.recv().await {
        // Everything already queued goes out under one flush.
        if sink.feed(frame).await.is_err() {
            return;
        }
        while let Ok(frame) = to_send.try_recv() {
            if sink.feed(frame).await.is_err() {
                return;
            }
        }
        if sink.flush().await.is_err() {
            return;
        }
    }
    let _ = sink.close().await;
}

async fn read(
    inner: Arc<Inner>,
    mut stream: SplitStream<Socket>,
    mut decoder: Decoder,
    early: Vec<ServerMessage>,
    events: mpsc::Sender<Event>,
) {
    for message in early {
        if let Some(event) = inner.take(message) {
            hand_on(&inner, &events, event).await;
        }
    }
    let why = loop {
        let Some(frame) = stream.next().await else {
            break Some("the connection dropped".to_string());
        };
        let message = match frame {
            Ok(Frame::Text(text)) => decoder.read_text(&text),
            Ok(Frame::Binary(bytes)) => decoder.read_binary(bytes),
            Ok(Frame::Close(frame)) => {
                break Some(
                    frame
                        .map(|f| f.reason.to_string())
                        .filter(|reason| !reason.is_empty())
                        .unwrap_or_else(|| "the server closed the connection".into()),
                );
            }
            Ok(_) => continue,
            Err(error) => break Some(error.to_string()),
        };
        inner.state().stats.frames += 1;
        let event = match message {
            Ok(message) => inner.take(message),
            Err(error) => {
                inner.state().stats.unreadable += 1;
                Some(Event::Problem(error.to_string()))
            }
        };
        if let Some(event) = event {
            hand_on(&inner, &events, event).await;
        }
    };
    inner.end(why.clone());
    let _ = events.send(Event::Closed(why)).await;
}

/// Hands an event on, counting any wait for room. A receiver that has gone away still
/// leaves calls to answer, so reading goes on without it.
async fn hand_on(inner: &Inner, events: &mpsc::Sender<Event>, event: Event) {
    let event = match events.try_send(event) {
        Ok(()) | Err(TrySendError::Closed(_)) => return,
        Err(TrySendError::Full(event)) => event,
    };
    let from_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    let started = Instant::now();
    let _ = events.send(event).await;
    let waited = started.elapsed();
    {
        let mut state = inner.state();
        state.stats.held_back += 1;
        state.stats.held_back_for += waited;
        state.stats.longest_hold = state.stats.longest_hold.max(waited);
    }
    if waited >= HELD_BACK_REPORTED {
        let _ = events.send(Event::HeldBack { from_ns, waited }).await;
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in one message, answering any call waiting on it, and says what to tell the
    /// receiver of events.
    fn take(&self, message: ServerMessage) -> Option<Event> {
        let mut state = self.state();
        match message {
            ServerMessage::MessageData {
                subscription_id,
                log_time,
                data,
            } => {
                // A message for a subscription just ended can still be on its way.
                let Some(channel) = state.subscriptions.get(&subscription_id).cloned() else {
                    state.stats.after_unsubscribe += 1;
                    return None;
                };
                state.stats.messages += 1;
                state.stats.message_bytes += data.len() as u64;
                Some(Event::Message(Message {
                    channel,
                    subscription: subscription_id,
                    log_time,
                    data,
                }))
            }
            ServerMessage::Time(time) => Some(Event::Time(time)),
            ServerMessage::ServerInfo(info) => {
                let info = Arc::new(info);
                state.info = Arc::clone(&info);
                Some(Event::ServerInfo(info))
            }
            ServerMessage::Advertise {
                channels,
                unreadable,
            } => {
                let channels: Vec<Arc<Channel>> = channels.into_iter().map(Arc::new).collect();
                for channel in &channels {
                    state.channels.insert(channel.id, Arc::clone(channel));
                    for subscribed in state.subscriptions.values_mut() {
                        if subscribed.id == channel.id {
                            *subscribed = Arc::clone(channel);
                        }
                    }
                }
                Some(Event::Advertised {
                    channels,
                    unreadable,
                })
            }
            ServerMessage::Unadvertise(ids) => {
                for id in &ids {
                    state.channels.remove(id);
                }
                state
                    .subscriptions
                    .retain(|_, channel| !ids.contains(&channel.id));
                Some(Event::Unadvertised(ids))
            }
            ServerMessage::Status(status) => Some(Event::Status(status)),
            ServerMessage::RemoveStatus(ids) => Some(Event::StatusRemoved(ids)),
            ServerMessage::ParameterValues { parameters, id } => {
                match id.and_then(|id| state.parameter_requests.remove(&id)) {
                    Some(waiting) => {
                        let _ = waiting.send(parameters);
                        None
                    }
                    None => Some(Event::ParametersChanged(parameters)),
                }
            }
            ServerMessage::AdvertiseServices(services) => {
                let services: Vec<Arc<Service>> = services.into_iter().map(Arc::new).collect();
                for service in &services {
                    state.services.insert(service.id, Arc::clone(service));
                }
                Some(Event::ServicesAdvertised(services))
            }
            ServerMessage::UnadvertiseServices(ids) => {
                for id in &ids {
                    state.services.remove(id);
                }
                Some(Event::ServicesUnadvertised(ids))
            }
            ServerMessage::ConnectionGraph(graph) => Some(Event::ConnectionGraph(graph)),
            ServerMessage::ServiceCallResponse {
                call_id,
                encoding,
                payload,
                ..
            } => {
                if let Some(waiting) = state.calls.remove(&call_id) {
                    let _ = waiting.send(Ok(ServiceResponse { encoding, payload }));
                }
                None
            }
            ServerMessage::ServiceCallFailure {
                call_id, message, ..
            } => {
                if let Some(waiting) = state.calls.remove(&call_id) {
                    let _ = waiting.send(Err(ClientError::ServiceFailed(message)));
                }
                None
            }
            ServerMessage::FetchAssetResponse { request_id, result } => {
                if let Some(waiting) = state.assets.remove(&request_id) {
                    let _ = waiting.send(result.map_err(ClientError::AssetRefused));
                }
                None
            }
            ServerMessage::PlaybackState(playback) => Some(Event::PlaybackState(playback)),
            ServerMessage::Unknown { op } => {
                tracing::debug!(op, "skipped a message this client does not know");
                None
            }
        }
    }

    /// Marks the connection ended and fails every call still waiting.
    fn end(&self, why: Option<String>) {
        let mut state = self.state();
        state.closed = Some(why.clone());
        state.subscriptions.clear();
        for (_, waiting) in state.calls.drain() {
            let _ = waiting.send(Err(ClientError::Closed(why.clone())));
        }
        for (_, waiting) in state.assets.drain() {
            let _ = waiting.send(Err(ClientError::Closed(why.clone())));
        }
        // Dropping these wakes their callers with a closed connection.
        state.parameter_requests.clear();
    }

    fn check_open(state: &State) -> Result<(), ClientError> {
        match &state.closed {
            Some(why) => Err(ClientError::Closed(why.clone())),
            None => Ok(()),
        }
    }

    fn require(state: &State, capability: Capability) -> Result<(), ClientError> {
        Self::check_open(state)?;
        if state.info.has(capability) {
            Ok(())
        } else {
            Err(ClientError::NotSupported(capability))
        }
    }

    async fn send(&self, frame: Frame) -> Result<(), ClientError> {
        self.outgoing
            .send(frame)
            .await
            .map_err(|_| ClientError::Closed(self.state().closed.clone().flatten()))
    }

    fn closed_error(&self) -> ClientError {
        ClientError::Closed(self.state().closed.clone().flatten())
    }
}

impl Client {
    /// The version of the protocol the server chose.
    pub fn subprotocol(&self) -> Subprotocol {
        self.inner.subprotocol
    }

    /// What the server said about itself, most recently.
    pub fn server_info(&self) -> Arc<ServerInfo> {
        Arc::clone(&self.inner.state().info)
    }

    /// Every channel the server offers now, by id.
    pub fn channels(&self) -> Vec<Arc<Channel>> {
        let mut channels: Vec<_> = self.inner.state().channels.values().cloned().collect();
        channels.sort_by_key(|channel| channel.id);
        channels
    }

    /// Every service the server answers now, by id.
    pub fn services(&self) -> Vec<Arc<Service>> {
        let mut services: Vec<_> = self.inner.state().services.values().cloned().collect();
        services.sort_by_key(|service| service.id);
        services
    }

    /// Everything this connection has received, and every time it had to stop reading.
    pub fn stats(&self) -> Stats {
        self.inner.state().stats.clone()
    }

    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        self.inner.state().closed.is_some()
    }

    /// Asks for the messages of these channels, in one request. Returns a subscription
    /// for each, in the same order; their messages arrive as [`Event::Message`].
    pub async fn subscribe(
        &self,
        channels: &[ChannelId],
    ) -> Result<Vec<SubscriptionId>, ClientError> {
        let pairs = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            let mut pairs = Vec::with_capacity(channels.len());
            for id in channels {
                let channel = state
                    .channels
                    .get(id)
                    .cloned()
                    .ok_or(ClientError::UnknownChannel(*id))?;
                pairs.push((state.next(), channel));
            }
            // Known before the request goes, so the first message finds its channel.
            for (subscription, channel) in &pairs {
                state
                    .subscriptions
                    .insert(*subscription, Arc::clone(channel));
            }
            pairs
        };
        let ids: Vec<(SubscriptionId, ChannelId)> = pairs
            .iter()
            .map(|(subscription, channel)| (*subscription, channel.id))
            .collect();
        self.inner
            .send(Frame::text(protocol::subscribe(&ids)))
            .await?;
        Ok(ids
            .into_iter()
            .map(|(subscription, _)| subscription)
            .collect())
    }

    /// Ends these subscriptions. Messages already on their way are dropped.
    pub async fn unsubscribe(&self, subscriptions: &[SubscriptionId]) -> Result<(), ClientError> {
        {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            for id in subscriptions {
                state.subscriptions.remove(id);
            }
        }
        self.inner
            .send(Frame::text(protocol::unsubscribe(subscriptions)))
            .await
    }

    /// Says this client will publish on `topic`, with messages in `encoding` (one of the
    /// server's supported encodings) described by `schema`.
    pub async fn advertise(
        &self,
        topic: &str,
        encoding: &str,
        schema: Option<Schema>,
    ) -> Result<ClientChannelId, ClientError> {
        let channel = {
            let mut state = self.inner.state();
            Inner::require(&state, Capability::ClientPublish)?;
            let channel = ClientChannel {
                id: state.next(),
                topic: topic.to_string(),
                encoding: encoding.to_string(),
                schema,
            };
            state.client_channels.insert(channel.id, channel.clone());
            channel
        };
        self.inner
            .send(Frame::text(protocol::advertise(std::slice::from_ref(
                &channel,
            ))))
            .await?;
        Ok(channel.id)
    }

    /// Publishes one message on a channel this client advertised.
    pub async fn publish(&self, channel: ClientChannelId, data: &[u8]) -> Result<(), ClientError> {
        {
            let state = self.inner.state();
            Inner::check_open(&state)?;
            if !state.client_channels.contains_key(&channel) {
                return Err(ClientError::UnknownClientChannel(channel));
            }
        }
        self.inner
            .send(Frame::binary(protocol::client_message_data(channel, data)))
            .await
    }

    /// Stops publishing on a channel this client advertised.
    pub async fn unadvertise(&self, channel: ClientChannelId) -> Result<(), ClientError> {
        {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            state
                .client_channels
                .remove(&channel)
                .ok_or(ClientError::UnknownClientChannel(channel))?;
        }
        self.inner
            .send(Frame::text(protocol::unadvertise(&[channel])))
            .await
    }

    /// Calls a service with a request written in `encoding`, and waits for its answer.
    pub async fn call_service(
        &self,
        service: ServiceId,
        encoding: &str,
        request: &[u8],
    ) -> Result<ServiceResponse, ClientError> {
        let (call, answer) = {
            let mut state = self.inner.state();
            Inner::require(&state, Capability::Services)?;
            if !state.services.contains_key(&service) {
                return Err(ClientError::UnknownService(service));
            }
            let call = state.next();
            let (sender, answer) = oneshot::channel();
            state.calls.insert(call, sender);
            (call, answer)
        };
        self.inner
            .send(Frame::binary(protocol::service_call_request(
                service, call, encoding, request,
            )))
            .await?;
        answer.await.map_err(|_| self.inner.closed_error())?
    }

    /// Asks for these parameters' values; no names asks for every parameter.
    pub async fn get_parameters(&self, names: &[String]) -> Result<Vec<Parameter>, ClientError> {
        let (id, answer) = self.parameter_request()?;
        self.inner
            .send(Frame::text(protocol::get_parameters(names, &id)))
            .await?;
        answer.await.map_err(|_| self.inner.closed_error())
    }

    /// Sets these parameters, and returns their values as the server then has them.
    pub async fn set_parameters(
        &self,
        parameters: &[Parameter],
    ) -> Result<Vec<Parameter>, ClientError> {
        let (id, answer) = self.parameter_request()?;
        self.inner
            .send(Frame::text(protocol::set_parameters(parameters, Some(&id))))
            .await?;
        answer.await.map_err(|_| self.inner.closed_error())
    }

    fn parameter_request(
        &self,
    ) -> Result<(String, oneshot::Receiver<Vec<Parameter>>), ClientError> {
        let mut state = self.inner.state();
        Inner::require(&state, Capability::Parameters)?;
        let id = format!("disrupt-{}", state.next());
        let (sender, answer) = oneshot::channel();
        state.parameter_requests.insert(id.clone(), sender);
        Ok((id, answer))
    }

    /// Asks to be told when these parameters change, as [`Event::ParametersChanged`].
    pub async fn subscribe_parameter_updates(&self, names: &[String]) -> Result<(), ClientError> {
        Inner::require(&self.inner.state(), Capability::ParametersSubscribe)?;
        self.inner
            .send(Frame::text(protocol::subscribe_parameter_updates(names)))
            .await
    }

    /// Stops being told when these parameters change.
    pub async fn unsubscribe_parameter_updates(&self, names: &[String]) -> Result<(), ClientError> {
        Inner::require(&self.inner.state(), Capability::ParametersSubscribe)?;
        self.inner
            .send(Frame::text(protocol::unsubscribe_parameter_updates(names)))
            .await
    }

    /// Asks for the connection graph and its changes, as [`Event::ConnectionGraph`].
    pub async fn subscribe_connection_graph(&self) -> Result<(), ClientError> {
        Inner::require(&self.inner.state(), Capability::ConnectionGraph)?;
        self.inner
            .send(Frame::text(protocol::subscribe_connection_graph()))
            .await
    }

    /// Stops the connection graph's changes.
    pub async fn unsubscribe_connection_graph(&self) -> Result<(), ClientError> {
        Inner::require(&self.inner.state(), Capability::ConnectionGraph)?;
        self.inner
            .send(Frame::text(protocol::unsubscribe_connection_graph()))
            .await
    }

    /// Fetches a file the server holds, such as a mesh a robot description names
    /// (`package://…`).
    pub async fn fetch_asset(&self, uri: &str) -> Result<Bytes, ClientError> {
        let (id, answer) = {
            let mut state = self.inner.state();
            Inner::require(&state, Capability::Assets)?;
            let id = state.next();
            let (sender, answer) = oneshot::channel();
            state.assets.insert(id, sender);
            (id, answer)
        };
        self.inner
            .send(Frame::text(protocol::fetch_asset(id, uri)))
            .await?;
        answer.await.map_err(|_| self.inner.closed_error())?
    }

    /// Plays or pauses a server playing data back, at `speed`, from `seek_to` if given.
    /// Where it goes arrives as [`Event::PlaybackState`].
    pub async fn control_playback(
        &self,
        command: PlaybackCommand,
        speed: f32,
        seek_to: Option<u64>,
    ) -> Result<(), ClientError> {
        let id = {
            let mut state = self.inner.state();
            Inner::require(&state, Capability::PlaybackControl)?;
            format!("disrupt-{}", state.next())
        };
        self.inner
            .send(Frame::binary(protocol::playback_control_request(
                command, speed, seek_to, &id,
            )))
            .await
    }

    /// Closes the connection. [`Event::Closed`] follows once the server agrees.
    pub async fn close(&self) {
        let _ = self.inner.send(Frame::Close(None)).await;
    }
}
