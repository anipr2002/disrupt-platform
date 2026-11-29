//! Topic Graph: the live source's nodes, topics and services, as its connection graph
//! says (`crate::graph`). It reads no messages; asking is what makes the source follow
//! the graph.
//!
//! Asked `{"since": <revision>}`, it answers `{"state": "graph", "revision", "topics":
//! [{"name", "publishers", "subscribers"}], "services": [{"name", "providers"}]}`, or
//! `{"state": "graph", "revision"}` alone when nothing changed since `since`;
//! `{"state": "waiting"}` before the source has said; `{"state": "none", "why"}` where it
//! has none to give, such as a recording.

use std::sync::Arc;

use serde_json::json;

use crate::graph::GraphState;
use crate::source::SourceView;

use super::{Answer, Asked, Context, Message, Processor};

pub(super) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(TopicGraph {
        source: context.source.clone(),
    })
}

struct TopicGraph {
    source: SourceView,
}

impl Processor for TopicGraph {
    fn take(&self, _: &[Message]) {}

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        if self.source.name().is_none() {
            return Ok(Answer::Json(json!({
                "state": "none",
                "why": "No source is open.",
            })));
        }
        if self.source.recording().is_some() {
            return Ok(Answer::Json(json!({
                "state": "none",
                "why": "A recording holds messages, not the nodes that sent them, so it has no graph. Topic Graph shows a live source's.",
            })));
        }
        let since = asked.body["since"].as_u64();
        Ok(Answer::Json(match self.source.graph() {
            GraphState::Waiting => json!({ "state": "waiting" }),
            GraphState::None(why) => json!({ "state": "none", "why": why }),
            GraphState::Heard { revision, .. } if since == Some(revision) => {
                json!({ "state": "graph", "revision": revision })
            }
            GraphState::Heard { graph, revision } => {
                let mut answer = graph.to_json();
                answer["state"] = json!("graph");
                answer["revision"] = json!(revision);
                answer
            }
        }))
    }
}
