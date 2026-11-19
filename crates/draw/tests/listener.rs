//! The listener, driven over a real socket with Connect requests as Viam's client
//! writes them.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::io::Write as _;
use std::sync::Arc;

use disrupt_draw::{DrawError, Drawings, Listening, MOST_REQUEST_BYTES};
use support::{call, listening, read_answer, send, unary_head};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

/// `AddEntityRequest { transform: Transform { reference_frame: "ball" } }`, written out.
const BALL: &[u8] = &[0x0a, 0x06, 0x0a, 0x04, b'b', b'a', b'l', b'l'];

#[tokio::test]
async fn add_entity_should_answer_with_the_id_it_drew() {
    let (drawings, port) = listening().await;

    let answer = call(port, "AddEntity", BALL).await;

    assert_eq!(
        (answer.status, answer.header("content-type")),
        (200, Some("application/proto"))
    );
    // AddEntityResponse { uuid: 16 bytes }: field 1, length 16.
    assert_eq!(&answer.body[..2], &[0x0a, 16]);
    let drawn = drawings.since(None).expect("drawn").entities;
    assert_eq!(drawn[0].uuid, hex(&answer.body[2..]));
}

#[tokio::test]
async fn remove_entity_should_say_not_found_as_connect_does_for_nothing_drawn() {
    let (_, port) = listening().await;
    // RemoveEntityRequest { uuid: 16 bytes of 7 }.
    let mut message = vec![0x0a, 16];
    message.extend([7u8; 16]);

    let answer = call(port, "RemoveEntity", &message).await;

    assert_eq!(answer.status, 404);
    assert_eq!(answer.header("content-type"), Some("application/json"));
    assert_eq!(
        answer.error(),
        (
            "not_found".to_owned(),
            "entity 07070707-0707-0707-0707-070707070707 not found".to_owned()
        )
    );
}

#[tokio::test]
async fn a_call_declared_larger_than_the_limit_should_be_refused_once_it_is_sent() {
    let (drawings, port) = listening().await;
    let head = unary_head(port, "AddEntity", MOST_REQUEST_BYTES + 1, &[]);

    // Sent whole, as Viam's client sends it: the refusal must arrive, not a reset.
    let answer = send(port, &head, &vec![0u8; MOST_REQUEST_BYTES + 1]).await;

    assert_eq!(answer.status, 429);
    assert_eq!(answer.error().0, "resource_exhausted");
    assert_eq!(drawings.count(), 0);
}

#[tokio::test]
async fn a_call_declared_larger_than_the_limit_should_be_refused_when_the_rest_never_comes() {
    let (drawings, port) = listening().await;
    let head = unary_head(port, "AddEntity", MOST_REQUEST_BYTES + 1, &[]);

    // Only the head is sent: the answer must not wait for ever for the body.
    let answer = send(port, &head, &[]).await;

    assert_eq!(answer.status, 429);
    assert_eq!(drawings.count(), 0);
}

#[tokio::test]
async fn a_call_that_turns_out_larger_than_the_limit_should_be_refused() {
    let (drawings, port) = listening().await;
    let head = format!(
        "POST /draw.v1.DrawService/AddEntity HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/proto\r\nTransfer-Encoding: chunked\r\nConnection: close"
    );
    let piece = vec![0u8; 1024 * 1024];
    let mut body = Vec::new();
    for _ in 0..(MOST_REQUEST_BYTES / piece.len() + 1) {
        body.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
        body.extend_from_slice(&piece);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"0\r\n\r\n");

    let answer = send(port, &head, &body).await;

    assert_eq!(answer.status, 429);
    assert_eq!(answer.error().0, "resource_exhausted");
    assert_eq!(drawings.count(), 0);
}

#[tokio::test]
async fn a_call_naming_another_host_should_be_refused() {
    let (drawings, port) = listening().await;
    let head = unary_head(port, "AddEntity", BALL.len(), &[]).replace(
        &format!("Host: localhost:{port}"),
        &format!("Host: rebound.example.com:{port}"),
    );

    let answer = send(port, &head, BALL).await;

    assert_eq!(
        (answer.status, answer.error().0.as_str(), drawings.count()),
        (403, "permission_denied", 0)
    );
}

#[tokio::test]
async fn a_call_from_a_web_page_should_be_refused() {
    let (drawings, port) = listening().await;
    let head = unary_head(
        port,
        "AddEntity",
        BALL.len(),
        &["Origin: https://example.com"],
    );

    let answer = send(port, &head, BALL).await;

    assert_eq!(
        (answer.status, answer.error().0.as_str(), drawings.count()),
        (403, "permission_denied", 0)
    );
}

