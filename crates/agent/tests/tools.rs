//! An agent using the tools through the socket, as Claude Code or Codex would, against a
//! real viam-server with fake components.

#![expect(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

#[path = "../../machine/tests/support/mod.rs"]
mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use disrupt_agent::{
    BookedEpisode, CallState, Decider, Desk, EpisodeBook, EpisodeMark, Group, Rule, Tools,
};
use disrupt_engine::Engine;
use disrupt_machine::{Client, Connector, State};
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};
use support::{FakeMachine, MOVERS, eventually};

const SOON: Duration = Duration::from_secs(10);

type Agent = RunningService<RoleClient, ClientConfig>;

struct Bench {
    machine: FakeMachine,
    engine: Arc<Engine>,
    connector: Arc<Connector>,
    desk: Arc<Desk>,
    /// What agents marked as episodes.
    book: Arc<Book>,
    socket: std::path::PathBuf,
    _folder: tempfile::TempDir,
}

/// Episodes kept in memory, in the order they were marked.
#[derive(Default)]
struct Book {
    marked: Mutex<Vec<EpisodeMark>>,
}

impl Book {
    fn marked(&self) -> Vec<EpisodeMark> {
        self.marked.lock().expect("lock").clone()
    }
}

fn booked(id: usize, mark: &EpisodeMark) -> BookedEpisode {
    BookedEpisode {
        id: id as u64,
        name: mark.name.clone(),
        note: mark.note.clone(),
        by: mark.by.clone(),
        t0_ns: mark.t0_ns,
        t1_ns: mark.t1_ns,
    }
}

impl EpisodeBook for Book {
    fn mark(&self, mark: EpisodeMark) -> Result<BookedEpisode, String> {
        let mut marked = self.marked.lock().expect("lock");
        marked.push(mark.clone());
        Ok(booked(marked.len(), &mark))
    }

    fn within(&self, machine: &str, t0_ns: i64, t1_ns: i64) -> Vec<BookedEpisode> {
        self.marked
            .lock()
            .expect("lock")
            .iter()
            .enumerate()
            .filter(|(_, m)| m.machine == machine && m.t0_ns <= t1_ns && m.t1_ns >= t0_ns)
            .map(|(at, m)| booked(at + 1, m))
            .collect()
    }
}

/// A machine with one of each mover, connected, with tools served on a socket.
async fn bench() -> Bench {
    bench_with(MOVERS).await
}

/// A machine with `components`, connected, with tools served on a socket.
async fn bench_with(components: &str) -> Bench {
    bench_of(FakeMachine::start(components)).await
}

/// `machine`, connected, with tools served on a socket.
async fn bench_of(machine: FakeMachine) -> Bench {
    let engine = Arc::new(Engine::new(1));
    let connector = Arc::new(Connector::new(Arc::clone(&engine), Duration::from_secs(60)));
    connector.connect(&machine.address, None);
    assert!(
        eventually(SOON, || connector.status().state == State::Connected).await,
        "status is {:?}",
        connector.status()
    );
    let desk = Arc::new(Desk::default());
    let folder = tempfile::tempdir().expect("a temporary folder");
    let socket = folder.path().join("disrupt").join("agent.sock");
    let listener = disrupt_agent::listen(&socket).await.expect("listens");
    let book = Arc::new(Book::default());
    let tools = Tools::new(
        Arc::clone(&engine),
        Arc::clone(&connector),
        Arc::clone(&desk),
    )
    .with_episodes(Arc::clone(&book) as Arc<dyn EpisodeBook>);
    tokio::spawn(disrupt_agent::serve(listener, tools, Arc::clone(&desk)));
    Bench {
        machine,
        engine,
        connector,
        desk,
        book,
        socket,
        _folder: folder,
    }
}

impl Bench {
    /// An agent connected to the socket, calling itself "Test agent".
    async fn agent(&self) -> Agent {
        let stream = tokio::net::UnixStream::connect(&self.socket)
            .await
            .expect("connects to the socket");
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("test-agent", "1").with_title("Test agent"),
        )
        .serve(stream)
        .await
        .expect("starts a session")
    }

    async fn watcher(&self) -> Client {
        Client::dial(&self.machine.address, Duration::from_secs(5))
            .await
            .expect("dials")
    }

    /// Waits until a call is put to the operator, and returns its id.
    async fn asked(&self) -> u64 {
        assert!(
            eventually(SOON, || !self.desk.asking().is_empty()).await,
            "nothing was put to the operator"
        );
        self.desk.asking()[0].id
    }
}

async fn call(agent: &Agent, tool: &'static str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("arguments must be an object")
    };
    agent
        .call_tool(CallToolRequestParams::new(tool).with_arguments(arguments))
        .await
        .expect("the call is answered")
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

fn failed(result: &CallToolResult) -> bool {
    result.is_error == Some(true)
}

