//! The models an agent's program offers, as the program itself says: Claude Code in
//! its answer to `initialize` over the stream-json control protocol, Codex's app server
//! to `model/list`. Nothing is asked of the model, so nothing is spent.
//!
//! The answer is kept for a while, since starting a program takes a second or two and
//! the list changes only when the program is updated.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::program::Program;
use crate::{Agent, AssistantError};

/// How long a program has to say which models it offers.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long a program's list is kept.
const KEPT: Duration = Duration::from_secs(10 * 60);

/// One model an agent's program offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    /// What the program is told to use it by: `sonnet`, `gpt-6.2-sol`.
    pub id: String,
    /// Its name as the program shows it: `Sonnet 5.5`.
    pub name: String,
    /// What its maker says it is for.
    pub description: String,
    /// Whether the program uses it when told nothing.
    pub default: bool,
}

/// Lists kept, by program, with when each was read.
type Lists = HashMap<PathBuf, (Instant, Vec<Model>)>;

static KEPT_LISTS: Mutex<Option<Lists>> = Mutex::new(None);

/// The models `agent`'s program offers, found where [`disrupt_usage_limits::locate`]
/// looks.
pub async fn models(agent: Agent) -> Result<Vec<Model>, AssistantError> {
    let program = disrupt_usage_limits::locate(agent).ok_or(AssistantError::NotFound {
        program: agent.program(),
    })?;
    models_at(agent, &program).await
}

/// The models the program at `program` offers, as `agent`'s.
pub async fn models_at(agent: Agent, program: &Path) -> Result<Vec<Model>, AssistantError> {
    let kept = KEPT_LISTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(|lists| lists.get(program).cloned());
    if let Some((at, list)) = kept
        && at.elapsed() < KEPT
    {
        return Ok(list);
    }
    let failed = |reason: String| AssistantError::Models {
        program: crate::name(agent),
        reason,
    };
    let list = tokio::time::timeout(PATIENCE, ask(agent, program))
        .await
        .map_err(|_| failed(format!("it did not answer in {} s", PATIENCE.as_secs())))?
        .map_err(failed)?;
    KEPT_LISTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashMap::new)
        .insert(program.to_owned(), (Instant::now(), list.clone()));
    Ok(list)
}

/// Starts the program, asks, and ends it.
async fn ask(agent: Agent, path: &Path) -> Result<Vec<Model>, String> {
    let (args, env): (Vec<&str>, &[(&str, &str)]) = match agent {
        Agent::Claude => (
            vec![
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--setting-sources",
                "",
                "--strict-mcp-config",
                "--tools",
                "",
                "--no-session-persistence",
            ],
            &crate::claude::ENV,
        ),
        Agent::Codex => (crate::codex::ARGS.to_vec(), &[]),
    };
    let mut program = Program::start(agent, path, &args, env).map_err(|e| e.to_string())?;
    let first = match agent {
        Agent::Claude => json!({"type": "control_request", "request_id": "models",
                                "request": {"subtype": "initialize"}}),
        Agent::Codex => json!({"id": 1, "method": "initialize", "params": {
            "clientInfo": {"name": "disrupt", "title": "Disrupt", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true},
        }}),
    };
    let _ = program.out.send(first.to_string());
    let list = loop {
        let line = match program.lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) | Err(_) => break Err(program.why_it_went().await),
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        match agent {
            Agent::Claude => {
                let response = &message["response"];
                if message["type"] == "control_response" && response["request_id"] == "models" {
                    break match response["subtype"].as_str() {
                        Some("success") => Ok(claude_models(&response["response"]["models"])),
                        _ => Err(response["error"]
                            .as_str()
                            .unwrap_or("it refused")
                            .to_owned()),
                    };
                }
            }
            Agent::Codex => match message["id"].as_u64() {
                Some(1) => {
                    if let Some(error) = message["error"]["message"].as_str() {
                        break Err(error.to_owned());
                    }
                    let _ = program
                        .out
                        .send(json!({"method": "initialized"}).to_string());
                    let _ = program
                        .out
                        .send(json!({"id": 2, "method": "model/list", "params": {}}).to_string());
                }
                Some(2) => {
                    break match message["error"]["message"].as_str() {
                        Some(error) => Err(error.to_owned()),
                        None => Ok(codex_models(&message["result"]["data"])),
                    };
                }
                _ => {}
            },
        }
    };
    program.end().await;
    list
}

