//! Codex's usage limits, asked of `codex app-server`.
//!
//! The app server speaks JSON-RPC a line at a time. It is told who is asking
//! (`initialize`, then `initialized`) and asked `account/rateLimits/read`, which it
//! answers from the ChatGPT sign-in it holds; signed in any other way, it refuses with
//! "chatgpt authentication required".
//!
//! The answer's snapshot for the limit `codex` (in `rateLimitsByLimitId`, else
//! `rateLimits`) holds the plan's windows by position: `primary` is the shorter, five
//! hours on paid plans and a month on Free and Go, and `secondary` the week. Each says
//! its length in `windowDurationMins` where the server knows it. Snapshots of other
//! limits belong to particular models and are not the plan's.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::talk::{Talk, settle};
use crate::{Allowance, LimitsError, Window, minutes_ms, percent};

const PROGRAM: &str = "codex";

const SESSION_MINUTES: i64 = 5 * 60;
const WEEK_MINUTES: i64 = 7 * 24 * 60;
const MONTH_MINUTES: i64 = 30 * 24 * 60;

/// Asks the `codex` at `path` for its limits, giving it `within`.
pub async fn ask(path: &Path, within: Duration) -> Result<Allowance, LimitsError> {
    let mut talk = Talk::start(PROGRAM, path, &["app-server"], &[])?;
    let answer = tokio::time::timeout(within, rate_limits(&mut talk)).await;
    settle(talk, within, answer).and_then(|limits| allowance(&limits))
}

async fn rate_limits(talk: &mut Talk) -> Result<Value, LimitsError> {
    talk.send(&json!({
        "id": 1,
        "method": "initialize",
        "params": {"clientInfo": {
            "name": "disrupt",
            "title": "Disrupt",
            "version": env!("CARGO_PKG_VERSION"),
        }},
    }))
    .await?;
    talk.until(|message| answer_to(&message, 1)).await??;
    talk.send(&json!({"method": "initialized"})).await?;
    talk.send(&json!({"id": 2, "method": "account/rateLimits/read", "params": null}))
        .await?;
    talk.until(|message| answer_to(&message, 2)).await?
}

/// The result of request `id`, or its error, if `message` answers it.
fn answer_to(message: &Value, id: u64) -> Option<Result<Value, LimitsError>> {
    if message["id"].as_u64() != Some(id) {
        return None;
    }
    if let Some(error) = message.get("error") {
        let reason = error["message"].as_str().unwrap_or("it gave no reason");
        if reason.contains("chatgpt authentication required") {
            return Some(Err(LimitsError::NoLimits(
                "Codex is not signed in with ChatGPT, so it has no usage limits",
            )));
        }
        return Some(Err(LimitsError::Refused {
            program: PROGRAM,
            reason: reason.to_owned(),
        }));
    }
    Some(Ok(message["result"].clone()))
}

/// The plan's windows in what `account/rateLimits/read` answered.
pub fn allowance(limits: &Value) -> Result<Allowance, LimitsError> {
    let snapshot = match &limits["rateLimitsByLimitId"]["codex"] {
        Value::Object(_) => &limits["rateLimitsByLimitId"]["codex"],
        _ => &limits["rateLimits"],
    };
    if !snapshot.is_object() {
        return Err(LimitsError::Unreadable {
            program: PROGRAM,
            reason: "its answer holds no rate limits".into(),
        });
    }
    let plan = snapshot["planType"].as_str().map(str::to_owned);
    // An older server names no limit; any other is one model's, not the plan's.
    if snapshot["limitId"].as_str().is_some_and(|id| id != "codex") {
        return Ok(Allowance {
            plan,
            windows: Vec::new(),
        });
    }
    let monthly_plan = matches!(plan.as_deref(), Some("free" | "go"));
    let mut windows = Vec::new();
    for (key, fallback) in [
        (
            "primary",
            if monthly_plan {
                MONTH_MINUTES
            } else {
                SESSION_MINUTES
            },
        ),
        ("secondary", WEEK_MINUTES),
    ] {
        let limit = &snapshot[key];
        let Some(used_percent) = percent(&limit["usedPercent"]) else {
            continue;
        };
        let minutes = limit["windowDurationMins"].as_i64().unwrap_or(fallback);
        windows.push(Window {
            label: label(minutes).to_owned(),
            used_percent,
            resets_ms: seconds_ms(&limit["resetsAt"]),
            length_ms: Some(minutes_ms(minutes)),
        });
    }
    let credit = &snapshot["individualLimit"];
    if let Some(left) = percent(&credit["remainingPercent"]) {
        windows.push(Window {
            label: "Monthly credit limit".into(),
            used_percent: 100.0 - left,
            resets_ms: seconds_ms(&credit["resetsAt"]),
            length_ms: None,
        });
    }
    Ok(Allowance { plan, windows })
}

