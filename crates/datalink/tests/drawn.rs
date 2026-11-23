//! What programs draw reaching a renderer: a draw call over Connect to the listener,
//! then the Scene's requests over the data link's WebSocket.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;

use disrupt_draw::Drawings;
use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A data link and a draw listener sharing what is drawn: the socket, and the port
/// programs draw on.
async fn start() -> (Socket, u16) {
    let engine = Arc::new(Engine::new(100));
    let drawings = Arc::new(Drawings::default());
    let listeners = disrupt_draw::listen(0).await.expect("a free port");
    let draw_port = disrupt_draw::port_of(&listeners).expect("a port");
    tokio::spawn(disrupt_draw::serve(Arc::clone(&drawings), listeners));

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine: Arc::clone(&engine),
        connector: Arc::new(disrupt_machine::Connector::new(
            engine,
            std::time::Duration::from_secs(1),
        )),
        agents: disrupt_datalink::Agents {
            desk: Arc::new(disrupt_agent::Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::new(disrupt_recorder::Recordings::off()),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings,
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "t".into()));
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=t"))
        .await
        .expect("connects");
    (socket, draw_port)
}

/// `AddEntityRequest` for a drawing called `dots` of the points given in millimetres,
/// written out field by field.
fn dots(points: &[[f32; 3]]) -> Vec<u8> {
    let positions: Vec<u8> = points
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    // Points { positions = 1 }
    let mut shape_points = vec![0x0a];
    shape_points.extend(varint(positions.len()));
    shape_points.extend(positions);
    // Shape { points = 5 }
    let mut shape = vec![0x2a];
    shape.extend(varint(shape_points.len()));
    shape.extend(shape_points);
    // Drawing { reference_frame = 1, physical_object = 3 }
    let mut drawing = vec![0x0a, 4, b'd', b'o', b't', b's', 0x1a];
    drawing.extend(varint(shape.len()));
    drawing.extend(shape);
    // AddEntityRequest { drawing = 2 }
    let mut request = vec![0x12];
    request.extend(varint(drawing.len()));
    request.extend(drawing);
    request
}

fn varint(mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// Sends a draw call as Viam's client does, and gives back the HTTP status.
async fn draw_call(port: u16, method: &str, message: &[u8]) -> u16 {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("connects");
    let head = format!(
        "POST /draw.v1.DrawService/{method} HTTP/1.1\r\nHost: localhost:{port}\r\n\
         Content-Type: application/proto\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        message.len()
    );
    stream.write_all(head.as_bytes()).await.expect("writes");
    stream.write_all(message).await.expect("writes");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.expect("reads");
    String::from_utf8_lossy(&answer)
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("a status")
}

async fn ask(socket: &mut Socket, request: &str) -> Message {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("sends");
    socket.next().await.expect("an answer").expect("a message")
}

async fn ask_json(socket: &mut Socket, request: &str) -> Value {
    let Message::Text(text) = ask(socket, request).await else {
        panic!("expected text");
    };
    serde_json::from_str(&text).expect("JSON")
}

#[tokio::test]
async fn drawings_should_list_what_a_program_drew_and_where_it_can_draw() {
    let (mut socket, port) = start().await;
    assert_eq!(
        draw_call(port, "AddEntity", &dots(&[[1000.0, 0.0, 0.0]])).await,
        200
    );

    let reply = ask_json(&mut socket, r#"{"type":"drawings","id":1}"#).await;

    assert_eq!(
        reply["listening"],
        serde_json::json!({"state": "on", "port": port})
    );
    assert_eq!(reply["count"], 1);
    let dots = &reply["entities"][0];
    assert_eq!(
        (
            &dots["name"],
            &dots["parent"],
            &dots["shape"]["kind"],
            &dots["shape"]["count"]
        ),
        (
            &Value::from("dots"),
            &Value::from("world"),
            &Value::from("points"),
            &Value::from(1)
        )
    );
}

#[tokio::test]
async fn drawings_should_send_nothing_when_nothing_changed_since_the_revision_asked() {
    let (mut socket, port) = start().await;
    draw_call(port, "AddEntity", &dots(&[[0.0; 3]])).await;
    let first = ask_json(&mut socket, r#"{"type":"drawings","id":1}"#).await;

    let again = ask_json(
        &mut socket,
        &format!(
            r#"{{"type":"drawings","id":2,"since":{}}}"#,
            first["revision"]
        ),
    )
    .await;

    assert_eq!(
        (again["entities"].clone(), again["count"].clone()),
        (Value::Null, Value::from(1))
    );
}

#[tokio::test]
async fn drawn_points_should_come_as_a_cloud_in_metres() {
    let (mut socket, port) = start().await;
    draw_call(
        port,
        "AddEntity",
        &dots(&[[1000.0, 0.0, 0.0], [0.0, 2000.0, 0.0], [0.0, 0.0, -500.0]]),
    )
    .await;
    let listed = ask_json(&mut socket, r#"{"type":"drawings","id":1}"#).await;
    let uuid = listed["entities"][0]["uuid"]
        .as_str()
        .expect("an id")
        .to_owned();

    let reply = ask(
        &mut socket,
        &format!(r#"{{"type":"drawn_points","id":7,"uuid":"{uuid}","points":1000}}"#),
    )
    .await;

    let Message::Binary(bytes) = reply else {
        panic!("expected a cloud, got {reply:?}");
    };
    assert_eq!(&bytes[..4], b"DCL1");
    assert_eq!(
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        7
    );
    let count = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    let mut positions: Vec<[f32; 3]> = bytes[32..32 + 12 * count]
        .as_chunks::<12>()
        .0
        .iter()
        .map(|p| {
            let f = |i: usize| f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
            [f(0), f(4), f(8)]
        })
        .collect();
    positions.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    assert_eq!(
        positions,
        vec![[0.0, 0.0, -0.5], [0.0, 2.0, 0.0], [1.0, 0.0, 0.0]]
    );
}

#[tokio::test]
async fn drawn_points_should_say_so_when_nothing_has_that_id() {
    let (mut socket, _) = start().await;

    let reply = ask_json(
        &mut socket,
        r#"{"type":"drawn_points","id":3,"uuid":"00","points":10}"#,
    )
    .await;

    assert_eq!(
        (reply["type"].as_str(), reply["id"].as_u64()),
        (Some("error"), Some(3))
    );
}

#[tokio::test]
async fn clear_drawings_should_take_everything_away() {
    let (mut socket, port) = start().await;
    draw_call(port, "AddEntity", &dots(&[[0.0; 3]])).await;

    let cleared = ask_json(&mut socket, r#"{"type":"clear_drawings","id":4}"#).await;
    let listed = ask_json(&mut socket, r#"{"type":"drawings","id":5}"#).await;

    assert_eq!(
        (cleared["removed"].as_u64(), listed["count"].as_u64()),
        (Some(1), Some(0))
    );
}
