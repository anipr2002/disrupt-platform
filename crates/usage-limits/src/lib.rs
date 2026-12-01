//! How much of their plans' usage the coding agents on this computer have left, Claude
//! Code's and Codex's, and when each allowance is given back.
//!
//! Each agent's own program is asked, with the sign-in it already has. Nothing here
//! reads a token or a credentials file, talks to Anthropic or OpenAI itself, or sends
//! anything that would spend an allowance: Claude Code is started with a prompt it is
//! never given and asked `get_usage` over its stream-json control protocol, with hooks,
//! settings and MCP servers off ([`claude`]); Codex's app server is asked
//! `account/rateLimits/read` ([`codex`]). That is how T3 Code reads them. A sign-in with
//! no limits, such as an API key, is said as [`LimitsError::NoLimits`].
//!
//! Asking starts a program, which takes under a second for Claude Code, so [`Limits`]
//! keeps the last answers for a while and callers asking at once share one read.

pub mod claude;
pub mod codex;
mod locate;
mod talk;

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub use locate::{child_path, find_in, locate, places};

/// How long an agent's program is given to answer. Codex's app server can take a few
/// seconds to start when its plugins are fetched.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(20);

/// How long one read is kept before the programs are asked again.
pub const FRESH_FOR: Duration = Duration::from_secs(30);

/// A coding agent whose usage limits can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    /// Anthropic's Claude Code, the program `claude`.
    Claude,
    /// OpenAI's Codex, the program `codex`.
    Codex,
}

impl Agent {
    /// Every agent, in the order they are shown.
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    /// The program's name, as it is found on the `PATH`.
    pub fn program(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    /// The environment variable that names the program to ask instead of finding it,
    /// as `VIAM_SERVER` does for viam-server.
    pub fn variable(self) -> &'static str {
        match self {
            Agent::Claude => "DISRUPT_CLAUDE",
            Agent::Codex => "DISRUPT_CODEX",
        }
    }
}

/// One allowance: a share of the plan's usage over a stretch of time.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Window {
    /// What the agent's maker calls it: `Session`, `Weekly`, `Weekly · Fable`.
    pub label: String,
    /// How much of it is used, from 0 to 100.
    pub used_percent: f64,
    /// When it is given back, in milliseconds since the Unix epoch, if the agent said.
    pub resets_ms: Option<i64>,
    /// How long the window is, in milliseconds, if known.
    pub length_ms: Option<i64>,
}

/// What an agent said of its sign-in's limits.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Allowance {
    /// The plan, as the agent names it (`team`, `max`, `plus`, `pro`), if it said.
    pub plan: Option<String>,
    /// Its windows, in the order the agent gave them. Empty when it reported none.
    pub windows: Vec<Window>,
}

/// One agent's usage limits as last read, or why they could not be.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Usage {
    /// Whose limits these are.
    pub agent: Agent,
    /// The plan, if the agent said.
    pub plan: Option<String>,
    /// The windows, empty when there is a problem.
    pub windows: Vec<Window>,
    /// Why there are no windows, in words, when the agent could not be read.
    pub problem: Option<String>,
    /// When it was read, in milliseconds since the Unix epoch.
    pub checked_ms: i64,
}

/// Why an agent's limits could not be read.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LimitsError {
    /// The program is not where this app looks.
    #[error(
        "`{program}` was not found on the PATH, in ~/.local/bin, /opt/homebrew/bin or /usr/local/bin"
    )]
    NotFound {
        /// The program looked for.
        program: &'static str,
    },
    /// The program was found but would not start.
    #[error("`{program}` could not be started: {reason}")]
    Start {
        /// The program.
        program: &'static str,
        /// The system's reason.
        reason: String,
    },
    /// The program did not answer in time.
    #[error("`{program}` did not answer within {seconds} s")]
    NoAnswer {
        /// The program.
        program: &'static str,
        /// How long it was given.
        seconds: u64,
    },
    /// The program ended before it answered.
    #[error("`{program}` stopped before it answered{}", said.as_deref().map(|s| format!(": {s}")).unwrap_or_default())]
    Stopped {
        /// The program.
        program: &'static str,
        /// The last thing it wrote to its standard error, if anything.
        said: Option<String>,
    },
    /// The program answered with an error.
    #[error("`{program}` would not say: {reason}")]
    Refused {
        /// The program.
        program: &'static str,
        /// Its error, as it wrote it.
        reason: String,
    },
    /// The agent is signed in, but not to a plan with usage limits.
    #[error("{0}")]
    NoLimits(&'static str),
    /// The answer was not what the agent's protocol says it should be.
    #[error("`{program}` answered with something this app cannot read: {reason}")]
    Unreadable {
        /// The program.
        program: &'static str,
        /// What was wrong with it.
        reason: String,
    },
}