/// What a window `minutes` long is called, as T3 Code and Claude Code call theirs.
fn label(minutes: i64) -> &'static str {
    if minutes >= MONTH_MINUTES {
        "Monthly"
    } else if minutes >= WEEK_MINUTES {
        "Weekly"
    } else {
        "Session"
    }
}

/// Seconds since the Unix epoch, as Codex gives times, in milliseconds.
fn seconds_ms(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .filter(|s| *s > 0)
        .map(|s| s.saturating_mul(1000))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../fixtures/codex_rate_limits.json")).unwrap()
    }

    #[test]
    fn allowance_should_read_the_session_and_weekly_windows_of_the_codex_limit() {
        let read = allowance(&fixture()).unwrap();
        assert_eq!(read.plan.as_deref(), Some("plus"));
        assert_eq!(
            read.windows,
            [
                Window {
                    label: "Session".into(),
                    used_percent: 28.0,
                    resets_ms: Some(1_795_997_999_000),
                    length_ms: Some(5 * 3_600_000),
                },
                Window {
                    label: "Weekly".into(),
                    used_percent: 64.5,
                    resets_ms: Some(1_796_428_799_000),
                    length_ms: Some(7 * 24 * 3_600_000),
                },
            ]
        );
    }

    #[test]
    fn allowance_should_fall_back_to_the_snapshot_of_an_older_server() {
        let limits = json!({"rateLimits": {
            "primary": {"usedPercent": 10, "resetsAt": null},
        }});
        let read = allowance(&limits).unwrap();
        assert_eq!(read.windows.len(), 1);
        assert_eq!(read.windows[0].label, "Session");
        assert_eq!(read.windows[0].resets_ms, None);
    }

    #[test]
    fn allowance_should_take_a_free_plans_primary_window_as_monthly() {
        let limits = json!({"rateLimits": {
            "planType": "free",
            "primary": {"usedPercent": 80},
        }});
        let read = allowance(&limits).unwrap();
        assert_eq!(read.windows[0].label, "Monthly");
        assert_eq!(read.windows[0].length_ms, Some(30 * 24 * 3_600_000));
    }

    #[test]
    fn allowance_should_leave_out_a_limit_that_is_one_models() {
        let limits = json!({"rateLimits": {
            "limitId": "codex_other_model",
            "primary": {"usedPercent": 90, "windowDurationMins": 300},
        }});
        assert!(allowance(&limits).unwrap().windows.is_empty());
    }

    #[test]
    fn allowance_should_read_a_credit_limit_as_used_of_a_hundred() {
        let limits = json!({"rateLimits": {
            "individualLimit": {"remainingPercent": 30, "resetsAt": 1_800_000_000},
        }});
        let read = allowance(&limits).unwrap();
        assert_eq!(read.windows[0].label, "Monthly credit limit");
        assert_eq!(read.windows[0].used_percent, 70.0);
    }

    #[test]
    fn allowance_should_refuse_an_answer_with_no_rate_limits() {
        assert!(matches!(
            allowance(&json!({"accountId": "a"})),
            Err(LimitsError::Unreadable { .. })
        ));
    }

    #[test]
    fn answer_to_should_say_an_api_key_sign_in_has_no_limits() {
        let message = json!({"id": 2, "error": {
            "code": -32600,
            "message": "chatgpt authentication required to read rate limits",
        }});
        assert!(matches!(
            answer_to(&message, 2),
            Some(Err(LimitsError::NoLimits(_)))
        ));
    }

    #[test]
    fn answer_to_should_pass_over_messages_answering_something_else() {
        assert!(answer_to(&json!({"id": 1, "result": {}}), 2).is_none());
        assert!(answer_to(&json!({"method": "account/updated"}), 2).is_none());
    }
}
