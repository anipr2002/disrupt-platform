//! A machine made from the home screen, through the data link: made in a folder, run by
//! a real viam-server, and deleted once nothing runs from it.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Sends `request` and waits for the reply with the same id, skipping any other.
async fn exchange(socket: &mut Socket, id: u64, request: &str) -> serde_json::Value {
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("request sends");
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(30), socket.next())
            .await
            .expect("a reply arrives in time")
            .expect("the socket is open")
            .expect("a valid message");
        let Message::Text(text) = reply else {
            continue;
        };
        let reply: serde_json::Value = serde_json::from_str(text.as_str()).expect("JSON");
        if reply["id"] == id {
            return reply;
        }
    }
}

/// A data link that keeps the machines it makes in `folder`.
async fn link_keeping_machines_in(folder: &std::path::Path) -> Socket {
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(disrupt_machine::Connector::new(
        Arc::clone(&engine),
        Duration::from_secs(60),
    ));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector,
        agents: disrupt_datalink::Agents {
            desk: Arc::new(disrupt_agent::Desk::default()),
            command: None,
            problem: None,
        },
        recordings: Arc::new(disrupt_recorder::Recordings::off()),
        machines: Arc::new(disrupt_machine::MadeMachines::at(folder)),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    let (socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    socket
}

#[tokio::test(flavor = "multi_thread")]
async fn a_made_machine_should_run_and_be_deleted_only_once_let_go() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let mut socket = link_keeping_machines_in(folder.path()).await;

    let made = exchange(
        &mut socket,
        1,
        r#"{"type":"new_machine","id":1,"name":"bench","parts":"simulated"}"#,
    )
    .await;
    let config = made["machine"]["config"]
        .as_str()
        .expect("its file")
        .to_owned();
    let run = serde_json::json!({ "type": "run", "id": 2, "config": config }).to_string();
    exchange(&mut socket, 2, &run).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = exchange(&mut socket, 3, r#"{"type":"machine","id":3}"#).await;
        if status["state"] == "connected" {
            break;
        }
        assert!(Instant::now() < deadline, "never connected: {status}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let refused = exchange(
        &mut socket,
        4,
        r#"{"type":"delete_machine","id":4,"name":"bench"}"#,
    )
    .await;
    assert_eq!(
        refused["message"],
        "bench is open; disconnect from it before deleting it"
    );

    exchange(&mut socket, 5, r#"{"type":"disconnect","id":5}"#).await;
    let deleted = exchange(
        &mut socket,
        6,
        r#"{"type":"delete_machine","id":6,"name":"bench"}"#,
    )
    .await;
    assert_eq!(deleted["machines"], serde_json::json!([]));
    assert!(!std::path::Path::new(&config).exists());
}