/// Asks `agent`'s `program` for its limits, giving it `within` to answer. With no
/// program, says it was not found.
pub async fn read(agent: Agent, program: Option<PathBuf>, within: Duration) -> Usage {
    let answer = match program {
        None => Err(LimitsError::NotFound {
            program: agent.program(),
        }),
        Some(program) => match agent {
            Agent::Claude => claude::ask(&program, within).await,
            Agent::Codex => codex::ask(&program, within).await,
        },
    };
    let checked_ms = now_ms();
    match answer {
        Ok(allowance) => Usage {
            agent,
            plan: allowance.plan,
            windows: allowance.windows,
            problem: None,
            checked_ms,
        },
        Err(e) => Usage {
            agent,
            plan: None,
            windows: Vec::new(),
            problem: Some(e.to_string()),
            checked_ms,
        },
    }
}

type Locator = Box<dyn Fn(Agent) -> Option<PathBuf> + Send + Sync>;

/// Every agent's limits, read when asked and kept for a while, so a page asking every
/// minute and two windows asking at once start each program once.
pub struct Limits {
    locate: Locator,
    within: Duration,
    fresh_for: Duration,
    last: tokio::sync::Mutex<Option<(Instant, Vec<Usage>)>>,
}

impl Limits {
    /// The agents installed on this computer, found by [`locate`] at each read, so one
    /// installed while the app runs is seen.
    pub fn on_this_computer() -> Self {
        Self::new(locate, ANSWER_WITHIN, FRESH_FOR)
    }

    /// Reads the agents' programs `locate` finds, giving each `within` to answer and
    /// keeping what they said for `fresh_for`.
    pub fn new(
        locate: impl Fn(Agent) -> Option<PathBuf> + Send + Sync + 'static,
        within: Duration,
        fresh_for: Duration,
    ) -> Self {
        Self {
            locate: Box::new(locate),
            within,
            fresh_for,
            last: tokio::sync::Mutex::new(None),
        }
    }

    /// Every agent's limits, in [`Agent::ALL`]'s order: the last read if it is fresh,
    /// else a new one, both agents asked at once.
    pub async fn read(&self) -> Vec<Usage> {
        let mut last = self.last.lock().await;
        if let Some((at, usage)) = last.as_ref()
            && at.elapsed() < self.fresh_for
        {
            return usage.clone();
        }
        let (claude, codex) = tokio::join!(
            read(Agent::Claude, (self.locate)(Agent::Claude), self.within),
            read(Agent::Codex, (self.locate)(Agent::Codex), self.within),
        );
        let usage = vec![claude, codex];
        *last = Some((Instant::now(), usage.clone()));
        usage
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// A percentage an agent gave, kept within 0 to 100, or `None` when it is not a number.
pub(crate) fn percent(value: &serde_json::Value) -> Option<f64> {
    let used = value.as_f64()?;
    used.is_finite().then(|| used.clamp(0.0, 100.0))
}

/// The length of a window of `minutes`, in milliseconds.
pub(crate) fn minutes_ms(minutes: i64) -> i64 {
    minutes.saturating_mul(60_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_should_keep_a_share_within_nought_and_a_hundred() {
        assert_eq!(percent(&serde_json::json!(42.5)), Some(42.5));
        assert_eq!(percent(&serde_json::json!(130)), Some(100.0));
        assert_eq!(percent(&serde_json::json!(-3)), Some(0.0));
    }

    #[test]
    fn percent_should_refuse_what_is_not_a_number() {
        assert_eq!(percent(&serde_json::json!(null)), None);
        assert_eq!(percent(&serde_json::json!("42")), None);
    }

    #[test]
    fn stopped_should_say_what_the_program_last_wrote() {
        let e = LimitsError::Stopped {
            program: "claude",
            said: Some("Not logged in".into()),
        };
        assert_eq!(
            e.to_string(),
            "`claude` stopped before it answered: Not logged in"
        );
        let e = LimitsError::Stopped {
            program: "claude",
            said: None,
        };
        assert_eq!(e.to_string(), "`claude` stopped before it answered");
    }

    #[test]
    fn usage_should_be_sent_with_the_agent_in_lower_case() {
        let usage = Usage {
            agent: Agent::Codex,
            plan: Some("plus".into()),
            windows: vec![Window {
                label: "Session".into(),
                used_percent: 28.0,
                resets_ms: Some(1),
                length_ms: Some(18_000_000),
            }],
            problem: None,
            checked_ms: 2,
        };
        assert_eq!(
            serde_json::to_value(&usage).ok(),
            Some(serde_json::json!({
                "agent": "codex",
                "plan": "plus",
                "windows": [{
                    "label": "Session",
                    "used_percent": 28.0,
                    "resets_ms": 1,
                    "length_ms": 18_000_000,
                }],
                "problem": null,
                "checked_ms": 2,
            }))
        );
    }
}
