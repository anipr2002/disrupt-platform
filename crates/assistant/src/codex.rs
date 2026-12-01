//! Codex, started as `codex app-server` speaking JSON-RPC, one message a line.
//!
//! After `initialize` (asking for its experimental API) and `initialized`, one
//! ephemeral thread is started with this app's tools as dynamic tools, which Codex
//! calls back with `item/tool/call` requests, and with no environment, so it has no
//! shell or files to work with. Each thing the person says starts a turn
//! (`turn/start`); the answer comes as `item/agentMessage/delta` notifications, the
//! summary of its reasoning as `item/reasoning/summaryTextDelta`, and `turn/completed`
//! ends it. Stopping is `turn/interrupt`. The model chosen goes with `thread/start`, and
//! with each `turn/start` once it is changed. Anything Codex asks to be approved is
//! declined.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::talk::{Ctx, Flow, Protocol};
use crate::{Event, PROMPT};

/// What `codex` is started with.
pub(crate) const ARGS: [&str; 1] = ["app-server"];

/// What a request sent to Codex was, to read its answer by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Initialize,
    ThreadStart,
    TurnStart,
    Other,
}

/// Where a conversation with Codex stands.
#[derive(Default)]
pub(crate) struct Codex {
    /// The id the next request is sent with.
    next: u64,
    asked: HashMap<u64, Asked>,
    /// The thread, once Codex has started it.
    thread: Option<String>,
    /// What was said before the thread started.
    waiting: Vec<String>,
    /// The turn under way, once Codex has said its id.
    turn: Option<String>,
    /// Whether the person asked to stop a turn whose id is not known yet.
    stop_when_started: bool,
    /// The model chosen, or none for Codex's own default.
    model: Option<String>,
}

impl Codex {
    /// A conversation on `model`, or on Codex's own default.
    pub(crate) fn on(model: Option<String>) -> Self {
        Self {
            model,
            ..Self::default()
        }
    }

    fn request(&mut self, ctx: &Ctx, asked: Asked, method: &str, params: Value) {
        self.next += 1;
        self.asked.insert(self.next, asked);
        ctx.send(&json!({"id": self.next, "method": method, "params": params}));
    }

    fn start_turn(&mut self, ctx: &Ctx, thread: &str, text: String) {
        let mut params = json!({"threadId": thread, "input": [{"type": "text", "text": text}]});
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        self.request(ctx, Asked::TurnStart, "turn/start", params);
    }

    fn interrupt(&mut self, ctx: &Ctx) {
        if let (Some(thread), Some(turn)) = (self.thread.clone(), self.turn.clone()) {
            self.request(
                ctx,
                Asked::Other,
                "turn/interrupt",
                json!({"threadId": thread, "turnId": turn}),
            );
        }
    }

    fn answered(&mut self, ctx: &Ctx, id: u64, message: &Value) -> Flow {
        let error = message["error"]["message"].as_str().map(str::to_owned);
        let result = &message["result"];
        match self.asked.remove(&id) {
            Some(Asked::Initialize) => match error {
                Some(error) => return Flow::End(format!("Codex would not start: {error}")),
                None => {
                    ctx.send(&json!({"method": "initialized"}));
                    let tools: Vec<Value> = ctx.toolbox.list().iter().map(dynamic_tool).collect();
                    let instructions = format!("{PROMPT}\n\n{}", ctx.toolbox.instructions());
                    let mut params = json!({
                        "cwd": std::env::temp_dir(),
                        "ephemeral": true,
                        "approvalPolicy": "never",
                        "sandbox": "read-only",
                        "environments": [],
                        "developerInstructions": instructions,
                        "dynamicTools": tools,
                    });
                    if let Some(model) = &self.model {
                        params["model"] = json!(model);
                    }
                    self.request(ctx, Asked::ThreadStart, "thread/start", params);
                }
            },
            Some(Asked::ThreadStart) => {
                if let Some(error) = error {
                    return Flow::End(format!("Codex would not start a conversation: {error}"));
                }
                let Some(thread) = result["thread"]["id"].as_str().map(str::to_owned) else {
                    return Flow::End("Codex started a conversation without an id".to_owned());
                };
                for text in std::mem::take(&mut self.waiting) {
                    self.start_turn(ctx, &thread, text);
                }
                self.thread = Some(thread);
            }
            Some(Asked::TurnStart) => match error {
                Some(error) => ctx.push(Event::Done {
                    stopped: false,
                    error: Some(error),
                }),
                None => {
                    // The turn may already have ended, reported before this answer.
                    if result["turn"]["status"] == "inProgress" {
                        self.turn = result["turn"]["id"].as_str().map(str::to_owned);
                        if std::mem::take(&mut self.stop_when_started) {
                            self.interrupt(ctx);
                        }
                    }
                }
            },
            Some(Asked::Other) | None => {}
        }
        Flow::Go
    }

