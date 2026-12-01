//! A recording's events through the data link: those it carries in MCAP metadata records,
//! the episodes marked on the machine it was made of, and those made here, kept beside
//! it in a folder of their own.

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
/// When the recording starts: past what a double holds in nanoseconds.
const T0: u64 = 1_763_400_000 * S;

/// A recording the app made of `bench:8080`, three seconds of `/a` from `T0`, carrying
/// one event.
fn recording(path: &Path) {
    recording_from(path, T0);
}

/// As [`recording`], from `t0`.
fn recording_from(path: &Path, t0: u64) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer = mcap::Writer::new(file).expect("writer");
    let channel = writer
        .add_channel(0, "/a", "json", &BTreeMap::new())
        .expect("channel");
    for second in 0..=3 {
        let time = t0 + second * S;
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
    for (name, pairs) in [
        ("disrupt", vec![("machine", "bench:8080".to_owned())]),
        (
            "lift",
            vec![
                ("start_ns", (t0 + S / 5).to_string()),
                ("end_ns", (t0 + 2 * S / 5).to_string()),
                ("arm", "left".to_owned()),
            ],
        ),
    ] {
        writer
            .write_metadata(&mcap::records::Metadata {
                name: name.to_owned(),
                metadata: pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
            })
            .expect("metadata");
    }
    writer.finish().expect("finished");
}

