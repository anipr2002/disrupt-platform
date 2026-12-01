//! A ROS bridge reached through the data link: a renderer's requests over the data link's
//! WebSocket against a real server, Foxglove's own SDK, which foxglove_bridge builds on.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use foxglove::{Context, PartialMetadata, RawChannel, WebSocketServer, WebSocketServerHandle};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const WAIT: Duration = Duration::from_secs(10);

const POSE: &str = "\
std_msgs/Header header
geometry_msgs/Pose pose
================================================================================
MSG: std_msgs/Header
builtin_interfaces/Time stamp
string frame_id
================================================================================
MSG: geometry_msgs/Pose
geometry_msgs/Point position
geometry_msgs/Quaternion orientation
================================================================================
MSG: geometry_msgs/Point
float64 x
float64 y
float64 z
================================================================================
MSG: geometry_msgs/Quaternion
float64 x 0
float64 y 0
float64 z 0
float64 w 1
";

fn pose(x: f64) -> Vec<u8> {
    let mut data = vec![0x00, 0x01, 0x00, 0x00];
    data.extend_from_slice(&1i32.to_le_bytes());
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&4u32.to_le_bytes());
    data.extend_from_slice(b"map\0");
    for v in [x, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data
}

struct Bench {
    _context: Arc<Context>,
    _server: WebSocketServerHandle,
    channel: Arc<RawChannel>,
    url: String,
}

/// A Foxglove SDK server offering `/pose`.
async fn bench() -> Bench {
    let context = Context::new();
    let server = WebSocketServer::new()
        .name("bench")
        .context(&context)
        .bind("127.0.0.1", 0)
        .start()
        .await
        .expect("the server starts");
    let channel = foxglove::ChannelBuilder::new("/pose")
        .context(&context)
        .message_encoding("cdr")
        .schema(foxglove::Schema::new(
            "geometry_msgs/msg/PoseStamped",
            "ros2msg",
            POSE.as_bytes().to_vec(),
        ))
        .build_raw()
        .expect("the channel is made");
    let url = format!("ws://127.0.0.1:{}", server.port());
    Bench {
        _context: context,
        _server: server,
        channel,
        url,
    }
}

/// A data link with an engine of its own; the renderer's socket, and the engine.
async fn link() -> (Socket, Arc<Engine>, u16) {
    let engine = Arc::new(Engine::new(100));
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine: Arc::clone(&engine),
        connector: Arc::new(disrupt_machine::Connector::new(
            Arc::clone(&engine),
            Duration::from_secs(1),
        )),
        agents: disrupt_datalink::Agents {
            desk: Arc::new(disrupt_agent::Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::new(disrupt_recorder::Recordings::off()),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "t".into()));
    (renderer(port).await, engine, port)
}

async fn renderer(port: u16) -> Socket {
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=t"))
        .await
        .expect("connects");
    socket
}

/// Sends `request` and gives the reply with its id, skipping any other.
async fn ask(socket: &mut Socket, request: Value) -> Value {
    let id = request["id"].clone();
    socket
        .send(Message::Text(request.to_string().into()))
        .await
        .expect("sends");
    tokio::time::timeout(WAIT, async {
        loop {
            let Some(Ok(Message::Text(text))) = socket.next().await else {
                panic!("the link closed");
            };
            let reply: Value = serde_json::from_str(&text).expect("JSON");
            if reply["id"] == id {
                return reply;
            }
        }
    })
    .await
    .expect("a reply in time")
}

