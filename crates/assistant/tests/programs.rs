//! Conversations with programs that stand in for `claude` and `codex`, over real
//! pipes: shell scripts that answer as each agent's protocol does, calling a tool on
//! the way.

// The helpers that write the stand-ins are test code too.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use disrupt_assistant::{Agent, AssistantError, Conversation, Event, Model, Toolbox, models_at};
use serde_json::{Map, Value, json};
use tempfile::TempDir;

/// Tools that answer every call with the caller's and the tool's names.
struct Named;

impl Toolbox for Named {
    fn list(&self) -> Vec<Value> {
        vec![json!({"name": "machine", "description": "Look", "inputSchema": {"type": "object"}})]
    }

    fn instructions(&self) -> &'static str {
        "Call machine first."
    }

    fn call(
        &self,
        agent: &'static str,
        name: String,
        _arguments: Map<String, Value>,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'static>> {
        Box::pin(async move {
            json!({
                "content": [{"type": "text", "text": format!("{agent} called {name}")}],
                "structuredContent": {"components": 2},
            })
        })
    }
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A `claude` that, asked anything, calls `machine` and then answers.
const CLAUDE: &str = r#"while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"control_response","response":{"subtype":"success","request_id":"disrupt-1","response":{}}}' ;;
    *'"type":"user"'*) echo '{"type":"control_request","request_id":"t1","request":{"subtype":"mcp_message","server_name":"disrupt","message":{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"machine","arguments":{}}}}}' ;;
    *'"request_id":"t1"'*)
      echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Two "}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"motors."}}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":"Two motors."}' ;;
  esac
done
"#;

/// A `codex app-server` that, asked anything, calls `machine` and then answers.
const CODEX: &str = r#"[ "$1" = app-server ] || exit 2
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{"id":1,"result":{}}' ;;
    *'"method":"thread/start"'*) echo '{"id":2,"result":{"thread":{"id":"t1"}}}' ;;
    *'"method":"turn/start"'*)
      echo '{"id":3,"result":{"turn":{"id":"u1","status":"inProgress"}}}'
      echo '{"id":50,"method":"item/tool/call","params":{"callId":"c","threadId":"t1","turnId":"u1","tool":"machine","arguments":{}}}' ;;
    *'"id":50'*)
      echo '{"method":"item/agentMessage/delta","params":{"delta":"Two "}}'
      echo '{"method":"item/agentMessage/delta","params":{"delta":"motors."}}'
      echo '{"method":"turn/completed","params":{"turn":{"id":"u1","status":"completed"}}}' ;;
  esac
done
"#;

