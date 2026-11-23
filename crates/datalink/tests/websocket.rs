//! Exercises the data link through a real WebSocket, the way a renderer uses it.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;

use disrupt_engine::{Engine, wire};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

/// Starts a server holding one four-sample signal and returns its port.
async fn start_server(token: &str) -> u16 {
    let engine = Engine::new(100);
    let id = engine.register("motor/current", "A");
    engine
        .append(id, &[0, 10, 20, 30], &[1.0, 5.0, -2.0, 3.0])
        .expect("samples are ordered");

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener
        .local_addr()
        .expect("listener has an address")
        .port();
    let engine = Arc::new(engine);
    let connector = Arc::new(disrupt_machine::Connector::new(
        Arc::clone(&engine),
        std::time::Duration::from_secs(1),
    ));
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector,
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
    tokio::spawn(disrupt_datalink::serve(link, listener, token.into()));
    port
}

#[tokio::test]
async fn frame_request_should_return_the_decimated_values_over_the_socket() {
    let port = start_server("secret").await;
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("the right token connects");

    socket
        .send(Message::Text(
            r#"{"type":"frame","id":5,"signals":[0],"t1_ns":"40","span_ns":40,"buckets":2}"#.into(),
        ))
        .await
        .expect("request sends");
    let reply = socket
        .next()
        .await
        .expect("a reply arrives")
        .expect("the reply is a valid message");

    let Message::Binary(bytes) = reply else {
        panic!("expected a binary frame, got {reply:?}");
    };
    let pairs_at = wire::HEADER_LEN + wire::SERIES_HEADER_LEN;
    let (chunks, _) = bytes[pairs_at..].as_chunks::<4>();
    let values: Vec<f32> = chunks.iter().map(|c| f32::from_le_bytes(*c)).collect();
    assert_eq!(values, vec![1.0, 5.0, -2.0, 3.0]);
}

#[tokio::test]
async fn connection_should_be_refused_when_the_token_is_wrong() {
    let port = start_server("secret").await;

    let result =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=guess")).await;

    assert!(result.is_err());
}

#[tokio::test]
async fn connection_should_be_refused_when_the_token_is_missing() {
    let port = start_server("secret").await;

    let result = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/")).await;

    assert!(result.is_err());
}

/// Connects with `query` as the whole query string and reports whether it was let in.
async fn connects_with(port: u16, query: &str) -> bool {
    tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?{query}"))
        .await
        .is_ok()
}

#[tokio::test]
async fn connection_should_be_accepted_when_the_token_follows_other_parameters() {
    let port = start_server("secret").await;

    assert!(connects_with(port, "client=ui&token=secret").await);
}

#[tokio::test]
async fn connection_should_be_refused_when_the_token_only_starts_with_the_right_value() {
    let port = start_server("secret").await;

    assert!(!connects_with(port, "token=secret-and-more").await);
}

#[tokio::test]
async fn connection_should_be_refused_when_the_token_is_a_prefix_of_the_right_value() {
    let port = start_server("secret").await;

    assert!(!connects_with(port, "token=sec").await);
}

#[tokio::test]
async fn connection_should_be_refused_when_another_parameter_merely_ends_in_token() {
    let port = start_server("secret").await;

    assert!(!connects_with(port, "mytoken=secret").await);
}

