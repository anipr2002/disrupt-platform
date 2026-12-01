//! Claude Code's usage limits, asked of `claude` itself.
//!
//! `claude -p` with stream-json input waits for a prompt; none is given, so nothing
//! reaches Anthropic's API as a message. It is asked `initialize` and then `get_usage`
//! over its control protocol, the request behind its `/usage` command and the Agent
//! SDK's `usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET`, with
//! `skip_behaviors` so it does not read through the person's transcripts. It is started
//! with no settings, hooks or MCP servers, as T3 Code's probe does, so the person's
//! SessionStart hooks do not run each time the limits are read.
//!
//! The answer's `five_hour` and `seven_day` are the plan's session and weekly windows,
//! and each of `model_scoped` a weekly window for one model; utilization is already a
//! percentage.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::talk::{Talk, settle};
use crate::{Allowance, LimitsError, Window, minutes_ms, percent};

const PROGRAM: &str = "claude";

/// What `claude` is started with: waiting on stream-json input, with nothing of the
/// person's settings, hooks or MCP servers, and no session written down.
pub const ARGS: [&str; 14] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--setting-sources",
    "",
    "--settings",
    r#"{"disableAllHooks":true}"#,
    "--strict-mcp-config",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
    "--no-session-persistence",
];

/// Keeps claude.ai's MCP servers and the IDE out of a read, as T3 Code's probe does.
const ENV: [(&str, &str); 3] = [
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    ("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"),
    ("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1"),
];

const SESSION_MINUTES: i64 = 5 * 60;
const WEEK_MINUTES: i64 = 7 * 24 * 60;

/// Asks the `claude` at `path` for its limits, giving it `within`.
pub async fn ask(path: &Path, within: Duration) -> Result<Allowance, LimitsError> {
    let mut talk = Talk::start(PROGRAM, path, &ARGS, &ENV)?;
    let answer = tokio::time::timeout(within, usage(&mut talk)).await;
    settle(talk, within, answer).and_then(|usage| allowance(&usage))
}

async fn usage(talk: &mut Talk) -> Result<Value, LimitsError> {
    let ask = |id: &str, request: Value| json!({"type": "control_request", "request_id": id, "request": request});
    talk.send(&ask("init", json!({"subtype": "initialize"})))
        .await?;
    talk.send(&ask(
        "usage",
        json!({"subtype": "get_usage", "skip_behaviors": true}),
    ))
    .await?;
    talk.until(|message| {
        if message["type"] != "control_response" {
            return None;
        }
        let response = &message["response"];
        let id = response["request_id"].as_str()?;
        match response["subtype"].as_str() {
            Some("error") => Some(Err(LimitsError::Refused {
                program: PROGRAM,
                reason: response["error"]
                    .as_str()
                    .unwrap_or("it gave no reason")
                    .to_owned(),
            })),
            _ if id == "usage" => Some(Ok(response["response"].clone())),
            _ => None,
        }
    })
    .await?
}

/// The windows in what `get_usage` answered.
pub fn allowance(usage: &Value) -> Result<Allowance, LimitsError> {
    if !usage.is_object() {
        return Err(LimitsError::Unreadable {
            program: PROGRAM,
            reason: "its usage is not a JSON object".into(),
        });
    }
    let limits = &usage["rate_limits"];
    if usage["rate_limits_available"] != true || !limits.is_object() {
        return Err(LimitsError::NoLimits(
            "Claude Code is not signed in to a Claude plan, so it has no usage limits",
        ));
    }
    let mut windows = Vec::new();
    for (key, label, minutes) in [
        ("five_hour", "Session", SESSION_MINUTES),
        ("seven_day", "Weekly", WEEK_MINUTES),
    ] {
        windows.extend(window(&limits[key], label.to_owned(), minutes));
    }
    for scoped in limits["model_scoped"].as_array().into_iter().flatten() {
        if let Some(model) = scoped["display_name"].as_str() {
            windows.extend(window(scoped, format!("Weekly · {model}"), WEEK_MINUTES));
        }
    }
    Ok(Allowance {
        plan: usage["subscription_type"].as_str().map(str::to_owned),
        windows,
    })
}

fn window(limit: &Value, label: String, minutes: i64) -> Option<Window> {
    Some(Window {
        label,
        used_percent: percent(&limit["utilization"])?,
        resets_ms: limit["resets_at"]
            .as_str()
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            .map(|at| at.as_millisecond()),
        length_ms: Some(minutes_ms(minutes)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../fixtures/claude_get_usage.json"))
            .unwrap_or(Value::Null)
    }

    #[test]
    fn allowance_should_read_the_session_weekly_and_model_windows() {
        let read = allowance(&fixture());
        let Ok(read) = read else {
            panic!("not read: {read:?}");
        };
        assert_eq!(read.plan.as_deref(), Some("team"));
        let labels: Vec<_> = read.windows.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, ["Session", "Weekly", "Weekly · Fable"]);
        let used: Vec<_> = read.windows.iter().map(|w| w.used_percent).collect();
        assert_eq!(used, [42.0, 58.0, 0.0]);
    }

    #[test]
    fn allowance_should_read_reset_times_with_their_offset_and_microseconds() {
        let read = allowance(&fixture()).ok();
        let session = read.as_ref().map(|r| &r.windows[0]);
        // 2026-12-01T01:59:59.826180+00:00
        assert_eq!(session.and_then(|w| w.resets_ms), Some(1_796_090_399_826));
        assert_eq!(session.and_then(|w| w.length_ms), Some(5 * 3_600_000));
    }

    #[test]
    fn allowance_should_say_there_are_no_limits_without_a_plan() {
        let usage = json!({"rate_limits_available": false, "rate_limits": null});
        assert!(matches!(allowance(&usage), Err(LimitsError::NoLimits(_))));
    }

    #[test]
    fn allowance_should_pass_over_a_window_with_no_utilization() {
        let usage = json!({
            "rate_limits_available": true,
            "rate_limits": {
                "five_hour": {"utilization": null, "resets_at": null},
                "seven_day": {"utilization": 12.5, "resets_at": null},
            },
        });
        let read = allowance(&usage).ok();
        let windows = read.map(|r| r.windows).unwrap_or_default();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].label, "Weekly");
        assert_eq!(windows[0].resets_ms, None);
    }

    #[test]
    fn allowance_should_refuse_an_answer_that_is_not_an_object() {
        assert!(matches!(
            allowance(&json!([])),
            Err(LimitsError::Unreadable { .. })
        ));
    }

    #[test]
    fn args_should_keep_the_persons_hooks_settings_and_mcp_servers_out() {
        let at = |flag: &str| ARGS.iter().position(|a| *a == flag).map(|i| ARGS[i + 1]);
        assert_eq!(at("--setting-sources"), Some(""));
        assert_eq!(at("--settings"), Some(r#"{"disableAllHooks":true}"#));
        assert_eq!(at("--mcp-config"), Some(r#"{"mcpServers":{}}"#));
        assert!(ARGS.contains(&"--strict-mcp-config"));
        assert!(ARGS.contains(&"--no-session-persistence"));
    }
}
