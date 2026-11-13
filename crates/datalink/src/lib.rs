//! The data link: serves engine queries to a renderer over a local WebSocket.
//!
//! Sample data deliberately does not travel over Tauri's IPC. Measurements showed that
//! bursts of Tauri channel messages freeze the UI thread while a loopback WebSocket
//! does not (see `docs/learnings.md`). Using a WebSocket also means the same UI code
//! runs inside the desktop app and in a plain browser during development and testing.
//!
//! # Protocol
//!
//! The client connects to `ws://127.0.0.1:<port>/?token=<token>`. A wrong or missing
//! token is refused with HTTP 401 before the WebSocket is established.
//!
//! The client drives everything by sending JSON text messages; the server never sends
//! unprompted. A renderer therefore asks for exactly one frame per screen refresh and
//! can never fall behind a queue.
//!
//! | Client sends | Server replies |
//! |---|---|
//! | `{"type":"catalog"}` | text: `{"type":"catalog","signals":[{"id","name","unit"}],"latest_ns":"…"}` |
//! | `{"type":"frame","id":1,"signals":[0,1],"span_ns":10000000000,"buckets":1200}` | binary frame, layout in [`disrupt_engine::wire`] |
//! | anything invalid | text: `{"type":"error","id":1,"message":"…"}` |
//!
//! A `frame` request shows the most recent `span_ns` by default. Adding
//! `"t1_ns":"1763000000000000000"` ends the window at that time instead.
//!
//! Absolute timestamps cross the JSON boundary as decimal **strings**, because
//! nanoseconds since 1970 do not fit in a JavaScript number without losing precision.

mod protocol;

use std::net::SocketAddr;
use std::sync::Arc;

use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

use protocol::Reply;

/// Accepts renderer connections on `listener` forever.
///
/// Returns only if the listener itself fails. A failure on one connection is logged
/// and ends that connection alone.
pub async fn serve(
    engine: Arc<Engine>,
    listener: TcpListener,
    token: Arc<str>,
) -> std::io::Result<()> {
    loop {
        let (stream, peer) = listener.accept().await?;
        let engine = Arc::clone(&engine);
        let token = Arc::clone(&token);
        tokio::spawn(async move {
            if let Err(error) = handle_connection(engine, stream, &token).await {
                tracing::debug!(%peer, %error, "connection ended");
            }
        });
    }
}

/// Returns true when the request's query string carries `token=<expected>`.
fn has_valid_token(request: &Request, expected: &str) -> bool {
    request.uri().query().is_some_and(|query| {
        query
            .split('&')
            .filter_map(|pair| pair.strip_prefix("token="))
            .any(|given| given == expected)
    })
}

async fn handle_connection(
    engine: Arc<Engine>,
    stream: TcpStream,
    token: &str,
) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    // Frames are latency-sensitive and already batched; do not let the kernel hold them.
    let _ = stream.set_nodelay(true);
    let peer: Option<SocketAddr> = stream.peer_addr().ok();

    #[expect(
        clippy::result_large_err,
        reason = "the error type is fixed by tungstenite's handshake callback signature"
    )]
    let authorise = |request: &Request, response: Response| {
        if has_valid_token(request, token) {
            Ok(response)
        } else {
            tracing::warn!(?peer, "rejected connection with a missing or wrong token");
            let mut refusal = ErrorResponse::new(Some("invalid token".to_owned()));
            *refusal.status_mut() = StatusCode::UNAUTHORIZED;
            Err(refusal)
        }
    };
    let mut socket = tokio_tungstenite::accept_hdr_async(stream, authorise).await?;
    tracing::debug!(?peer, "renderer connected");

    while let Some(message) = socket.next().await {
        let Message::Text(text) = message? else {
            // Pings are answered by the library; binary input is not part of the protocol.
            continue;
        };
        let reply = protocol::handle(&engine, text.as_str()).await;
        let outgoing = match reply {
            Reply::Text(json) => Message::Text(json.into()),
            Reply::Binary(bytes) => Message::Binary(bytes.into()),
        };
        tracing::trace!(bytes = outgoing.len(), "reply sent");
        socket.send(outgoing).await?;
    }
    Ok(())
}