fn turn() -> Value {
    json!({ "component": "motor1", "command": { "do": "motor_go_for", "rpm": 600, "revolutions": 1 } })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_should_see_every_tool() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let tools = agent.list_all_tools().await.expect("lists");

    assert_eq!(
        tools.iter().map(|t| t.name.as_ref()).collect::<Vec<_>>(),
        [
            "machine",
            "signals",
            "source",
            "message",
            "read",
            "log",
            "image",
            "mark_episode",
            "episodes",
            "dashboards",
            "read_dashboard",
            "write_dashboard",
            "plan",
            "control",
            "run_plan",
            "do_command",
            "stop"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn machine_should_list_what_is_on_the_machine() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "machine", json!({})).await;

    let found = result.structured_content.expect("a structured result");
    assert_eq!(found["state"], "connected");
    assert!(
        found["components"]
            .as_array()
            .expect("a list")
            .contains(&json!({ "name": "motor1", "kind": "motor", "api": "rdk:component:motor" })),
        "{found}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn machine_should_say_which_parts_are_failing_and_why() {
    let bench = bench_with(
        r#"[{ "name": "motor1", "api": "rdk:component:motor", "model": "rdk:builtin:fake",
              "attributes": { "encoder": "encoder1", "ticks_per_rotation": 1 } }]"#,
    )
    .await;
    let agent = bench.agent().await;

    // viam-server is asked how its parts stand just after connecting.
    let deadline = std::time::Instant::now() + SOON;
    let found = loop {
        let result = call(&agent, "machine", json!({})).await;
        let found = result.structured_content.unwrap_or_default();
        if found["failing"].as_array().is_some_and(|f| !f.is_empty())
            || std::time::Instant::now() > deadline
        {
            break found;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };

    let motor = &found["failing"][0];
    assert_eq!(motor["name"], "motor1", "{found}");
    assert_eq!(motor["kind"], "motor", "{found}");
    assert!(
        motor["error"]
            .as_str()
            .is_some_and(|e| e.contains("encoder1")),
        "{found}"
    );
    assert_eq!(found["restarted"], json!([]), "{found}");
}

#[tokio::test(flavor = "multi_thread")]
async fn read_should_give_a_signals_latest_value_summary_and_shape() {
    let bench = bench().await;
    assert!(
        eventually(SOON, || bench
            .engine
            .catalog()
            .iter()
            .any(|s| s.name == "motor1/position"))
        .await
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    let agent = bench.agent().await;

    let result = call(
        &agent,
        "read",
        json!({ "signals": ["motor1/position"], "seconds": 5, "points": 10 }),
    )
    .await;

    assert!(!failed(&result), "{}", text(&result));
    let signal = &result.structured_content.expect("a structured result")["signals"][0];
    assert_eq!(signal["latest"]["value"], 0.0, "{signal}");
    assert!(
        signal["summary"]["count"].as_u64().is_some_and(|n| n > 0),
        "{signal}"
    );
    let points = signal["points"].as_array().expect("points");
    assert!(!points.is_empty() && points.len() <= 10, "{signal}");
}

#[tokio::test(flavor = "multi_thread")]
async fn read_should_say_which_signals_do_not_exist() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "read", json!({ "signals": ["nope/nothing"] })).await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "no signal called nope/nothing; `signals` lists them"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_should_wait_for_the_operator_and_run_once_allowed() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move { call(&agent, "control", turn()).await })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    assert_eq!(
        (asking.agent.as_str(), asking.words.as_str()),
        ("Test agent", "Turn motor1 1 revolution at 600 rpm")
    );
    assert!(bench.desk.decide(id, true));
    let result = moving.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
    assert_eq!(result.structured_content, Some(json!({ "done": true })));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_move_should_not_move_anything() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let watcher = bench.watcher().await;
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "motor1", "command": { "do": "motor_power", "power": 0.5 } }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    bench.desk.decide(id, false);
    let result = moving.await.expect("the call ran");

    assert!(failed(&result));
    assert_eq!(text(&result), "Not done: the operator refused.");
    assert!(!watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn moves_should_go_ahead_without_asking_once_allowed_outright() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;

    let result = call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "motor_power", "power": 0.5 } }),
    )
    .await;

    assert!(!failed(&result), "{}", text(&result));
    assert!(watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_stop_what_an_agent_set_moving() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;
    call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "motor_power", "power": 0.5 } }),
    )
    .await;

    let result = call(&agent, "stop", json!({})).await;

    assert!(!failed(&result), "{}", text(&result));
    assert!(!watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_never_be_asked_about_even_when_moves_are_refused() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Refuse);
    bench.desk.set_rule(Group::Read, Rule::Refuse);
    let agent = bench.agent().await;

    let stopped = call(&agent, "stop", json!({})).await;
    let one = call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "stop" } }),
    )
    .await;

    assert!(!failed(&stopped), "{}", text(&stopped));
    assert!(!failed(&one), "{}", text(&one));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_refuse_moves_waiting_for_the_operator() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move { call(&agent, "control", turn()).await })
    };
    bench.asked().await;

    call(&agent, "stop", json!({})).await;
    let result = moving.await.expect("the call ran");

    assert_eq!(text(&result), "Not done: the operator pressed Stop.");
}

/// The operator's Stop, as the data link presses it: agents are held, then the machine
/// is stopped.
async fn operator_stop(bench: &Bench) -> i64 {
    let since = bench.desk.hold();
    let stopper = Client::dial(&bench.machine.address, SOON)
        .await
        .expect("dials");
    stopper.stop_all().await.expect("stops");
    since
}

