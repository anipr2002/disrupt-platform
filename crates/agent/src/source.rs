//! The source the app shows (a ROS bridge, rosbridge, or recordings played back), as
//! agents look at it.
//!
//! This crate does not open sources: the app does, and hands the tools a [`SourceLook`]
//! onto the one it has open. Both calls only look; neither subscribes to anything for
//! longer than it takes to answer, nor changes what the person's panels show.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde_json::Value;

/// The longest `message` waits for a topic's first message, in seconds, unless told.
pub const MESSAGE_PATIENCE_S: f64 = 3.0;
/// The longest `message` may be told to wait, in seconds.
pub const MOST_MESSAGE_PATIENCE_S: f64 = 10.0;

/// A source's latest message, as the agent is given it.
pub type Latest = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'static>>;

/// The source open in the app, as the tools look at it.
pub trait SourceLook: Send + Sync {
    /// How the source stands, every topic it offers and the problems the app knows of,
    /// as JSON for the agent: at least `state` and a `topics` array, and `problems`.
    fn describe(&self) -> Value;

    /// The latest message on `topic`, decoded and cut down to what a screen can show,
    /// waiting up to `patience` for one to come. Says why when the source offers no such
    /// topic, cannot read it, or sent nothing in that time.
    fn latest(&self, topic: String, patience: Duration) -> Latest;
}

/// A few words for the operator about what `describe` gave.
pub(crate) fn described_words(described: &Value) -> String {
    let state = described
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("idle");
    if state == "idle" {
        return "No source open".to_owned();
    }
    let topics = described
        .get("topics")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let problems = described
        .get("problems")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let topics = match topics {
        1 => "1 topic".to_owned(),
        n => format!("{n} topics"),
    };
    let problems = match problems {
        0 => String::new(),
        1 => ", 1 problem".to_owned(),
        n => format!(", {n} problems"),
    };
    format!("{state}, {topics}{problems}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn described_words_should_say_no_source_when_idle() {
        assert_eq!(
            described_words(&json!({"state": "idle", "topics": []})),
            "No source open"
        );
    }

    #[test]
    fn described_words_should_count_topics_and_problems() {
        let described = json!({
            "state": "connected",
            "topics": [{"topic": "/a"}, {"topic": "/b"}],
            "problems": [{"message": "late"}],
        });
        assert_eq!(
            described_words(&described),
            "connected, 2 topics, 1 problem"
        );
    }

    #[test]
    fn described_words_should_leave_out_problems_when_there_are_none() {
        let described = json!({"state": "connected", "topics": [{"topic": "/a"}], "problems": []});
        assert_eq!(described_words(&described), "connected, 1 topic");
    }
}
