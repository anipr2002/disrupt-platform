//! A connection to rosbridge.
//!
//! [`connect`] opens one, lists the robot's topics with `/rosapi/topics_and_raw_types`,
//! tells ROS 1 from ROS 2, and hands back a [`Client`] and a receiver of [`Event`]s. The
//! listing is asked for again every [`Options::refresh_every`] (3 s, as Foxglove's own
//! rosbridge source did), and what changed arrives as [`Event::Advertised`] and
//! [`Event::Unadvertised`]. Every subscription asks for `cbor-raw`, so each message comes as
//! the bytes ROS serialized, with the [`Channel`] that says how to decode them; nothing here
//! decodes them.
//!
//! **What rosbridge refuses.** rosbridge sends no `status` messages (neither 2.7 on ROS 2
//! nor 0.11 on ROS 1): a subscription it cannot make, a message it cannot publish, a type
//! it cannot load go only to its log. Its log is published on `/rosout`, so the client
//! subscribes to `/rosout` itself ([`Options::watch_log`]), reads rosbridge's lines, and
//! reports those naming one of this client's requests as [`Event::Refused`], and
//! rosbridge's warnings about itself (a full write queue, a failed callback) as
//! [`Event::BridgeLog`]. If nothing arrives on `/rosout`, it says so once
//! ([`Event::Problem`]), since then refusals go unseen.
//!
//! **Time.** Each message carries rosbridge's clock when it sent the message on
//! ([`Message::log_time`]). When the robot publishes `/clock`, the client subscribes and
//! reports it as [`Event::Time`], which is the robot's time under simulation. The first
//! message of each subscription is preceded by [`Event::Receiving`], with how long it took
//! from asking: on ROS 2 that is the only sign a subscription works, and messages published
//! before rosbridge's ROS subscription was matched never arrive.
//!
//! **When the reader falls behind**, the connection stops reading the socket, exactly as
//! `crates/foxglove-ws` does, and counts each wait in [`Stats`]; waits that matter arrive
//! as [`Event::HeldBack`]. rosbridge on ROS 2 then fills this client's write queue of 1,000
//! messages and drops the newest. It writes a warning to its log, but the warning goes into
//! the same full queue, so this client never sees it; the hold is the only sign. rosbridge
//! on ROS 1 drops nothing itself: the one thread that serves a topic waits for this
//! client's socket, which stalls the topic for every client of that rosbridge, and the
//! publishing node's own queue overflows instead.
//!
//! **Messages too long for rosbridge.** rosbridge 2.7 cannot split a `cbor-raw` message
//! longer than its `max_message_size` (10 MB as launched), so it drops it and logs the
//! message's bytes as text, naming the client but no request. Such a message never
//! arrives. rosbridge 0.11 on ROS 1 has no such limit.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use tokio::net::TcpStream;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message as Frame};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::protocol::{
    self, Channel, ChannelId, Decoder, Ids, Level, Listed, ProtocolError, PublicationId,
    RequestKind, RosVersion, Schema, ServerMessage, SubscribeOptions, SubscriptionId, Unreadable,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The service that lists topics with their full definitions.
const LISTING: &str = "/rosapi/topics_and_raw_types";
/// The service that says which ROS rosapi runs on; only ROS 2's rosapi has it.
const VERSION: &str = "/rosapi/get_ros_version";
/// Where every ROS node's log is published, rosbridge's among them.
const ROSOUT: &str = "/rosout";
/// How long `/rosout` may stay silent after subscribing before the client says that what
/// rosbridge refuses will go unseen. rosbridge logs each subscription it makes, so the
/// subscription to `/rosout` itself is normally heard at once.
const LOG_SILENCE: Duration = Duration::from_secs(5);
/// How long [`connect`] waits for its watch on rosbridge's log to be live, so that what
/// rosbridge refuses right after connecting is seen. On ROS 2 rosbridge drops the lines
/// `/rosout` kept from before a client joined a topic another client has, all but the
/// first, so a refusal logged before that first line is lost; on ROS 1 nothing is kept, but
/// rosbridge's own last line is latched and arrives once its link is up.
const LOG_READY_WAIT: Duration = Duration::from_secs(3);

