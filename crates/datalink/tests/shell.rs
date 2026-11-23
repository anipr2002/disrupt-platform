//! A shell on a real viam-server, opened, typed into and read through the data link,
//! and closed with the window that opened it.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use disrupt_engine::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

#[path = "../../machine/tests/support/mod.rs"]
mod support;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

const SOON: Duration = Duration::from_secs(20);
const SHELL_SERVICE: &str =
    r#"[ { "name": "shell", "api": "rdk:service:shell", "model": "rdk:builtin:builtin" } ]"#;

/// A renderer's side of the link: requests numbered, and replies matched to them
/// whatever order they come back in.
struct Renderer {
    socket: Socket,
    next: u64,
    early: HashMap<u64, Value>,
}

impl Renderer {
    /// Sends `request`, numbered, and gives back the number to wait for.
    async fn send(&mut self, mut request: Value) -> u64 {
        self.next += 1;
        request["id"] = json!(self.next);
        self.socket
            .send(Message::Text(request.to_string().into()))
            .await
            .expect("request sends");
        self.next
    }

    /// The reply to the request numbered `id`.
    async fn reply(&mut self, id: u64) -> Value {
        loop {
            if let Some(reply) = self.early.remove(&id) {
                return reply;
            }
            let message = tokio::time::timeout(SOON, self.socket.next())
                .await
                .expect("a reply arrives in time")
                .expect("the socket is open")
                .expect("a valid message");
            let Message::Text(text) = message else {
                continue;
            };
            let reply: Value = serde_json::from_str(text.as_str()).expect("JSON");
            let number = reply["id"]
                .as_u64()
                .expect("replies carry their request's id");
            self.early.insert(number, reply);
        }
    }

    async fn exchange(&mut self, request: Value) -> Value {
        let id = self.send(request).await;
        self.reply(id).await
    }

    async fn open_shell(&mut self) -> u64 {
        let opened = self
            .exchange(json!({ "type": "shell_open", "service": "shell", "cols": 80, "rows": 24 }))
            .await;
        assert_eq!(opened["type"], "shell_opened", "{opened}");
        opened["shell"].as_u64().expect("a shell number")
    }

    /// What the shell writes until `done` says it is enough.
    async fn read_until(&mut self, shell: u64, done: impl Fn(&str) -> bool) -> String {
        let mut seen = String::new();
        while !done(&seen) {
            let read = self
                .exchange(json!({ "type": "shell_read", "shell": shell }))
                .await;
            assert_eq!(read["type"], "shell_output", "{read}");
            seen.push_str(read["data"].as_str().unwrap_or_default());
            assert!(
                read["ended"].is_null() || done(&seen),
                "ended ({}) before it was in {seen:?}",
                read["ended"]
            );
        }
        seen
    }
}