/// A data link keeping events in `events`, whose recordings folder holds an episode of
/// `bench:8080` within the recording and one of another machine.
async fn link(recordings: &Path, events: &Path) -> Socket {
    std::fs::create_dir_all(recordings).expect("a folder");
    std::fs::write(
        recordings.join("episodes.json"),
        json!({"next_id": 3, "episodes": [
            {"id": 1, "machine": "bench:8080", "name": "stall", "t0_ns": T0 + 2 * S,
             "t1_ns": T0 + 5 * S / 2, "note": "kd 0.05", "by": "operator"},
            {"id": 2, "machine": "other:8080", "name": "elsewhere", "t0_ns": T0 + S,
             "t1_ns": T0 + 2 * S},
        ]})
        .to_string(),
    )
    .expect("episodes written");
    let engine = Arc::new(Engine::new(100));
    let connector = Arc::new(Connector::new(Arc::clone(&engine), Duration::from_secs(1)));
    let desk = Arc::new(Desk::default());
    let kept = Recordings::start(
        recordings,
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
        Arc::new(disrupt_datalink::EventBook::at(events)),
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

/// Each event as `(id, start in ms from the recording's start, end, name)`.
fn listed(reply: &Value) -> Vec<(String, u64, u64, String)> {
    reply["events"]
        .as_array()
        .expect("events")
        .iter()
        .map(|event| {
            let ms = |key: &str| {
                (event[key]
                    .as_str()
                    .expect("a time")
                    .parse::<u64>()
                    .expect("a number")
                    - T0)
                    / 1_000_000
            };
            (
                event["id"].as_str().expect("an id").to_owned(),
                ms("start_ns"),
                ms("end_ns"),
                event["metadata"]["name"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_recordings_events_should_be_those_it_carries_its_machines_episodes_and_those_made_here()
{
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let events = folder.path().join("events");
    let mut socket = link(&folder.path().join("recordings"), &events).await;
    let opened = ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "files", "paths": [file]}),
    )
    .await;
    assert_eq!(opened["type"], "source", "{opened}");

    let first = ask(&mut socket, json!({"type": "source_events", "id": 2})).await;
    assert_eq!(first["kept"], true, "{first}");
    assert_eq!(
        listed(&first),
        [
            ("recording:1".to_owned(), 200, 400, "lift".to_owned()),
            ("episode:1".to_owned(), 2_000, 2_500, "stall".to_owned()),
        ]
    );
    assert_eq!(first["events"][0]["from"], "recording");
    assert_eq!(first["events"][0]["metadata"]["arm"], "left");
    assert_eq!(first["events"][1]["from"], "episode");
    assert_eq!(first["events"][1]["metadata"]["note"], "kd 0.05");

    // Made here, at a moment, it is kept beside the recording and listed in its place.
    let made = ask(
        &mut socket,
        json!({"type": "source_event_save", "id": 3, "start_ns": (T0 + S).to_string(),
               "end_ns": (T0 + S).to_string(), "metadata": {"name": "bump"}}),
    )
    .await;
    assert_eq!(made["type"], "source_event", "{made}");
    assert_eq!(made["event"]["id"], "kept:1");
    assert_eq!(made["event"]["from"], "kept");
    let renamed = ask(
        &mut socket,
        json!({"type": "source_event_save", "id": 4, "event": "kept:1",
               "start_ns": (T0 + S).to_string(), "end_ns": (T0 + 3 * S / 2).to_string(),
               "metadata": {"name": "bump", "kind": "contact"}}),
    )
    .await;
    assert_eq!(renamed["event"]["end_ns"], (T0 + 3 * S / 2).to_string());
    let after = ask(&mut socket, json!({"type": "source_events", "id": 5})).await;
    assert_eq!(
        listed(&after)
            .iter()
            .map(|(id, ..)| id.as_str())
            .collect::<Vec<_>>(),
        ["recording:1", "kept:1", "episode:1"]
    );
    let files: Vec<_> = std::fs::read_dir(&events)
        .expect("the events folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert!(
        files[0].len() == 21 && files[0].ends_with(".json"),
        "{files:?}"
    );
    let kept: Value =
        serde_json::from_slice(&std::fs::read(events.join(&files[0])).expect("the events file"))
            .expect("JSON");
    assert_eq!(kept["recording"]["files"], json!(["run.mcap"]));

    // What the file carries cannot be changed; what was made here can be deleted.
    let refused = ask(
        &mut socket,
        json!({"type": "source_event_delete", "id": 6, "event": "recording:1"}),
    )
    .await;
    assert_eq!(refused["type"], "error", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|m| m.contains("not written to")),
        "{refused}"
    );
    let deleted = ask(
        &mut socket,
        json!({"type": "source_event_delete", "id": 7, "event": "kept:1"}),
    )
    .await;
    assert_eq!(deleted["type"], "source_event_deleted", "{deleted}");
    let last = ask(&mut socket, json!({"type": "source_events", "id": 8})).await;
    assert_eq!(listed(&last).len(), 2);
}

#[tokio::test]
async fn events_with_no_source_open_should_be_refused_saying_why() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut socket = link(
        &folder.path().join("recordings"),
        &folder.path().join("events"),
    )
    .await;

    let refused = ask(&mut socket, json!({"type": "source_events", "id": 1})).await;

    assert_eq!(refused["type"], "error", "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .is_some_and(|m| m.contains("no source is open")),
        "{refused}"
    );
}

#[tokio::test]
async fn a_recording_compared_should_bring_its_events_in_its_slot_on_the_firsts_clock() {
    let folder = tempfile::tempdir().expect("a folder");
    let first = folder.path().join("run.mcap");
    let second = folder.path().join("later.mcap");
    recording(&first);
    recording_from(&second, T0 + 100 * S);
    let mut socket = link(
        &folder.path().join("recordings"),
        &folder.path().join("events"),
    )
    .await;

    let opened = ask(
        &mut socket,
        json!({"type": "source_open", "id": 1, "kind": "files", "paths": [first],
               "compare": [{"paths": [second], "offset_ns": "500000000"}]}),
    )
    .await;

    assert_eq!(opened["paths"], json!([first]), "{opened}");
    let compared = &opened["compared"][0];
    assert_eq!(compared["slot"], "B", "{opened}");
    assert_eq!(compared["prefix"], "//B");
    assert_eq!(compared["offset_ns"], "500000000");
    assert_eq!(
        compared["shift_ns"],
        (-(100 * S as i64) + 500_000_000).to_string()
    );
    let events = ask(&mut socket, json!({"type": "source_events", "id": 2})).await;
    assert_eq!(
        listed(&events),
        [
            ("recording:1".to_owned(), 200, 400, "lift".to_owned()),
            ("B/recording:1".to_owned(), 700, 900, "lift".to_owned()),
            ("episode:1".to_owned(), 2_000, 2_500, "stall".to_owned()),
        ]
    );
    assert_eq!(events["events"][1]["slot"], "B");
    assert_eq!(events["events"][0]["slot"], Value::Null);
    // The second's cannot be changed while compared.
    let refused = ask(
        &mut socket,
        json!({"type": "source_event_delete", "id": 3, "event": "B/recording:1"}),
    )
    .await;
    assert_eq!(refused["type"], "error", "{refused}");
}
