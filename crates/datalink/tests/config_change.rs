//! Changing parts of a machine's configuration through the data link: a frame moved
//! and an obstacle added, as the Scene's build mode saves them, against a real
//! viam-server run from a file.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Sends `request` and waits for the reply with the same id, skipping any other.
async fn exchange(socket: &mut Socket, request: &Value) -> Value {
    let id = request["id"].clone();
    socket
        .send(Message::Text(request.to_string().into()))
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
        let reply: Value = serde_json::from_str(text.as_str()).expect("JSON");
        if reply["id"] == id {
            return reply;
        }
    }
}

/// A data link keeping versions of the configurations it runs in `versions`.
async fn link(versions: &std::path::Path) -> Socket {
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(
        disrupt_machine::Connector::new(Arc::clone(&engine), Duration::from_secs(60))
            .with_versions(disrupt_machine::ConfigVersions::at(versions)),
    );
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
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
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

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("an address").port()
}

/// A configuration with a table on a frame in the world, written to `folder`.
fn table_config(folder: &std::path::Path) -> (std::path::PathBuf, String) {
    let text = serde_json::to_string_pretty(&json!({
        "network": { "bind_address": format!("localhost:{}", free_port()) },
        "components": [{
            "name": "table",
            "api": "rdk:component:generic",
            "model": "rdk:builtin:fake",
            "frame": {
                "parent": "world",
                "translation": { "x": 400, "y": 0, "z": -20 },
                "orientation": { "type": "euler_angles", "value": { "roll": 0, "pitch": 0, "yaw": 0.3 } },
                "geometry": { "type": "box", "x": 800, "y": 600, "z": 40 }
            }
        }]
    }))
    .expect("writes");
    let path = folder.join("machine.json");
    std::fs::write(&path, &text).expect("writes");
    (path, text)
}

async fn run(socket: &mut Socket, path: &std::path::Path) {
    exchange(
        socket,
        &json!({ "type": "run", "id": 1, "config": path.display().to_string() }),
    )
    .await;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = exchange(socket, &json!({ "type": "machine", "id": 2 })).await;
        if status["state"] == "connected" {
            return;
        }
        assert!(Instant::now() < deadline, "never connected: {status}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn moved_table() -> Value {
    json!({
        "kind": "frame",
        "component": "table",
        "frame": {
            "parent": "world",
            "translation": { "x": 450, "y": 0, "z": -20 },
            "orientation": { "type": "euler_angles", "value": { "roll": 0, "pitch": 0, "yaw": 0.3 } },
            "geometry": { "type": "box", "x": 800, "y": 600, "z": 40 }
        }
    })
}

fn a_crate() -> Value {
    json!({
        "kind": "add",
        "component": {
            "name": "crate1",
            "api": "rdk:component:generic",
            "model": "rdk:builtin:obstacle",
            "attributes": { "geometries": [{ "type": "box", "x": 100, "y": 100, "z": 100 }] },
            "frame": { "parent": "table", "translation": { "x": 0, "y": 0, "z": 70 } }
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn change_config_should_save_a_moved_frame_and_an_added_obstacle_as_one_version() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let versions = tempfile::tempdir().expect("temporary folder");
    let (path, text) = table_config(folder.path());
    let mut socket = link(versions.path()).await;
    run(&mut socket, &path).await;

    let changed = exchange(
        &mut socket,
        &json!({
            "type": "change_config", "id": 3,
            "changes": [moved_table(), a_crate()],
            "base": text,
            "save": true,
        }),
    )
    .await;

    assert_eq!(changed["type"], "config_changed", "{changed}");
    assert_eq!(changed["before"], json!(text));
    assert_eq!(changed["saved"], json!(true));
    let written = std::fs::read_to_string(&path).expect("reads");
    assert_eq!(changed["after"], json!(written));
    let config: Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(
        config["components"][0]["frame"]["translation"]["x"],
        json!(450)
    );
    assert_eq!(
        config["components"][0]["frame"]["orientation"]["type"],
        json!("euler_angles")
    );
    assert_eq!(
        config["components"][1]["model"],
        json!("rdk:builtin:obstacle")
    );
    let listed = exchange(&mut socket, &json!({ "type": "config_versions", "id": 4 })).await;
    let sources: Vec<&Value> = listed["versions"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|v| &v["source"])
        .collect();
    assert_eq!(sources, [&json!("here"), &json!("file")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn change_config_should_say_what_it_would_save_without_saving() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let versions = tempfile::tempdir().expect("temporary folder");
    let (path, text) = table_config(folder.path());
    let mut socket = link(versions.path()).await;
    run(&mut socket, &path).await;

    let changed = exchange(
        &mut socket,
        &json!({ "type": "change_config", "id": 3, "changes": [a_crate()] }),
    )
    .await;

    assert_eq!(changed["saved"], json!(false));
    assert!(
        changed["after"]
            .as_str()
            .is_some_and(|a| a.contains("crate1"))
    );
    assert_eq!(std::fs::read_to_string(&path).expect("reads"), text);
}

#[tokio::test(flavor = "multi_thread")]
async fn change_config_should_refuse_to_write_over_a_change_made_elsewhere() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let versions = tempfile::tempdir().expect("temporary folder");
    let (path, text) = table_config(folder.path());
    let mut socket = link(versions.path()).await;
    run(&mut socket, &path).await;
    let elsewhere = text.replace("800", "900");
    std::fs::write(&path, &elsewhere).expect("writes");

    let refused = exchange(
        &mut socket,
        &json!({
            "type": "change_config", "id": 3,
            "changes": [moved_table()], "base": text, "save": true,
        }),
    )
    .await;

    assert_eq!(refused["type"], "error", "{refused}");
    assert_eq!(
        refused["message"],
        "the configuration was changed elsewhere since it was read, so nothing was saved; read it again"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("reads"), elsewhere);
}
