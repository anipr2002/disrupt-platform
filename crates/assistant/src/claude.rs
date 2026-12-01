//! Claude Code, started as `claude -p` reading and writing stream-json.
//!
//! The person's words go in as `user` messages; the answer comes back as
//! `stream_event`s carrying text and thinking deltas, and a `result` ends each one. The
//! model is chosen with `--model` and changed between answers with `set_model`. This app's tools
//! are an in-process MCP server named `disrupt`: declared in `--mcp-config` with type
//! `sdk` and named in `initialize`'s `sdkMcpServers`, so Claude Code sends its MCP
//! messages back over the control protocol as `mcp_message` requests, as the Agent SDK
//! does with its own servers. Claude Code's built-in tools are all left out
//! (`--tools ""`), and only `disrupt`'s are allowed. As for usage limits, the person's
//! settings, hooks and MCP servers are left out too, and no session is written down.

use serde_json::{Value, json};

use crate::talk::{Ctx, Flow, Protocol};
use crate::{Event, PROMPT};

/// What the in-process MCP server is called; Claude Code names its tools
/// `mcp__disrupt__<tool>`.
const SERVER: &str = "disrupt";

/// Keeps claude.ai's MCP servers and the IDE out, as for usage limits, and every tool
/// loaded at once rather than searched for.
pub(crate) const ENV: [(&str, &str); 4] = [
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    ("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"),
    ("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1"),
    ("ENABLE_TOOL_SEARCH", "false"),
];

/// What `claude` is started with, on `model` or its own default.
pub(crate) fn args(instructions: &str, model: Option<&str>) -> Vec<String> {
    let server = json!({"mcpServers": {SERVER: {"type": "sdk", "name": SERVER}}}).to_string();
    let allowed = format!("mcp__{SERVER}");
    let prompt = format!("{PROMPT}\n\n{instructions}");
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--setting-sources",
        "",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--strict-mcp-config",
        "--mcp-config",
        server.as_str(),
        "--tools",
        "",
        "--allowedTools",
        allowed.as_str(),
        "--no-session-persistence",
        "--append-system-prompt",
        prompt.as_str(),
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args
}

/// Where a conversation with Claude Code stands.
#[derive(Default)]
pub(crate) struct Claude {
    /// Whether the person asked to stop the answer under way.
    stopping: bool,
    /// The number of the next control request sent.
    requests: u32,
}

impl Claude {
    fn request(&mut self, ctx: &Ctx, request: Value) {
        self.requests += 1;
        ctx.send(&json!({
            "type": "control_request",
            "request_id": format!("disrupt-{}", self.requests),
            "request": request,
        }));
    }

    fn control(ctx: &Ctx, message: &Value) {
        let id = message["request_id"].clone();
        let request = &message["request"];
        let answer = {
            let id = id.clone();
            move |response: Value| {
                json!({"type": "control_response", "response": {
                    "subtype": "success", "request_id": id, "response": response,
                }})
            }
        };
        match request["subtype"].as_str() {
            Some("mcp_message") if request["server_name"] == SERVER => {
                mcp(ctx, &request["message"], move |reply| {
                    answer(json!({"mcp_response": reply}))
                });
            }
            // Only this app's tools are allowed, so nothing should be put to the person;
            // anything that is, is refused.
            Some("can_use_tool") => ctx.send(&answer(json!({
                "behavior": "deny",
                "message": "Only Disrupt's tools can be used here.",
            }))),
            other => ctx.send(&json!({"type": "control_response", "response": {
                "subtype": "error",
                "request_id": id,
                "error": format!("Disrupt does not answer {}", other.unwrap_or("this request")),
            }})),
        }
    }
}

/// Answers the MCP `message` Claude Code sent to this app's server, writing back what
/// `wrap` makes of the JSON-RPC reply.
fn mcp(ctx: &Ctx, message: &Value, wrap: impl FnOnce(Value) -> Value + Send + 'static) {
    let id = message.get("id").cloned();
    let result = |id: Value, result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
    let Some(id) = id else {
        // A notification wants no answer, but the control request still does.
        ctx.send(&wrap(result(json!(0), json!({}))));
        return;
    };
    let params = &message["params"];
    let reply = match message["method"].as_str() {
        Some("initialize") => result(
            id,
            json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER, "title": "Disrupt", "version": env!("CARGO_PKG_VERSION")},
                "instructions": ctx.toolbox.instructions(),
            }),
        ),
        Some("tools/list") => result(id, json!({"tools": ctx.toolbox.list()})),
        Some("ping") => result(id, json!({})),
        Some("tools/call") => {
            let name = params["name"].as_str().unwrap_or_default().to_owned();
            let arguments = params["arguments"].clone();
            ctx.run_tool(name, arguments, move |answer| wrap(result(id, answer)));
            return;
        }
        other => json!({"jsonrpc": "2.0", "id": id, "error": {
            "code": -32601,
            "message": format!("Disrupt does not answer {}", other.unwrap_or("this")),
        }}),
    };
    ctx.send(&wrap(reply));
}