fn power(power: f64) -> Value {
    json!({ "component": "motor1", "command": { "do": "motor_power", "power": power } })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_should_be_refused_after_the_operator_presses_stop() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;
    let since = operator_stop(&bench).await;

    let result = call(&agent, "control", power(0.5)).await;

    assert!(failed(&result));
    let unix = format!("{}.{:06}", since / 1_000_000_000, since / 1_000 % 1_000_000);
    assert_eq!(
        text(&result),
        format!(
            "Not done: the operator pressed Stop at {unix} (Unix seconds), and agents may not \
             move anything until the operator allows them again. Looking still works."
        )
    );
    assert!(!watcher.motor_is_moving("motor1").await.expect("asks"));
    assert!(
        bench.desk.asking().is_empty(),
        "a held move is not asked about"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_be_refused_while_agents_are_held() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    operator_stop(&bench).await;

    let result = call(
        &agent,
        "do_command",
        json!({ "component": "generic1", "command": { "ping": 1 } }),
    )
    .await;

    assert!(failed(&result));
    assert!(text(&result).contains("pressed Stop"), "{}", text(&result));
    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 100);
    let refused = calls.last().expect("recorded");
    assert_eq!(
        (refused.tool.as_str(), refused.state, refused.decided_by),
        ("do_command", CallState::Refused, Decider::Stop)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn looking_should_go_on_while_agents_are_held() {
    let bench = bench().await;
    let agent = bench.agent().await;
    operator_stop(&bench).await;

    let machine = call(&agent, "machine", json!({})).await;
    let signals = call(&agent, "signals", json!({})).await;
    let image = call(&agent, "image", json!({ "camera": "cam1" })).await;
    let stop_one = call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "stop" } }),
    )
    .await;

    for result in [&machine, &signals, &image, &stop_one] {
        assert!(!failed(result), "{}", text(result));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_should_go_ahead_once_the_operator_allows_agents_again() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;
    operator_stop(&bench).await;
    assert!(failed(&call(&agent, "control", power(0.5)).await));

    bench.desk.allow_again();
    let result = call(&agent, "control", power(0.5)).await;

    assert!(!failed(&result), "{}", text(&result));
    assert!(watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_move_should_still_be_put_to_the_operator_once_allowed_again() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    operator_stop(&bench).await;
    bench.desk.allow_again();
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move { call(&agent, "control", power(0.5)).await })
    };

    let id = bench.asked().await;
    bench.desk.decide(id, true);

    let result = moving.await.expect("the call ran");
    assert!(!failed(&result), "{}", text(&result));
}

/// A move the operator allows just before pressing Stop has been let through but not
/// yet placed among the machine's stops; it must be held all the same. On one thread,
/// nothing runs between the answer and the Stop, so the order is certain.
#[tokio::test(flavor = "current_thread")]
async fn a_move_allowed_just_before_stop_should_be_held() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let watcher = bench.watcher().await;
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move { call(&agent, "control", power(0.5)).await })
    };
    let id = bench.asked().await;

    bench.desk.decide(id, true);
    bench.desk.hold();

    let result = moving.await.expect("the call ran");
    assert!(failed(&result));
    assert!(
        text(&result).contains("pressed Stop at"),
        "{}",
        text(&result)
    );
    assert!(!watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_do_command_allowed_just_before_stop_should_be_held() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let sending = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "do_command",
                json!({ "component": "generic1", "command": { "ping": 1 } }),
            )
            .await
        })
    };
    let id = bench.asked().await;

    bench.desk.decide(id, true);
    bench.desk.hold();

    let result = sending.await.expect("the call ran");
    assert!(failed(&result));
    assert!(
        text(&result).contains("pressed Stop at"),
        "{}",
        text(&result)
    );
}

/// An agent's own stop holds nothing: stopping must never cost an agent its moves, or
/// it would learn not to stop. Only the operator's Stop holds agents.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_own_stop_should_not_hold_its_later_moves() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;

    let stopped = call(&agent, "stop", json!({})).await;
    let result = call(&agent, "control", power(0.5)).await;

    assert!(!failed(&stopped), "{}", text(&stopped));
    assert_eq!(bench.desk.held_since(), None);
    assert!(!failed(&result), "{}", text(&result));
    assert!(watcher.motor_is_moving("motor1").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_should_say_that_the_motion_service_ended_its_teleop() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "stop", json!({})).await;

    assert_eq!(
        result.structured_content,
        Some(json!({
            "stopped": true,
            "teleop": [{ "service": "builtin", "ended": true, "problem": null }],
        }))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_group_should_be_refused_without_asking() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Read, Rule::Refuse);
    let agent = bench.agent().await;

    let result = call(&agent, "machine", json!({})).await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "Not done: the operator does not allow agents to read the machine."
    );
    assert!(bench.desk.asking().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn every_call_should_be_recorded_with_who_made_it_and_how_it_ended() {
    let bench = bench().await;
    let agent = bench.agent().await;
    call(&agent, "machine", json!({})).await;
    call(&agent, "read", json!({ "signals": ["nope"] })).await;
    call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "fly" } }),
    )
    .await;

    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 100);

    let seen: Vec<_> = calls
        .iter()
        .map(|c| (c.agent.as_str(), c.tool.as_str(), c.state, c.decided_by))
        .collect();
    assert_eq!(
        seen,
        [
            ("Test agent", "machine", CallState::Done, Decider::Rule),
            ("Test agent", "read", CallState::Failed, Decider::Rule),
            ("Test agent", "control", CallState::Failed, Decider::Rule),
        ]
    );
    assert!(calls.iter().all(|c| c.t_end_ns.is_some()));
}