/// How to connect.
#[derive(Debug, Clone)]
pub struct Options {
    /// How many events may wait to be read before the connection stops reading.
    pub event_capacity: usize,
    /// How long to wait for rosbridge to answer, and for rosapi to list the topics.
    pub hello_timeout: Duration,
    /// The largest message to take, whole or put back together from fragments.
    pub max_message_bytes: usize,
    /// How often to list the topics again.
    pub refresh_every: Duration,
    /// Whether to read rosbridge's log on `/rosout` to find what it refused.
    ///
    /// Beware one thing it costs rosbridge 2.7: when any of its clients is sent a `cbor-raw`
    /// message too long to send, the line it logs about it is longer still, and sending
    /// that line to a client reading `/rosout` raw fails the same way. Each failure logs a
    /// longer line, until no client reads `/rosout` raw: rosbridge's log grew by 225 MB in
    /// 4 s that way. ROS 2 keeps `/rosout` lines for 10 s, so a client that starts reading
    /// within 10 s of such a message sets it off too, which left the containers' rosbridge
    /// at a full core and 900 MB (`docs/learnings.md`, 2026-11-29).
    pub watch_log: bool,
    /// The topic to take the robot's time from, when it is published.
    pub clock_topic: Option<String>,
    /// Asks rosbridge to split anything it sends this connection that is longer than this
    /// many characters into fragments, which the client puts back together. rosbridge
    /// splits JSON this way, but drops a `cbor-raw` message that long instead (see
    /// [`watch_log`](Self::watch_log) for what else that does). Unset, rosbridge splits
    /// only past its own `max_message_size`, which it will not let a client raise.
    pub fragment_size: Option<usize>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            event_capacity: 4096,
            hello_timeout: Duration::from_secs(10),
            max_message_bytes: 1 << 30,
            refresh_every: Duration::from_secs(3),
            watch_log: true,
            clock_topic: Some("/clock".into()),
            fragment_size: None,
        }
    }
}

/// A message on a topic this client subscribed to.
#[derive(Debug, Clone)]
pub struct Message {
    /// The topic, with how its messages are written and described.
    pub channel: Arc<Channel>,
    /// The subscription it came on.
    pub subscription: SubscriptionId,
    /// rosbridge's clock when it sent the message on, in nanoseconds: ROS time, so
    /// simulated time when rosbridge runs on it.
    pub log_time: u64,
    /// The message as ROS serialized it. It shares the memory of the frame it arrived in.
    pub data: Bytes,
}

/// A request rosbridge refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// A subscription, which has ended.
    Subscribe(SubscriptionId),
    /// Advertising a topic, which this client no longer publishes on.
    Advertise(PublicationId),
    /// One message, which was not published. The topic stays advertised.
    Publish(PublicationId),
    /// Something else this client asked, by the op rosbridge named.
    Other(String),
}

/// Something rosbridge sent, or something that happened to the connection.
#[derive(Debug, Clone)]
pub enum Event {
    /// Topics now offered: new ones, and ones whose type or definition changed, under a new
    /// id.
    Advertised {
        /// Those that can be read.
        channels: Vec<Arc<Channel>>,
        /// Those rosapi listed but could not describe, and why.
        unreadable: Vec<Unreadable>,
    },
    /// Topics no longer offered. A subscription to one goes on, since rosbridge keeps it,
    /// and its messages resume if the topic comes back.
    Unadvertised(Vec<ChannelId>),
    /// A message on a subscribed topic.
    Message(Message),
    /// The first message of a subscription is next, this long after it was asked for.
    Receiving {
        /// The subscription.
        subscription: SubscriptionId,
        /// How long it took.
        after: Duration,
    },
    /// The robot's time, from its clock topic, in nanoseconds.
    Time(u64),
    /// rosbridge refused something this client asked, as its log said.
    Refused {
        /// What was refused.
        request: Request,
        /// rosbridge's words.
        reason: String,
    },
    /// rosbridge warned about something not tied to one request, or sent a `status`
    /// message. "Write queue full, dropping outgoing message" says some client's queue was
    /// full, not whose; it never reaches the client whose queue it is.
    BridgeLog {
        /// How serious it is.
        level: Level,
        /// rosbridge's words.
        text: String,
    },
    /// Something that could not be read or done. The connection carries on.
    Problem(String),
    /// Whoever reads these events fell behind, so the connection stopped reading the socket
    /// for `waited`, starting at `from_ns` (this computer's clock, nanoseconds since 1970).
    /// rosbridge may have dropped messages in that time. Sent for waits of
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

/// The shortest wait reported as [`Event::HeldBack`].
pub const HELD_BACK_REPORTED: Duration = Duration::from_millis(10);

/// Everything a connection received, and every time it had to stop reading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Frames read from the socket.
    pub frames: u64,
    /// Messages handed on, once per subscription they were for.
    pub messages: u64,
    /// Their bytes.
    pub message_bytes: u64,
    /// Messages for a topic no longer subscribed to, dropped here on purpose.
    pub after_unsubscribe: u64,
    /// Frames that could not be read, each also sent as [`Event::Problem`].
    pub unreadable: u64,
    /// Lines of rosbridge's log read from `/rosout`.
    pub log_lines: u64,
    /// Times the connection stopped reading because the events were not read fast enough.
    pub held_back: u64,
    /// How long, in all.
    pub held_back_for: Duration,
    /// The longest single wait.
    pub longest_hold: Duration,
}

/// Why something asked of a connection did not happen.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The address could not be reached or the handshake failed.
    #[error("could not connect: {0}")]
    Connect(#[from] tungstenite::Error),
    /// rosbridge did not connect, or rosapi did not list the topics, in time.
    #[error("rosbridge did not connect and list the topics within {0:?}")]
    NoAnswer(Duration),
    /// Neither a log type among the topics nor rosapi said which ROS this is.
    #[error(
        "could not tell ROS 1 from ROS 2: no log topic is listed and rosapi has no get_ros_version"
    )]
    NoRosVersion,
    /// Something rosbridge sent could not be read.
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    /// No topic has this id.
    #[error("rosbridge offers no topic {0}")]
    UnknownChannel(ChannelId),
    /// This client publishes on no topic with this id.
    #[error("this client advertised no topic {0}")]
    UnknownPublication(PublicationId),
    /// The service said the call failed.
    #[error("the service call failed: {0}")]
    ServiceFailed(String),
    /// The connection has ended.
    #[error("the connection has ended{}", .0.as_deref().map(|why| format!(": {why}")).unwrap_or_default())]
    Closed(Option<String>),
}

