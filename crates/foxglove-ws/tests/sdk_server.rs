//! The client against a real server: Foxglove's own SDK, which foxglove_bridge builds on.
//! Each test runs its own server on a free port, with a context of its own so no channel
//! leaks between tests.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use disrupt_foxglove_ws::protocol::ParameterValue;
use disrupt_foxglove_ws::{
    Capability, ClientError, Event, Level, Options, Parameter, Subprotocol, connect,
};
use foxglove::websocket::service::{Service, ServiceSchema};
use foxglove::websocket::{
    AnyClient, Capability as Offers, ChannelView, Client as ServerSide, ClientChannel,
    GetParametersResponder, ParameterHandler, ServerListener, SetParametersResponder,
};
use foxglove::{Context, PartialMetadata, RawChannel, WebSocketServer, WebSocketServerHandle};
use tokio::sync::mpsc;

/// A protobuf `FileDescriptorSet`'s bytes; any bytes would do, but these are not UTF-8,
/// so they only survive if base64 is undone.
const DESCRIPTOR: &[u8] = &[0x0a, 0x05, 0xff, 0x00, 0x80, b'x', 0x01];

struct Server {
    context: Arc<Context>,
    handle: WebSocketServerHandle,
    url: String,
    heard: mpsc::UnboundedReceiver<Heard>,
}

/// What the server's listener heard from the client.
#[derive(Debug, PartialEq)]
enum Heard {
    Subscribed(String),
    Unsubscribed(String),
    Advertised(String),
    Published(String, Vec<u8>),
}

struct Listener(mpsc::UnboundedSender<Heard>);

impl ServerListener for Listener {
    fn on_subscribe(&self, _: ServerSide, channel: ChannelView) {
        let _ = self.0.send(Heard::Subscribed(channel.topic().to_string()));
    }
    fn on_unsubscribe(&self, _: ServerSide, channel: ChannelView) {
        let _ = self
            .0
            .send(Heard::Unsubscribed(channel.topic().to_string()));
    }
    fn on_client_advertise(&self, _: ServerSide, channel: &ClientChannel) {
        let _ = self.0.send(Heard::Advertised(channel.topic.clone()));
    }
    fn on_message_data(&self, _: ServerSide, channel: &ClientChannel, payload: &[u8]) {
        let _ = self
            .0
            .send(Heard::Published(channel.topic.clone(), payload.to_vec()));
    }
}

async fn server(configure: impl FnOnce(WebSocketServer) -> WebSocketServer) -> Server {
    let context = Context::new();
    let (tell, heard) = mpsc::unbounded_channel();
    let handle = configure(
        WebSocketServer::new()
            .name("bench")
            .context(&context)
            .bind("127.0.0.1", 0)
            .listener(Arc::new(Listener(tell))),
    )
    .start()
    .await
    .expect("the server starts");
    let url = format!("ws://127.0.0.1:{}", handle.port());
    Server {
        context,
        handle,
        url,
        heard,
    }
}

impl Server {
    fn channel(
        &self,
        topic: &str,
        encoding: &str,
        schema: Option<foxglove::Schema>,
    ) -> Arc<RawChannel> {
        foxglove::ChannelBuilder::new(topic)
            .context(&self.context)
            .message_encoding(encoding)
            .schema(schema)
            .build_raw()
            .expect("the channel is made")
    }

    async fn heard(&mut self) -> Heard {
        tokio::time::timeout(Duration::from_secs(5), self.heard.recv())
            .await
            .expect("the server hears something in time")
            .expect("the listener is still there")
    }
}

/// The first event `pick` accepts, skipping the rest, within five seconds.
async fn next<T>(
    events: &mut mpsc::Receiver<Event>,
    mut pick: impl FnMut(Event) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.recv().await {
            if let Some(picked) = pick(event) {
                return picked;
            }
        }
        panic!("the events ended first");
    })
    .await
    .expect("the event arrives in time")
}

async fn advertised(
    events: &mut mpsc::Receiver<Event>,
    topic: &str,
) -> Arc<disrupt_foxglove_ws::Channel> {
    next(events, |event| match event {
        Event::Advertised { channels, .. } => channels.into_iter().find(|c| c.topic == topic),
        _ => None,
    })
    .await
}

fn only(subprotocol: Subprotocol) -> Options {
    Options {
        subprotocols: vec![subprotocol],
        ..Options::default()
    }
}

#[tokio::test]
async fn connect_should_choose_the_newest_version_and_say_what_the_server_offers() {
    let server = server(|s| s.capabilities([Offers::Time, Offers::Services])).await;

    let (client, _events) = connect(&server.url, Options::default())
        .await
        .expect("connects");

    assert_eq!(client.subprotocol(), Subprotocol::SdkV1_1);
    let info = client.server_info();
    assert_eq!(info.name, "bench");
    assert!(info.has(Capability::Time) && info.has(Capability::Services));
    assert!(!info.has(Capability::ClientPublish));
}

