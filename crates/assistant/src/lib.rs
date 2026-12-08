//! The assistant built into the app: the person's own Claude Code or Codex, started
//! from this app and talked to from its window.
//!
//! The program is the one the person installed and signed in to. Nothing here signs
//! anyone in, reads a token, or talks to Anthropic or OpenAI itself: the program keeps
//! its sign-in and its billing (`docs/plan.md`, "How people pay for the model").
//!
//! This app's tools reach the program over the same pipe as the conversation, so no
//! MCP server has to be set up or left running. Claude Code is given them as an
//! in-process MCP server through its stream-json control protocol (`mcp_message`), the
//! way the Agent SDK hands over its own ([`claude`]); Codex's app server as dynamic
//! tools, which it calls back with `item/tool/call` ([`codex`]). Either way a call
//! lands in a [`Toolbox`], which in the app is the same agent access every other agent
//! goes through, under the operator's rules and on the record. Neither program is
//! given its own tools: Claude Code is started with none of its built-in ones, and
//! Codex with no environment to run commands in, so the assistant cannot run programs
//! or change files on this computer.
//!
//! A [`Conversation`] keeps what was said as a list of [`Event`]s, which a window reads
//! from any point and waits on for more. It runs on the model the person chose from
//! those the program itself offers ([`models`]), and can change model between answers.

mod claude;
mod codex;
mod models;
mod program;
mod talk;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde_json::{Map, Value};
use tokio::sync::{Notify, mpsc};

pub use disrupt_usage_limits::Agent;
pub use models::{Model, models, models_at};

/// What the assistant is told about where it is, beside what the tools say of
/// themselves.
pub const PROMPT: &str = "You are the assistant built into Disrupt, the desktop app the person \
is using beside their robot; they talk to you in a panel of the app. You reach the robot and the \
app only through Disrupt's tools. You cannot run programs, read or write files, or browse the web \
here. What the person sees is most often a ROS bridge, rosbridge or recordings rather than a Viam \
machine: for topics, messages and what the panels show, start with `source`, then `message` for a \
topic's latest message, and say plainly when no source is open. Look before you answer rather than \
guess, and call several tools at once when they do not depend on each other. Answer briefly and \
exactly: numbers with their units, and names as the tools give them, in backticks. A question may come after one or more `<slice>` blocks: stretches of time the person \
marked, each with its source, its exact `start` and `end` in Unix seconds, and what each signal \
did over it as their screen shows it. Answer about that stretch: start from its numbers, and to \
look closer call `read` with the slice's `start` and `end` and `points`. A slice of a recording \
can only be answered from its block, since the tools read the machine connected now.";

/// The tools a conversation's program may call, and what it is told about them.
pub trait Toolbox: Send + Sync + 'static {
    /// Every tool as MCP lists it: `name`, `description`, `inputSchema` and the rest.
    fn list(&self) -> Vec<Value>;

    /// What the program should know before it uses the tools.
    fn instructions(&self) -> &'static str;

    /// Runs the tool `name` for `agent` (the program's name, as the operator sees it)
    /// and gives back what MCP's `tools/call` answers: `content` and `isError`.
    fn call(
        &self,
        agent: &'static str,
        name: String,
        arguments: Map<String, Value>,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'static>>;
}

/// One thing that happened in a conversation, in order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// The person said `text`.
    Said {
        /// What they said.
        text: String,
    },
    /// The next piece of the assistant's answer.
    Text {
        /// The words, to follow the ones before them.
        text: String,
    },
    /// The next piece of what the assistant thought before answering, as far as its
    /// program shows it: Claude's thinking, Codex's summary of its reasoning.
    Thinking {
        /// The words, to follow the ones before them.
        text: String,
    },
    /// The assistant called a tool.
    Tool {
        /// The number the call's [`Event::ToolDone`] names it by.
        call: u32,
        /// The tool's name.
        name: String,
        /// What it was called with.
        arguments: Value,
    },
    /// A tool the assistant called has answered.
    ToolDone {
        /// The call's number.
        call: u32,
        /// Whether the tool did what was asked.
        ok: bool,
        /// The start of what it said.
        text: String,
        /// What it gave the assistant as data (MCP's `structuredContent`), for the
        /// window to show as more than words; left out when there is none, or when it
        /// is too large to send on.
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<Value>,
        /// The pictures it gave the assistant, such as a camera's.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<Picture>,
    },
    /// The assistant has finished answering.
    Done {
        /// Whether the person stopped it.
        stopped: bool,
        /// Why it could not answer, when it could not.
        error: Option<String>,
    },
    /// The program has gone, and the conversation with it.
    Ended {
        /// Why.
        reason: String,
    },
}

