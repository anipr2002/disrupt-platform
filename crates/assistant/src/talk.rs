//! Talking to a running program: what the window asks for, what the program writes,
//! and the tool calls it makes, for either agent's protocol.

use std::sync::Arc;

use serde_json::{Map, Value};
use tokio::sync::mpsc;

use crate::program::{Out, Program};
use crate::{Agent, Event, Order, Picture, Shared, Toolbox};

/// The most characters of a tool's answer kept in [`Event::ToolDone`].
const MOST_TOOL_TEXT: usize = 400;

/// The most bytes of a tool's data, as JSON, passed on to the window. A `read` of 16
/// signals at 200 points is about 40 KB; more than this is left to the words.
const MOST_TOOL_DATA: usize = 128 * 1024;

/// The most bytes of base64 of one picture passed on to the window, and the most
/// pictures from one call.
const MOST_PICTURE: usize = 4 * 1024 * 1024;
const MOST_PICTURES: usize = 4;

/// Whether to go on talking after a message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Go,
    /// The conversation cannot go on, for this reason.
    End(String),
}

/// What a protocol is given to act with.
pub(crate) struct Ctx {
    pub(crate) agent: Agent,
    pub(crate) shared: Arc<Shared>,
    pub(crate) out: Out,
    pub(crate) toolbox: Arc<dyn Toolbox>,
}

impl Ctx {
    /// Writes `message` to the program as one line.
    pub(crate) fn send(&self, message: &Value) {
        let _ = self.out.send(message.to_string());
    }

    pub(crate) fn push(&self, event: Event) {
        self.shared.push(event);
    }

    /// Runs the tool `name` with `arguments` while the conversation goes on, shows the
    /// call and its answer, and writes back what `reply` makes of MCP's answer.
    pub(crate) fn run_tool(
        &self,
        name: String,
        arguments: Value,
        reply: impl FnOnce(Value) -> Value + Send + 'static,
    ) {
        let call = self.shared.next_call();
        self.push(Event::Tool {
            call,
            name: name.clone(),
            arguments: arguments.clone(),
        });
        let arguments = match arguments {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            other => {
                let mut map = Map::new();
                map.insert("value".to_owned(), other);
                map
            }
        };
        let calling = self.toolbox.call(crate::name(self.agent), name, arguments);
        let shared = Arc::clone(&self.shared);
        let out = self.out.clone();
        tokio::spawn(async move {
            let answer = calling.await;
            shared.push(Event::ToolDone {
                call,
                ok: answer["isError"] != true,
                text: summary(&answer),
                data: data(&answer),
                pictures: pictures(&answer),
            });
            let _ = out.send(reply(answer).to_string());
        });
    }
}

/// What a tool's answer says, shortened: its text, or what else it holds.
pub(crate) fn summary(answer: &Value) -> String {
    let mut texts = Vec::new();
    let mut pictures = 0;
    for item in answer["content"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("text") => texts.extend(item["text"].as_str()),
            Some("image") => pictures += 1,
            _ => {}
        }
    }
    let mut text = texts.join("\n");
    if text.is_empty() && pictures > 0 {
        text = if pictures == 1 {
            "a picture".to_owned()
        } else {
            format!("{pictures} pictures")
        };
    }
    if text.chars().count() > MOST_TOOL_TEXT {
        text = text.chars().take(MOST_TOOL_TEXT).collect::<String>() + "…";
    }
    text
}

/// What a tool's answer gave as data, when it is small enough to pass on.
pub(crate) fn data(answer: &Value) -> Option<Value> {
    let data = answer.get("structuredContent").filter(|d| !d.is_null())?;
    (data.to_string().len() <= MOST_TOOL_DATA).then(|| data.clone())
}

/// The pictures in a tool's answer, each small enough to pass on.
pub(crate) fn pictures(answer: &Value) -> Vec<Picture> {
    answer["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "image")
        .filter_map(|item| {
            let data = item["data"].as_str()?;
            let mime = item["mimeType"].as_str().unwrap_or("image/png");
            (!data.is_empty() && data.len() <= MOST_PICTURE && mime.starts_with("image/")).then(
                || Picture {
                    mime: mime.to_owned(),
                    data: data.to_owned(),
                },
            )
        })
        .take(MOST_PICTURES)
        .collect()
}

/// One agent's protocol.
pub(crate) trait Protocol: Send + 'static {
    /// What is sent as soon as the program starts.
    fn begin(&mut self, ctx: &Ctx);
    /// The person said `text`.
    fn say(&mut self, ctx: &Ctx, text: String);
    /// The person chose `model` for the answers from now on.
    fn set_model(&mut self, ctx: &Ctx, model: String);
    /// The person asked to stop the answer under way.
    fn stop(&mut self, ctx: &Ctx);
    /// The program wrote `message`.
    fn heard(&mut self, ctx: &Ctx, message: &Value) -> Flow;
}

/// Talks to `program` in `protocol` until it goes or the window closes the
/// conversation, then ends it.
pub(crate) async fn drive(
    mut program: Program,
    mut protocol: impl Protocol,
    mut orders: mpsc::UnboundedReceiver<Order>,
    shared: Arc<Shared>,
    toolbox: Arc<dyn Toolbox>,
    agent: Agent,
) {
    let ctx = Ctx {
        agent,
        shared,
        out: program.out.clone(),
        toolbox,
    };
    protocol.begin(&ctx);
    loop {
        tokio::select! {
            line = program.lines.next_line() => match line {
                Ok(Some(line)) => {
                    // A program may write lines that are not JSON, such as a warning.
                    let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Flow::End(reason) = protocol.heard(&ctx, &message) {
                        ctx.push(Event::Ended { reason });
                        break;
                    }
                }
                Ok(None) | Err(_) => {
                    let reason = program.why_it_went().await;
                    ctx.push(Event::Ended { reason });
                    break;
                }
            },
            order = orders.recv() => match order {
                Some(Order::Say(text)) => protocol.say(&ctx, text),
                Some(Order::Model(model)) => protocol.set_model(&ctx, model),
                Some(Order::Stop) => protocol.stop(&ctx),
                Some(Order::Close) | None => {
                    ctx.push(Event::Ended { reason: "closed".to_owned() });
                    break;
                }
            },
        }
    }
    program.end().await;
}