#[tokio::test(flavor = "multi_thread")]
async fn log_should_say_when_disrupt_did_not_start_the_machine() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "log", json!({})).await;

    assert!(failed(&result));
    assert!(
        text(&result).starts_with("the log is only available"),
        "{}",
        text(&result)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_should_count_as_connected_until_it_leaves() {
    let bench = bench().await;
    let agent = bench.agent().await;
    assert!(eventually(SOON, || bench.desk.connected() == 1).await);

    agent.cancel().await.expect("leaves");

    assert!(eventually(SOON, || bench.desk.connected() == 0).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_socket_and_its_folder_should_be_private_to_this_user() {
    use std::os::unix::fs::PermissionsExt;
    let bench = bench().await;

    let mode =
        |p: &std::path::Path| std::fs::metadata(p).expect("exists").permissions().mode() & 0o777;

    assert_eq!(mode(&bench.socket), 0o600);
    assert_eq!(mode(bench.socket.parent().expect("a folder")), 0o700);
}

#[tokio::test(flavor = "multi_thread")]
async fn listen_should_leave_a_socket_another_copy_is_serving() {
    let bench = bench().await;

    let second = disrupt_agent::listen(&bench.socket).await;

    assert!(
        matches!(second, Err(disrupt_agent::AgentError::InUse(_))),
        "{second:?}"
    );
    // The first copy still serves.
    let agent = bench.agent().await;
    assert!(!failed(&call(&agent, "machine", json!({})).await));
}

#[tokio::test(flavor = "multi_thread")]
async fn listen_should_leave_a_folder_it_did_not_make_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().expect("a temporary folder");
    std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o755))
        .expect("sets permissions");
    let path = folder.path().join("agent.sock");

    let listener = disrupt_agent::listen(&path).await;

    assert!(listener.is_ok(), "{listener:?}");
    let mode =
        |p: &std::path::Path| std::fs::metadata(p).expect("exists").permissions().mode() & 0o777;
    assert_eq!(mode(folder.path()), 0o755);
    assert_eq!(mode(&path), 0o600);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_should_be_recorded_with_its_arguments_in_the_order_sent() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Refuse);
    let agent = bench.agent().await;
    call(
        &agent,
        "control",
        json!({ "component": "motor1", "command": { "do": "motor_go_for", "rpm": 60, "revolutions": 1 } }),
    )
    .await;

    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 1);

    assert_eq!(
        calls[0].arguments.to_string(),
        r#"{"component":"motor1","command":{"do":"motor_go_for","rpm":60,"revolutions":1}}"#
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn image_should_show_an_agent_what_a_camera_sees_without_asking() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "image", json!({ "camera": "cam1" })).await;

    assert!(!failed(&result), "{}", text(&result));
    let picture = result
        .content
        .iter()
        .find_map(|c| c.as_image())
        .expect("an image comes back");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&picture.data)
        .expect("the image is base64");
    assert_eq!(picture.mime_type, "image/jpeg");
    assert!(bytes.starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(
        bench.desk.calls(0, i64::MAX, 10).0[0].words,
        "Look through cam1"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn image_through_a_vision_service_should_say_what_it_found_in_the_picture() {
    let shapes = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../machine/tests/fixtures/shapes.png"
    );
    let bench = bench_of(FakeMachine::start_with_services(
        r##"[{ "name": "red-finder", "api": "rdk:service:vision", "model": "rdk:builtin:color_detector",
               "attributes": { "detect_color": "#dc1e1e", "hue_tolerance_pct": 0.05,
                               "segment_size_px": 100, "label": "red square" } }]"##,
        &format!(
            r#"[{{ "name": "shapes", "api": "rdk:component:camera", "model": "rdk:builtin:image_file",
                   "attributes": {{ "color_image_file_path": {shapes:?} }} }}]"#
        ),
    ))
    .await;
    let agent = bench.agent().await;

    let result = call(
        &agent,
        "image",
        json!({ "camera": "shapes", "vision": "red-finder" }),
    )
    .await;

    assert!(!failed(&result), "{}", text(&result));
    let about: Value = serde_json::from_str(&text(&result)).expect("JSON about the picture");
    assert_eq!(
        about["vision"],
        json!({
            "service": "red-finder",
            "detections": [{ "label": "red square", "confidence": 1.0, "box": [80, 120, 239, 279] }],
            "classifications": [],
            "problem": null
        })
    );
    assert!(result.content.iter().any(|c| c.as_image().is_some()));
    let (calls, _) = bench.desk.calls(0, i64::MAX, 10);
    assert_eq!(
        (calls[0].words.as_str(), calls[0].group),
        ("Look through shapes with red-finder", Some(Group::Read))
    );
    assert_eq!(
        calls[0].outcome,
        "image/jpeg picture, 7 kB; red-finder found 1 thing and 0 labels"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn image_should_refuse_a_component_that_is_not_a_camera() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "image", json!({ "camera": "motor1" })).await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "motor1 is a rdk:component:motor, which has no pictures"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn control_should_set_a_boards_pin_once_moves_are_allowed() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let watcher = bench.watcher().await;

    let result = call(
        &agent,
        "control",
        json!({ "component": "board1", "command": { "do": "board_gpio", "pin": "11", "high": true } }),
    )
    .await;

    assert!(!failed(&result), "{}", text(&result));
    assert!(watcher.board_gpio("board1", "11").await.expect("asks"));
}