/// Asks rosbridge for things. Cheap to clone; every clone is the same connection.
#[derive(Clone, Debug)]
pub struct Client {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    ids: Ids,
    outgoing: mpsc::Sender<Frame>,
    events: mpsc::Sender<Event>,
    watch_log: bool,
    clock_topic: Option<String>,
    fragment_size: Option<usize>,
    /// Becomes true once the watch on rosbridge's log is live.
    log_ready: tokio::sync::watch::Sender<bool>,
    state: Mutex<State>,
}

#[derive(Debug)]
struct Subscription {
    channel: Arc<Channel>,
    asked: Instant,
    receiving: bool,
}

#[derive(Debug)]
struct Publication {
    topic: String,
}

/// One of the client's own subscriptions: to rosbridge's log, or to the clock.
#[derive(Debug)]
struct Watch {
    topic: String,
    version: RosVersion,
    decoder: disrupt_decode::Decoder,
    asked: Instant,
    /// rosbridge's clock when the first message came, before which a line on `/rosout` is
    /// history that ROS 2 keeps for late subscribers rather than something new.
    since_ns: Option<u64>,
    silence_reported: bool,
}

#[derive(Debug, Default)]
enum WatchState {
    #[default]
    Waiting,
    Running(Watch),
    /// Could not be started, or rosbridge refused it; not tried again.
    Failed,
}

#[derive(Debug, Default)]
struct State {
    version: Option<RosVersion>,
    channels: HashMap<String, Arc<Channel>>,
    /// Topics already reported unreadable, with the type they had then.
    unreadable: HashMap<String, String>,
    subscriptions: HashMap<SubscriptionId, Subscription>,
    publications: HashMap<PublicationId, Publication>,
    calls: HashMap<String, oneshot::Sender<Result<Json, ClientError>>>,
    log: WatchState,
    clock: WatchState,
    /// rosbridge's id for this connection, once a line of its log has named it.
    bridge_client: Option<String>,
    time: Option<u64>,
    listing_failed: bool,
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

/// Connects to rosbridge at `url` (`ws://host:9090`), lists its topics and tells which ROS
/// it runs on.
pub async fn connect(
    url: &str,
    options: Options,
) -> Result<(Client, mpsc::Receiver<Event>), ClientError> {
    let request = url.into_client_request()?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(options.max_message_bytes))
        .max_frame_size(Some(options.max_message_bytes));
    // Nagle's algorithm would hold small requests back to batch them.
    let (socket, _) = tokio::time::timeout(
        options.hello_timeout,
        tokio_tungstenite::connect_async_with_config(request, Some(config), true),
    )
    .await
    .map_err(|_| ClientError::NoAnswer(options.hello_timeout))??;
    let (sink, stream) = socket.split();

    let (outgoing, to_send) = mpsc::channel(1024);
    let (events, received) = mpsc::channel(options.event_capacity.max(1));
    let inner = Arc::new(Inner {
        ids: Ids::new(connection_number()),
        outgoing,
        events: events.clone(),
        watch_log: options.watch_log,
        clock_topic: options.clock_topic.clone(),
        fragment_size: options.fragment_size,
        log_ready: tokio::sync::watch::Sender::new(false),
        state: Mutex::new(State::default()),
    });
    tokio::spawn(write(sink, to_send));
    tokio::spawn(read(
        Arc::clone(&inner),
        stream,
        Decoder::new(options.max_message_bytes),
        events,
    ));

    let client = Client { inner };
    let first = tokio::time::timeout(options.hello_timeout, client.first_listing()).await;
    match first {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            client.close().await;
            return Err(error);
        }
        Err(_) => {
            client.close().await;
            return Err(ClientError::NoAnswer(options.hello_timeout));
        }
    }
    if client.watching_log() {
        // Not hearing it is said later (`check_log_heard`); connecting goes on.
        let mut ready = client.inner.log_ready.subscribe();
        let _ = tokio::time::timeout(LOG_READY_WAIT, ready.wait_for(|ready| *ready)).await;
    }
    tokio::spawn(refresh_now_and_then(
        Arc::downgrade(&client.inner),
        options.refresh_every,
    ));
    Ok((client, received))
}

