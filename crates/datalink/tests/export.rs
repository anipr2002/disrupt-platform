//! A range of a recording exported to a new MCAP file through the data link: started,
//! followed until it is written, and refused, saying why.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use disrupt_agent::Desk;
use disrupt_engine::Engine;
use disrupt_machine::Connector;
use disrupt_recorder::{Machine, Recordings};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const S: u64 = 1_000_000_000;
const T0: u64 = 1_763_400_000 * S;

/// Ten seconds of `/a`, one message a second, and an event from 4 s to 5 s.
fn recording(path: &Path) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer = mcap::Writer::new(file).expect("writer");
    let channel = writer
        .add_channel(0, "/a", "json", &BTreeMap::new())
        .expect("channel");
    for second in 0..10 {
        let time = T0 + second * S;
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: time,
                    publish_time: time,
                },
                b"{}",
            )
            .expect("written");
    }
    writer
        .write_metadata(&mcap::records::Metadata {
            name: "lift".into(),
            metadata: BTreeMap::from([
                ("start_ns".into(), (T0 + 4 * S).to_string()),
                ("end_ns".into(), (T0 + 5 * S).to_string()),
            ]),
        })
        .expect("metadata");
    writer.finish().expect("finished");
}

async fn link(folder: &Path) -> Socket {
    let engine = Arc::new(Engine::new(100));
    let connector = Arc::new(Connector::new(Arc::clone(&engine), Duration::from_secs(1)));
    let desk = Arc::new(Desk::default());
    let kept = Recordings::start(
        &folder.join("recordings"),
        1 << 30,
        Arc::clone(&engine),
        Arc::clone(&desk),
        Arc::clone(&connector) as Arc<dyn Machine>,
    )
    .expect("recording starts");
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("an ephemeral port is available");
    let port = listener.local_addr().expect("an address").port();
    let link = Arc::new(disrupt_datalink::Link {
        engine,
        connector,
        agents: disrupt_datalink::Agents {
            desk,
            command: None,
            problem: None,
        },
        recordings: Arc::new(kept),
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve_keeping(
        link,
        listener,
        "t".into(),
        Arc::new(disrupt_datalink::BridgeChecks::off()),
        Arc::new(disrupt_datalink::EventBook::at(&folder.join("events"))),
    ));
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
    tokio::time::timeout(Duration::from_secs(10), async {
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

/// Asks how the export stands until it is no longer being written.
async fn finished(socket: &mut Socket) -> Value {
    for id in 100..1100 {
        let reply = ask(socket, json!({"type": "source_export_state", "id": id})).await;
        if reply["export"]["state"] != "writing" {
            return reply["export"].clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the export never finished");
}

#[tokio::test]
async fn a_range_exported_should_be_written_and_said_to_be_done_with_what_it_holds() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let to = folder.path().join("copy.mcap");
    let mut socket = link(folder.path()).await;
    ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "files", "paths": [file]}),
    )
    .await;

    let started = ask(
        &mut socket,
        json!({"type": "source_export", "id": 2, "path": to,
               "range_ns": [(T0 + 3 * S).to_string(), (T0 + 6 * S).to_string()]}),
    )
    .await;
    let done = finished(&mut socket).await;

    assert_eq!(started["type"], "source_export");
    assert_eq!(
        (
            &done["state"],
            &done["path"],
            &done["messages"],
            &done["topics"],
            &done["events"],
            done["file_bytes"].as_u64() == std::fs::metadata(&to).ok().map(|m| m.len()),
        ),
        (
            &json!("done"),
            &json!(to.display().to_string()),
            &json!(4),
            &json!(1),
            &json!(1),
            true
        )
    );
}

#[tokio::test]
async fn an_export_over_a_file_should_fail_saying_why_unless_replacing_it_was_asked() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let to = folder.path().join("copy.mcap");
    std::fs::write(&to, b"mine").expect("a file");
    let mut socket = link(folder.path()).await;
    ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "files", "paths": [file]}),
    )
    .await;
    let range = json!([T0.to_string(), (T0 + S).to_string()]);

    ask(
        &mut socket,
        json!({"type": "source_export", "id": 2, "path": to, "range_ns": range}),
    )
    .await;
    let refused = finished(&mut socket).await;
    ask(
        &mut socket,
        json!({"type": "source_export", "id": 3, "path": to, "range_ns": range, "replace": true,
               "topics": ["/a"]}),
    )
    .await;
    let replaced = finished(&mut socket).await;

    assert_eq!(
        (
            &refused["state"],
            refused["problem"]
                .as_str()
                .map(|p| p.ends_with("already exists: choose another name, or replace it"))
        ),
        (&json!("failed"), Some(true))
    );
    assert_eq!(
        (&replaced["state"], &replaced["messages"]),
        (&json!("done"), &json!(2))
    );
}

#[tokio::test]
async fn an_export_should_be_refused_with_no_recording_open_or_a_range_unreadable() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let mut socket = link(folder.path()).await;
    let to = folder.path().join("copy.mcap");

    let none_open = ask(
        &mut socket,
        json!({"type": "source_export", "id": 1, "path": to, "range_ns": ["1", "2"]}),
    )
    .await;
    ask(
        &mut socket,
        json!({"type": "source_open", "id": 2, "kind": "files", "paths": [file]}),
    )
    .await;
    let unreadable = ask(
        &mut socket,
        json!({"type": "source_export", "id": 3, "path": to, "range_ns": [1, 2]}),
    )
    .await;
    let idle = ask(
        &mut socket,
        json!({"type": "source_export_cancel", "id": 4}),
    )
    .await;

    assert_eq!(
        (
            &none_open["message"],
            &unreadable["message"],
            &idle["export"]
        ),
        (
            &json!("no source is open"),
            &json!("range_ns must be null or two whole numbers in strings"),
            &json!({"state": "idle"})
        )
    );
}