/// What a `result` says went wrong: its text, its errors, or its kind.
fn failure(result: &Value) -> String {
    if let Some(text) = result["result"].as_str().filter(|t| !t.trim().is_empty()) {
        return text.trim().to_owned();
    }
    let errors: Vec<&str> = result["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if errors.is_empty() {
        result["subtype"].as_str().unwrap_or("it failed").to_owned()
    } else {
        errors.join("; ")
    }
}

impl Protocol for Claude {
    fn begin(&mut self, ctx: &Ctx) {
        self.request(
            ctx,
            json!({"subtype": "initialize", "sdkMcpServers": [SERVER]}),
        );
    }

    fn say(&mut self, ctx: &Ctx, text: String) {
        self.stopping = false;
        ctx.send(&json!({
            "type": "user",
            "session_id": "",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
        }));
    }

    fn set_model(&mut self, ctx: &Ctx, model: String) {
        self.request(ctx, json!({"subtype": "set_model", "model": model}));
    }

    fn stop(&mut self, ctx: &Ctx) {
        self.stopping = true;
        self.request(ctx, json!({"subtype": "interrupt"}));
    }

    fn heard(&mut self, ctx: &Ctx, message: &Value) -> Flow {
        match message["type"].as_str() {
            Some("control_request") => Self::control(ctx, message),
            Some("control_response") => {
                let response = &message["response"];
                if response["subtype"] == "error" && response["request_id"] == "disrupt-1" {
                    let error = response["error"].as_str().unwrap_or("it gave no reason");
                    return Flow::End(format!("Claude Code would not start: {error}"));
                }
            }
            Some("stream_event") => {
                let event = &message["event"];
                let delta = &event["delta"];
                if event["type"] == "content_block_delta" {
                    match (delta["type"].as_str(), &delta["text"], &delta["thinking"]) {
                        (Some("text_delta"), Value::String(text), _) => ctx.push(Event::Text {
                            text: text.to_owned(),
                        }),
                        (Some("thinking_delta"), _, Value::String(text)) => {
                            ctx.push(Event::Thinking {
                                text: text.to_owned(),
                            });
                        }
                        _ => {}
                    }
                }
            }
            Some("result") => {
                let stopped = std::mem::take(&mut self.stopping);
                let failed = message["is_error"] == true || message["subtype"] != "success";
                ctx.push(Event::Done {
                    stopped,
                    error: (failed && !stopped).then(|| failure(message)),
                });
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

    fn mcp_request(id: &str, message: Value) -> Value {
        json!({"type": "control_request", "request_id": id, "request": {
            "subtype": "mcp_message", "server_name": "disrupt", "message": message,
        }})
    }

    #[test]
    fn args_should_give_no_built_in_tools_and_allow_only_disrupts() {
        let args = args("Call machine first.", None);
        let at = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
        };
        assert_eq!(at("--tools"), Some(""));
        assert_eq!(at("--allowedTools"), Some("mcp__disrupt"));
        assert_eq!(at("--setting-sources"), Some(""));
        assert_eq!(
            at("--mcp-config").and_then(|c| serde_json::from_str::<Value>(c).ok()),
            Some(json!({"mcpServers": {"disrupt": {"type": "sdk", "name": "disrupt"}}}))
        );
        assert!(args.contains(&"--strict-mcp-config".to_owned()));
        assert!(at("--append-system-prompt").is_some_and(|p| p.ends_with("Call machine first.")));
        assert_eq!(at("--model"), None);
    }

    #[test]
    fn args_should_name_the_model_chosen() {
        let args = args("", Some("sonnet"));
        let at = args.iter().position(|a| a == "--model");
        assert_eq!(
            at.and_then(|i| args.get(i + 1)).map(String::as_str),
            Some("sonnet")
        );
    }

    #[test]
    fn set_model_should_ask_claude_code_to_change_model() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        Claude::default().set_model(&ctx, "haiku".into());
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["type"], "control_request");
        assert_eq!(
            sent[0]["request"],
            json!({"subtype": "set_model", "model": "haiku"})
        );
    }

    #[test]
    fn heard_should_pass_thinking_deltas_on() {
        let (ctx, _lines) = ctx(Agent::Claude);
        let message = json!({"type": "stream_event", "event": {
            "type": "content_block_delta", "index": 0,
            "delta": {"type": "thinking_delta", "thinking": "Check the motor first"},
        }});
        Claude::default().heard(&ctx, &message);
        assert_eq!(
            events(&ctx),
            [Event::Thinking {
                text: "Check the motor first".into()
            }]
        );
    }