#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_be_put_to_the_operator_like_a_move() {
    let bench = bench().await;
    let agent = Arc::new(bench.agent().await);
    let sending = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "do_command",
                json!({ "component": "generic1", "command": { "ping": 1 } }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    assert_eq!(
        bench.desk.asking()[0].words,
        r#"Send generic1 DoCommand {"ping":1}"#
    );
    bench.desk.decide(id, true);
    let result = sending.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
    assert!(
        result
            .structured_content
            .is_some_and(|answer| answer.is_object())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn do_command_should_refuse_a_command_that_is_not_an_object() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(
        &agent,
        "do_command",
        json!({ "component": "generic1", "command": [1] }),
    )
    .await;

    assert!(failed(&result));
    assert!(bench.desk.asking().is_empty());
}

/// Now, in nanoseconds since 1970.
fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_nanos()
        .try_into()
        .expect("fits")
}

#[tokio::test(flavor = "multi_thread")]
async fn mark_episode_should_mark_the_stretch_given_on_the_machine_connected_as_the_agent() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(
        &agent,
        "mark_episode",
        json!({ "name": "attempt 3", "note": "overshot by 4%", "start": 1_763_400_000.25, "end": 1_763_400_002.5 }),
    )
    .await;

    assert!(!failed(&result), "{}", text(&result));
    assert_eq!(
        bench.book.marked(),
        [EpisodeMark {
            machine: bench.machine.address.clone(),
            name: "attempt 3".to_owned(),
            note: "overshot by 4%".to_owned(),
            by: "Test agent".to_owned(),
            t0_ns: 1_763_400_000_250_000_000,
            t1_ns: 1_763_400_002_500_000_000,
        }]
    );
    let answer = result.structured_content.expect("a structured result");
    assert_eq!(
        (&answer["episode"], &answer["start"], &answer["end"]),
        (&json!(1), &json!(1_763_400_000.25), &json!(1_763_400_002.5))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mark_episode_by_seconds_should_mark_that_long_ending_now() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let before = now_ns();
    let result = call(
        &agent,
        "mark_episode",
        json!({ "name": "", "seconds": 2.5 }),
    )
    .await;
    let after = now_ns();

    assert!(!failed(&result), "{}", text(&result));
    let marked = &bench.book.marked()[0];
    assert!(
        (before..=after).contains(&marked.t1_ns),
        "{marked:?} ends between {before} and {after}"
    );
    assert_eq!(marked.t1_ns - marked.t0_ns, 2_500_000_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn mark_episode_without_a_start_or_a_length_should_mark_nothing() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(&agent, "mark_episode", json!({ "name": "attempt 3" })).await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "give `start`, or `seconds` to mark that long ending at `end` or now"
    );
    assert!(bench.book.marked().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn mark_episode_should_refuse_a_start_that_is_not_a_time() {
    let bench = bench().await;
    let agent = bench.agent().await;

    let result = call(
        &agent,
        "mark_episode",
        json!({ "name": "", "start": 12.5e12 }),
    )
    .await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "start must be a time in Unix seconds, as `read` gives them"
    );
    assert!(bench.book.marked().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn marking_should_follow_the_operators_rule_for_looking() {
    let bench = bench().await;
    bench.desk.set_rule(Group::Read, Rule::Refuse);
    let agent = bench.agent().await;

    let result = call(&agent, "mark_episode", json!({ "name": "", "seconds": 1 })).await;

    assert!(failed(&result));
    assert!(bench.book.marked().is_empty());
    let (calls, _) = bench.desk.calls(0, i64::MAX, 10);
    assert_eq!(
        (calls[0].group, calls[0].words.as_str()),
        (Some(Group::Read), "Mark an episode")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn episodes_should_list_the_machine_connected_in_unix_seconds() {
    let bench = bench().await;
    let agent = bench.agent().await;
    let start = now_ns() as f64 / 1e9 - 30.0;
    call(
        &agent,
        "mark_episode",
        json!({ "name": "grasp", "note": "slipped", "start": start, "seconds": 1 }),
    )
    .await;
    bench
        .book
        .mark(EpisodeMark {
            machine: "elsewhere:8080".to_owned(),
            name: "another machine".to_owned(),
            note: String::new(),
            by: "operator".to_owned(),
            t0_ns: now_ns() - 1_000_000_000,
            t1_ns: now_ns(),
        })
        .expect("marked");

    let result = call(&agent, "episodes", json!({})).await;

    assert!(!failed(&result), "{}", text(&result));
    let found = result.structured_content.expect("a structured result");
    let episodes = found["episodes"].as_array().expect("a list");
    assert_eq!(episodes.len(), 1, "{found}");
    assert_eq!(
        (
            &episodes[0]["name"],
            &episodes[0]["note"],
            &episodes[0]["by"]
        ),
        (&json!("grasp"), &json!("slipped"), &json!("Test agent"))
    );
    let shown = episodes[0]["start"].as_f64().expect("a time");
    assert!((shown - start).abs() < 1e-3, "{shown} is {start}");
}

/// A UR5e with viam-server's fake driver and a frame, so the motion service can plan for
/// it.
const FRAMED_ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:fake",
      "attributes": { "arm-model": "ur5e" }, "frame": { "parent": "world" } }
]"#;

/// Where the arm starts, in degrees: bent, away from its singularities.
const BENT: [f64; 6] = [0.0, -68.75, 80.21, -103.13, -89.95, 0.0];

impl Bench {
    /// The newest value of the signal `name` read from the machine.
    fn newest(&self, name: &str) -> Option<f64> {
        let meta = self
            .engine
            .catalog()
            .into_iter()
            .find(|s| s.source == self.machine.address && s.name == name)?;
        self.engine
            .read(&[meta.id], 0, i64::MAX)
            .ok()?
            .remove(0)
            .at_end
            .map(|s| s.value)
    }

    fn joints(&self) -> Option<Vec<f64>> {
        (0..6)
            .map(|i| self.newest(&format!("arm1/joint{i}")))
            .collect()
    }

    /// Puts the arm at `joints`, as the operator could, and waits until it is read there.
    async fn arm_at(&self, joints: &[f64]) {
        self.connector
            .command(
                "arm1",
                &disrupt_machine::Command::ArmJoints {
                    positions: joints.to_vec(),
                },
            )
            .await
            .expect("moves the arm");
        assert!(
            eventually(SOON, || self
                .joints()
                .is_some_and(|read| close(&read, joints)))
            .await,
            "the arm is read at {:?}",
            self.joints()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    /// Where the arm's end is now in its own base's frame, 200 mm further along y, as
    /// an agent's arguments.
    fn along_y(&self) -> serde_json::Map<String, Value> {
        self.along_y_by(200.0)
    }

    /// Where the arm's end is now in its own base's frame, `dy` mm further along y.
    fn along_y_by(&self, dy: f64) -> serde_json::Map<String, Value> {
        let read = |name: &str| {
            self.newest(&format!("arm1/end/{name}"))
                .expect("the end is read")
        };
        let Value::Object(pose) = json!({
            "x": read("x"), "y": read("y") + dy, "z": read("z"),
            "o_x": read("o_x"), "o_y": read("o_y"), "o_z": read("o_z"), "theta": read("theta"),
        }) else {
            unreachable!()
        };
        pose
    }
}

fn close(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

fn steps_of(plan: &Value) -> Vec<Vec<f64>> {
    serde_json::from_value(plan["steps"].clone()).expect("steps")
}

#[tokio::test(flavor = "multi_thread")]
async fn plan_should_give_a_plan_without_asking_or_moving_anything() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = bench.agent().await;
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));

    let result = call(&agent, "plan", Value::Object(arguments)).await;

    assert!(!failed(&result), "{}", text(&result));
    let plan = result.structured_content.expect("a plan");
    assert!(close(&steps_of(&plan)[0], &BENT), "{plan}");
    assert!(
        plan["path_mm"].as_f64().is_some_and(|mm| mm >= 199.0),
        "{plan}"
    );
    assert!(bench.desk.asking().is_empty());
    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 10);
    let made = calls
        .iter()
        .find(|c| c.tool == "plan")
        .expect("the call is recorded");
    assert_eq!(made.plan, plan["plan"].as_u64());
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_arm_pose_should_be_put_to_the_operator_with_its_plan_and_run_only_once_allowed() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut command = bench.along_y();
    command.insert("do".to_owned(), json!("arm_pose"));
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "arm1", "command": command }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    let plan = bench
        .connector
        .planned(asking.plan.expect("the question carries its plan"))
        .expect("the plan is kept");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved before it was allowed"
    );
    assert!(bench.desk.decide(id, true));
    let result = moving.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
    let last = plan.steps.last().expect("a last step");
    assert!(
        eventually(SOON, || bench
            .joints()
            .is_some_and(|read| close(&read, last)))
        .await,
        "the arm is at {:?}, not {last:?}",
        bench.joints()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_be_put_to_the_operator_and_run_that_plan() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));
    let planned = call(&agent, "plan", Value::Object(arguments))
        .await
        .structured_content
        .expect("a plan");
    let number = planned["plan"].as_u64().expect("a number");
    let running = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move { call(&agent, "run_plan", json!({ "plan": number })).await })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    assert_eq!(asking.plan, Some(number));
    assert!(
        asking
            .words
            .starts_with(&format!("Move arm1 along plan {number}")),
        "{}",
        asking.words
    );
    bench.desk.decide(id, true);
    let result = running.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
    let last = steps_of(&planned).pop().expect("a last step");
    assert!(
        eventually(SOON, || bench
            .joints()
            .is_some_and(|read| close(&read, &last)))
        .await,
        "the arm is at {:?}",
        bench.joints()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_first_run_on_a_machine_should_be_asked_though_moves_are_allowed() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let pose = |by: f64| {
        let mut command = bench.along_y_by(by);
        command.insert("do".to_owned(), json!("arm_pose"));
        json!({ "component": "arm1", "command": command })
    };
    let first = {
        let agent = Arc::clone(&agent);
        let arguments = pose(100.0);
        tokio::spawn(async move { call(&agent, "control", arguments).await })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    assert_eq!(asking.outcome, disrupt_agent::FIRST_RUN);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved before it was allowed"
    );
    bench.desk.decide(id, true);
    let ran = first.await.expect("the call ran");
    assert!(!failed(&ran), "{}", text(&ran));

    // Once one has been allowed there, the rule decides.
    let second = call(&agent, "control", pose(-100.0)).await;

    assert!(!failed(&second), "{}", text(&second));
    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 10);
    let decided: Vec<_> = calls
        .iter()
        .filter(|c| c.tool == "control")
        .map(|c| c.decided_by)
        .collect();
    assert_eq!(decided, [Decider::Operator, Decider::Rule]);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_say_the_speed_it_runs_at_and_run_slower_when_asked() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));
    let planned = call(&agent, "plan", Value::Object(arguments))
        .await
        .structured_content
        .expect("a plan");
    let number = planned["plan"].as_u64().expect("a number");
    let running = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "run_plan",
                json!({ "plan": number, "speed_deg_s": 4 }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    assert!(
        asking.words.ends_with(", at up to 4 °/s"),
        "{}",
        asking.words
    );
    bench.desk.decide(id, true);
    let result = running.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
    assert_eq!(
        result.structured_content.expect("an answer")["speed_deg_s"],
        4.0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_never_go_faster_than_the_operators_limit() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));
    let planned = call(&agent, "plan", Value::Object(arguments))
        .await
        .structured_content
        .expect("a plan");
    let number = planned["plan"].as_u64().expect("a number");
    let running = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "run_plan",
                json!({ "plan": number, "speed_deg_s": 170 }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    assert!(
        bench.desk.asking()[0].words.ends_with(", at up to 10 °/s"),
        "{}",
        bench.desk.asking()[0].words
    );
    bench.desk.decide(id, true);
    let result = running.await.expect("the call ran");

    assert_eq!(
        result.structured_content.expect("an answer")["speed_deg_s"],
        10.0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_refuse_a_speed_that_is_no_speed_without_asking() {
    let bench = bench_with(FRAMED_ARM).await;
    let agent = bench.agent().await;

    let result = call(&agent, "run_plan", json!({ "plan": 1, "speed_deg_s": 0 })).await;

    assert!(failed(&result));
    assert!(text(&result).contains("speed limit"), "{}", text(&result));
    assert!(bench.desk.asking().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_plan_and_its_run_should_be_written_down_as_the_agents() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut command = bench.along_y();
    command.insert("do".to_owned(), json!("arm_pose"));
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "arm1", "command": command }),
            )
            .await
        })
    };
    let id = bench.asked().await;
    bench.desk.decide(id, true);
    moving.await.expect("the call ran");

    let who: Vec<String> = bench
        .connector
        .plan_events(0)
        .into_iter()
        .map(|event| match event.what {
            disrupt_machine::PlanHappened::Made(plan) => plan.by.clone(),
            disrupt_machine::PlanHappened::Run(run) => run.by,
        })
        .collect();

    assert_eq!(who, ["Test agent", "Test agent", "Test agent"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_planned_move_should_not_move_the_arm() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut command = bench.along_y();
    command.insert("do".to_owned(), json!("arm_pose"));
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "arm1", "command": command }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    bench.desk.decide(id, false);
    let result = moving.await.expect("the call ran");

    assert_eq!(text(&result), "Not done: the operator refused.");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_refuse_a_plan_never_made_without_asking() {
    let bench = bench_with(FRAMED_ARM).await;
    let agent = bench.agent().await;

    let result = call(&agent, "run_plan", json!({ "plan": 999 })).await;

    assert!(failed(&result));
    assert_eq!(
        text(&result),
        "no plan 999 is kept for this machine; plan the move again"
    );
    assert!(bench.desk.asking().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn planning_should_go_on_while_agents_are_held() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = bench.agent().await;
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));
    bench.desk.hold();

    let result = call(&agent, "plan", Value::Object(arguments)).await;

    assert!(!failed(&result), "{}", text(&result));
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn run_plan_should_be_refused_while_agents_are_held() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    bench.arm_at(&BENT).await;
    let agent = bench.agent().await;
    let mut arguments = bench.along_y();
    arguments.insert("component".to_owned(), json!("arm1"));
    let planned = call(&agent, "plan", Value::Object(arguments))
        .await
        .structured_content
        .expect("a plan");
    operator_stop(&bench).await;

    let result = call(&agent, "run_plan", json!({ "plan": planned["plan"] })).await;

    assert!(failed(&result));
    assert!(
        text(&result).contains("pressed Stop at"),
        "{}",
        text(&result)
    );
    assert!(
        bench.desk.asking().is_empty(),
        "a held move is not asked about"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_arm_pose_should_be_neither_planned_nor_run_while_agents_are_held() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    bench.arm_at(&BENT).await;
    let agent = bench.agent().await;
    let mut command = bench.along_y();
    command.insert("do".to_owned(), json!("arm_pose"));
    operator_stop(&bench).await;

    let result = call(
        &agent,
        "control",
        json!({ "component": "arm1", "command": command }),
    )
    .await;

    assert!(
        text(&result).contains("pressed Stop at"),
        "{}",
        text(&result)
    );
    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 10);
    let refused = calls
        .iter()
        .find(|c| c.tool == "control")
        .expect("recorded");
    assert_eq!(refused.plan, None, "nothing was planned");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

/// A plan the operator allows just before pressing Stop has been let through but not
/// yet placed among the machine's stops; it must be held all the same. On one thread,
/// nothing runs between the answer and the Stop, so the order is certain.
#[tokio::test(flavor = "current_thread")]
async fn a_plan_allowed_just_before_stop_should_be_held() {
    let bench = bench_with(FRAMED_ARM).await;
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    let mut command = bench.along_y();
    command.insert("do".to_owned(), json!("arm_pose"));
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "arm1", "command": command }),
            )
            .await
        })
    };
    let id = bench.asked().await;

    bench.desk.decide(id, true);
    bench.desk.hold();

    let result = moving.await.expect("the call ran");
    assert!(failed(&result));
    assert!(
        text(&result).contains("pressed Stop at"),
        "{}",
        text(&result)
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        close(&bench.joints().expect("read"), &BENT),
        "the arm moved"
    );
}