/// Claude Code's models, from its answer to `initialize`.
///
/// It lists each model under its alias (`opus`, `sonnet`) and older ones under their
/// full ids, beside a `default` entry naming the model the alias resolves to. Only the
/// aliases are offered, since they follow each new model; the one `default` resolves
/// to is marked as the default. A program that lists no aliases has all it lists
/// offered.
pub(crate) fn claude_models(models: &Value) -> Vec<Model> {
    let entries: Vec<&Value> = models.as_array().into_iter().flatten().collect();
    let default = entries
        .iter()
        .find(|m| m["value"] == "default")
        .and_then(|m| m["resolvedModel"].as_str());
    let model = |entry: &&Value| -> Option<Model> {
        let id = entry["value"].as_str()?;
        Some(Model {
            id: id.to_owned(),
            name: entry["displayName"].as_str().unwrap_or(id).to_owned(),
            description: entry["description"].as_str().unwrap_or_default().to_owned(),
            default: default.is_some() && entry["resolvedModel"].as_str() == default,
        })
    };
    let others = || entries.iter().filter(|m| m["value"] != "default");
    let aliases: Vec<Model> = others()
        .filter(|m| {
            m["value"]
                .as_str()
                .is_some_and(|v| !v.starts_with("claude-"))
        })
        .filter_map(model)
        .collect();
    if aliases.is_empty() {
        others().filter_map(model).collect()
    } else {
        aliases
    }
}

/// Codex's models, from its answer to `model/list`: those it does not hide.
pub(crate) fn codex_models(data: &Value) -> Vec<Model> {
    data.as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"] != true)
        .filter_map(|m| {
            let id = m["model"].as_str().or_else(|| m["id"].as_str())?;
            Some(Model {
                id: id.to_owned(),
                name: m["displayName"].as_str().unwrap_or(id).to_owned(),
                description: m["description"].as_str().unwrap_or_default().to_owned(),
                default: m["isDefault"] == true,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude_entry(value: &str, resolved: &str, name: &str) -> Value {
        json!({"value": value, "resolvedModel": resolved, "displayName": name, "description": "d"})
    }

    #[test]
    fn claude_models_should_offer_the_aliases_and_mark_the_default() {
        let models = json!([
            claude_entry("default", "claude-opus-5-5", "Default (recommended)"),
            claude_entry("opus", "claude-opus-5-5", "Opus 5.5"),
            claude_entry("sonnet", "claude-sonnet-5-5", "Sonnet 5.5"),
            claude_entry(
                "claude-haiku-4-5-20251001",
                "claude-haiku-4-5-20251001",
                "Haiku 4.5"
            ),
        ]);
        let listed = claude_models(&models);
        let ids: Vec<&str> = listed.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["opus", "sonnet"]);
        assert!(listed[0].default);
        assert!(!listed[1].default);
        assert_eq!(listed[1].name, "Sonnet 5.5");
    }

    #[test]
    fn claude_models_should_offer_full_ids_when_there_are_no_aliases() {
        let models = json!([claude_entry("claude-x-1", "claude-x-1", "X 1")]);
        assert_eq!(
            claude_models(&models),
            [Model {
                id: "claude-x-1".into(),
                name: "X 1".into(),
                description: "d".into(),
                default: false,
            }]
        );
    }

    #[test]
    fn claude_models_should_be_empty_when_none_are_listed() {
        assert_eq!(claude_models(&Value::Null), []);
    }

    #[test]
    fn codex_models_should_leave_out_hidden_ones_and_mark_the_default() {
        let data = json!([
            {"id": "a", "model": "gpt-a", "displayName": "GPT-A", "description": "Fast", "hidden": false, "isDefault": true},
            {"id": "b", "model": "gpt-b", "displayName": "GPT-B", "hidden": true, "isDefault": false},
        ]);
        assert_eq!(
            codex_models(&data),
            [Model {
                id: "gpt-a".into(),
                name: "GPT-A".into(),
                description: "Fast".into(),
                default: true,
            }]
        );
    }
}
