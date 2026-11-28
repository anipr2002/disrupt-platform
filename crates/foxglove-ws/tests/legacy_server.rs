//! The client against a server that speaks only the original `foxglove.websocket.v1`, as
//! the ROS 1 foxglove_bridge does. The Foxglove SDK no longer serves that version, so this
//! server is written out here, sending what the ROS 1 bridge sends: `ros1` channels with
//! no `schemaEncoding`.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use disrupt_foxglove_ws::{ClientError, Event, Options, Subprotocol, connect};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;

const LEGACY: &str = "foxglove.websocket.v1";

/// Serves one client: says who it is, advertises `/chatter`, and answers its subscription
/// with one message logged at 42 ns.
async fn legacy_server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let url = format!("ws://{}", listener.local_addr().expect("has an address"));
    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        // tungstenite's callback type fixes the error's size; it is not ours to shrink.
        #[allow(clippy::result_large_err)]
        let choose = |request: &Request, mut response: Response| {
            let offered = request
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if !offered.split(',').any(|p| p.trim() == LEGACY) {
                // As a server that speaks no offered version answers: no subprotocol.
                return Ok(response);
            }
            response
                .headers_mut()
                .insert("sec-websocket-protocol", HeaderValue::from_static(LEGACY));
            Ok::<_, ErrorResponse>(response)
        };
        let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, choose).await else {
            return;
        };
        let hello = json!({"op": "serverInfo", "name": "ros1 bridge", "capabilities": [], "supportedEncodings": ["ros1"]});
        let advertise = json!({"op": "advertise", "channels": [{
            "id": 3, "topic": "/chatter", "encoding": "ros1",
            "schemaName": "std_msgs/String", "schema": "string data"
        }]});
        for message in [hello, advertise] {
            if socket.send(Frame::text(message.to_string())).await.is_err() {
                return;
            }
        }
        while let Some(Ok(frame)) = socket.next().await {
            let Frame::Text(text) = frame else { continue };
            let Ok(request) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if request["op"] != "subscribe" {
                continue;
            }
            let id = request["subscriptions"][0]["id"].as_u64().unwrap_or(0) as u32;
            let mut data = vec![1];
            data.extend_from_slice(&id.to_le_bytes());
            data.extend_from_slice(&42u64.to_le_bytes());
            // A ROS 1 string: its length, then its bytes.
            data.extend_from_slice(&5u32.to_le_bytes());
            data.extend_from_slice(b"hello");
            let _ = socket.send(Frame::binary(data)).await;
        }
    });
    url
}

#[tokio::test]
async fn connect_should_fall_back_to_the_original_version_and_read_its_channels() {
    let url = legacy_server().await;

    let (client, mut events) = connect(&url, Options::default()).await.expect("connects");

    assert_eq!(client.subprotocol(), Subprotocol::WebsocketV1);
    let channel = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match events.recv().await.expect("events go on") {
                Event::Advertised { mut channels, .. } => return channels.remove(0),
                _ => continue,
            }
        }
    })
    .await
    .expect("advertised in time");
    let schema = channel.schema.as_ref().expect("a schema");
    assert_eq!(
        (
            schema.name.as_str(),
            schema.encoding.as_str(),
            &schema.data[..]
        ),
        ("std_msgs/String", "ros1msg", &b"string data"[..])
    );

    client.subscribe(&[channel.id]).await.expect("subscribes");
    let message = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Message(message) = events.recv().await.expect("events go on") {
                return message;
            }
        }
    })
    .await
    .expect("a message in time");
    assert_eq!(message.log_time, 42);
    assert_eq!(&message.data[4..], b"hello");
}

#[tokio::test]
async fn connect_should_refuse_a_server_that_speaks_no_version_offered() {
    let url = legacy_server().await;

    let refused = connect(
        &url,
        Options {
            subprotocols: vec![Subprotocol::SdkV1_1],
            ..Options::default()
        },
    )
    .await;

    assert!(
        matches!(
            refused,
            Err(ClientError::Connect(_) | ClientError::NoSubprotocol { .. })
        ),
        "{refused:?}"
    );
}
