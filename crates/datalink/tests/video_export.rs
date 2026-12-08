//! A range of a recording exported to a video through the data link: playback stepped
//! to each frame's moment, frames sent as binary messages and encoded, the file read
//! back by ffprobe; and refusals, saying why.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::process::Command;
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
const WIDTH: u32 = 32;
const HEIGHT: u32 = 16;

/// Ten seconds of `/a`, one message a second.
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
    writer.finish().expect("finished");
}

async fn link(folder: &Path, codecs: disrupt_datalink::Codecs) -> Socket {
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
    tokio::spawn(disrupt_datalink::serve_exporting(
        link,
        listener,
        "t".into(),
        Arc::new(disrupt_datalink::BridgeChecks::off()),
        Arc::new(disrupt_datalink::EventBook::off()),
        Arc::new(codecs),
    ));
    let (socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=t"))
        .await
        .expect("connects");
    socket
}

/// The next reply with `id`, skipping any other.
async fn reply(socket: &mut Socket, id: &Value) -> Value {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let Some(Ok(message)) = socket.next().await else {
                panic!("the link closed");
            };
            let Message::Text(text) = message else {
                continue;
            };
            let reply: Value = serde_json::from_str(&text).expect("JSON");
            if &reply["id"] == id {
                return reply;
            }
        }
    })
    .await
    .expect("a reply in time")
}

/// Sends `request` and gives the reply with its id, skipping any other.
async fn ask(socket: &mut Socket, request: Value) -> Value {
    socket
        .send(Message::Text(request.to_string().into()))
        .await
        .expect("sends");
    reply(socket, &request["id"]).await
}

/// A frame as the window sends it: `DVF1`, the id, the frame's number, its pixels.
fn frame(id: u32, index: u32, rgba: [u8; 4]) -> Message {
    let mut bytes = b"DVF1".to_vec();
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&index.to_le_bytes());
    for _ in 0..WIDTH * HEIGHT {
        bytes.extend_from_slice(&rgba);
    }
    Message::Binary(bytes.into())
}

async fn opened(socket: &mut Socket, file: &Path) {
    let reply = ask(
        socket,
        json!({"type": "source_open", "id": 1, "kind": "files", "paths": [file]}),
    )
    .await;
    assert_ne!(reply["type"], "error", "{reply}");
}

fn gif_request(id: u32, to: &Path, frames: u64) -> Value {
    json!({"type": "video_export", "id": id, "path": to, "format": "gif",
           "width": WIDTH, "height": HEIGHT, "fps": 10, "frames": frames})
}

/// Asks how the export stands until it is writing.
async fn writing(socket: &mut Socket) -> Value {
    for id in 1000..2000 {
        let reply = ask(socket, json!({"type": "video_export_state", "id": id})).await;
        if reply["export"]["state"] != "preparing" {
            return reply["export"].clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the export never began writing");
}

/// What ffprobe reads of `path`: its frames, width and height.
fn probed(path: &Path) -> (u64, u64, u64) {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
        .args(["-show_entries", "stream=width,height,nb_read_frames"])
        .args(["-of", "json"])
        .arg(path)
        .output()
        .expect("ffprobe runs");
    let read: Value = serde_json::from_slice(&out.stdout).expect("ffprobe's JSON");
    let stream = &read["streams"][0];
    let number = |field: &str| {
        stream[field]
            .as_u64()
            .or_else(|| stream[field].as_str().and_then(|s| s.parse().ok()))
            .expect("a number")
    };
    (number("nb_read_frames"), number("width"), number("height"))
}

#[tokio::test]
async fn a_gif_exported_should_hold_every_frame_sent_after_each_step() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let to = folder.path().join("run.gif");
    let mut socket = link(folder.path(), disrupt_datalink::Codecs::off()).await;
    opened(&mut socket, &file).await;

    let started = ask(&mut socket, gif_request(2, &to, 3)).await;
    assert_eq!(writing(&mut socket).await["state"], "writing");
    let mut stepped_to = Vec::new();
    let mut taken = Vec::new();
    for n in 0..3u32 {
        let at = T0 + 2 * S + u64::from(n) * S / 10;
        let stepped = ask(
            &mut socket,
            json!({"type": "video_export_step", "id": 10 + n, "at_ns": at.to_string()}),
        )
        .await;
        stepped_to.push((
            stepped["type"].clone(),
            stepped["playback"]["at_ns"].clone(),
            stepped["playback"]["playing"].clone(),
        ));
        socket
            .send(frame(20 + n, n, [200, 40, 40, 255]))
            .await
            .expect("sends");
        taken.push(reply(&mut socket, &json!(20 + n)).await["export"]["frames"].clone());
    }
    socket
        .send(Message::Text(
            json!({"type": "video_export_finish", "id": 30})
                .to_string()
                .into(),
        ))
        .await
        .expect("sends");
    let done = reply(&mut socket, &json!(30)).await["export"].clone();

    assert_eq!(started["export"]["state"], "preparing");
    assert_eq!(
        stepped_to,
        (0..3)
            .map(|n| (
                json!("video_export_stepped"),
                json!((T0 + 2 * S + n * S / 10).to_string()),
                json!(false)
            ))
            .collect::<Vec<_>>()
    );
    assert_eq!(taken, vec![json!(1), json!(2), json!(3)]);
    assert_eq!(
        (
            &done["state"],
            &done["frames"],
            done["file_bytes"].as_u64() == std::fs::metadata(&to).ok().map(|m| m.len()),
        ),
        (&json!("done"), &json!(3), true)
    );
    assert_eq!(probed(&to), (3, u64::from(WIDTH), u64::from(HEIGHT)));
}

#[tokio::test]
async fn an_mp4_should_fail_saying_why_when_there_is_nowhere_to_keep_ciscos_library() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let to = folder.path().join("run.mp4");
    let mut socket = link(folder.path(), disrupt_datalink::Codecs::off()).await;
    opened(&mut socket, &file).await;

    ask(
        &mut socket,
        json!({"type": "video_export", "id": 2, "path": to, "format": "mp4",
               "width": WIDTH, "height": HEIGHT, "fps": 30, "frames": 3}),
    )
    .await;
    let state = writing(&mut socket).await;

    assert_eq!(state["state"], "failed");
    assert!(
        state["problem"]
            .as_str()
            .is_some_and(|p| p.contains("Cisco's H.264 library")),
        "{state}"
    );
    assert!(!to.exists());
}