    #[test]
    fn begin_should_declare_the_in_process_server() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        Claude::default().begin(&ctx);
        assert_eq!(
            sent(&mut lines),
            [
                json!({"type": "control_request", "request_id": "disrupt-1", "request": {
                    "subtype": "initialize", "sdkMcpServers": ["disrupt"],
                }})
            ]
        );
    }

    #[test]
    fn say_should_send_a_user_message() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        Claude::default().say(&ctx, "What is moving?".into());
        let sent = sent(&mut lines);
        assert_eq!(sent[0]["type"], "user");
        assert_eq!(sent[0]["message"]["content"], "What is moving?");
    }

    #[test]
    fn heard_should_answer_mcp_initialize_with_the_instructions() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let message = mcp_request(
            "r1",
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}}),
        );
        Claude::default().heard(&ctx, &message);
        let reply = &sent(&mut lines)[0]["response"];
        assert_eq!(reply["request_id"], "r1");
        let result = &reply["response"]["mcp_response"]["result"];
        assert_eq!(result["protocolVersion"], "2025-11-25");
        assert_eq!(result["instructions"], "Call machine first.");
    }

    #[test]
    fn heard_should_list_the_toolboxs_tools() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let message = mcp_request(
            "r2",
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}),
        );
        Claude::default().heard(&ctx, &message);
        let reply = &sent(&mut lines)[0]["response"]["response"]["mcp_response"];
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["tools"][0]["name"], "machine");
    }

    #[test]
    fn heard_should_still_answer_a_notification() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let message = mcp_request(
            "r3",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        Claude::default().heard(&ctx, &message);
        let reply = &sent(&mut lines)[0]["response"];
        assert_eq!(reply["subtype"], "success");
        assert_eq!(reply["request_id"], "r3");
    }

    #[tokio::test]
    async fn heard_should_run_a_tool_call_and_answer_it() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let message = mcp_request(
            "r4",
            json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
                   "params": {"name": "read", "arguments": {"signals": ["a"]}}}),
        );
        Claude::default().heard(&ctx, &message);
        let line = lines.recv().await.unwrap_or_default();
        let reply: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let mcp = &reply["response"]["response"]["mcp_response"];
        assert_eq!(reply["response"]["request_id"], "r4");
        assert_eq!(mcp["id"], 7);
        assert_eq!(
            mcp["result"]["content"][0]["text"],
            r#"Claude Code read {"signals":["a"]}"#
        );
    }

    #[test]
    fn heard_should_refuse_to_put_a_tool_to_the_person() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let message = json!({"type": "control_request", "request_id": "r5", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "input": {},
        }});
        Claude::default().heard(&ctx, &message);
        assert_eq!(
            sent(&mut lines)[0]["response"]["response"]["behavior"],
            "deny"
        );
    }

    #[test]
    fn heard_should_pass_text_deltas_on() {
        let (ctx, _lines) = ctx(Agent::Claude);
        let message = json!({"type": "stream_event", "event": {
            "type": "content_block_delta", "index": 0,
            "delta": {"type": "text_delta", "text": "The arm"},
        }});
        Claude::default().heard(&ctx, &message);
        assert_eq!(
            events(&ctx),
            [Event::Text {
                text: "The arm".into()
            }]
        );
    }

    #[test]
    fn heard_should_end_a_turn_on_its_result() {
        let (ctx, _lines) = ctx(Agent::Claude);
        let message =
            json!({"type": "result", "subtype": "success", "is_error": false, "result": "Done."});
        Claude::default().heard(&ctx, &message);
        assert_eq!(
            events(&ctx),
            [Event::Done {
                stopped: false,
                error: None
            }]
        );
    }

    #[test]
    fn heard_should_say_why_a_turn_failed() {
        let (ctx, _lines) = ctx(Agent::Claude);
        let message = json!({"type": "result", "subtype": "success", "is_error": true,
                             "result": "Not logged in · Please run /login"});
        Claude::default().heard(&ctx, &message);
        assert_eq!(
            events(&ctx),
            [Event::Done {
                stopped: false,
                error: Some("Not logged in · Please run /login".into()),
            }]
        );
    }

    #[test]
    fn heard_should_say_a_stopped_turn_was_stopped_not_failed() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        let mut claude = Claude::default();
        claude.stop(&ctx);
        assert_eq!(sent(&mut lines)[0]["request"]["subtype"], "interrupt");
        let message =
            json!({"type": "result", "subtype": "error_during_execution", "is_error": true});
        claude.heard(&ctx, &message);
        assert_eq!(
            events(&ctx),
            [Event::Done {
                stopped: true,
                error: None
            }]
        );
    }

    #[test]
    fn heard_should_end_when_initialize_is_refused() {
        let (ctx, _lines) = ctx(Agent::Claude);
        let message = json!({"type": "control_response", "response": {
            "subtype": "error", "request_id": "disrupt-1", "error": "Unknown option sdkMcpServers",
        }});
        assert_eq!(
            Claude::default().heard(&ctx, &message),
            Flow::End("Claude Code would not start: Unknown option sdkMcpServers".into())
        );
    }
}