#[tokio::test]
async fn catalog_request_should_be_answered_as_text_over_the_socket() {
    let port = start_server("secret").await;
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("the right token connects");

    socket
        .send(Message::Text(r#"{"type":"catalog"}"#.into()))
        .await
        .expect("request sends");
    let reply = socket
        .next()
        .await
        .expect("a reply arrives")
        .expect("the reply is a valid message");

    assert_eq!(
        reply,
        Message::Text(
            r#"{"type":"catalog","signals":[{"id":0,"name":"motor/current","unit":"A","source":""}],"latest_ns":"30"}"#
                .into()
        )
    );
}

#[tokio::test]
async fn binary_input_should_be_ignored_and_the_connection_kept_open() {
    let port = start_server("secret").await;
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("the right token connects");

    socket
        .send(Message::Binary(vec![1, 2, 3].into()))
        .await
        .expect("binary sends");
    socket
        .send(Message::Text(r#"{"type":"catalog"}"#.into()))
        .await
        .expect("request sends");
    let reply = socket
        .next()
        .await
        .expect("a reply arrives")
        .expect("the reply is a valid message");

    // The first thing back answers the catalog request: nothing was sent for the binary.
    assert!(matches!(reply, Message::Text(text) if text.as_str().contains(r#""type":"catalog""#)));
}

#[tokio::test]
async fn a_bad_request_should_get_an_error_and_leave_the_connection_usable() {
    let port = start_server("secret").await;
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("the right token connects");

    socket
        .send(Message::Text("not json".into()))
        .await
        .expect("request sends");
    let first = socket
        .next()
        .await
        .expect("a reply arrives")
        .expect("the reply is a valid message");
    socket
        .send(Message::Text(r#"{"type":"catalog"}"#.into()))
        .await
        .expect("request sends");
    let second = socket
        .next()
        .await
        .expect("a reply arrives")
        .expect("the reply is a valid message");

    let kind = |message: &Message| match message {
        Message::Text(text) if text.as_str().contains(r#""type":"error""#) => "error",
        Message::Text(text) if text.as_str().contains(r#""type":"catalog""#) => "catalog",
        _ => "other",
    };
    assert_eq!((kind(&first), kind(&second)), ("error", "catalog"));
}

#[tokio::test]
async fn two_connections_should_each_get_their_own_replies() {
    let port = start_server("secret").await;
    let url = format!("ws://127.0.0.1:{port}/?token=secret");
    let (mut one, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("the right token connects");
    let (mut two, _) = tokio_tungstenite::connect_async(&url)
        .await
        .expect("the right token connects");

    one.send(Message::Text(
        r#"{"type":"frame","id":1,"signals":[0],"t1_ns":"40","span_ns":40,"buckets":2}"#.into(),
    ))
    .await
    .expect("request sends");
    two.send(Message::Text(r#"{"type":"catalog"}"#.into()))
        .await
        .expect("request sends");
    let from_one = one.next().await.expect("a reply arrives").expect("valid");
    let from_two = two.next().await.expect("a reply arrives").expect("valid");

    assert!(matches!(
        (from_one, from_two),
        (Message::Binary(_), Message::Text(_))
    ));
}

#[path = "../../machine/tests/support/mod.rs"]
mod support;

/// Sends `request` and returns the next text reply.
async fn exchange(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    request: &str,
) -> serde_json::Value {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
    next_text(socket).await
}

async fn next_text(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> serde_json::Value {
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message");
    let Message::Text(text) = reply else {
        panic!("expected text, got {reply:?}");
    };
    serde_json::from_str(text.as_str()).expect("the reply is JSON")
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A socket to a data link that is connected to `machine`.
async fn connected_to(machine: &support::FakeMachine) -> Socket {
    let port = start_server("secret").await;
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    exchange(
        &mut socket,
        &format!(
            r#"{{"type":"connect","id":1,"address":"{}"}}"#,
            machine.address
        ),
    )
    .await;
    let mut state = String::new();
    for _ in 0..200 {
        let reply = exchange(&mut socket, r#"{"type":"machine","id":2}"#).await;
        state = reply["state"].as_str().unwrap_or_default().to_owned();
        if state == "connected" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(state, "connected");
    socket
}

/// At 1 rpm, 100 revolutions take well over an hour.
fn long_turn(id: u32) -> String {
    format!(
        r#"{{"type":"control","id":{id},"component":"motor1","command":{{"do":"motor_go_for","rpm":1,"revolutions":100}}}}"#
    )
}

/// A move that takes minutes must not hold up anything asked after it, least of all a
/// stop, which is what ends it.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_move_should_not_hold_up_a_stop() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let mut socket = connected_to(&machine).await;
    socket
        .send(Message::Text(long_turn(3).into()))
        .await
        .expect("request sends");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    let stopped = exchange(&mut socket, r#"{"type":"stop","id":4}"#).await;
    let after = next_text(&mut socket).await;

    assert_eq!(stopped["type"], "stopped", "{stopped}");
    assert_eq!(
        stopped["teleop"],
        serde_json::json!([{ "service": "builtin", "problem": null }]),
        "every machine's built-in motion service is told to end its teleop"
    );
    assert_eq!(
        after["id"], 3,
        "the move's own reply comes once it is stopped: {after}"
    );
}

/// The data link runs each move on a task of its own, and viam-server may handle a
/// stop before a move sent just ahead of it. Neither may leave the move running.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_sent_right_behind_a_move_should_end_it() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let mut socket = connected_to(&machine).await;

    for round in 0..10_u32 {
        let (move_id, stop_id) = (10 + 2 * round, 11 + 2 * round);
        let began = std::time::Instant::now();
        socket
            .send(Message::Text(long_turn(move_id).into()))
            .await
            .expect("request sends");
        socket
            .send(Message::Text(
                format!(r#"{{"type":"stop","id":{stop_id}}}"#).into(),
            ))
            .await
            .expect("request sends");
        let replies = [next_text(&mut socket).await, next_text(&mut socket).await];

        let moved = replies
            .iter()
            .find(|r| r["id"] == move_id)
            .unwrap_or_else(|| panic!("round {round}: no reply to the move in {replies:?}"));
        assert_eq!(
            moved["message"], "GoFor was stopped",
            "round {round}: {moved}"
        );
        // A move left running would only end when the connector gave up on it.
        assert!(
            began.elapsed() < std::time::Duration::from_secs(1),
            "round {round} took {:?}",
            began.elapsed()
        );
    }
}

/// A free-form command reaches the component's `DoCommand` and its answer comes back as
/// JSON.
#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_carry_json_to_a_component_and_back() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let mut socket = connected_to(&machine).await;

    let reply = exchange(
        &mut socket,
        r#"{"type":"do_command","id":7,"component":"generic1","command":{"ping":1}}"#,
    )
    .await;

    assert_eq!(reply["type"], "command_result", "{reply}");
    assert_eq!(reply["id"], 7);
    assert!(reply["result"].is_object(), "{reply}");
}

/// A command for one of the newer kinds of component goes through `control` as the
/// older ones do.
#[tokio::test(flavor = "multi_thread")]
async fn control_should_set_a_switch() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let mut socket = connected_to(&machine).await;

    let reply = exchange(
        &mut socket,
        r#"{"type":"control","id":8,"component":"switch1","command":{"do":"switch_set","position":1}}"#,
    )
    .await;

    assert_eq!(reply["type"], "controlled", "{reply}");
    assert_eq!(reply["id"], 8);
}

/// A camera's picture comes back as a binary message of its own, with the picture as
/// the camera encoded it at the end.
#[tokio::test(flavor = "multi_thread")]
async fn image_should_send_a_cameras_picture_as_binary() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;

    socket
        .send(Message::Text(
            r#"{"type":"image","id":9,"component":"cam1"}"#.into(),
        ))
        .await
        .expect("request sends");
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message");

    let Message::Binary(bytes) = reply else {
        panic!("expected a picture, got {reply:?}");
    };
    let header_len = u32::from_le_bytes(bytes[16..20].try_into().expect("4 bytes")) as usize;
    let header: serde_json::Value =
        serde_json::from_slice(&bytes[20..20 + header_len]).expect("the header is JSON");
    assert_eq!(&bytes[0..4], b"DPC1");
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")),
        9
    );
    assert_eq!(header["mime"], "image/jpeg");
    assert!(bytes[20 + header_len..].starts_with(&[0xff, 0xd8, 0xff]));
}

/// The next binary message, as a picture's request id and when it was taken.
async fn picture_reply(socket: &mut Socket) -> (u32, i64) {
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message");
    let Message::Binary(bytes) = reply else {
        panic!("expected a picture, got {reply:?}");
    };
    (
        u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")),
        i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")),
    )
}

/// A picture asked for at a moment past is the one taken by then, from what the
/// connection kept, not a new one.
#[tokio::test(flavor = "multi_thread")]
async fn image_at_a_moment_past_should_give_the_picture_kept_from_then() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;
    socket
        .send(Message::Text(
            r#"{"type":"image","id":9,"component":"cam1"}"#.into(),
        ))
        .await
        .expect("request sends");
    let (_, taken) = picture_reply(&mut socket).await;

    socket
        .send(Message::Text(
            format!(
                r#"{{"type":"image","id":10,"component":"cam1","at_ns":"{}"}}"#,
                taken + 1_000_000
            )
            .into(),
        ))
        .await
        .expect("request sends");
    let looked_back = picture_reply(&mut socket).await;
    let before = exchange(
        &mut socket,
        &format!(
            r#"{{"type":"image","id":11,"component":"cam1","at_ns":"{}"}}"#,
            // Before the machine was connected to.
            taken - 60_000_000_000
        ),
    )
    .await;

    assert_eq!(looked_back, (10, taken));
    assert_eq!(
        before["message"],
        "no picture cam1 took by then is kept: pictures are kept from connecting, the newest 128 MB",
        "{before}"
    );
}

/// The next binary message, as a cloud's request id, when it was taken, the points
/// sent and the points the cloud had.
async fn cloud_reply(socket: &mut Socket) -> (u32, i64, u32, u32) {
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
        .await
        .expect("a reply arrives in time")
        .expect("the socket is open")
        .expect("the reply is a valid message");
    let Message::Binary(bytes) = reply else {
        panic!("expected a cloud, got {reply:?}");
    };
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    assert_eq!(&bytes[0..4], b"DCL1");
    (
        u32_at(4),
        i64::from_le_bytes(bytes[8..16].try_into().expect("8 bytes")),
        u32_at(16),
        u32_at(20),
    )
}

/// A camera's point cloud comes back as a binary message of its own, thinned to the
/// points the view asked for.
#[tokio::test(flavor = "multi_thread")]
async fn cloud_should_send_a_cameras_cloud_thinned_to_the_points_asked_for() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;

    socket
        .send(Message::Text(
            r#"{"type":"cloud","id":12,"component":"cam1","points":10000}"#.into(),
        ))
        .await
        .expect("request sends");
    let (id, _, sent, of) = cloud_reply(&mut socket).await;

    assert_eq!((id, of), (12, 1280 * 720));
    assert!(sent <= 10_000 && sent > 5_000, "{sent} sent");
}

/// A cloud asked for at a moment past is the one kept from then, not a new one.
#[tokio::test(flavor = "multi_thread")]
async fn cloud_at_a_moment_past_should_give_the_cloud_kept_from_then() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;
    socket
        .send(Message::Text(
            r#"{"type":"cloud","id":12,"component":"cam1","points":10000}"#.into(),
        ))
        .await
        .expect("request sends");
    let (_, taken, _, _) = cloud_reply(&mut socket).await;

    socket
        .send(Message::Text(
            format!(
                r#"{{"type":"cloud","id":13,"component":"cam1","points":10000,"at_ns":"{}"}}"#,
                taken + 1_000_000
            )
            .into(),
        ))
        .await
        .expect("request sends");
    let (id, t_ns, sent, of) = cloud_reply(&mut socket).await;

    // What was kept is thinned already, so it is all of what is sent.
    assert_eq!((id, t_ns), (13, taken));
    assert!(of <= 50_000 && sent <= 10_000, "{sent} of {of}");
}

#[tokio::test(flavor = "multi_thread")]
async fn clouds_should_name_the_cameras_that_give_clouds() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;

    let reply = exchange(&mut socket, r#"{"type":"clouds","id":14}"#).await;

    assert_eq!(reply["cameras"], serde_json::json!(["cam1"]), "{reply}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cameras_should_name_the_machines_cameras() {
    let machine = support::FakeMachine::start(support::COMPONENTS);
    let mut socket = connected_to(&machine).await;

    let reply = exchange(&mut socket, r#"{"type":"cameras","id":3}"#).await;

    assert_eq!(reply["cameras"], serde_json::json!(["cam1"]), "{reply}");
}

/// An input controller is told to report an event through `control`.
#[tokio::test(flavor = "multi_thread")]
async fn control_should_press_an_input_controllers_button() {
    let machine = support::FakeMachine::start(support::MOVERS);
    let mut socket = connected_to(&machine).await;

    let reply = exchange(
        &mut socket,
        r#"{"type":"control","id":8,"component":"pad1","command":{"do":"input_event","control":"ButtonSouth","event":"ButtonPress","value":1}}"#,
    )
    .await;

    assert_eq!(reply["type"], "controlled", "{reply}");
}