/// A picture a tool gave the assistant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    /// Its media type, such as `image/jpeg`.
    pub mime: String,
    /// Its bytes in base64.
    pub data: String,
}

/// The events of a conversation from some point on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Read {
    /// The events, in order.
    pub events: Vec<Event>,
    /// Where to read from next.
    pub next: usize,
}

/// Why a conversation could not be started or spoken to.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssistantError {
    /// The agent's program is not installed where it was looked for.
    #[error(
        "`{program}` was not found on the PATH, in ~/.local/bin, /opt/homebrew/bin or /usr/local/bin"
    )]
    NotFound {
        /// The program's name.
        program: &'static str,
    },
    /// The program was found but could not be started.
    #[error("`{program}` could not be started: {reason}")]
    Start {
        /// The program's name.
        program: &'static str,
        /// What starting it said.
        reason: String,
    },
    /// The assistant is still answering the last thing said.
    #[error("the assistant is still answering: wait for it, or stop it")]
    Busy,
    /// Nothing was said.
    #[error("there is nothing to send")]
    Empty,
    /// The program has gone.
    #[error("this conversation has ended: {0}")]
    Ended(String),
    /// The program would not say which models it offers.
    #[error("{program} did not say which models it offers: {reason}")]
    Models {
        /// The program's name.
        program: &'static str,
        /// Why.
        reason: String,
    },
}

/// The name the operator sees for `agent`'s calls, as its maker names it.
pub fn name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
    }
}

/// What a window may ask of a running conversation.
#[derive(Debug)]
pub(crate) enum Order {
    Say(String),
    Model(String),
    Stop,
    Close,
}

/// What has happened in a conversation, shared by the task that talks to the program
/// and whoever reads it.
#[derive(Default)]
pub(crate) struct Shared {
    state: Mutex<State>,
    changed: Notify,
}

#[derive(Default)]
struct State {
    events: Vec<Event>,
    /// Whether an answer is under way.
    busy: bool,
    /// Why the program went, once it has.
    ended: Option<String>,
    /// The number the next tool call is given.
    calls: u32,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds `event`, unless the conversation has already ended.
    pub(crate) fn push(&self, event: Event) {
        {
            let mut state = self.lock();
            if state.ended.is_some() {
                return;
            }
            match &event {
                Event::Said { .. } => state.busy = true,
                Event::Done { .. } => state.busy = false,
                Event::Ended { reason } => {
                    state.busy = false;
                    state.ended = Some(reason.clone());
                }
                _ => {}
            }
            state.events.push(event);
        }
        self.changed.notify_waiters();
    }

    /// The number for the next tool call.
    pub(crate) fn next_call(&self) -> u32 {
        let mut state = self.lock();
        state.calls += 1;
        state.calls
    }

    fn check_can_say(&self) -> Result<(), AssistantError> {
        let state = self.lock();
        if let Some(reason) = &state.ended {
            return Err(AssistantError::Ended(reason.clone()));
        }
        if state.busy {
            return Err(AssistantError::Busy);
        }
        Ok(())
    }

    fn since(&self, after: usize) -> Option<Read> {
        let state = self.lock();
        let next = state.events.len();
        (next > after || (state.ended.is_some() && after >= next)).then(|| Read {
            events: state
                .events
                .get(after..)
                .map(<[Event]>::to_vec)
                .unwrap_or_default(),
            next,
        })
    }

    async fn read(&self, after: usize) -> Read {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if let Some(read) = self.since(after) {
                return read;
            }
            changed.await;
        }
    }
}

/// A conversation with one agent's program, which runs as long as this is kept.
pub struct Conversation {
    agent: Agent,
    shared: Arc<Shared>,
    orders: mpsc::UnboundedSender<Order>,
}