#[tokio::test]
async fn advertise_should_carry_a_binary_schema_intact_in_either_sdk_version() {
    let server = server(|s| s).await;
    let _pose = server.channel(
        "/pose",
        "protobuf",
        Some(foxglove::Schema::new(
            "foxglove.Pose",
            "protobuf",
            DESCRIPTOR,
        )),
    );

    for version in [Subprotocol::SdkV1_1, Subprotocol::SdkV1] {
        let (client, mut events) = connect(&server.url, only(version)).await.expect("connects");
        assert_eq!(client.subprotocol(), version);

        let channel = advertised(&mut events, "/pose").await;

        let schema = channel.schema.as_ref().expect("a schema");
        assert_eq!(
            (
                channel.encoding.as_str(),
                schema.name.as_str(),
                schema.encoding.as_str()
            ),
            ("protobuf", "foxglove.Pose", "protobuf"),
            "{version:?}"
        );
        assert_eq!(&schema.data[..], DESCRIPTOR, "{version:?}");
    }
}

#[tokio::test]
async fn channels_sharing_a_schema_should_each_get_it_when_the_server_sends_it_once() {
    let server = server(|s| s).await;
    let schema = foxglove::Schema::new("Reading", "jsonschema", br#"{"type":"object"}"#.to_vec());
    let _left = server.channel("/left", "json", Some(schema.clone()));
    let _right = server.channel("/right", "json", Some(schema));

    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    advertised(&mut events, "/left").await;
    // The two may come in one advertisement or two; either way both resolve.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.channels().len() < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let channels = client.channels();
    assert_eq!(channels.len(), 2);
    for channel in channels {
        assert_eq!(
            channel.schema.as_ref().map(|s| &s.data[..]),
            Some(&br#"{"type":"object"}"#[..]),
            "{}",
            channel.topic
        );
    }
}

#[tokio::test]
async fn subscribe_should_deliver_each_message_with_its_log_time_and_bytes() {
    let mut server = server(|s| s).await;
    let chatter = server.channel("/chatter", "json", None);
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let channel = advertised(&mut events, "/chatter").await;

    let subscribed = client.subscribe(&[channel.id]).await.expect("subscribes");
    assert_eq!(server.heard().await, Heard::Subscribed("/chatter".into()));
    for (i, text) in ["one", "two", "three"].into_iter().enumerate() {
        chatter.log_with_meta(
            text.as_bytes(),
            PartialMetadata {
                log_time: Some(1_000 + i as u64),
            },
        );
    }

    let mut received = Vec::new();
    while received.len() < 3 {
        let message = next(&mut events, |event| match event {
            Event::Message(message) => Some(message),
            _ => None,
        })
        .await;
        assert_eq!(message.subscription, subscribed[0]);
        assert_eq!(message.channel.topic, "/chatter");
        received.push((message.log_time, message.data.to_vec()));
    }
    assert_eq!(
        received,
        vec![
            (1_000, b"one".to_vec()),
            (1_001, b"two".to_vec()),
            (1_002, b"three".to_vec())
        ]
    );
}

#[tokio::test]
async fn unsubscribe_should_stop_a_channels_messages() {
    let mut server = server(|s| s).await;
    let quiet = server.channel("/quiet", "json", None);
    let marker = server.channel("/marker", "json", None);
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let quiet_id = advertised(&mut events, "/quiet").await.id;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client.channels().len() < 2 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let marker_id = client
        .channels()
        .iter()
        .find(|c| c.topic == "/marker")
        .expect("marker advertised")
        .id;
    let subscriptions = client
        .subscribe(&[quiet_id, marker_id])
        .await
        .expect("subscribes");
    server.heard().await;
    server.heard().await;

    client
        .unsubscribe(&subscriptions[..1])
        .await
        .expect("unsubscribes");
    assert_eq!(server.heard().await, Heard::Unsubscribed("/quiet".into()));
    quiet.log(b"should not arrive");
    marker.log(b"after");

    let first = next(&mut events, |event| match event {
        Event::Message(message) => Some(message),
        _ => None,
    })
    .await;
    assert_eq!(
        (first.channel.topic.as_str(), &first.data[..]),
        ("/marker", &b"after"[..])
    );
}

#[tokio::test]
async fn a_channel_the_server_closes_should_be_unadvertised_and_its_subscription_ended() {
    let mut server = server(|s| s).await;
    let going = server.channel("/going", "json", None);
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let id = advertised(&mut events, "/going").await.id;
    client.subscribe(&[id]).await.expect("subscribes");
    server.heard().await;

    going.close();

    let gone = next(&mut events, |event| match event {
        Event::Unadvertised(ids) => Some(ids),
        _ => None,
    })
    .await;
    assert_eq!(gone, vec![id]);
    assert!(client.channels().is_empty());
}

#[tokio::test]
async fn publish_should_reach_the_server_byte_for_byte() {
    let mut server = server(|s| {
        s.capabilities([Offers::ClientPublish])
            .supported_encodings(["json"])
    })
    .await;
    let (client, _events) = connect(&server.url, Options::default())
        .await
        .expect("connects");

    let channel = client
        .advertise("/cmd_vel", "json", None)
        .await
        .expect("advertises");
    assert_eq!(server.heard().await, Heard::Advertised("/cmd_vel".into()));
    client
        .publish(channel, br#"{"linear":0.5}"#)
        .await
        .expect("publishes");

    assert_eq!(
        server.heard().await,
        Heard::Published("/cmd_vel".into(), br#"{"linear":0.5}"#.to_vec())
    );
}

#[tokio::test]
async fn publish_should_be_refused_here_when_the_server_takes_no_messages() {
    let server = server(|s| s).await;
    let (client, _events) = connect(&server.url, Options::default())
        .await
        .expect("connects");

    let refused = client.advertise("/cmd_vel", "json", None).await;

    assert!(matches!(
        refused,
        Err(ClientError::NotSupported(Capability::ClientPublish))
    ));
}

fn echo_service() -> Service {
    Service::builder("/echo", ServiceSchema::new("std_srvs/Echo")).handler_fn(|request| {
        if request.payload() == b"fail" {
            Err("the arm is not homed".to_string())
        } else {
            Ok(request.payload().iter().rev().copied().collect::<Vec<u8>>())
        }
    })
}

#[tokio::test]
async fn call_service_should_return_the_services_answer() {
    let server = server(|s| {
        s.capabilities([Offers::Services])
            .supported_encodings(["json"])
            .services([echo_service()])
    })
    .await;
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let service = next(&mut events, |event| match event {
        Event::ServicesAdvertised(services) => services.into_iter().find(|s| s.name == "/echo"),
        _ => None,
    })
    .await;
    assert_eq!(service.service_type, "std_srvs/Echo");

    let answer = client
        .call_service(service.id, "json", b"abc")
        .await
        .expect("answers");

    assert_eq!(&answer.payload[..], b"cba");
    assert_eq!(answer.encoding, "json");
}

#[tokio::test]
async fn call_service_should_fail_with_the_services_reason() {
    let server = server(|s| {
        s.capabilities([Offers::Services])
            .supported_encodings(["json"])
            .services([echo_service()])
    })
    .await;
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let service = next(&mut events, |event| match event {
        Event::ServicesAdvertised(services) => services.into_iter().next(),
        _ => None,
    })
    .await;

    let failed = client.call_service(service.id, "json", b"fail").await;

    assert!(
        matches!(&failed, Err(ClientError::ServiceFailed(why)) if why.contains("the arm is not homed")),
        "{failed:?}"
    );
}

/// Parameters kept in memory, as a ROS node keeps its own.
#[derive(Default)]
struct Kept(Mutex<Vec<foxglove::websocket::Parameter>>);

impl ParameterHandler for Kept {
    fn get(
        &self,
        _: AnyClient,
        names: Vec<String>,
        _: Option<String>,
        responder: GetParametersResponder,
    ) {
        let kept = self.0.lock().expect("not poisoned");
        responder.respond(
            kept.iter()
                .filter(|p| names.is_empty() || names.contains(&p.name))
                .cloned()
                .collect(),
        );
    }

    fn set(
        &self,
        _: AnyClient,
        parameters: Vec<foxglove::websocket::Parameter>,
        _: Option<String>,
        responder: SetParametersResponder,
    ) {
        let mut kept = self.0.lock().expect("not poisoned");
        for parameter in &parameters {
            kept.retain(|p| p.name != parameter.name);
            kept.push(parameter.clone());
        }
        responder.respond(parameters);
    }
}

#[tokio::test]
async fn parameters_set_should_be_read_back_with_their_types() {
    let server = server(|s| {
        s.capabilities([Offers::Parameters])
            .parameter_handler(Arc::new(Kept::default()))
    })
    .await;
    let (client, _events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let wanted = vec![
        Parameter {
            name: "/camera/exposure".into(),
            value: Some(ParameterValue::Float(2.0)),
        },
        Parameter {
            name: "/camera/calibration".into(),
            value: Some(ParameterValue::Bytes(bytes::Bytes::from_static(&[
                0, 255, 7,
            ]))),
        },
        Parameter {
            name: "/camera/name".into(),
            value: Some(ParameterValue::String("left".into())),
        },
    ];

    client.set_parameters(&wanted).await.expect("sets");
    let mut read = client.get_parameters(&[]).await.expect("gets");

    read.sort_by(|a, b| a.name.cmp(&b.name));
    let mut wanted = wanted;
    wanted.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(read, wanted);
}

#[tokio::test]
async fn fetch_asset_should_return_the_file_or_why_not() {
    let server = server(|s| {
        s.capabilities([Offers::Assets])
            .fetch_asset_handler_blocking_fn(|_, uri: String| {
                if uri == "package://robot/meshes/base.stl" {
                    Ok(b"solid base".to_vec())
                } else {
                    Err(format!("{uri} is not here"))
                }
            })
    })
    .await;
    let (client, _events) = connect(&server.url, Options::default())
        .await
        .expect("connects");

    let found = client
        .fetch_asset("package://robot/meshes/base.stl")
        .await
        .expect("found");
    let missing = client.fetch_asset("package://robot/nothing.stl").await;

    assert_eq!(&found[..], b"solid base");
    assert!(
        matches!(&missing, Err(ClientError::AssetRefused(why)) if why.contains("is not here")),
        "{missing:?}"
    );
}

#[tokio::test]
async fn the_servers_clock_and_statuses_should_arrive_as_events() {
    let server = server(|s| s.capabilities([Offers::Time])).await;
    let (_client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");

    server.handle.broadcast_time(123_456);
    let time = next(&mut events, |event| match event {
        Event::Time(time) => Some(time),
        _ => None,
    })
    .await;
    server
        .handle
        .publish_status(foxglove::websocket::Status::warning("disk nearly full").with_id("disk"));
    let status = next(&mut events, |event| match event {
        Event::Status(status) => Some(status),
        _ => None,
    })
    .await;
    server.handle.remove_status(vec!["disk".into()]);
    let removed = next(&mut events, |event| match event {
        Event::StatusRemoved(ids) => Some(ids),
        _ => None,
    })
    .await;

    assert_eq!(time, 123_456);
    assert_eq!(
        (status.level, status.message.as_str(), status.id.as_deref()),
        (Level::Warning, "disk nearly full", Some("disk"))
    );
    assert_eq!(removed, vec!["disk".to_string()]);
}

#[tokio::test]
async fn a_server_that_goes_away_should_close_the_connection_and_fail_what_waits() {
    let slow = Service::builder("/slow", ServiceSchema::new("Slow")).async_handler_fn(|_| async {
        tokio::time::sleep(Duration::from_secs(60)).await;
        Ok::<_, String>(Vec::<u8>::new())
    });
    let server = server(|s| {
        s.capabilities([Offers::Services])
            .supported_encodings(["json"])
            .services([slow])
    })
    .await;
    let (client, mut events) = connect(&server.url, Options::default())
        .await
        .expect("connects");
    let service = next(&mut events, |event| match event {
        Event::ServicesAdvertised(services) => services.into_iter().next(),
        _ => None,
    })
    .await;
    let waiting = tokio::spawn({
        let client = client.clone();
        async move { client.call_service(service.id, "json", b"{}").await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    let _ = server.handle.stop();

    next(&mut events, |event| match event {
        Event::Closed(_) => Some(()),
        _ => None,
    })
    .await;
    let failed = tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("the call ends in time")
        .expect("the task ran");
    assert!(matches!(failed, Err(ClientError::Closed(_))), "{failed:?}");
    assert!(client.is_closed());
    assert!(matches!(
        client.subscribe(&[]).await,
        Err(ClientError::Closed(_))
    ));
}

#[tokio::test]
async fn a_reader_that_falls_behind_should_be_told_when_and_for_how_long() {
    let mut server = server(|s| s).await;
    let fast = server.channel("/fast", "json", None);
    let small_queue = Options {
        event_capacity: 1,
        ..Options::default()
    };
    let (client, mut events) = connect(&server.url, small_queue).await.expect("connects");
    let id = advertised(&mut events, "/fast").await.id;
    client.subscribe(&[id]).await.expect("subscribes");
    server.heard().await;

    for _ in 0..100 {
        fast.log(b"{}");
    }
    // Nobody reads for 300 ms, so the connection has to stop reading the socket.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut messages = 0u64;
    let waited = next(&mut events, |event| match event {
        Event::Message(_) => {
            messages += 1;
            None
        }
        Event::HeldBack { waited, .. } => Some(waited),
        _ => None,
    })
    .await;

    assert!(waited >= Duration::from_millis(200), "{waited:?}");
    let stats = client.stats();
    assert!(
        stats.held_back >= 1 && stats.longest_hold >= waited,
        "{stats:?}"
    );
    assert!(stats.messages >= messages, "{stats:?}");
}