/// viam-server's simulated UR5e, which turns its joints at 0.3 rad/s and stops when told.
const SLOW_ARM: &str = r#"[
    { "name": "arm1", "api": "rdk:component:arm", "model": "rdk:builtin:simulated",
      "attributes": { "arm-model": "ur5e", "speed": 0.3, "simulate-time": true },
      "frame": { "parent": "world" } }
]"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_running_when_the_operator_presses_stop_should_be_stopped() {
    let bench = bench_with(SLOW_ARM).await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    bench.arm_at(&BENT).await;
    let agent = Arc::new(bench.agent().await);
    // About 48° of the base's turn, nearly three seconds at this speed.
    let mut command = bench.along_y_by(600.0);
    command.insert("do".to_owned(), json!("arm_pose"));
    let moving = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "arm1", "command": command }),
            )
            .await
        })
    };
    // An agent's first run on a machine is asked about, whatever the rule.
    let id = bench.asked().await;
    bench.desk.decide(id, true);
    assert!(
        eventually(SOON, || bench
            .joints()
            .is_some_and(|read| !close(&read, &BENT)))
        .await,
        "the plan never started"
    );

    // The operator's Stop, as the data link presses it: agents held, then the machine
    // stopped through the app's own connection.
    bench.desk.hold();
    bench.connector.stop_all().await.expect("stops");

    let result = tokio::time::timeout(SOON, moving)
        .await
        .expect("the run ends once stopped")
        .expect("the call ran");
    assert_eq!(text(&result), "MoveThroughJointPositions was stopped");
    let (calls, _) = bench.desk.calls(i64::MIN, i64::MAX, 10);
    let plan = calls
        .iter()
        .find(|c| c.tool == "control")
        .and_then(|c| c.plan)
        .and_then(|plan| bench.connector.planned(plan))
        .expect("the plan is kept");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let stopped_at = bench.joints().expect("read");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        close(&bench.joints().expect("read"), &stopped_at),
        "still moving"
    );
    let last = plan.steps.last().expect("a last step");
    assert!(
        (stopped_at[0] - last[0]).abs() > 5.0,
        "the arm reached the goal: {stopped_at:?}"
    );
}

