//! Reading limits from programs that stand in for `claude` and `codex`, over real
//! pipes: shell scripts that answer as each agent's protocol does.

// The helpers that write the stand-ins are test code too.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use disrupt_usage_limits::{Agent, Limits, LimitsError, claude, codex, read};
use tempfile::TempDir;

const SOON: Duration = Duration::from_secs(10);

/// Writes an executable shell script called `name` into `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Writes `line` into a file of `dir` for a script to `cat`, so its JSON needs no
/// quoting in the shell.
fn line(dir: &Path, name: &str, line: &serde_json::Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("{line}\n")).unwrap();
    path
}

fn fixture(name: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A `claude` that answers `initialize` and then `get_usage` with `usage`, and writes
/// the arguments it was started with into `args`.
fn fake_claude(dir: &Path, usage: &serde_json::Value) -> PathBuf {
    let init = line(
        dir,
        "init.json",
        &serde_json::json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": "init", "response": {"commands": []},
        }}),
    );
    let usage = line(
        dir,
        "usage.json",
        &serde_json::json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": "usage", "response": usage,
        }}),
    );
    let args = dir.join("args");
    script(
        dir,
        "claude",
        &format!(
            r#"for a in "$@"; do printf '[%s]\n' "$a"; done > '{args}'
echo '{{"type":"system","subtype":"hook_started"}}'
while IFS= read -r line; do
  case "$line" in
    *'"request_id":"init"'*) cat '{init}' ;;
    *'"request_id":"usage"'*) cat '{usage}' ;;
  esac
done
"#,
            args = args.display(),
            init = init.display(),
            usage = usage.display(),
        ),
    )
}

/// A `codex app-server` that answers `initialize`, and `account/rateLimits/read` with
/// `answer` (a whole message but for its id) only once told `initialized`.
fn fake_codex(dir: &Path, answer: &serde_json::Value) -> PathBuf {
    let mut answer = answer.clone();
    answer["id"] = 2.into();
    let answer = line(dir, "limits.json", &answer);
    script(
        dir,
        "codex",
        &format!(
            r#"[ "$1" = app-server ] || exit 2
ready=no
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{{"id":1,"result":{{"userAgent":"codex/0.172.0"}}}}' ;;
    *'"method":"initialized"'*) ready=yes ;;
    *'"method":"account/rateLimits/read"'*)
      [ "$ready" = yes ] && cat '{answer}' || echo '{{"id":2,"error":{{"code":-32002,"message":"not initialized"}}}}' ;;
  esac
done
"#,
            answer = answer.display(),
        ),
    )
}

#[tokio::test]
async fn claude_should_give_its_windows_through_its_control_protocol() {
    let dir = TempDir::new().unwrap();
    let program = fake_claude(dir.path(), &fixture("claude_get_usage.json"));
    let read = claude::ask(&program, SOON).await.unwrap();
    let labels: Vec<_> = read.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(labels, ["Session", "Weekly", "Weekly · Fable"]);
    assert_eq!(read.plan.as_deref(), Some("team"));
}

#[tokio::test]
async fn claude_should_be_started_with_the_persons_hooks_and_mcp_servers_off() {
    let dir = TempDir::new().unwrap();
    let program = fake_claude(dir.path(), &fixture("claude_get_usage.json"));
    claude::ask(&program, SOON).await.unwrap();
    let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
    let expected: String = claude::ARGS.iter().map(|a| format!("[{a}]\n")).collect();
    assert_eq!(args, expected);
}

#[tokio::test]
async fn claude_should_pass_on_an_error_it_answers_with() {
    let dir = TempDir::new().unwrap();
    let error = line(
        dir.path(),
        "error.json",
        &serde_json::json!({"type": "control_response", "response": {
            "subtype": "error", "request_id": "usage", "error": "Unknown subtype: get_usage",
        }}),
    );
    let program = script(
        dir.path(),
        "claude",
        &format!(
            "while IFS= read -r line; do cat '{}'; done\n",
            error.display()
        ),
    );
    assert_eq!(
        claude::ask(&program, SOON).await,
        Err(LimitsError::Refused {
            program: "claude",
            reason: "Unknown subtype: get_usage".into(),
        })
    );
}

#[tokio::test]
async fn claude_should_say_what_it_wrote_when_it_stops_without_answering() {
    let dir = TempDir::new().unwrap();
    let program = script(
        dir.path(),
        "claude",
        "echo 'Invalid API key · Please run /login' >&2\nexit 1\n",
    );
    assert_eq!(
        claude::ask(&program, SOON).await,
        Err(LimitsError::Stopped {
            program: "claude",
            said: Some("Invalid API key · Please run /login".into()),
        })
    );
}