/// Asks with ids counting up from `from` until `found` takes a reply.
async fn until<T>(
    socket: &mut Socket,
    from: u32,
    request: Value,
    mut found: impl FnMut(&Value) -> Option<T>,
) -> T {
    let mut id = from;
    tokio::time::timeout(WAIT, async {
        loop {
            let mut asked = request.clone();
            asked["id"] = json!(id);
            id += 1;
            let reply = ask(socket, asked).await;
            if let Some(it) = found(&reply) {
                return it;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{request} never gave what was wanted"))
}

#[tokio::test]
async fn renderer_should_connect_list_read_and_plot_a_bridge_through_the_data_link() {
    let bench = bench().await;
    let (mut socket, engine, _) = link().await;

    let connecting = ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "foxglove", "url": bench.url.trim_start_matches("ws://")}),
    )
    .await;
    assert_eq!(connecting["type"], "source");
    assert_eq!(connecting["url"], bench.url.as_str());
    until(&mut socket, 100, json!({"type": "source"}), |reply| {
        (reply["state"] == "connected").then_some(())
    })
    .await;
    let topics = until(
        &mut socket,
        200,
        json!({"type": "source_topics"}),
        |reply| {
            let topics = reply["topics"].as_array()?;
            (!topics.is_empty()).then(|| topics.clone())
        },
    )
    .await;
    assert_eq!(topics[0]["topic"], "/pose");
    assert_eq!(topics[0]["schema"], "geometry_msgs/msg/PoseStamped");
    assert_eq!(topics[0]["encoding"], "cdr");
    assert_eq!(topics[0]["problem"], Value::Null);

    ask(
        &mut socket,
        json!({"type": "source_want", "id": 2, "panel": "plot", "topics": ["/pose"]}),
    )
    .await;
    let wanted = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 3, "panel": "plot", "processor": "plot",
               "body": {"paths": ["/pose.pose.position.x"]}}),
    )
    .await;
    let signal = wanted["body"]["plots"][0]["signal"]
        .as_u64()
        .expect("plotted") as u32;
    // Messages logged with known times once the subscription is in.
    until(
        &mut socket,
        300,
        json!({"type": "source_topics"}),
        |reply| reply["topics"][0]["subscribed"].as_bool()?.then_some(()),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for n in 1..=3u64 {
        bench
            .channel
            .log_with_meta(&pose(n as f64), PartialMetadata::with_log_time(n * 1_000));
    }
    let latest = until(
        &mut socket,
        400,
        json!({"type": "source_ask", "panel": "plot", "processor": "raw_messages", "body": {"topic": "/pose"}}),
        |reply| (reply["body"]["message"] != Value::Null).then(|| reply["body"].clone()),
    )
    .await;
    let read = until(
        &mut socket,
        500,
        json!({"type": "read", "signals": [signal], "t0_ns": "0", "t1_ns": "10000"}),
        |reply| (reply["readings"][0]["summary"]["count"] == 3).then(|| reply.clone()),
    )
    .await;
    let catalog = {
        socket
            .send(Message::Text(r#"{"type":"catalog"}"#.into()))
            .await
            .expect("sends");
        let Some(Ok(Message::Text(text))) = socket.next().await else {
            panic!("no catalog");
        };
        serde_json::from_str::<Value>(&text).expect("JSON")
    };

    assert_eq!(latest["topic"], "/pose");
    assert!(latest["seq"].is_string());
    assert_eq!(latest["bytes"], pose(0.0).len());
    let fields = latest["message"]["fields"].as_array().expect("fields");
    assert_eq!(fields[0][0], "header");
    assert_eq!(read["readings"][0]["at_end"]["value"], 3.0);
    let listed = catalog["signals"]
        .as_array()
        .expect("signals")
        .iter()
        .find(|s| s["id"] == signal)
        .expect("the plotted path is in the catalog")
        .clone();
    assert_eq!(listed["name"], "/pose.pose.position.x");
    assert_eq!(listed["source"], bench.url.as_str());
    assert_eq!(
        engine.appended(disrupt_engine::SignalId(signal)).ok(),
        Some(3)
    );
}

#[tokio::test]
async fn path_being_typed_should_be_checked_and_completed_through_the_data_link() {
    let bench = bench().await;
    let (mut socket, _, _) = link().await;
    ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "foxglove", "url": bench.url}),
    )
    .await;
    until(
        &mut socket,
        100,
        json!({"type": "source_topics"}),
        |reply| (!reply["topics"].as_array()?.is_empty()).then_some(()),
    )
    .await;

    let topic = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 2, "panel": "plot", "processor": "plot", "body": {"check": "/po"}}),
    )
    .await;
    let fields = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 3, "panel": "plot", "processor": "plot", "body": {"check": "/pose.pose.position."}}),
    )
    .await;
    let fine = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 4, "panel": "plot", "processor": "plot", "body": {"check": "/pose.pose.position.x"}}),
    )
    .await;
    let wrong = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 5, "panel": "plot", "processor": "plot", "body": {"check": "/pose.header.frame_id"}}),
    )
    .await;

    assert_eq!(topic["body"]["suggestions"][0]["text"], "/pose");
    assert_eq!(topic["body"]["replace"], json!([0, 3]));
    assert_eq!(
        fields["body"]["suggestions"].as_array().map(Vec::len),
        Some(3)
    );
    assert_eq!(fields["body"]["replace"], json!([20, 20]));
    assert_eq!(fine["body"]["problem"], Value::Null);
    assert_eq!(fine["body"]["type_name"], "float64");
    assert!(
        wrong["body"]["problem"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("a plot needs a number"))
    );
}