impl Conversation {
    /// Starts `agent`'s program, found where [`disrupt_usage_limits::locate`] looks,
    /// with `toolbox`'s tools, on `model` (a [`Model::id`]) or the program's own
    /// default.
    pub fn start(
        agent: Agent,
        model: Option<&str>,
        toolbox: Arc<dyn Toolbox>,
    ) -> Result<Self, AssistantError> {
        let program = disrupt_usage_limits::locate(agent).ok_or(AssistantError::NotFound {
            program: agent.program(),
        })?;
        Self::start_at(agent, &program, model, toolbox)
    }

    /// Starts the program at `program` as `agent`'s, with `toolbox`'s tools, on
    /// `model` or the program's own default.
    pub fn start_at(
        agent: Agent,
        program: &Path,
        model: Option<&str>,
        toolbox: Arc<dyn Toolbox>,
    ) -> Result<Self, AssistantError> {
        let shared = Arc::new(Shared::default());
        let (orders, taken) = mpsc::unbounded_channel();
        let model = model.map(str::trim).filter(|m| !m.is_empty());
        let started = match agent {
            Agent::Claude => {
                let args = claude::args(toolbox.instructions(), model);
                program::Program::start(agent, program, &args, &claude::ENV).map(|running| {
                    tokio::spawn(talk::drive(
                        running,
                        claude::Claude::default(),
                        taken,
                        Arc::clone(&shared),
                        toolbox,
                        agent,
                    ));
                })
            }
            Agent::Codex => {
                program::Program::start(agent, program, &codex::ARGS, &[]).map(|running| {
                    tokio::spawn(talk::drive(
                        running,
                        codex::Codex::on(model.map(str::to_owned)),
                        taken,
                        Arc::clone(&shared),
                        toolbox,
                        agent,
                    ));
                })
            }
        };
        started.map_err(|reason| AssistantError::Start {
            program: agent.program(),
            reason: reason.to_string(),
        })?;
        Ok(Self {
            agent,
            shared,
            orders,
        })
    }

    /// Which agent this is.
    pub fn agent(&self) -> Agent {
        self.agent
    }

    /// Says `text` to the assistant. Refused while it is still answering, or once the
    /// program has gone.
    pub fn say(&self, text: &str) -> Result<(), AssistantError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AssistantError::Empty);
        }
        self.shared.check_can_say()?;
        self.shared.push(Event::Said {
            text: text.to_owned(),
        });
        self.orders
            .send(Order::Say(text.to_owned()))
            .map_err(|_| AssistantError::Ended("the program has gone".to_owned()))
    }

    /// Answers from now on with `model` (a [`Model::id`] of this conversation's
    /// agent), keeping what was said. An answer under way finishes on the model it
    /// began with.
    pub fn set_model(&self, model: &str) -> Result<(), AssistantError> {
        if let Some(reason) = &self.shared.lock().ended {
            return Err(AssistantError::Ended(reason.clone()));
        }
        let model = model.trim();
        if model.is_empty() {
            return Err(AssistantError::Empty);
        }
        self.orders
            .send(Order::Model(model.to_owned()))
            .map_err(|_| AssistantError::Ended("the program has gone".to_owned()))
    }

    /// Stops the answer under way, if there is one.
    pub fn stop(&self) {
        let _ = self.orders.send(Order::Stop);
    }

    /// Ends the conversation and its program.
    pub fn close(&self) {
        let _ = self.orders.send(Order::Close);
    }

    /// Whether the program has gone.
    pub fn has_ended(&self) -> bool {
        self.shared.lock().ended.is_some()
    }

    /// The events from `after` on, once there is at least one, or at once when the
    /// conversation has ended and there are none.
    pub async fn read(&self, after: usize) -> Read {
        self.shared.read(after).await
    }

    /// Resolves once the conversation has ended, without keeping it going.
    pub fn when_ended(&self) -> impl Future<Output = ()> + Send + 'static {
        let shared = Arc::clone(&self.shared);
        async move {
            let mut after = 0;
            loop {
                if shared.lock().ended.is_some() {
                    return;
                }
                after = shared.read(after).await.next;
            }
        }
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.close();
    }
}