/// A number for this connection, different from any other this computer makes, so that
/// its requests' ids are its own among every client of a rosbridge.
fn connection_number() -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos()),
    );
    hasher.write_u32(std::process::id());
    hasher.finish()
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64)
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
    events: mpsc::Sender<Event>,
) {
    let mut out = Vec::new();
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
                        .unwrap_or_else(|| "rosbridge closed the connection".into()),
                );
            }
            Ok(_) => continue,
            Err(error) => break Some(error.to_string()),
        };
        inner.state().stats.frames += 1;
        match message {
            Ok(Some(message)) => inner.take(message, &mut out),
            Ok(None) => {}
            Err(error) => {
                inner.state().stats.unreadable += 1;
                out.push(Event::Problem(error.to_string()));
            }
        }
        for event in out.drain(..) {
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
    let from_ns = now_ns();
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

/// Lists the topics again every `every` until the connection ends.
async fn refresh_now_and_then(inner: Weak<Inner>, every: Duration) {
    loop {
        tokio::time::sleep(every).await;
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let client = Client { inner };
        let result = client.refresh().await;
        let report = {
            let mut state = client.inner.state();
            match &result {
                Ok(()) => {
                    state.listing_failed = false;
                    None
                }
                Err(_) if state.closed.is_some() => return,
                // Said once, not every few seconds while rosapi stays away.
                Err(error) if !state.listing_failed => {
                    state.listing_failed = true;
                    Some(Event::Problem(format!(
                        "could not list the topics again: {error}"
                    )))
                }
                Err(_) => None,
            }
        };
        if let Some(event) = report {
            let _ = client.inner.events.send(event).await;
        }
        client.check_log_heard().await;
    }
}

/// The time in a decoded `builtin_interfaces/Time` (`sec`, `nanosec`) or ROS 1 `time`
/// (`sec`, `nsec`), in nanoseconds.
fn time_ns(value: &disrupt_decode::Value) -> Option<u64> {
    let sec = value.get("sec")?.as_f64()?;
    let nsec = value
        .get("nanosec")
        .or_else(|| value.get("nsec"))?
        .as_f64()?;
    if sec < 0.0 {
        return None;
    }
    Some((sec as u64).saturating_mul(1_000_000_000) + nsec as u64)
}

fn text<'a>(value: &'a disrupt_decode::Value, field: &str) -> Option<&'a str> {
    match value.get(field)? {
        disrupt_decode::Value::String(text) => Some(text),
        _ => None,
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes in one message, answering any call waiting on it, and puts what to tell the
    /// receiver of events in `out`.
    fn take(&self, message: ServerMessage, out: &mut Vec<Event>) {
        let mut guard = self.state();
        let state = &mut *guard;
        match message {
            ServerMessage::Raw {
                topic,
                log_time,
                data,
            } => {
                let mut wanted = false;
                if let WatchState::Running(watch) = &mut state.log
                    && watch.topic == topic
                {
                    wanted = true;
                    let since = *watch.since_ns.get_or_insert(log_time);
                    let version = watch.version;
                    let line = watch.decoder.decode(&data);
                    self.read_log(state, version, since, line, out);
                }
                if let WatchState::Running(watch) = &state.clock
                    && watch.topic == topic
                {
                    wanted = true;
                    let clock = watch.decoder.decode(&data);
                    Self::read_clock(state, &topic, clock, out);
                }
                // A handful of subscriptions at most, so they are searched rather than
                // indexed by topic.
                for (id, subscription) in &mut state.subscriptions {
                    if subscription.channel.topic != topic {
                        continue;
                    }
                    wanted = true;
                    if !subscription.receiving {
                        subscription.receiving = true;
                        out.push(Event::Receiving {
                            subscription: *id,
                            after: subscription.asked.elapsed(),
                        });
                    }
                    state.stats.messages += 1;
                    state.stats.message_bytes += data.len() as u64;
                    out.push(Event::Message(Message {
                        channel: Arc::clone(&subscription.channel),
                        subscription: *id,
                        log_time,
                        data: data.clone(),
                    }));
                }
                if !wanted {
                    // A message for a subscription just ended can still be on its way.
                    state.stats.after_unsubscribe += 1;
                }
            }
            ServerMessage::Json { topic } => {
                state.stats.unreadable += 1;
                out.push(Event::Problem(format!(
                    "a message on {topic} came as JSON, not as its ROS bytes"
                )));
            }
            ServerMessage::ServiceResponse {
                id, result, values, ..
            } => {
                if let Some(waiting) = id.and_then(|id| state.calls.remove(&id)) {
                    let answer = if result {
                        Ok(values)
                    } else {
                        Err(ClientError::ServiceFailed(match values {
                            Json::String(why) => why,
                            other => other.to_string(),
                        }))
                    };
                    let _ = waiting.send(answer);
                }
            }
            ServerMessage::Status { id, level, msg } => {
                match id.as_deref().and_then(|id| self.ids.parse(id)) {
                    Some(kind) => self.refused(state, kind, msg, out),
                    None => out.push(Event::BridgeLog {
                        level: Level::from_status(&level),
                        text: msg,
                    }),
                }
            }
            ServerMessage::Unknown { op } => {
                tracing::debug!(op, "skipped a message this client does not know");
            }
        }
    }

    /// Reads a line of `/rosout`, and reports it if rosbridge wrote it about this client or
    /// about itself.
    fn read_log(
        &self,
        state: &mut State,
        version: RosVersion,
        since: u64,
        line: Result<disrupt_decode::Value, disrupt_decode::DecodeError>,
        out: &mut Vec<Event>,
    ) {
        let line = match line {
            Ok(line) => line,
            Err(error) => {
                state.stats.unreadable += 1;
                out.push(Event::Problem(format!(
                    "a line of the log on {ROSOUT} could not be read: {error}"
                )));
                return;
            }
        };
        state.stats.log_lines += 1;
        // On ROS 2 the first line, whoever wrote it, means rosbridge has joined this client
        // to the topic; on ROS 1 a line from rosbridge means the link to its log is up.
        if version == RosVersion::Ros2 {
            self.log_ready.send_replace(true);
        }
        let (Some(name), Some(msg)) = (text(&line, "name"), text(&line, "msg")) else {
            return;
        };
        if !name.contains("rosbridge") {
            return;
        }
        self.log_ready.send_replace(true);
        let level = line
            .get("level")
            .and_then(disrupt_decode::Value::as_f64)
            .map_or(Level::Info, |level| {
                Level::from_rosout(level as u64, version)
            });
        // ROS 2 keeps the last lines of `/rosout` for whoever subscribes later; those from
        // before this client was listening are not about it.
        let stamp = line
            .get("stamp")
            .or_else(|| line.at(&["header", "stamp"]))
            .and_then(time_ns);
        let parsed = protocol::log_line(msg);
        if let Some(kind) = parsed.id.and_then(|id| self.ids.parse(id)) {
            if let Some(client) = parsed.client {
                state.bridge_client = Some(client.to_string());
            }
            let reason = parsed.text.to_string();
            self.refused(state, kind, reason, out);
            return;
        }
        let ours = parsed.client.is_some() && parsed.client == state.bridge_client.as_deref();
        let about_itself = parsed.client.is_none() && stamp.is_none_or(|stamp| stamp >= since);
        if level >= Level::Warning && (ours || about_itself) {
            out.push(Event::BridgeLog {
                level,
                text: parsed.text.to_string(),
            });
        }
    }

    fn read_clock(
        state: &mut State,
        topic: &str,
        clock: Result<disrupt_decode::Value, disrupt_decode::DecodeError>,
        out: &mut Vec<Event>,
    ) {
        let time = match clock {
            Ok(clock) => clock.get("clock").and_then(time_ns),
            Err(error) => {
                state.stats.unreadable += 1;
                out.push(Event::Problem(format!(
                    "the time on {topic} could not be read: {error}"
                )));
                return;
            }
        };
        if let Some(time) = time {
            state.time = Some(time);
            out.push(Event::Time(time));
        }
    }

    /// Acts on rosbridge saying it refused one of this client's requests.
    fn refused(&self, state: &mut State, kind: RequestKind, reason: String, out: &mut Vec<Event>) {
        let request = match kind {
            RequestKind::Subscription(id) => {
                state.subscriptions.remove(&id);
                Request::Subscribe(id)
            }
            RequestKind::Publication(id) if reason.starts_with("advertise") => {
                state.publications.remove(&id);
                Request::Advertise(id)
            }
            RequestKind::Publication(id) if reason.starts_with("publish") => Request::Publish(id),
            RequestKind::Publication(_) => Request::Other(
                reason
                    .split([':', ' '])
                    .next()
                    .unwrap_or_default()
                    .to_string(),
            ),
            // The answer to the call says the same, and the caller is waiting for it.
            RequestKind::Call(_) => return,
            RequestKind::Log => {
                state.log = WatchState::Failed;
                out.push(Event::Problem(format!(
                    "rosbridge would not send its log on {ROSOUT}, so what it refuses will go unseen: {reason}"
                )));
                return;
            }
            RequestKind::Clock => {
                state.clock = WatchState::Failed;
                out.push(Event::Problem(format!(
                    "rosbridge would not send the clock: {reason}"
                )));
                return;
            }
        };
        out.push(Event::Refused { request, reason });
    }

    /// Marks the connection ended and fails every call still waiting.
    fn end(&self, why: Option<String>) {
        let mut state = self.state();
        state.closed = Some(why.clone());
        state.subscriptions.clear();
        for (_, waiting) in state.calls.drain() {
            let _ = waiting.send(Err(ClientError::Closed(why.clone())));
        }
    }

    fn check_open(state: &State) -> Result<(), ClientError> {
        match &state.closed {
            Some(why) => Err(ClientError::Closed(why.clone())),
            None => Ok(()),
        }
    }

    async fn send(&self, text: String) -> Result<(), ClientError> {
        self.outgoing
            .send(Frame::text(text))
            .await
            .map_err(|_| self.closed_error())
    }

    fn closed_error(&self) -> ClientError {
        ClientError::Closed(self.state().closed.clone().flatten())
    }
}

