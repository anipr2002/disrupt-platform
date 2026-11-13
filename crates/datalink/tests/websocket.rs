//! Exercises the data link through a real WebSocket, the way a renderer uses it.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;

use disrupt_engine::Engine;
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
    tokio::spawn(disrupt_datalink::serve(
        Arc::new(engine),
        listener,
        token.into(),
    ));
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
    let (chunks, _) = bytes[40..].as_chunks::<4>();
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
