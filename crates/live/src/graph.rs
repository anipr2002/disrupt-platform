//! The connection graph of a live source: which ROS nodes publish and subscribe to which
//! topics, and which answer which services, for Topic Graph.
//!
//! A Foxglove WebSocket server that offers `connectionGraph` sends it when asked
//! (`subscribeConnectionGraph`) and then each change to it; rosbridge has no such message,
//! so rosapi is asked (`/rosapi/nodes`, then `/rosapi/node_details` of each node) every
//! few seconds while a panel shows it. Either way nothing is asked of the source until a
//! panel wants the graph ([`crate::SourceView::graph`]), and a Foxglove server is then
//! followed for the rest of the connection: foxglove_bridge 3.6.3 on ROS 2 answers the
//! first subscriber with an empty graph and sends the real one only when the ROS graph
//! next changes, and stops keeping it up to date once nobody follows it, so letting go
//! would leave the next subscriber an old graph.
//!
//! A recording holds no graph: rosbag and MCAP keep messages, not the nodes that sent them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_foxglove_ws as fws;
use disrupt_rosbridge as rb;
use serde_json::{Value as Json, json};

/// How often rosapi is asked for the graph while a panel shows it.
pub(crate) const ROSAPI_EVERY: Duration = Duration::from_secs(3);
/// How long after a panel last asked rosapi is still asked.
pub(crate) const WANTED_FOR: Duration = Duration::from_secs(10);
/// How long one rosapi call may take.
const ROSAPI_WAIT: Duration = Duration::from_secs(5);

/// Who publishes and who subscribes to one topic, by node name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ends {
    /// The nodes publishing it.
    pub publishers: BTreeSet<String>,
    /// The nodes subscribed to it.
    pub subscribers: BTreeSet<String>,
}

/// A live source's connection graph.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Graph {
    /// Every topic someone publishes or subscribes to, by name.
    pub topics: BTreeMap<String, Ends>,
    /// Every service, by name, with the nodes answering it.
    pub services: BTreeMap<String, BTreeSet<String>>,
}

impl Graph {
    /// Takes in a change a Foxglove WebSocket server sent: each topic or service named
    /// has its publishers, subscribers or providers replaced, and those removed go.
    pub(crate) fn apply(&mut self, update: &fws::protocol::ConnectionGraphUpdate) {
        for entry in &update.published_topics {
            self.topics
                .entry(entry.name.clone())
                .or_default()
                .publishers = entry.ids.iter().cloned().collect();
        }
        for entry in &update.subscribed_topics {
            self.topics
                .entry(entry.name.clone())
                .or_default()
                .subscribers = entry.ids.iter().cloned().collect();
        }
        for entry in &update.advertised_services {
            self.services
                .insert(entry.name.clone(), entry.ids.iter().cloned().collect());
        }
        for name in &update.removed_topics {
            self.topics.remove(name);
        }
        for name in &update.removed_services {
            self.services.remove(name);
        }
        self.topics
            .retain(|_, ends| !ends.publishers.is_empty() || !ends.subscribers.is_empty());
    }

