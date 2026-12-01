//! User scripts' output topics: TypeScript kept in the layout (Foxglove's `userNodes`),
//! run in the page, whose output becomes a topic of the source like any other.
//!
//! A script runs in a worker in the page, as Foxglove runs it, because that is where its
//! TypeScript can be compiled and checked against types made from the source's schemas.
//! What it reads and what it writes still travel through here, so that every panel
//! reads its output as it reads any topic (rule 1 of `docs/plan.md`):
//!
//! - The page says which output topics its scripts write, each with the schema its
//!   TypeScript return type gives (`Viewer::set_scripts`). Each becomes a [`Topic`] of
//!   JSON messages described by a JSON Schema, marked [`Topic::scripted`], listed with
//!   the source's own topics and offered to every processor. A topic the source offers
//!   itself, or another renderer's script writes, is refused with the reason, as
//!   Foxglove refuses it.
//! - A script's inputs reach the page through the `user_scripts` processor
//!   (`processor::scripts`), decoded, in log-time order, taken as fast as the page asks
//!   and no faster; one that cannot keep up has the oldest left out and counted.
//! - What the script returns comes back as JSON (`Viewer::script_messages`), with the
//!   log time of the message it answered, and is handed to every processor as a message
//!   of its topic, unless the processors started over (a seek) since its input was sent.
//!
//! A renderer's scripts go when it does.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use crate::topic::Topic;

/// The longest output topic name taken.
pub const LONGEST_TOPIC: usize = 256;
/// The most room one output schema may take, as JSON.
pub const LARGEST_SCHEMA: usize = 256 * 1024;

/// An output topic a renderer's script writes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ScriptOutput {
    /// The topic, such as `/studio_script/doubled`.
    pub topic: String,
    /// The name of its messages' type, from the script's return type: a schema of the
    /// source (`geometry_msgs/Pose`), one of Foxglove's (`foxglove.LocationFix`), or one
    /// the script declares itself.
    pub schema_name: String,
    /// A JSON Schema of its messages; `{}` when nothing is known of them.
    #[serde(default)]
    pub schema: Option<String>,
}

/// A message a script returned.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct ScriptMessage {
    /// Its output topic.
    pub topic: String,
    /// The log time of the input message it answered, in nanoseconds.
    pub log_time: u64,
    /// What the script returned, as JSON.
    pub message: serde_json::Value,
}

/// An output topic as the source holds it.
#[derive(Debug)]
pub(crate) struct Scripted {
    /// The renderer whose script writes it.
    pub viewer: u64,
    /// The topic every processor reads it as.
    pub topic: Arc<Topic>,
    /// The JSON Schema it was given, to tell a change from the same again.
    pub schema: String,
    /// Messages handed on so far.
    pub messages: AtomicU64,
}

impl Scripted {
    pub(crate) fn new(viewer: u64, output: &ScriptOutput) -> Self {
        let schema = output.schema.clone().unwrap_or_else(|| "{}".to_owned());
        Self {
            viewer,
            topic: Arc::new(Topic::scripted(&output.topic, &output.schema_name, &schema)),
            schema,
            messages: AtomicU64::new(0),
        }
    }

    /// Whether `output` says what this already is.
    pub(crate) fn same(&self, output: &ScriptOutput) -> bool {
        self.topic.schema == output.schema_name
            && self.schema == output.schema.as_deref().unwrap_or("{}")
    }
}

/// Why `output` cannot be taken, before looking at what else writes its topic.
pub(crate) fn malformed(output: &ScriptOutput) -> Option<String> {
    if output.topic.trim().is_empty() {
        return Some("A script's output needs a topic name".to_owned());
    }
    if output.topic.len() > LONGEST_TOPIC {
        return Some(format!(
            "Output topic names are at most {LONGEST_TOPIC} characters"
        ));
    }
    if output
        .schema
        .as_ref()
        .is_some_and(|s| s.len() > LARGEST_SCHEMA)
    {
        return Some(format!(
            "Output \"{}\" has a schema larger than {} KiB",
            output.topic,
            LARGEST_SCHEMA / 1024
        ));
    }
    None
}