/// Every event until the answer is done or the conversation ends.
async fn until_done(conversation: &Conversation, mut after: usize) -> Vec<Event> {
    let mut events = Vec::new();
    let reading = async {
        loop {
            let read = conversation.read(after).await;
            after = read.next;
            let finished = read
                .events
                .iter()
                .any(|e| matches!(e, Event::Done { .. } | Event::Ended { .. }));
            events.extend(read.events);
            if finished {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), reading)
        .await
        .expect("the answer did not end in time");
    events
}

fn answer(name: &str) -> Vec<Event> {
    vec![
        Event::Said {
            text: "What is on the machine?".into(),
        },
        Event::Tool {
            call: 1,
            name: "machine".into(),
            arguments: json!({}),
        },
        Event::ToolDone {
            call: 1,
            ok: true,
            text: format!("{name} called machine"),
            data: Some(json!({"components": 2})),
            pictures: Vec::new(),
        },
        Event::Text {
            text: "Two ".into(),
        },
        Event::Text {
            text: "motors.".into(),
        },
        Event::Done {
            stopped: false,
            error: None,
        },
    ]
}

#[tokio::test]
async fn claude_should_call_a_tool_in_process_and_answer() {
    let dir = TempDir::new().unwrap();
    let program = script(dir.path(), "claude", CLAUDE);
    let conversation =
        Conversation::start_at(Agent::Claude, &program, None, Arc::new(Named)).unwrap();
    conversation.say("What is on the machine?").unwrap();
    assert_eq!(until_done(&conversation, 0).await, answer("Claude Code"));
}

#[tokio::test]
async fn codex_should_call_a_dynamic_tool_and_answer() {
    let dir = TempDir::new().unwrap();
    let program = script(dir.path(), "codex", CODEX);
    let conversation =
        Conversation::start_at(Agent::Codex, &program, None, Arc::new(Named)).unwrap();
    conversation.say("What is on the machine?").unwrap();
    assert_eq!(until_done(&conversation, 0).await, answer("Codex"));
}

#[tokio::test]
async fn a_conversation_should_take_a_second_question_after_the_first_answer() {
    let dir = TempDir::new().unwrap();
    let program = script(dir.path(), "codex", CODEX);
    let conversation =
        Conversation::start_at(Agent::Codex, &program, None, Arc::new(Named)).unwrap();
    conversation.say("What is on the machine?").unwrap();
    let first = until_done(&conversation, 0).await;
    conversation.say("And now?").unwrap();
    let second = until_done(&conversation, first.len()).await;
    assert!(matches!(
        second.last(),
        Some(Event::Done { error: None, .. })
    ));
}

#[tokio::test]
async fn say_should_be_refused_while_the_assistant_answers() {
    let dir = TempDir::new().unwrap();
    // Takes what it is told and never answers.
    let program = script(
        dir.path(),
        "claude",
        "while IFS= read -r line; do :; done\n",
    );
    let conversation =
        Conversation::start_at(Agent::Claude, &program, None, Arc::new(Named)).unwrap();
    conversation.say("one").unwrap();
    assert_eq!(conversation.say("two"), Err(AssistantError::Busy));
}

#[tokio::test]
async fn a_program_that_stops_should_end_the_conversation_with_what_it_said() {
    let dir = TempDir::new().unwrap();
    let program = script(
        dir.path(),
        "claude",
        "echo 'Not logged in · Please run /login' >&2\nexit 1\n",
    );
    let conversation =
        Conversation::start_at(Agent::Claude, &program, None, Arc::new(Named)).unwrap();
    assert_eq!(
        until_done(&conversation, 0).await,
        [Event::Ended {
            reason: "Claude Code stopped: Not logged in · Please run /login".into()
        }]
    );
    assert!(conversation.has_ended());
    assert!(matches!(
        conversation.say("hello"),
        Err(AssistantError::Ended(_))
    ));
}

#[tokio::test]
async fn close_should_end_the_program() {
    let dir = TempDir::new().unwrap();
    let pid = dir.path().join("pid");
    let program = script(
        dir.path(),
        "claude",
        &format!(
            "echo $$ > '{}'\nwhile IFS= read -r line; do :; done\n",
            pid.display()
        ),
    );
    let conversation =
        Conversation::start_at(Agent::Claude, &program, None, Arc::new(Named)).unwrap();
    while std::fs::read_to_string(&pid)
        .unwrap_or_default()
        .trim()
        .is_empty()
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    conversation.close();
    assert_eq!(
        until_done(&conversation, 0).await,
        [Event::Ended {
            reason: "closed".into()
        }]
    );
    // Gone once it has been ended: `kill -0` finds no such process.
    let gone = async {
        loop {
            let pid = std::fs::read_to_string(&pid).unwrap_or_default();
            let alive = std::process::Command::new("kill")
                .args(["-0", pid.trim()])
                .status()
                .is_ok_and(|s| s.success());
            if !alive {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), gone)
        .await
        .expect("the program was still running");
}

#[tokio::test]
async fn start_should_say_why_a_program_would_not_start() {
    let dir = TempDir::new().unwrap();
    let started = Conversation::start_at(
        Agent::Codex,
        &dir.path().join("gone"),
        None,
        Arc::new(Named),
    );
    assert!(matches!(
        started,
        Err(AssistantError::Start {
            program: "codex",
            ..
        })
    ));
}

/// A `claude` that says which models it offers when asked to `initialize`, and
/// records what it was started with.
fn claude_with_models(dir: &Path) -> PathBuf {
    let args = dir.join("args");
    script(
        dir,
        "claude",
        &format!(
            r#"echo "$@" >> '{}'
while IFS= read -r line; do
  case "$line" in
    *'"request_id":"models"'*) echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"models","response":{{"models":[{{"value":"default","resolvedModel":"claude-o","displayName":"Default"}},{{"value":"opus","resolvedModel":"claude-o","displayName":"Opus","description":"Deep"}},{{"value":"haiku","resolvedModel":"claude-h","displayName":"Haiku","description":"Quick"}}]}}}}}}' ;;
    *'"subtype":"initialize"'*) echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"disrupt-1","response":{{}}}}}}' ;;
    *'"subtype":"set_model"'*) echo "$line" >> '{}' ;;
    *'"type":"user"'*)
      echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"thinking_delta","thinking":"Look first."}}}}}}'
      echo '{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"Done."}}}}}}'
      echo '{{"type":"result","subtype":"success","is_error":false,"result":"Done."}}' ;;
  esac