    /// The graph as Topic Graph reads it.
    pub fn to_json(&self) -> Json {
        json!({
            "topics": self.topics.iter().map(|(name, ends)| json!({
                "name": name,
                "publishers": ends.publishers,
                "subscribers": ends.subscribers,
            })).collect::<Vec<_>>(),
            "services": self.services.iter().map(|(name, providers)| json!({
                "name": name,
                "providers": providers,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Where the source's graph stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphState {
    /// Asked for, and not heard yet; or no panel has asked.
    Waiting,
    /// The graph as last heard. `revision` moves on with every change.
    Heard {
        /// The graph.
        graph: Arc<Graph>,
        /// Counts the changes heard on this source.
        revision: u64,
    },
    /// The source cannot give it, for the reason said.
    None(String),
}

/// What the source holds of its graph, and when a panel last asked for it.
#[derive(Debug, Clone)]
pub(crate) struct GraphHold {
    pub state: GraphState,
    pub asked: Option<Instant>,
    pub revision: u64,
}

impl Default for GraphHold {
    fn default() -> Self {
        Self {
            state: GraphState::Waiting,
            asked: None,
            revision: 0,
        }
    }
}

impl GraphHold {
    /// Whether a panel asked for the graph lately.
    pub(crate) fn wanted(&self) -> bool {
        self.asked.is_some_and(|at| at.elapsed() < WANTED_FOR)
    }

    /// Puts `graph` in place of what was held, if it differs.
    pub(crate) fn set(&mut self, graph: Graph) {
        if let GraphState::Heard { graph: held, .. } = &self.state
            && **held == graph
        {
            return;
        }
        self.revision += 1;
        self.state = GraphState::Heard {
            graph: Arc::new(graph),
            revision: self.revision,
        };
    }

    /// Takes in a change a Foxglove WebSocket server sent.
    pub(crate) fn apply(&mut self, update: &fws::protocol::ConnectionGraphUpdate) {
        let mut graph = match &self.state {
            GraphState::Heard { graph, .. } => (**graph).clone(),
            _ => Graph::default(),
        };
        graph.apply(update);
        self.revision += 1;
        self.state = GraphState::Heard {
            graph: Arc::new(graph),
            revision: self.revision,
        };
    }
}

/// The graph as rosapi gives it: every node, then what each publishes, subscribes to and
/// answers.
pub(crate) async fn from_rosapi(client: &rb::Client) -> Result<Graph, String> {
    let nodes = ask_rosapi(client, "/rosapi/nodes", json!({})).await?;
    let nodes: Vec<String> = nodes["nodes"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .filter_map(|n| n.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut asking = tokio::task::JoinSet::new();
    for node in nodes {
        let client = client.clone();
        asking.spawn(async move {
            let details =
                ask_rosapi(&client, "/rosapi/node_details", json!({ "node": node })).await;
            (node, details)
        });
    }
    let mut graph = Graph::default();
    let names = |value: &Json| -> Vec<String> {
        value
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    while let Some(done) = asking.join_next().await {
        // A node that went between the two questions, or would not say, is left out.
        let Ok((node, Ok(details))) = done else {
            continue;
        };
        for topic in names(&details["publishing"]) {
            graph
                .topics
                .entry(topic)
                .or_default()
                .publishers
                .insert(node.clone());
        }
        for topic in names(&details["subscribing"]) {
            graph
                .topics
                .entry(topic)
                .or_default()
                .subscribers
                .insert(node.clone());
        }
        for service in names(&details["services"]) {
            graph
                .services
                .entry(service)
                .or_default()
                .insert(node.clone());
        }
    }
    Ok(graph)
}

async fn ask_rosapi(client: &rb::Client, service: &str, args: Json) -> Result<Json, String> {
    tokio::time::timeout(ROSAPI_WAIT, client.call_service(service, &args))
        .await
        .map_err(|_| format!("rosapi did not answer `{service}` in time"))?
        .map_err(|e| format!("rosapi would not answer `{service}`: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fws::protocol::{ConnectionGraphUpdate, GraphEntry};

    fn entry(name: &str, ids: &[&str]) -> GraphEntry {
        GraphEntry {
            name: name.into(),
            ids: ids.iter().map(|id| id.to_string()).collect(),
        }
    }

    fn names(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn update_should_replace_the_ends_it_names_and_keep_the_rest() {
        let mut graph = Graph::default();
        graph.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/odom", &["/base"]), entry("/scan", &["/lidar"])],
            subscribed_topics: vec![entry("/odom", &["/nav"])],
            advertised_services: vec![entry("/reset", &["/base"])],
            ..ConnectionGraphUpdate::default()
        });

        graph.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/odom", &["/base", "/sim"])],
            ..ConnectionGraphUpdate::default()
        });

        assert_eq!(graph.topics["/odom"].publishers, names(&["/base", "/sim"]));
        assert_eq!(graph.topics["/odom"].subscribers, names(&["/nav"]));
        assert_eq!(graph.topics["/scan"].publishers, names(&["/lidar"]));
        assert_eq!(graph.services["/reset"], names(&["/base"]));
    }

    #[test]
    fn update_should_remove_what_it_names_and_topics_left_with_no_ends() {
        let mut graph = Graph::default();
        graph.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/odom", &["/base"]), entry("/scan", &["/lidar"])],
            advertised_services: vec![entry("/reset", &["/base"])],
            ..ConnectionGraphUpdate::default()
        });

        graph.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/scan", &[])],
            removed_topics: vec!["/odom".into()],
            removed_services: vec!["/reset".into()],
            ..ConnectionGraphUpdate::default()
        });

        assert!(graph.topics.is_empty(), "{:?}", graph.topics);
        assert!(graph.services.is_empty());
    }

    #[test]
    fn graph_should_be_sent_as_topics_and_services_by_name() {
        let mut graph = Graph::default();
        graph.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/odom", &["/base"])],
            subscribed_topics: vec![entry("/odom", &["/nav", "/logger"])],
            advertised_services: vec![entry("/reset", &["/base"])],
            ..ConnectionGraphUpdate::default()
        });

        assert_eq!(
            graph.to_json(),
            json!({
                "topics": [{"name": "/odom", "publishers": ["/base"], "subscribers": ["/logger", "/nav"]}],
                "services": [{"name": "/reset", "providers": ["/base"]}],
            })
        );
    }

    #[test]
    fn hold_should_move_its_revision_on_only_when_the_graph_changes() {
        let mut hold = GraphHold::default();
        let mut graph = Graph::default();
        graph.services.insert("/reset".into(), names(&["/base"]));

        hold.set(graph.clone());
        hold.set(graph.clone());
        let same = hold.revision;
        graph.services.insert("/stop".into(), names(&["/base"]));
        hold.set(graph);

        assert_eq!(same, 1);
        assert_eq!(hold.revision, 2);
        assert!(matches!(hold.state, GraphState::Heard { revision: 2, .. }));
    }

    #[test]
    fn hold_should_take_an_update_onto_what_it_heard_before() {
        let mut hold = GraphHold::default();
        hold.apply(&ConnectionGraphUpdate {
            published_topics: vec![entry("/odom", &["/base"])],
            ..ConnectionGraphUpdate::default()
        });

        hold.apply(&ConnectionGraphUpdate {
            advertised_services: vec![entry("/reset", &["/base"])],
            ..ConnectionGraphUpdate::default()
        });

        let GraphState::Heard { graph, revision } = &hold.state else {
            panic!("heard: {:?}", hold.state);
        };
        assert_eq!(*revision, 2);
        assert!(graph.topics.contains_key("/odom"));
        assert!(graph.services.contains_key("/reset"));
    }

    #[test]
    fn hold_should_be_wanted_only_while_a_panel_asked_lately() {
        let mut hold = GraphHold::default();
        assert!(!hold.wanted());

        hold.asked = Some(Instant::now());
        assert!(hold.wanted());

        hold.asked = Instant::now().checked_sub(WANTED_FOR + Duration::from_secs(1));
        assert!(!hold.wanted());
    }
}