/// A humanoid as the G1 driver's fragment has it, with the access service so the app
/// can read each component's model (`modules/robot/simhumanoid`).
const HUMANOID: &str = r#"[
    { "name": "body", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-body",
      "frame": { "parent": "world" } },
    { "name": "left-arm", "api": "rdk:component:arm", "model": "disrupt:sim:humanoid-arm",
      "attributes": { "side": "left" }, "frame": { "parent": "body" } },
    { "name": "mode", "api": "rdk:component:switch", "model": "disrupt:sim:humanoid-mode" },
    { "name": "g1", "api": "rdk:component:generic", "model": "disrupt:sim:humanoid" }
]"#;

async fn humanoid() -> Bench {
    let bench = bench_of(FakeMachine::start_with_access(HUMANOID)).await;
    assert!(
        eventually(Duration::from_secs(30), || bench
            .connector
            .status()
            .resources
            .iter()
            .any(|r| r.name == "mode" && r.model.is_some()))
        .await,
        "the models were never read"
    );
    bench
}

#[tokio::test(flavor = "multi_thread")]
async fn damp_should_be_put_to_the_operator_though_moves_are_allowed() {
    let bench = humanoid().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = Arc::new(bench.agent().await);
    let setting = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "control",
                json!({ "component": "mode", "command": { "do": "switch_set", "position": 1 } }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    let asking = bench.desk.asking().remove(0);
    assert!(
        asking.outcome.starts_with(disrupt_agent::DROPS_ROBOT),
        "{}",
        asking.outcome
    );
    assert!(asking.outcome.contains("gantry"), "{}", asking.outcome);
    assert!(bench.desk.decide(id, true));
    let result = setting.await.expect("the call ran");

    assert!(!failed(&result), "{}", text(&result));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropping_do_command_refused_by_the_operator_should_not_reach_the_robot() {
    let bench = humanoid().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = Arc::new(bench.agent().await);
    let sending = {
        let agent = Arc::clone(&agent);
        tokio::spawn(async move {
            call(
                &agent,
                "do_command",
                json!({ "component": "g1", "command": { "command": "try_fsm" } }),
            )
            .await
        })
    };

    let id = bench.asked().await;
    bench.desk.decide(id, false);
    let result = sending.await.expect("the call ran");

    assert!(failed(&result));
    let taken = bench
        .connector
        .do_command("g1", &json!({ "taken": true }))
        .await
        .expect("taken");
    assert_eq!(taken["taken"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_should_not_move_a_read_only_arm() {
    let bench = humanoid().await;
    bench.desk.set_rule(Group::Move, Rule::Allow);
    let agent = bench.agent().await;
    let machine = call(&agent, "machine", json!({})).await;
    let listed = machine.structured_content.expect("the machine");
    let body = listed["components"]
        .as_array()
        .expect("components")
        .iter()
        .find(|c| c["name"] == "body")
        .expect("the body is listed")
        .clone();
    assert_eq!(body["read_only"], true, "{body}");
    assert_eq!(body["model"], "disrupt:sim:humanoid-body");

    let result = call(
        &agent,
        "control",
        json!({ "component": "body", "command": { "do": "arm_joints", "positions": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] } }),
    )
    .await;

    assert!(failed(&result));
    assert!(
        text(&result).contains("only says where its joints are"),
        "{}",
        text(&result)
    );
}
