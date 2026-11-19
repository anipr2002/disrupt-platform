//! Driving the listener over a real socket.

#![allow(dead_code, reason = "each test file uses a part")]
#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;

use disrupt_draw::Drawings;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// A listener on a free port of this computer's loopback, taking calls into `drawings`.
pub async fn listening() -> (Arc<Drawings>, u16) {
    let drawings = Arc::new(Drawings::default());
    let listeners = disrupt_draw::listen(0).await.expect("a free port");
    let port = disrupt_draw::port_of(&listeners).expect("a port");
    tokio::spawn(disrupt_draw::serve(Arc::clone(&drawings), listeners));
    (drawings, port)
}

/// What came back.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The Connect error's code and message.
    pub fn error(&self) -> (String, String) {
        let json: serde_json::Value = serde_json::from_slice(&self.body).expect("JSON");
        (
            json["code"].as_str().unwrap_or_default().to_owned(),
            json["message"].as_str().unwrap_or_default().to_owned(),
        )
    }
}

/// Sends `head` (the request line and headers, without the blank line) and `body`, as
/// they are, on a new connection, and reads the answer.
pub async fn send(port: u16, head: &str, body: &[u8]) -> Answer {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connects");
    stream
        .write_all(format!("{head}\r\n\r\n").as_bytes())
        .await
        .expect("writes the head");
    // The server may answer and close before reading a body it refuses.
    let _ = stream.write_all(body).await;
    read_answer(&mut stream).await
}

/// A Connect unary call to `method` with `message`, as Viam's client sends one.
pub async fn call(port: u16, method: &str, message: &[u8]) -> Answer {
    send(port, &unary_head(port, method, message.len(), &[]), message).await
}

pub fn unary_head(port: u16, method: &str, length: usize, extra: &[&str]) -> String {
    let mut head = format!(
        "POST /draw.v1.DrawService/{method} HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/proto\r\nConnect-Protocol-Version: 1\r\n\
         Content-Length: {length}\r\nConnection: close"
    );
    for line in extra {
        head.push_str("\r\n");
        head.push_str(line);
    }
    head
}

/// Reads one HTTP/1.1 answer with a length from `stream`.
pub async fn read_answer(stream: &mut TcpStream) -> Answer {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 8192];
    let end_of_head = loop {
        // An answer that never comes fails the test rather than hanging it.
        let read =
            tokio::time::timeout(std::time::Duration::from_secs(10), stream.read(&mut buffer))
                .await
                .expect("an answer within ten seconds")
                .expect("reads");
        assert!(read > 0, "the connection closed before an answer: {raw:?}");
        raw.extend_from_slice(&buffer[..read]);
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
    };
    let head = String::from_utf8_lossy(&raw[..end_of_head]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .expect("a status line");
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let length: usize = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .expect("a length");
    let mut body = raw[end_of_head + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut buffer).await.expect("reads");
        assert!(read > 0, "the connection closed mid-answer");
        body.extend_from_slice(&buffer[..read]);
    }
    body.truncate(length);
    Answer {
        status,
        headers,
        body,
    }
}