/// Readies one of the client's own subscriptions, or says why it cannot be made.
fn start_watch(
    state: &mut State,
    version: RosVersion,
    kind: RequestKind,
    topic: &str,
    schema: &Schema,
) -> Result<(), String> {
    let slot = match kind {
        RequestKind::Log => &mut state.log,
        _ => &mut state.clock,
    };
    match disrupt_decode::Decoder::new(
        version.encoding(),
        &schema.name,
        &schema.encoding,
        &schema.data,
    ) {
        Ok(decoder) => {
            *slot = WatchState::Running(Watch {
                topic: topic.to_string(),
                version,
                decoder,
                asked: Instant::now(),
                since_ns: None,
                silence_reported: false,
            });
            Ok(())
        }
        Err(why) => {
            *slot = WatchState::Failed;
            Err(match kind {
                RequestKind::Log => format!(
                    "rosbridge's log on {ROSOUT} cannot be read, so what it refuses will go unseen: {why}"
                ),
                _ => format!("the time on {topic} cannot be read: {why}"),
            })
        }
    }
}

impl Client {
    /// Which ROS rosbridge runs on.
    pub fn ros_version(&self) -> RosVersion {
        // Known before `connect` returns.
        self.inner.state().version.unwrap_or(RosVersion::Ros2)
    }