#[cfg(test)]
pub(crate) mod tests {
    use std::future::Future;
    use std::pin::Pin;

    use serde_json::json;

    use super::*;

    /// Tools that answer every call with the call's own name and arguments.
    pub(crate) struct Echo;

    impl Toolbox for Echo {
        fn list(&self) -> Vec<Value> {
            vec![json!({
                "name": "machine",
                "description": "Look at the machine",
                "inputSchema": {"type": "object", "properties": {}},
            })]
        }

        fn instructions(&self) -> &'static str {
            "Call machine first."
        }

        fn call(
            &self,
            agent: &'static str,
            name: String,
            arguments: Map<String, Value>,
        ) -> Pin<Box<dyn Future<Output = Value> + Send + 'static>> {
            Box::pin(async move {
                json!({
                    "content": [{"type": "text", "text": format!("{agent} {name} {}", Value::Object(arguments))}],
                    "isError": name == "fails",
                })
            })
        }
    }

    /// A context whose lines are kept to be looked at.
    pub(crate) fn ctx(agent: Agent) -> (Ctx, mpsc::UnboundedReceiver<String>) {
        let (out, sent) = mpsc::unbounded_channel();
        let ctx = Ctx {
            agent,
            shared: Arc::new(Shared::default()),
            out,
            toolbox: Arc::new(Echo),
        };
        (ctx, sent)
    }

    /// Every line sent so far, read as JSON.
    pub(crate) fn sent(lines: &mut mpsc::UnboundedReceiver<String>) -> Vec<Value> {
        let mut sent = Vec::new();
        while let Ok(line) = lines.try_recv() {
            sent.push(serde_json::from_str(&line).unwrap_or(Value::Null));
        }
        sent
    }

    /// Every event so far.
    pub(crate) fn events(ctx: &Ctx) -> Vec<Event> {
        ctx.shared.since(0).map(|r| r.events).unwrap_or_default()
    }

    #[test]
    fn summary_should_give_a_tools_text() {
        let answer = json!({"content": [{"type": "text", "text": "2 signals"}]});
        assert_eq!(summary(&answer), "2 signals");
    }

    #[test]
    fn summary_should_name_pictures_when_there_is_no_text() {
        let answer = json!({"content": [{"type": "image", "data": "", "mimeType": "image/jpeg"}]});
        assert_eq!(summary(&answer), "a picture");
    }

    #[test]
    fn summary_should_shorten_a_long_answer() {
        let answer = json!({"content": [{"type": "text", "text": "x".repeat(1000)}]});
        assert_eq!(summary(&answer).chars().count(), MOST_TOOL_TEXT + 1);
    }

    #[test]
    fn data_should_pass_on_a_tools_structured_content() {
        let answer = json!({"content": [], "structuredContent": {"signals": []}});
        assert_eq!(data(&answer), Some(json!({"signals": []})));
    }

    #[test]
    fn data_should_leave_out_what_is_too_large_to_send_on() {
        let answer = json!({"structuredContent": {"x": "y".repeat(MOST_TOOL_DATA)}});
        assert_eq!(data(&answer), None);
    }

    #[test]
    fn data_should_be_none_without_structured_content() {
        assert_eq!(data(&json!({"content": []})), None);
    }

    #[test]
    fn pictures_should_pass_on_each_picture_with_its_type() {
        let answer = json!({"content": [
            {"type": "text", "text": "{}"},
            {"type": "image", "data": "AAAA", "mimeType": "image/jpeg"},
        ]});
        assert_eq!(
            pictures(&answer),
            [Picture {
                mime: "image/jpeg".into(),
                data: "AAAA".into()
            }]
        );
    }

    #[test]
    fn pictures_should_leave_out_one_too_large_to_send_on() {
        let answer = json!({"content": [
            {"type": "image", "data": "A".repeat(MOST_PICTURE + 1), "mimeType": "image/png"},
        ]});
        assert_eq!(pictures(&answer), []);
    }

    #[tokio::test]
    async fn run_tool_should_show_the_call_and_write_back_the_answer() {
        let (ctx, mut lines) = ctx(Agent::Claude);
        ctx.run_tool("machine".into(), json!({}), |answer| json!({"got": answer}));
        let line = lines.recv().await.unwrap_or_default();
        let written: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        assert_eq!(
            written["got"]["content"][0]["text"],
            "Claude Code machine {}"
        );
        assert_eq!(
            events(&ctx),
            [
                Event::Tool {
                    call: 1,
                    name: "machine".into(),
                    arguments: json!({}),
                },
                Event::ToolDone {
                    call: 1,
                    ok: true,
                    text: "Claude Code machine {}".into(),
                    data: None,
                    pictures: Vec::new(),
                },
            ]
        );
    }

    #[tokio::test]
    async fn run_tool_should_show_a_tool_that_failed() {
        let (ctx, mut lines) = ctx(Agent::Codex);
        ctx.run_tool("fails".into(), Value::Null, |answer| answer);
        lines.recv().await;
        assert!(matches!(
            events(&ctx).last(),
            Some(Event::ToolDone { ok: false, .. })
        ));
    }
}