    /// Answers a request Codex sent.
    fn asked_of_us(ctx: &Ctx, id: Value, method: &str, params: &Value) {
        let reply = {
            let id = id.clone();
            move |result: Value| json!({"id": id, "result": result})
        };
        match method {
            "item/tool/call" => {
                let name = params["tool"].as_str().unwrap_or_default().to_owned();
                let arguments = params["arguments"].clone();
                ctx.run_tool(name, arguments, move |answer| reply(tool_output(&answer)));
            }
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                ctx.send(&reply(json!({"decision": "decline"})));
            }
            "execCommandApproval" | "applyPatchApproval" => {
                ctx.send(&reply(json!({"decision": "denied"})));
            }
            _ => ctx.send(&json!({"id": id, "error": {
                "code": -32601,
                "message": format!("Disrupt does not answer {method}"),
            }})),
        }
    }
}

/// An MCP tool, as Codex takes a dynamic one.
fn dynamic_tool(tool: &Value) -> Value {
    json!({
        "type": "function",
        "name": tool["name"],
        "description": tool["description"].as_str().unwrap_or_default(),
        "inputSchema": tool["inputSchema"],
    })
}

/// MCP's answer to a tool call, as Codex takes a dynamic tool's: text as text, and
/// pictures as data URLs.
fn tool_output(answer: &Value) -> Value {
    let items: Vec<Value> = answer["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| match item["type"].as_str() {
            Some("text") => Some(json!({"type": "inputText", "text": item["text"]})),
            Some("image") => Some(json!({
                "type": "inputImage",
                "imageUrl": format!(
                    "data:{};base64,{}",
                    item["mimeType"].as_str().unwrap_or("image/png"),
                    item["data"].as_str().unwrap_or_default()
                ),
            })),
            _ => None,
        })
        .collect();
    json!({"contentItems": items, "success": answer["isError"] != true})
}

impl Protocol for Codex {
    fn begin(&mut self, ctx: &Ctx) {
        self.request(
            ctx,
            Asked::Initialize,
            "initialize",
            json!({
                "clientInfo": {"name": "disrupt", "title": "Disrupt", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true},
            }),
        );
    }

    fn say(&mut self, ctx: &Ctx, text: String) {
        match self.thread.clone() {
            Some(thread) => self.start_turn(ctx, &thread, text),
            None => self.waiting.push(text),
        }
    }

    fn set_model(&mut self, _ctx: &Ctx, model: String) {
        self.model = Some(model);
    }

    fn stop(&mut self, ctx: &Ctx) {
        if self.turn.is_some() {
            self.interrupt(ctx);
        } else {
            self.stop_when_started = true;
        }
    }

    fn heard(&mut self, ctx: &Ctx, message: &Value) -> Flow {
        let method = message["method"].as_str();
        match (message.get("id"), method) {
            (Some(id), Some(method)) => {
                Self::asked_of_us(ctx, id.clone(), method, &message["params"])
            }
            (Some(id), None) => {
                if let Some(id) = id.as_u64() {
                    return self.answered(ctx, id, message);
                }
            }
            (None, Some("item/agentMessage/delta")) => {
                if let Some(text) = message["params"]["delta"].as_str() {
                    ctx.push(Event::Text {
                        text: text.to_owned(),
                    });
                }
            }
            (None, Some("item/reasoning/summaryTextDelta")) => {
                if let Some(text) = message["params"]["delta"].as_str() {
                    ctx.push(Event::Thinking {
                        text: text.to_owned(),
                    });
                }
            }
            (None, Some("turn/completed")) => {
                self.turn = None;
                self.stop_when_started = false;
                let turn = &message["params"]["turn"];
                let stopped = turn["status"] == "interrupted";
                let error = (turn["status"] == "failed").then(|| {
                    turn["error"]["message"]
                        .as_str()
                        .unwrap_or("the turn failed")
                        .to_owned()
                });
                ctx.push(Event::Done { stopped, error });
            }
            _ => {}
        }
        Flow::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Agent;
    use crate::talk::tests::{ctx, events, sent};

    /// A conversation through `initialize` and `thread/start`, with what it sent
    /// cleared.
    fn started() -> (Codex, Ctx, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (ctx, mut lines) = ctx(Agent::Codex);
        let mut codex = Codex::default();
        codex.begin(&ctx);
        codex.heard(&ctx, &json!({"id": 1, "result": {}}));
        codex.heard(&ctx, &json!({"id": 2, "result": {"thread": {"id": "t1"}}}));
        sent(&mut lines);
        (codex, ctx, lines)
    }

    #[test]
    fn begin_should_ask_for_the_experimental_api() {
        let (ctx, mut lines) = ctx(Agent::Codex);
        Codex::default().begin(&ctx);
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["method"], "initialize");
        assert_eq!(sent[0]["params"]["capabilities"]["experimentalApi"], true);
    }