#[tokio::test]
async fn a_gzipped_call_should_be_read() {
    let (drawings, port) = listening().await;
    let mut zipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    zipped.write_all(BALL).expect("writes");
    let zipped = zipped.finish().expect("finishes");
    let head = unary_head(port, "AddEntity", zipped.len(), &["Content-Encoding: gzip"]);

    let answer = send(port, &head, &zipped).await;

    assert_eq!((answer.status, drawings.count()), (200, 1));
}

#[tokio::test]
async fn a_call_in_json_should_be_refused_as_a_form_not_read() {
    let (_, port) = listening().await;
    let body = br#"{"transform":{"referenceFrame":"ball"}}"#;
    let head = unary_head(port, "AddEntity", body.len(), &[]).replace(
        "Content-Type: application/proto",
        "Content-Type: application/json",
    );

    let answer = send(port, &head, body).await;

    assert_eq!(answer.status, 415);
}

#[tokio::test]
async fn a_method_the_service_does_not_have_should_be_unimplemented() {
    let (_, port) = listening().await;

    let answer = call(port, "MoveArm", &[]).await;

    assert_eq!(
        (answer.status, answer.error().0.as_str()),
        (501, "unimplemented")
    );
}

#[tokio::test]
async fn a_stream_should_be_ended_at_once_with_unimplemented() {
    let (_, port) = listening().await;
    let head = format!(
        "POST /draw.v1.DrawService/StreamEntityChanges HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/connect+proto\r\nContent-Length: 5\r\nConnection: close"
    );

    let answer = send(port, &head, &[0, 0, 0, 0, 0]).await;

    assert_eq!(answer.status, 200);
    // An end-of-stream message: flag 2, a length, then the error as JSON.
    assert_eq!(answer.body[0], 2);
    let end: serde_json::Value = serde_json::from_slice(&answer.body[5..]).expect("JSON");
    assert_eq!(end["error"]["code"], "unimplemented");
}

#[tokio::test]
async fn calls_should_share_one_connection_as_viams_client_keeps_it() {
    let (drawings, port) = listening().await;
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connects");
    let head = unary_head(port, "AddEntity", BALL.len(), &[]).replace("Connection: close", "");

    for _ in 0..2 {
        stream
            .write_all(format!("{}\r\n", head.trim_end()).as_bytes())
            .await
            .expect("writes");
        stream.write_all(b"\r\n").await.expect("ends the head");
        stream.write_all(BALL).await.expect("writes the body");
        let answer = read_answer(&mut stream).await;
        assert_eq!(answer.status, 200);
    }

    // The same name and no id: Viam's service makes a new id each time.
    assert_eq!(drawings.count(), 2);
}

#[tokio::test]
async fn listen_should_take_calls_at_both_loopback_addresses_only() {
    let listeners = disrupt_draw::listen(0).await.expect("a free port");

    let mut addresses: Vec<String> = listeners
        .iter()
        .map(|l| l.local_addr().expect("an address").ip().to_string())
        .collect();
    addresses.sort();

    assert_eq!(addresses, ["127.0.0.1", "::1"]);
}

#[tokio::test]
async fn listen_should_say_the_port_is_taken_when_something_answers_there() {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = holder.local_addr().expect("an address").port();

    let refused = disrupt_draw::listen(port).await;

    assert!(
        matches!(refused, Err(DrawError::Taken { port: p }) if p == port),
        "{refused:?}"
    );
}

#[tokio::test]
async fn listen_should_say_the_port_is_taken_when_only_its_other_address_is_held() {
    let holder = std::net::TcpListener::bind("[::1]:0").expect("a free port");
    let port = holder.local_addr().expect("an address").port();

    let refused = disrupt_draw::listen(port).await;

    assert!(
        matches!(refused, Err(DrawError::Taken { .. })),
        "{refused:?}"
    );
}

#[tokio::test]
async fn run_should_say_why_programs_cannot_draw_when_the_port_is_taken() {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = holder.local_addr().expect("an address").port();
    let drawings = Arc::new(Drawings::default());

    disrupt_draw::run(Arc::clone(&drawings), port).await;

    assert_eq!(
        drawings.listening(),
        Listening::Failed {
            port,
            problem: format!(
                "port {port} is taken by another program, perhaps Viam's own visualizer"
            ),
        }
    );
}

#[tokio::test]
async fn serve_should_say_where_programs_can_draw() {
    let (drawings, port) = listening().await;

    // Serving starts on its own task; give it a moment.
    for _ in 0..50 {
        if drawings.listening() != Listening::Off {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    assert_eq!(drawings.listening(), Listening::On { port });
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
