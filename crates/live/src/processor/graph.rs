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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::testing;

    fn topic_graph() -> (crate::source::Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        let graph = make(&testing::context(&feed));
        (feed, graph)
    }

    #[test]
    fn no_source_should_have_no_graph() {
        let (_feed, graph) = topic_graph();

        let answer = testing::ask_json(&*graph, json!({}));

        assert_eq!(
            answer,
            json!({"state": "none", "why": "No source is open."})
        );
    }

    #[test]
    fn live_source_not_heard_yet_should_be_waited_for_and_asked_to_follow() {
        let (feed, graph) = topic_graph();
        feed.open(Some("ws://robot:8765".into()), None, Vec::new());

        let answer = testing::ask_json(&*graph, json!({}));

        assert_eq!(answer, json!({"state": "waiting"}));
        assert!(feed.graph_wanted());
    }

    #[test]
    fn graph_heard_should_be_sent_with_its_revision_and_not_again_unchanged() {
        let (feed, graph) = topic_graph();
        feed.open(Some("ws://robot:8765".into()), None, Vec::new());
        let mut heard = Graph::default();
        heard
            .services
            .insert("/reset".into(), ["/base".to_string()].into());
        feed.set_graph(heard);

        let first = testing::ask_json(&*graph, json!({}));
        let again = testing::ask_json(&*graph, json!({"since": 1}));

        assert_eq!(
            first,
            json!({"state": "graph", "revision": 1, "topics": [],
                   "services": [{"name": "/reset", "providers": ["/base"]}]})
        );
        assert_eq!(again, json!({"state": "graph", "revision": 1}));
    }

    #[test]
    fn source_that_cannot_give_its_graph_should_say_why() {
        let (feed, graph) = topic_graph();
        feed.open(Some("ws://robot:9090".into()), None, Vec::new());
        feed.no_graph("rosapi did not answer `/rosapi/nodes` in time".into());

        let answer = testing::ask_json(&*graph, json!({}));

        assert_eq!(
            answer,
            json!({"state": "none", "why": "rosapi did not answer `/rosapi/nodes` in time"})
        );
    }

    #[test]
    fn recording_should_have_no_graph_and_say_why() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("r.mcap");
        testing::write_mcap(&file, "/x", [(1, 1.0)]);
        let path = file.to_string_lossy().into_owned();
        let recorded = crate::files::open_recorded(std::slice::from_ref(&path)).expect("opens");
        let (feed, graph) = topic_graph();
        feed.open(Some(path), Some(Arc::new(recorded)), Vec::new());

        let answer = testing::ask_json(&*graph, json!({}));

        assert_eq!(answer["state"], "none");
        assert!(
            answer["why"]
                .as_str()
                .is_some_and(|why| why.starts_with("A recording holds messages"))
        );
    }
}