/// A data link connected to `machine`, once its shell service is listed.
async fn renderer(machine: &support::FakeMachine) -> Renderer {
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
        machines: Arc::new(disrupt_machine::MadeMachines::off()),
        drawings: Arc::default(),
        dashboards: Arc::default(),
    });
    tokio::spawn(disrupt_datalink::serve(link, listener, "secret".into()));
    let (socket, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/?token=secret"))
            .await
            .expect("connects");
    let mut renderer = Renderer {
        socket,
        next: 0,
        early: HashMap::new(),
    };
    renderer
        .exchange(json!({ "type": "connect", "address": machine.address }))
        .await;
    let deadline = tokio::time::Instant::now() + SOON;
    loop {
        let status = renderer.exchange(json!({ "type": "machine" })).await;
        let listed = status["resources"]
            .as_array()
            .is_some_and(|all| all.iter().any(|r| r["api"] == "rdk:service:shell"));
        if listed {
            return renderer;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no shell service in {status}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The number the shell wrote after `name=`, once something follows it.
fn number_after(text: &str, name: &str) -> Option<u32> {
    text.match_indices(&format!("{name}="))
        .find_map(|(at, found)| {
            let after = &text[at + found.len()..];
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            let ended = after[digits.len()..].starts_with(|c: char| !c.is_ascii_digit());
            if ended { digits.parse().ok() } else { None }
        })
}

fn is_running(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_should_be_typed_into_and_read_over_the_link() {
    let machine = support::FakeMachine::start_with_services(SHELL_SERVICE, "[]");
    let mut renderer = renderer(&machine).await;
    let shell = renderer.open_shell().await;

    // A read asked for first waits for output, and does not hold up the typing.
    let reading = renderer
        .send(json!({ "type": "shell_read", "shell": shell }))
        .await;
    let written = renderer
        .exchange(
            json!({ "type": "shell_write", "shell": shell, "data": "echo dis$((1+1))rupt\r" }),
        )
        .await;
    assert_eq!(written["type"], "shell_written", "{written}");
    let resized = renderer
        .exchange(json!({ "type": "shell_resize", "shell": shell, "cols": 100, "rows": 30 }))
        .await;
    assert_eq!(resized["type"], "shell_resized", "{resized}");
    let first = renderer.reply(reading).await;
    let first = first["data"].as_str().unwrap_or_default().to_owned();

    let seen = first
        + &renderer
            .read_until(shell, |seen| seen.contains("dis2rupt"))
            .await;
    assert!(seen.contains("dis2rupt"));

    let closed = renderer
        .exchange(json!({ "type": "shell_close", "shell": shell }))
        .await;
    assert_eq!(closed["type"], "shell_closed", "{closed}");
    let typed = renderer
        .exchange(json!({ "type": "shell_write", "shell": shell, "data": "ls\r" }))
        .await;
    assert_eq!(typed["message"], "the shell has ended");

    // Its reader learns that it ended, and then it is gone.
    let ended = loop {
        let read = renderer
            .exchange(json!({ "type": "shell_read", "shell": shell }))
            .await;
        assert_eq!(read["type"], "shell_output", "{read}");
        if !read["ended"].is_null() {
            break read["ended"].clone();
        }
    };
    assert_eq!(ended, "closed");
    let after = renderer
        .exchange(json!({ "type": "shell_read", "shell": shell }))
        .await;
    assert_eq!(after["message"], format!("no shell {shell} is open"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_that_closes_should_take_its_shells_with_it() {
    let machine = support::FakeMachine::start_with_services(SHELL_SERVICE, "[]");
    let mut renderer = renderer(&machine).await;
    let shell = renderer.open_shell().await;
    renderer
        .exchange(json!({ "type": "shell_write", "shell": shell, "data": "echo shell=$$ ;\r" }))
        .await;
    let seen = renderer
        .read_until(shell, |seen| number_after(seen, "shell").is_some())
        .await;
    let pid = number_after(&seen, "shell").expect("read until it was there");
    assert!(is_running(pid));
    // A renderer always has a read waiting, which holds the shell.
    renderer
        .send(json!({ "type": "shell_read", "shell": shell }))
        .await;

    renderer
        .socket
        .close(None)
        .await
        .expect("the socket closes");
    drop(renderer);

    assert!(
        support::eventually(SOON, || !is_running(pid)).await,
        "the shell is still running"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_window_should_have_at_most_eight_shells_open() {
    let machine = support::FakeMachine::start_with_services(SHELL_SERVICE, "[]");
    let mut renderer = renderer(&machine).await;
    for _ in 0..8 {
        renderer.open_shell().await;
    }

    let ninth = renderer
        .exchange(json!({ "type": "shell_open", "service": "shell", "cols": 80, "rows": 24 }))
        .await;

    assert_eq!(ninth["type"], "error", "{ninth}");
    assert_eq!(ninth["message"], "at most 8 shells can be open at once");

    // One being closed makes room.
    renderer
        .exchange(json!({ "type": "shell_close", "shell": 1 }))
        .await;
    renderer.open_shell().await;
}