    #[test]
    fn initialize_should_start_a_thread_with_the_tools_and_no_environment() {
        let (ctx, mut lines) = ctx(Agent::Codex);
        let mut codex = Codex::default();
        codex.begin(&ctx);
        sent(&mut lines);
        codex.heard(&ctx, &json!({"id": 1, "result": {}}));
        let sent = sent(&mut lines);
        assert_eq!(sent[0], json!({"method": "initialized"}));
        let params = &sent[1]["params"];
        assert_eq!(sent[1]["method"], "thread/start");
        assert_eq!(params["environments"], json!([]));
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["dynamicTools"][0]["name"], "machine");
        assert_eq!(params["dynamicTools"][0]["type"], "function");
        assert!(
            params["developerInstructions"]
                .as_str()
                .is_some_and(|i| i.ends_with("Call machine first."))
        );
    }

    #[test]
    fn a_model_chosen_should_go_with_the_thread_and_with_turns_once_changed() {
        let (ctx, mut lines) = ctx(Agent::Codex);
        let mut codex = Codex::on(Some("gpt-a".into()));
        codex.begin(&ctx);
        codex.heard(&ctx, &json!({"id": 1, "result": {}}));
        assert_eq!(sent(&mut lines)[2]["params"]["model"], "gpt-a");
        codex.heard(&ctx, &json!({"id": 2, "result": {"thread": {"id": "t1"}}}));
        codex.set_model(&ctx, "gpt-b".into());
        codex.say(&ctx, "hello".into());
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["method"], "turn/start");
        assert_eq!(sent[0]["params"]["model"], "gpt-b");
    }

    #[test]
    fn a_turn_should_name_no_model_when_none_was_chosen() {
        let (mut codex, ctx, mut lines) = started();
        codex.say(&ctx, "hello".into());
        assert_eq!(sent(&mut lines)[0]["params"].get("model"), None);
    }

    #[test]
    fn heard_should_pass_the_reasoning_summary_on_as_thinking() {
        let (mut codex, ctx, _lines) = started();
        codex.heard(
            &ctx,
            &json!({"method": "item/reasoning/summaryTextDelta", "params": {"delta": "Reading the arm"}}),
        );
        assert_eq!(
            events(&ctx),
            [Event::Thinking {
                text: "Reading the arm".into()
            }]
        );
    }

    #[test]
    fn heard_should_end_when_initialize_fails() {
        let (ctx, _lines) = ctx(Agent::Codex);
        let mut codex = Codex::default();
        codex.begin(&ctx);
        let flow = codex.heard(
            &ctx,
            &json!({"id": 1, "error": {"code": 1, "message": "no"}}),
        );
        assert_eq!(flow, Flow::End("Codex would not start: no".into()));
    }

    #[test]
    fn say_should_wait_for_the_thread() {
        let (ctx, mut lines) = ctx(Agent::Codex);
        let mut codex = Codex::default();
        codex.begin(&ctx);
        codex.say(&ctx, "hello".into());
        codex.heard(&ctx, &json!({"id": 1, "result": {}}));
        sent(&mut lines);
        codex.heard(&ctx, &json!({"id": 2, "result": {"thread": {"id": "t1"}}}));
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["method"], "turn/start");
        assert_eq!(sent[0]["params"]["threadId"], "t1");
        assert_eq!(sent[0]["params"]["input"][0]["text"], "hello");
    }

    #[test]
    fn heard_should_pass_message_deltas_on_and_end_the_turn() {
        let (mut codex, ctx, _lines) = started();
        codex.heard(
            &ctx,
            &json!({"method": "item/agentMessage/delta", "params": {"delta": "Two motors"}}),
        );
        codex.heard(
            &ctx,
            &json!({"method": "turn/completed", "params": {"turn": {"id": "u1", "status": "completed"}}}),
        );
        assert_eq!(
            events(&ctx),
            [
                Event::Text {
                    text: "Two motors".into()
                },
                Event::Done {
                    stopped: false,
                    error: None
                },
            ]
        );
    }

    #[test]
    fn heard_should_say_why_a_turn_failed() {
        let (mut codex, ctx, _lines) = started();
        codex.heard(
            &ctx,
            &json!({"method": "turn/completed", "params": {"turn": {
                "id": "u1", "status": "failed", "error": {"message": "Quota exceeded"},
            }}}),
        );
        assert_eq!(
            events(&ctx),
            [Event::Done {
                stopped: false,
                error: Some("Quota exceeded".into())
            }]
        );
    }

    #[test]
    fn stop_should_interrupt_the_turn_under_way() {
        let (mut codex, ctx, mut lines) = started();
        codex.say(&ctx, "go".into());
        let turn_start = sent(&mut lines)[0]["id"].as_u64().unwrap_or_default();
        codex.heard(
            &ctx,
            &json!({"id": turn_start, "result": {"turn": {"id": "u1", "status": "inProgress"}}}),
        );
        codex.stop(&ctx);
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["method"], "turn/interrupt");
        assert_eq!(sent[0]["params"], json!({"threadId": "t1", "turnId": "u1"}));
    }

    #[test]
    fn stop_should_wait_for_a_turns_id_before_interrupting_it() {
        let (mut codex, ctx, mut lines) = started();
        codex.say(&ctx, "go".into());
        let turn_start = sent(&mut lines)[0]["id"].as_u64().unwrap_or_default();
        codex.stop(&ctx);
        assert!(sent(&mut lines).is_empty());
        codex.heard(
            &ctx,
            &json!({"id": turn_start, "result": {"turn": {"id": "u1", "status": "inProgress"}}}),
        );
        assert_eq!(sent(&mut lines)[0]["method"], "turn/interrupt");
    }

    #[test]
    fn heard_should_say_an_interrupted_turn_was_stopped() {
        let (mut codex, ctx, _lines) = started();
        codex.heard(
            &ctx,
            &json!({"method": "turn/completed", "params": {"turn": {"id": "u1", "status": "interrupted"}}}),
        );
        assert_eq!(
            events(&ctx),
            [Event::Done {
                stopped: true,
                error: None
            }]
        );
    }

    #[tokio::test]
    async fn heard_should_run_a_dynamic_tool_call() {
        let (mut codex, ctx, mut lines) = started();
        codex.heard(
            &ctx,
            &json!({"id": 9, "method": "item/tool/call", "params": {
                "callId": "c1", "threadId": "t1", "turnId": "u1",
                "tool": "signals", "arguments": {"matching": "arm"},
            }}),
        );
        let line = lines.recv().await.unwrap_or_default();
        let reply: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        assert_eq!(
            reply,
            json!({"id": 9, "result": {"success": true, "contentItems": [
                {"type": "inputText", "text": r#"Codex signals {"matching":"arm"}"#},
            ]}})
        );
    }

    #[test]
    fn heard_should_decline_running_a_command() {
        let (mut codex, ctx, mut lines) = started();
        codex.heard(
            &ctx,
            &json!({"id": 4, "method": "item/commandExecution/requestApproval", "params": {}}),
        );
        assert_eq!(
            sent(&mut lines),
            [json!({"id": 4, "result": {"decision": "decline"}})]
        );
    }

    #[test]
    fn tool_output_should_send_pictures_as_data_urls() {
        let answer = json!({"content": [
            {"type": "image", "data": "AAAA", "mimeType": "image/jpeg"},
        ], "isError": false});
        assert_eq!(
            tool_output(&answer)["contentItems"][0],
            json!({"type": "inputImage", "imageUrl": "data:image/jpeg;base64,AAAA"})
        );
    }
}