#[tokio::test]
async fn an_export_should_be_refused_saying_why_when_its_settings_cannot_be_written() {
    let folder = tempfile::tempdir().expect("a folder");
    let to = folder.path().join("run.mp4");
    let mut socket = link(folder.path(), disrupt_datalink::Codecs::off()).await;

    let odd = ask(
        &mut socket,
        json!({"type": "video_export", "id": 2, "path": to, "format": "mp4",
               "width": 33, "height": 16, "fps": 30, "frames": 3}),
    )
    .await;
    std::fs::write(&to, b"mine").expect("a file");
    let there = ask(
        &mut socket,
        json!({"type": "video_export", "id": 3, "path": to, "format": "gif",
               "width": 32, "height": 16, "fps": 10, "frames": 3}),
    )
    .await;

    assert_eq!(odd["type"], "error");
    assert!(
        odd["message"].as_str().is_some_and(|m| m.contains("even")),
        "{odd}"
    );
    assert_eq!(there["type"], "error");
    assert!(
        there["message"]
            .as_str()
            .is_some_and(|m| m.contains("already")),
        "{there}"
    );
    assert_eq!(std::fs::read(&to).expect("kept"), b"mine");
}

#[tokio::test]
async fn an_export_should_leave_nothing_when_its_window_goes_before_it_is_finished() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("run.mcap");
    recording(&file);
    let to = folder.path().join("run.gif");
    let mut socket = link(folder.path(), disrupt_datalink::Codecs::off()).await;
    opened(&mut socket, &file).await;
    ask(&mut socket, gif_request(2, &to, 3)).await;
    writing(&mut socket).await;
    socket
        .send(frame(20, 0, [0, 0, 0, 255]))
        .await
        .expect("sends");
    reply(&mut socket, &json!(20)).await;

    socket.close(None).await.expect("closes");
    drop(socket);
    let mut left = Vec::new();
    for _ in 0..200 {
        left = std::fs::read_dir(folder.path())
            .expect("listed")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains("run.gif"))
            .collect();
        if left.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    assert_eq!(left, Vec::<String>::new());
}

#[tokio::test]
async fn a_frame_should_be_refused_when_no_video_is_being_exported() {
    let folder = tempfile::tempdir().expect("a folder");
    let mut socket = link(folder.path(), disrupt_datalink::Codecs::off()).await;

    socket
        .send(frame(7, 0, [0, 0, 0, 255]))
        .await
        .expect("sends");
    let refused = reply(&mut socket, &json!(7)).await;

    assert_eq!(
        (&refused["type"], &refused["message"]),
        (&json!("error"), &json!("no video is being exported"))
    );
}