#[tokio::test]
async fn claude_should_be_given_up_on_when_it_does_not_answer_in_time() {
    let dir = TempDir::new().unwrap();
    let program = script(
        dir.path(),
        "claude",
        "while IFS= read -r line; do :; done\n",
    );
    let started = std::time::Instant::now();
    let read = claude::ask(&program, Duration::from_millis(300)).await;
    assert_eq!(
        read,
        Err(LimitsError::NoAnswer {
            program: "claude",
            seconds: 1,
        })
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn codex_should_give_its_windows_once_initialized() {
    let dir = TempDir::new().unwrap();
    let program = fake_codex(
        dir.path(),
        &serde_json::json!({"result": fixture("codex_rate_limits.json")}),
    );
    let read = codex::ask(&program, SOON).await.unwrap();
    let used: Vec<_> = read.windows.iter().map(|w| w.used_percent).collect();
    assert_eq!(used, [28.0, 64.5]);
}

#[tokio::test]
async fn codex_should_say_a_sign_in_without_chatgpt_has_no_limits() {
    let dir = TempDir::new().unwrap();
    let program = fake_codex(
        dir.path(),
        &serde_json::json!({"error": {
            "code": -32600,
            "message": "chatgpt authentication required to read rate limits",
        }}),
    );
    assert_eq!(
        codex::ask(&program, SOON).await,
        Err(LimitsError::NoLimits(
            "Codex is not signed in with ChatGPT, so it has no usage limits"
        ))
    );
}

#[tokio::test]
async fn read_should_say_where_it_looked_when_there_is_no_program() {
    let usage = read(Agent::Codex, None, SOON).await;
    assert!(usage.windows.is_empty());
    assert_eq!(
        usage.problem.as_deref(),
        Some(
            "`codex` was not found on the PATH, in ~/.local/bin, /opt/homebrew/bin or /usr/local/bin"
        )
    );
}

#[tokio::test]
async fn read_should_say_why_a_program_would_not_start() {
    let dir = TempDir::new().unwrap();
    let usage = read(Agent::Claude, Some(dir.path().join("gone")), SOON).await;
    let problem = usage.problem.unwrap_or_default();
    assert!(
        problem.starts_with("`claude` could not be started: "),
        "{problem}"
    );
}

/// Limits reading stand-ins that count how many times each was started.
fn counting(dir: &Path, fresh_for: Duration) -> Limits {
    let count = dir.join("count");
    let usage = fixture("claude_get_usage.json");
    fake_claude(dir, &usage);
    let fake = dir.join("claude");
    let counted = script(
        dir,
        "counted-claude",
        &format!(
            "echo started >> '{}'\nexec '{}' \"$@\"\n",
            count.display(),
            fake.display()
        ),
    );
    Limits::new(
        move |agent| (agent == Agent::Claude).then(|| counted.clone()),
        SOON,
        fresh_for,
    )
}

fn starts(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("count"))
        .unwrap_or_default()
        .lines()
        .count()
}

#[tokio::test]
async fn limits_should_ask_again_only_once_the_last_read_is_stale() {
    let dir = TempDir::new().unwrap();
    let limits = counting(dir.path(), Duration::from_millis(400));
    let first = limits.read().await;
    let second = limits.read().await;
    assert_eq!(first, second);
    assert_eq!(starts(dir.path()), 1);
    tokio::time::sleep(Duration::from_millis(500)).await;
    limits.read().await;
    assert_eq!(starts(dir.path()), 2);
}

#[tokio::test]
async fn limits_should_share_one_read_between_callers_asking_at_once() {
    let dir = TempDir::new().unwrap();
    let limits = counting(dir.path(), Duration::from_secs(60));
    let (a, b) = tokio::join!(limits.read(), limits.read());
    assert_eq!(a, b);
    assert_eq!(starts(dir.path()), 1);
}

#[tokio::test]
async fn limits_should_give_every_agent_in_order_with_a_problem_for_one_missing() {
    let dir = TempDir::new().unwrap();
    let limits = counting(dir.path(), Duration::from_secs(60));
    let read = limits.read().await;
    let agents: Vec<_> = read.iter().map(|u| u.agent).collect();
    assert_eq!(agents, Agent::ALL);
    assert_eq!(read[0].problem, None);
    assert_eq!(read[0].windows.len(), 3);
    assert!(read[1].problem.is_some());
}
