//! Asks the real `claude` or `codex` on this computer one question, with one stand-in
//! tool, and prints every event: `cargo run -p disrupt-assistant --example ask -- claude
//! "What motors are on the machine?" [model]`, or `-- claude models` to list the models it
//! offers. A question spends a little of the agent's allowance.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use disrupt_assistant::{Agent, Conversation, Event, Toolbox};
use serde_json::{Map, Value, json};

/// A machine with two motors, as `machine` would describe it.
struct TwoMotors;

impl Toolbox for TwoMotors {
    fn list(&self) -> Vec<Value> {
        vec![json!({
            "name": "machine",
            "description": "What is on the machine: its components by name and kind.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
        })]
    }

    fn instructions(&self) -> &'static str {
        "Call `machine` to see what is on the machine."
    }

    fn call(
        &self,
        _agent: &'static str,
        name: String,
        _arguments: Map<String, Value>,
    ) -> Pin<Box<dyn Future<Output = Value> + Send + 'static>> {
        Box::pin(async move {
            let text = if name == "machine" {
                r#"{"components":[{"name":"left","kind":"motor"},{"name":"right","kind":"motor"}]}"#
            } else {
                "no such tool"
            };
            json!({"content": [{"type": "text", "text": text}], "isError": name != "machine"})
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let agent = match args.next().as_deref() {
        Some("codex") => Agent::Codex,
        _ => Agent::Claude,
    };
    let question = args
        .next()
        .unwrap_or_else(|| "What motors are on the machine?".to_owned());
    if question == "models" {
        for model in disrupt_assistant::models(agent)
            .await
            .map_err(|e| e.to_string())?
        {
            println!("{}", serde_json::to_string(&model).unwrap_or_default());
        }
        return Ok(());
    }
    let model = args.next();
    let conversation = Conversation::start(agent, model.as_deref(), Arc::new(TwoMotors))
        .map_err(|e| e.to_string())?;
    conversation.say(&question).map_err(|e| e.to_string())?;
    let mut after = 0;
    loop {
        let read = conversation.read(after).await;
        after = read.next;
        for event in &read.events {
            println!("{}", serde_json::to_string(event).unwrap_or_default());
        }
        if read
            .events
            .iter()
            .any(|e| matches!(e, Event::Done { .. } | Event::Ended { .. }))
        {
            return Ok(());
        }
    }
}