    /// Every topic offered now, by id.
    pub fn channels(&self) -> Vec<Arc<Channel>> {
        let mut channels: Vec<_> = self.inner.state().channels.values().cloned().collect();
        channels.sort_by_key(|channel| channel.id);
        channels
    }

    /// The robot's time from its clock topic, as last heard, in nanoseconds.
    pub fn time(&self) -> Option<u64> {
        self.inner.state().time
    }

    /// Whether rosbridge's log on `/rosout` is being read, so that what it refuses is
    /// reported.
    pub fn watching_log(&self) -> bool {
        matches!(self.inner.state().log, WatchState::Running(_))
    }

    /// Everything this connection has received, and every time it had to stop reading.
    pub fn stats(&self) -> Stats {
        self.inner.state().stats.clone()
    }

    /// Whether rosbridge's log has been heard since subscribing to it, after which what
    /// rosbridge refuses is sure to be seen. [`connect`] waits a few seconds for this; on a
    /// busy computer rosbridge can take longer to join the subscription.
    pub fn log_live(&self) -> bool {
        *self.inner.log_ready.borrow()
    }

    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        self.inner.state().closed.is_some()
    }

    /// Subscribes to these topics, as rosbridge sends by default. Returns a subscription
    /// for each, in the same order.
    pub async fn subscribe(
        &self,
        channels: &[ChannelId],
    ) -> Result<Vec<SubscriptionId>, ClientError> {
        self.subscribe_with(channels, &SubscribeOptions::default())
            .await
    }

    /// Subscribes to these topics with rosbridge's queueing, throttling and QoS set as
    /// asked. Returns a subscription for each, in the same order; their messages arrive as
    /// [`Event::Message`], the first after [`Event::Receiving`].
    pub async fn subscribe_with(
        &self,
        channels: &[ChannelId],
        options: &SubscribeOptions,
    ) -> Result<Vec<SubscriptionId>, ClientError> {
        let made = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            let mut wanted = Vec::with_capacity(channels.len());
            for id in channels {
                let channel = state
                    .channels
                    .values()
                    .find(|channel| channel.id == *id)
                    .cloned()
                    .ok_or(ClientError::UnknownChannel(*id))?;
                wanted.push(channel);
            }
            let mut made = Vec::with_capacity(wanted.len());
            // Known before the request goes, so the first message finds its subscription.
            for channel in wanted {
                let id = state.next();
                state.subscriptions.insert(
                    id,
                    Subscription {
                        channel: Arc::clone(&channel),
                        asked: Instant::now(),
                        receiving: false,
                    },
                );
                made.push((id, channel));
            }
            made
        };
        for (id, channel) in &made {
            let type_name = channel.schema.as_ref().map_or("", |s| s.name.as_str());
            self.inner
                .send(protocol::subscribe(
                    &self.inner.ids.make(RequestKind::Subscription(*id)),
                    &channel.topic,
                    type_name,
                    options,
                ))
                .await?;
        }
        Ok(made.into_iter().map(|(id, _)| id).collect())
    }

    /// Ends these subscriptions. Messages already on their way are dropped.
    pub async fn unsubscribe(&self, subscriptions: &[SubscriptionId]) -> Result<(), ClientError> {
        let ended: Vec<(SubscriptionId, String)> = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            let mut ended = Vec::new();
            for id in subscriptions {
                if let Some(subscription) = state.subscriptions.remove(id) {
                    ended.push((*id, subscription.channel.topic.clone()));
                }
            }
            ended
        };
        for (id, topic) in ended {
            self.inner
                .send(protocol::unsubscribe(
                    &self.inner.ids.make(RequestKind::Subscription(id)),
                    &topic,
                ))
                .await?;
        }
        Ok(())
    }

    /// Says this client will publish on `topic`, with messages of type `type_name` (such as
    /// `std_msgs/msg/String`). On ROS 2, messages published in the moment after this may be
    /// lost while ROS matches rosbridge's new publisher with the topic's subscribers.
    pub async fn advertise(
        &self,
        topic: &str,
        type_name: &str,
    ) -> Result<PublicationId, ClientError> {
        let id = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            let id = state.next();
            state.publications.insert(
                id,
                Publication {
                    topic: topic.to_string(),
                },
            );
            id
        };
        self.inner
            .send(protocol::advertise(
                &self.inner.ids.make(RequestKind::Publication(id)),
                topic,
                type_name,
            ))
            .await?;
        Ok(id)
    }

    /// Publishes one message, written as JSON with the type's field names, on a topic this
    /// client advertised. rosbridge takes messages from clients only as JSON.
    pub async fn publish(
        &self,
        publication: PublicationId,
        message: &Json,
    ) -> Result<(), ClientError> {
        let topic = self.publication_topic(publication)?;
        self.inner
            .send(protocol::publish(
                &self.inner.ids.make(RequestKind::Publication(publication)),
                &topic,
                message,
            ))
            .await
    }

    /// Stops publishing on a topic this client advertised.
    pub async fn unadvertise(&self, publication: PublicationId) -> Result<(), ClientError> {
        let topic = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            state
                .publications
                .remove(&publication)
                .ok_or(ClientError::UnknownPublication(publication))?
                .topic
        };
        self.inner
            .send(protocol::unadvertise(
                &self.inner.ids.make(RequestKind::Publication(publication)),
                &topic,
            ))
            .await
    }

    fn publication_topic(&self, publication: PublicationId) -> Result<String, ClientError> {
        let state = self.inner.state();
        Inner::check_open(&state)?;
        state
            .publications
            .get(&publication)
            .map(|p| p.topic.clone())
            .ok_or(ClientError::UnknownPublication(publication))
    }

    /// Calls a service with arguments written as JSON with the request's field names, and
    /// waits for its answer, as JSON.
    pub async fn call_service(&self, service: &str, args: &Json) -> Result<Json, ClientError> {
        self.call(service, args, None).await
    }

    async fn call(
        &self,
        service: &str,
        args: &Json,
        fragment_size: Option<usize>,
    ) -> Result<Json, ClientError> {
        let (id, answer) = {
            let mut state = self.inner.state();
            Inner::check_open(&state)?;
            let id = self.inner.ids.make(RequestKind::Call(state.next()));
            let (sender, answer) = oneshot::channel();
            state.calls.insert(id.clone(), sender);
            (id, answer)
        };
        self.inner
            .send(protocol::call_service(&id, service, args, fragment_size))
            .await?;
        answer.await.map_err(|_| self.inner.closed_error())?
    }

    /// Lists the topics now, rather than waiting for the next time, and reports what
    /// changed as events.
    pub async fn refresh(&self) -> Result<(), ClientError> {
        let values = self.call_service(LISTING, &json!({})).await?;
        let listed = protocol::parse_listing(&values)?;
        self.apply(self.ros_version(), listed).await;
        Ok(())
    }

    async fn first_listing(&self) -> Result<(), ClientError> {
        // The first request carries the fragment size, which rosbridge keeps from then on.
        let values = self
            .call(LISTING, &json!({}), self.inner.fragment_size)
            .await?;
        let listed = protocol::parse_listing(&values)?;
        let version = match RosVersion::from_types(listed.iter().map(|l| l.type_name.as_str())) {
            Some(version) => version,
            None => {
                let answer = self.call_service(VERSION, &json!({})).await;
                answer
                    .ok()
                    .as_ref()
                    .and_then(RosVersion::from_get_ros_version)
                    .ok_or(ClientError::NoRosVersion)?
            }
        };
        self.inner.state().version = Some(version);
        self.apply(version, listed).await;
        Ok(())
    }

    /// Takes a new listing: reports what changed, and starts the client's own
    /// subscriptions to the log and the clock once their topics appear.
    async fn apply(&self, version: RosVersion, listed: Vec<Listed>) {
        let (events, starts) = {
            let mut state = self.inner.state();
            let mut advertised = Vec::new();
            let mut unreadable = Vec::new();
            let mut gone: Vec<ChannelId> = Vec::new();
            let listed_topics: std::collections::HashSet<&str> =
                listed.iter().map(|l| l.topic.as_str()).collect();
            state.channels.retain(|topic, channel| {
                let keep = listed_topics.contains(topic.as_str());
                if !keep {
                    gone.push(channel.id);
                }
                keep
            });
            state
                .unreadable
                .retain(|topic, _| listed_topics.contains(topic.as_str()));
            for item in &listed {
                match item.schema(version) {
                    Ok(schema) => {
                        let same = state
                            .channels
                            .get(&item.topic)
                            .is_some_and(|channel| channel.schema.as_deref() == Some(&schema));
                        if same {
                            continue;
                        }
                        let id = u64::from(state.next());
                        let channel = Arc::new(Channel {
                            id,
                            topic: item.topic.clone(),
                            encoding: version.encoding().into(),
                            schema: Some(Arc::new(schema)),
                            metadata: Default::default(),
                        });
                        if let Some(old) = state
                            .channels
                            .insert(item.topic.clone(), Arc::clone(&channel))
                        {
                            gone.push(old.id);
                        }
                        state.unreadable.remove(&item.topic);
                        for subscription in state.subscriptions.values_mut() {
                            if subscription.channel.topic == item.topic {
                                subscription.channel = Arc::clone(&channel);
                            }
                        }
                        advertised.push(channel);
                    }
                    Err(reason) => {
                        if let Some(old) = state.channels.remove(&item.topic) {
                            gone.push(old.id);
                        }
                        if state.unreadable.get(&item.topic) == Some(&item.type_name) {
                            continue;
                        }
                        state
                            .unreadable
                            .insert(item.topic.clone(), item.type_name.clone());
                        unreadable.push(Unreadable {
                            topic: item.topic.clone(),
                            reason,
                        });
                    }
                }
            }
            let mut events = Vec::new();
            if !gone.is_empty() {
                events.push(Event::Unadvertised(gone));
            }
            if !advertised.is_empty() || !unreadable.is_empty() {
                advertised.sort_by_key(|channel| channel.id);
                events.push(Event::Advertised {
                    channels: advertised,
                    unreadable,
                });
            }
            // Every channel has a schema; one without is no topic to watch.
            let described = |topic: &str| {
                let channel = state.channels.get(topic)?;
                Some((channel.topic.clone(), Arc::clone(channel.schema.as_ref()?)))
            };
            let mut starts = Vec::new();
            if self.inner.watch_log
                && matches!(state.log, WatchState::Waiting)
                && let Some((topic, schema)) = described(ROSOUT)
                && schema.name == version.log_type()
            {
                starts.push((RequestKind::Log, topic, schema));
            }
            if matches!(state.clock, WatchState::Waiting)
                && let Some(clock) = self.inner.clock_topic.as_deref()
                && let Some((topic, schema)) = described(clock)
            {
                starts.push((RequestKind::Clock, topic, schema));
            }
            starts.retain(|(kind, topic, schema)| {
                match start_watch(&mut state, version, *kind, topic, schema) {
                    Ok(()) => true,
                    Err(problem) => {
                        events.push(Event::Problem(problem));
                        false
                    }
                }
            });
            (events, starts)
        };
        for event in events {
            let _ = self.inner.events.send(event).await;
        }
        for (kind, topic, schema) in starts {
            let _ = self
                .inner
                .send(protocol::subscribe(
                    &self.inner.ids.make(kind),
                    &topic,
                    &schema.name,
                    &SubscribeOptions::default(),
                ))
                .await;
        }
    }

    /// Says once if nothing has come on `/rosout` since subscribing to it.
    async fn check_log_heard(&self) {
        let problem = {
            let mut state = self.inner.state();
            match &mut state.log {
                WatchState::Running(watch)
                    if watch.since_ns.is_none()
                        && !watch.silence_reported
                        && watch.asked.elapsed() >= LOG_SILENCE =>
                {
                    watch.silence_reported = true;
                    Some(Event::Problem(format!(
                        "nothing has come on {ROSOUT} in the {LOG_SILENCE:?} since subscribing, so what rosbridge refuses will go unseen. \
                         rosbridge sends a topic in one form to all its clients, and sends nothing to a client asking for another; \
                         another client of this rosbridge may have subscribed to {ROSOUT} as JSON first"
                    )))
                }
                _ => None,
            }
        };
        if let Some(problem) = problem {
            let _ = self.inner.events.send(problem).await;
        }
    }

    /// Closes the connection. [`Event::Closed`] follows once rosbridge agrees.
    pub async fn close(&self) {
        let _ = self.inner.outgoing.send(Frame::Close(None)).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use disrupt_decode::Value;

    use super::*;

    fn message(fields: &[(&str, Value)]) -> Value {
        Value::Message(
            fields
                .iter()
                .map(|(name, value)| (Arc::from(*name), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn connections_should_be_numbered_apart() {
        // Their requests' ids must differ, since every client of a rosbridge reads the same
        // log lines naming them.
        let numbers: std::collections::HashSet<u64> =
            (0..100).map(|_| connection_number()).collect();

        assert_eq!(numbers.len(), 100);
    }

    #[test]
    fn time_should_be_read_from_ros2_and_ros1_stamps() {
        let ros2 = message(&[("sec", Value::Int(42)), ("nanosec", Value::UInt(7))]);
        let ros1 = message(&[("sec", Value::Int(43)), ("nsec", Value::UInt(8))]);

        assert_eq!(time_ns(&ros2), Some(42_000_000_007));
        assert_eq!(time_ns(&ros1), Some(43_000_000_008));
    }

    #[test]
    fn time_should_be_read_at_its_start() {
        let start = message(&[("sec", Value::Int(0)), ("nanosec", Value::UInt(5))]);

        assert_eq!(time_ns(&start), Some(5));
    }

    #[test]
    fn time_should_be_none_without_nanoseconds() {
        assert_eq!(time_ns(&message(&[("sec", Value::Int(42))])), None);
    }

    #[test]
    fn time_should_be_none_before_1970() {
        let before = message(&[("sec", Value::Int(-1)), ("nanosec", Value::UInt(0))]);

        assert_eq!(time_ns(&before), None);
    }

    #[test]
    fn text_should_be_none_for_a_field_that_is_not_text() {
        let line = message(&[("name", Value::Int(1))]);

        assert_eq!(text(&line, "name"), None);
        assert_eq!(text(&line, "missing"), None);
    }
}
