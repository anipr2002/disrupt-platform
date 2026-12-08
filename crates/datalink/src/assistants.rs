//! The conversations one renderer connection has with the built-in assistant.
//!
//! As with shells, they belong to the connection: a window that closes or reloads ends
//! its conversations and their programs, so none is left running with nobody to see
//! it. While one runs, its program counts as an agent connected, and every tool it
//! calls goes through the same agent access as any other agent's, under the operator's
//! rules and on the record.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use disrupt_agent::{EpisodeBook, Tools};
use disrupt_assistant::{Agent, AssistantError, Conversation, Toolbox};
use disrupt_live::Sources;
use serde_json::{Map, Value};

use crate::protocol::Link;
use crate::source_look::LookAtSource;

/// The most conversations one connection may have going at once.
pub(crate) const MOST_CONVERSATIONS: usize = 4;

/// This app's agent tools, as the assistant's program is given them.
struct AgentTools(Tools);

impl Toolbox for AgentTools {
    fn list(&self) -> Vec<Value> {
        disrupt_agent::tools::list()
            .iter()
            .filter_map(|tool| serde_json::to_value(tool).ok())
            .collect()
    }

    fn instructions(&self) -> &'static str {
        disrupt_agent::INSTRUCTIONS
    }

    fn call(
        &self,
        agent: &'static str,
        name: String,
        arguments: Map<String, Value>,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'static>> {
        let tools = self.0.clone();
        Box::pin(async move {
            let answer = tools.call(agent, &name, arguments).await;
            serde_json::to_value(answer).unwrap_or(Value::Null)
        })
    }
}

/// The tools of `link`, and of the source open in the app when there is one to look at,
/// for the assistant.
fn toolbox(link: &Link, source: Option<&Arc<Sources>>) -> Arc<dyn Toolbox> {
    let tools = Tools::new(
        Arc::clone(&link.engine),
        Arc::clone(&link.connector),
        Arc::clone(&link.agents.desk),
    )
    .with_episodes(Arc::clone(&link.recordings) as Arc<dyn EpisodeBook>)
    .with_dashboards(Arc::clone(&link.dashboards));
    let tools = match source {
        Some(sources) => tools.with_source(Arc::new(LookAtSource(Arc::clone(sources)))),
        None => tools,
    };
    Arc::new(AgentTools(tools))
}

/// The conversations one connection has going, by the number it was given for each.
#[derive(Clone, Default)]
pub(crate) struct Assistants(Arc<Mutex<Going>>);

#[derive(Default)]
struct Going {
    /// The source the app has open, which the assistant's tools look at.
    source: Option<Arc<Sources>>,
    /// The number the next conversation is given; never reused.
    next: u32,
    conversations: HashMap<u32, Arc<Conversation>>,
}

impl Assistants {
    /// A connection's conversations, whose tools look at `sources` as well as the
    /// machine.
    pub(crate) fn looking_at(sources: Arc<Sources>) -> Self {
        Self(Arc::new(Mutex::new(Going {
            source: Some(sources),
            ..Going::default()
        })))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Going> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a conversation with `agent` on `model` (or its own default) and
    /// `link`'s tools, and gives back its number.
    pub(crate) fn start(
        &self,
        link: &Link,
        agent: Agent,
        model: Option<&str>,
    ) -> Result<u32, String> {
        let going = self
            .lock()
            .conversations
            .values()
            .filter(|c| !c.has_ended())
            .count();
        if going >= MOST_CONVERSATIONS {
            return Err(format!(
                "at most {MOST_CONVERSATIONS} conversations can be going at once"
            ));
        }
        let source = self.lock().source.clone();
        let conversation = Conversation::start(agent, model, toolbox(link, source.as_ref()))
            .map_err(|e: AssistantError| e.to_string())?;
        // Counted as an agent connected for as long as its program runs.
        let desk = Arc::clone(&link.agents.desk);
        let ended = conversation.when_ended();
        tokio::spawn(async move {
            let _here = desk.arrive();
            ended.await;
        });
        let mut going = self.lock();
        going.next += 1;
        let number = going.next;
        going.conversations.insert(number, Arc::new(conversation));
        Ok(number)
    }

    /// The conversation numbered `number`, while it is kept.
    pub(crate) fn get(&self, number: u32) -> Option<Arc<Conversation>> {
        self.lock().conversations.get(&number).cloned()
    }

    /// Ends the conversation numbered `number` and forgets it.
    pub(crate) fn close(&self, number: u32) {
        if let Some(conversation) = self.lock().conversations.remove(&number) {
            conversation.close();
        }
    }

    /// Ends every conversation, as the connection ends.
    pub(crate) fn close_all(&self) {
        let conversations: Vec<_> = self.lock().conversations.drain().collect();
        for (_, conversation) in conversations {
            conversation.close();
        }
    }
}

/// Ends a connection's conversations when dropped, however the connection ends.
pub(crate) struct CloseOnDrop(pub(crate) Assistants);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close_all();
    }
}