done
"#,
            args.display(),
            args.display()
        ),
    )
}

#[tokio::test]
async fn models_at_should_list_the_models_claude_code_offers() {
    let dir = TempDir::new().unwrap();
    let program = claude_with_models(dir.path());
    let listed = models_at(Agent::Claude, &program).await.unwrap();
    assert_eq!(
        listed,
        [
            Model {
                id: "opus".into(),
                name: "Opus".into(),
                description: "Deep".into(),
                default: true,
            },
            Model {
                id: "haiku".into(),
                name: "Haiku".into(),
                description: "Quick".into(),
                default: false,
            },
        ]
    );
}

#[tokio::test]
async fn models_at_should_list_the_models_codex_offers() {
    let dir = TempDir::new().unwrap();
    let program = script(
        dir.path(),
        "codex",
        r#"[ "$1" = app-server ] || exit 2
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) echo '{"id":1,"result":{}}' ;;
    *'"method":"model/list"'*) echo '{"id":2,"result":{"data":[{"id":"a","model":"gpt-a","displayName":"GPT-A","description":"Fast","hidden":false,"isDefault":true}]}}' ;;
  esac
done
"#,
    );
    let listed = models_at(Agent::Codex, &program).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "gpt-a");
    assert!(listed[0].default);
}

#[tokio::test]
async fn models_at_should_say_why_when_the_program_goes_without_answering() {
    let dir = TempDir::new().unwrap();
    let program = script(dir.path(), "codex", "echo 'not signed in' >&2\nexit 1\n");
    assert!(matches!(
        models_at(Agent::Codex, &program).await,
        Err(AssistantError::Models { program: "Codex", reason }) if reason.contains("not signed in")
    ));
}

#[tokio::test]
async fn claude_should_start_on_the_model_chosen_think_and_change_model() {
    let dir = TempDir::new().unwrap();
    let program = claude_with_models(dir.path());
    let conversation =
        Conversation::start_at(Agent::Claude, &program, Some("haiku"), Arc::new(Named)).unwrap();
    conversation.say("Look").unwrap();
    let events = until_done(&conversation, 0).await;
    assert_eq!(
        events[1],
        Event::Thinking {
            text: "Look first.".into()
        }
    );
    conversation.set_model("opus").unwrap();
    let recorded = dir.path().join("args");
    let changed = async {
        loop {
            let said = std::fs::read_to_string(&recorded).unwrap_or_default();
            if said.contains(r#""model":"opus""#) {
                break said;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let said = tokio::time::timeout(Duration::from_secs(5), changed)
        .await
        .expect("the model was not changed");
    assert!(said.contains("--model haiku"));
}