/// The program `agent` would be started from, if it is installed.
pub fn program(agent: Agent) -> Option<PathBuf> {
    disrupt_usage_limits::locate(agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_should_mark_the_assistant_busy_from_said_to_done() {
        let shared = Shared::default();
        shared.push(Event::Said { text: "hi".into() });
        assert_eq!(shared.check_can_say(), Err(AssistantError::Busy));
        shared.push(Event::Done {
            stopped: false,
            error: None,
        });
        assert_eq!(shared.check_can_say(), Ok(()));
    }

    #[test]
    fn push_should_keep_nothing_after_the_conversation_ends() {
        let shared = Shared::default();
        shared.push(Event::Ended {
            reason: "gone".into(),
        });
        shared.push(Event::Text {
            text: "late".into(),
        });
        assert_eq!(shared.since(0).map(|r| r.events.len()), Some(1));
        assert_eq!(
            shared.check_can_say(),
            Err(AssistantError::Ended("gone".into()))
        );
    }

    #[test]
    fn since_should_give_nothing_until_there_is_something_new() {
        let shared = Shared::default();
        assert_eq!(shared.since(0), None);
        shared.push(Event::Text { text: "a".into() });
        assert_eq!(shared.since(1), None);
        assert_eq!(
            shared.since(0),
            Some(Read {
                events: vec![Event::Text { text: "a".into() }],
                next: 1,
            })
        );
    }

    #[tokio::test]
    async fn read_should_wait_for_the_next_event() {
        let shared = Arc::new(Shared::default());
        let reading = {
            let shared = Arc::clone(&shared);
            tokio::spawn(async move { shared.read(0).await })
        };
        tokio::task::yield_now().await;
        shared.push(Event::Text { text: "a".into() });
        let read = reading.await.ok();
        assert_eq!(read.map(|r| r.next), Some(1));
    }

    #[tokio::test]
    async fn when_ended_should_resolve_once_the_conversation_ends() {
        let (orders, _taken) = mpsc::unbounded_channel();
        let conversation = Conversation {
            agent: Agent::Claude,
            shared: Arc::new(Shared::default()),
            orders,
        };
        let ended = tokio::spawn(conversation.when_ended());
        conversation.shared.push(Event::Text { text: "a".into() });
        tokio::task::yield_now().await;
        assert!(!ended.is_finished());
        conversation.shared.push(Event::Ended {
            reason: "closed".into(),
        });
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(1), ended)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn read_should_answer_at_once_after_the_end() {
        let shared = Shared::default();
        shared.push(Event::Ended {
            reason: "gone".into(),
        });
        assert_eq!(shared.read(1).await.events, []);
    }

    #[test]
    fn a_tool_answers_data_and_pictures_should_travel_with_it() {
        let event = Event::ToolDone {
            call: 1,
            ok: true,
            text: "{}".into(),
            data: Some(serde_json::json!({"state": "connected"})),
            pictures: vec![Picture {
                mime: "image/png".into(),
                data: "AA==".into(),
            }],
        };
        let value = serde_json::to_value(event).ok();
        assert_eq!(
            value.as_ref().map(|v| &v["data"]["state"]),
            Some(&serde_json::json!("connected"))
        );
        assert_eq!(
            value.as_ref().map(|v| &v["pictures"][0]["mime"]),
            Some(&serde_json::json!("image/png"))
        );
    }

    #[test]
    fn set_model_should_be_refused_once_the_conversation_has_ended() {
        let (orders, _taken) = mpsc::unbounded_channel();
        let conversation = Conversation {
            agent: Agent::Claude,
            shared: Arc::new(Shared::default()),
            orders,
        };
        assert_eq!(conversation.set_model("  "), Err(AssistantError::Empty));
        conversation.shared.push(Event::Ended {
            reason: "gone".into(),
        });
        assert_eq!(
            conversation.set_model("sonnet"),
            Err(AssistantError::Ended("gone".into()))
        );
    }

    #[test]
    fn events_should_travel_with_their_kind() {
        let event = Event::ToolDone {
            call: 2,
            ok: true,
            text: "1 signal".into(),
            data: None,
            pictures: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(event).ok(),
            Some(
                serde_json::json!({"kind": "tool_done", "call": 2, "ok": true, "text": "1 signal"})
            )
        );
    }
}
