//! An agent reaching a running engine the way Claude Code or Codex would: by starting
//! `disrupt-headless mcp` and speaking MCP on its standard input and output. Both the
//! engine and the bridge are real processes.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

const PROGRAM: &str = env!("CARGO_BIN_EXE_disrupt-headless");

/// A child process that is killed when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("binds")
        .local_addr()
        .expect("has an address")
        .port()
}

/// A small headless engine serving agents on `socket`, and the port its data link is on.
fn engine(socket: &Path) -> (Running, u16) {
    let port = free_port();
    let child = Command::new(PROGRAM)
        .env("DISRUPT_PORT", port.to_string())
        .env("DISRUPT_TOKEN", "secret")
        .env("DISRUPT_SIGNALS", "1")
        .env("DISRUPT_HISTORY_S", "1")
        .env("DISRUPT_AGENT_SOCKET", socket)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the engine starts");
    let running = Running(child);
    let began = Instant::now();
    while !(socket.exists() && std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()) {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the engine never listened"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    (running, port)
}

struct Bridge {
    _running: Running,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Bridge {
    fn start(socket: &Path) -> Self {
        let mut child = Command::new(PROGRAM)
            .args(["mcp", "--socket"])
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the bridge starts");
        let to = child.stdin.take().expect("stdin is piped");
        let from = BufReader::new(child.stdout.take().expect("stdout is piped"));
        Self {
            _running: Running(child),
            to,
            from,
        }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.to, "{message}").expect("writes");
        self.to.flush().expect("flushes");
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).expect("reads");
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON: {line:?}"))
    }

    /// Starts a session the way agents speaking the 2025 protocol do.
    fn initialize(&mut self) -> Value {
        self.send(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "bridge-test", "title": "Bridge test", "version": "1" }
            }
        }));
        let reply = self.receive();
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        reply
    }
}

async fn ask_link(port: u16, request: &str) -> Value {
    let (mut socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("sends");
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
            .await
            .expect("a reply in time")
            .expect("open")
            .expect("valid");
        if let Message::Text(text) = message {
            return serde_json::from_str(text.as_str()).expect("JSON");
        }
    }
}

#[test]
fn an_agent_should_reach_the_engine_through_the_bridge() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let socket = folder.path().join("agent.sock");
    let (_engine, _) = engine(&socket);
    let mut bridge = Bridge::start(&socket);

    let hello = bridge.initialize();
    bridge.send(&json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "machine", "arguments": {} }
    }));
    let machine = bridge.receive();

    assert_eq!(hello["result"]["serverInfo"]["name"], "disrupt", "{hello}");
    assert_eq!(
        machine["result"]["structuredContent"]["state"], "not connected",
        "{machine}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_operator_should_see_the_agent_and_how_to_connect_another() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let socket = folder.path().join("agent.sock");
    let (_engine, port) = engine(&socket);
    let mut bridge = Bridge::start(&socket);
    bridge.initialize();
    bridge.send(&json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": { "name": "signals", "arguments": {} }
    }));
    bridge.receive();

    let agents = ask_link(port, r#"{"type":"agents","id":1}"#).await;
    let calls = ask_link(
        port,
        r#"{"type":"calls","id":2,"t0_ns":"0","t1_ns":"9223372036854775807"}"#,
    )
    .await;

    assert_eq!(agents["connected"], 1, "{agents}");
    let command = agents["command"].as_str().expect("a command");
    assert!(
        command.ends_with(&format!("mcp --socket {}", socket.display())),
        "{command}"
    );
    assert_eq!(calls["calls"][0]["agent"], "Bridge test", "{calls}");
    assert_eq!(calls["calls"][0]["tool"], "signals", "{calls}");
}

#[test]
fn the_bridge_should_say_when_the_app_is_not_running() {
    let folder = tempfile::tempdir().expect("a temporary folder");

    let ran = Command::new(PROGRAM)
        .args(["mcp", "--socket"])
        .arg(folder.path().join("nobody.sock"))
        .stdin(Stdio::null())
        .output()
        .expect("runs");

    assert_eq!(ran.status.code(), Some(1));
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("Disrupt is not running"), "{said}");
}

#[test]
fn the_bridge_should_explain_arguments_it_does_not_take() {
    let ran = Command::new(PROGRAM)
        .args(["mcp", "--port", "1"])
        .stdin(Stdio::null())
        .output()
        .expect("runs");

    assert_eq!(ran.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&ran.stderr).contains("usage: mcp [--socket <path>]"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_started_without_a_socket_should_say_agents_cannot_reach_it() {
    let port = free_port();
    let _engine = Running(
        Command::new(PROGRAM)
            .env("DISRUPT_PORT", port.to_string())
            .env("DISRUPT_TOKEN", "secret")
            .env("DISRUPT_SIGNALS", "1")
            .env("DISRUPT_HISTORY_S", "1")
            .env_remove("DISRUPT_AGENT_SOCKET")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("starts"),
    );
    let began = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(began.elapsed() < Duration::from_secs(20), "never listened");
        std::thread::sleep(Duration::from_millis(50));
    }

    let agents = ask_link(port, r#"{"type":"agents","id":1}"#).await;

    assert_eq!(agents["command"], Value::Null);
    assert_eq!(
        agents["problem"],
        "this engine was started without DISRUPT_AGENT_SOCKET"
    );
}