#[tokio::test]
async fn renderer_that_goes_should_take_its_wants_with_it() {
    let bench = bench().await;
    let (mut first, _, port) = link().await;
    ask(
        &mut first,
        json!({"type": "source_open", "id": 1, "kind": "foxglove", "url": bench.url}),
    )
    .await;
    until(&mut first, 100, json!({"type": "source_topics"}), |reply| {
        (!reply["topics"].as_array()?.is_empty()).then_some(())
    })
    .await;
    ask(
        &mut first,
        json!({"type": "source_want", "id": 2, "panel": "raw", "topics": ["/pose"]}),
    )
    .await;
    let mut second = renderer(port).await;
    until(
        &mut second,
        200,
        json!({"type": "source_topics"}),
        |reply| reply["topics"][0]["subscribed"].as_bool()?.then_some(()),
    )
    .await;

    drop(first);

    until(
        &mut second,
        300,
        json!({"type": "source_topics"}),
        |reply| (!reply["topics"][0]["subscribed"].as_bool()?).then_some(()),
    )
    .await;
    // The bridge itself outlives the renderer that connected to it.
    let status = ask(&mut second, json!({"type": "source", "id": 4})).await;
    assert_eq!(status["state"], "connected");
}

#[tokio::test]
async fn bad_address_and_unknown_topic_should_be_refused_saying_why() {
    let (mut socket, _, _) = link().await;

    let address = ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "foxglove", "url": "http://robot:8765"}),
    )
    .await;
    let nothing = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 2, "panel": "raw", "processor": "raw_messages", "body": {"topic": "/pose"}}),
    )
    .await;
    let malformed = ask(
        &mut socket,
        json!({"type": "source_ask", "id": 3, "panel": "raw", "processor": "raw_messages", "body": {"topic": "/pose", "after": "soon"}}),
    )
    .await;
    let idle = ask(&mut socket, json!({"type": "source", "id": 4})).await;

    assert_eq!(address["type"], "error");
    assert!(
        address["message"]
            .as_str()
            .is_some_and(|m| m.contains("ws://"))
    );
    assert_eq!(nothing["type"], "error");
    assert_eq!(nothing["message"], "The source offers no topic `/pose` now");
    assert_eq!(malformed["type"], "error");
    assert_eq!(idle["state"], "idle");
}

#[tokio::test]
async fn check_of_a_server_that_is_no_ros_2_bridge_should_be_refused_saying_why() {
    let bench = bench().await;
    let (mut socket, _, _) = link().await;
    ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "foxglove", "url": bench.url}),
    )
    .await;
    until(&mut socket, 100, json!({"type": "source"}), |reply| {
        (reply["state"] == "connected").then_some(())
    })
    .await;

    let refused = ask(&mut socket, json!({"type": "source_check_bridge", "id": 2})).await;

    assert_eq!(refused["type"], "error");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|m| m.contains("no foxglove_bridge `get_parameters` service")),
        "{refused}"
    );
}

#[tokio::test]
async fn source_launch_should_say_what_starting_each_bridge_here_would_do() {
    let (mut socket, _engine, _port) = link().await;

    let reply = ask(&mut socket, json!({"type": "source_launch", "id": 1})).await;

    assert_eq!(reply["type"], "source_launch", "{reply}");
    assert_eq!(reply["state"], "idle", "{reply}");
    let offers = reply["offers"].as_array().expect("offers");
    let kinds: Vec<&str> = offers.iter().filter_map(|o| o["kind"].as_str()).collect();
    assert_eq!(kinds, ["foxglove", "rosbridge"]);
    for offer in offers {
        // Each says how it would run here, or why it cannot: never neither.
        assert!(
            offer["way"].is_string() != offer["cannot"].is_string(),
            "{offer}"
        );
    }
}

#[tokio::test]
async fn source_launch_start_should_refuse_what_is_not_a_bridge() {
    let (mut socket, _engine, _port) = link().await;

    let reply = ask(
        &mut socket,
        json!({"type": "source_launch_start", "id": 2, "kind": "files"}),
    )
    .await;

    assert_eq!(reply["type"], "error", "{reply}");
    assert_eq!(
        reply["message"],
        "`files` is not a bridge; start `foxglove` or `rosbridge`"
    );
}

#[tokio::test]
async fn source_launch_stop_should_leave_nothing_running() {
    let (mut socket, _engine, _port) = link().await;

    let reply = ask(&mut socket, json!({"type": "source_launch_stop", "id": 3})).await;

    assert_eq!(reply["state"], "idle", "{reply}");
    assert!(reply["problem"].is_null(), "{reply}");
}
