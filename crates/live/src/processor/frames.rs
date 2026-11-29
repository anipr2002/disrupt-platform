//! Transform Tree: every frame heard on the transform topics panels want
//! (`tf2_msgs/TFMessage` on `/tf` and `/tf_static`, `foxglove.FrameTransform` and
//! `foxglove.FrameTransforms`), each with its parent and its latest transform from it.
//!
//! Asked `{"topics":["/tf","/tf_static"]}`, it answers `{"frames":[{"frame","parent",
//! "translation":[x,y,z],"rotation":[x,y,z,w],"stamp_ns","received_ns","topic","count"}]}`,
//! by name, roots included with `parent` null and no transform. A frame given a new
//! parent keeps only the newest. A restart forgets every frame.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use disrupt_decode::Value;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use super::{Answer, Asked, Context, Message, Processor, Restart};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Clone)]
struct Frame {
    parent: String,
    translation: [f64; 3],
    rotation: [f64; 4],
    stamp_ns: i64,
    received_ns: i64,
    topic: Arc<str>,
    count: u64,
}

/// Transform Tree's processor.
pub(crate) struct Frames {
    frames: Mutex<BTreeMap<String, Frame>>,
}

pub(crate) fn make(_: &Context) -> Arc<dyn Processor> {
    Arc::new(Frames {
        frames: Mutex::new(BTreeMap::new()),
    })
}

fn number(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(0.0)
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        _ => None,
    }
}

fn time_ns(value: Option<&Value>) -> i64 {
    let Some(value) = value else { return 0 };
    let sec = number(value.get("sec")) as i64;
    let nsec = number(value.get("nsec").or_else(|| value.get("nanosec"))) as i64;
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

/// One transform as (parent, child, translation, rotation, stamp), from ROS's
/// `TransformStamped` or Foxglove's `FrameTransform`.
fn read_one(value: &Value) -> Option<(String, String, [f64; 3], [f64; 4], i64)> {
    if let Some(transform) = value.get("transform") {
        // geometry_msgs/TransformStamped
        let header = value.get("header")?;
        let parent = text(header.get("frame_id"))?;
        let child = text(value.get("child_frame_id"))?;
        let t = transform.get("translation")?;
        let r = transform.get("rotation")?;
        return Some((
            parent,
            child,
            [number(t.get("x")), number(t.get("y")), number(t.get("z"))],
            [
                number(r.get("x")),
                number(r.get("y")),
                number(r.get("z")),
                number(r.get("w")),
            ],
            time_ns(header.get("stamp")),
        ));
    }
    // foxglove.FrameTransform
    let parent = text(value.get("parent_frame_id"))?;
    let child = text(value.get("child_frame_id"))?;
    let t = value.get("translation")?;
    let r = value.get("rotation")?;
    Some((
        parent,
        child,
        [number(t.get("x")), number(t.get("y")), number(t.get("z"))],
        [
            number(r.get("x")),
            number(r.get("y")),
            number(r.get("z")),
            number(r.get("w")),
        ],
        time_ns(value.get("timestamp")),
    ))
}

#[derive(Deserialize)]
struct Question {
    topics: Vec<String>,
}

/// Whether messages of `schema` carry transforms.
fn is_transforms(schema: &str) -> bool {
    matches!(
        schema.replace("/msg/", "/").as_str(),
        "tf2_msgs/TFMessage"
            | "foxglove.FrameTransform"
            | "foxglove.FrameTransforms"
            | "foxglove_msgs/FrameTransform"
            | "foxglove_msgs/FrameTransforms"
    )
}

impl Processor for Frames {
    fn take(&self, messages: &[Message]) {
        let mut frames = lock(&self.frames);
        for message in messages {
            // Every topic some panel wants comes here; only transforms are read.
            if !is_transforms(&message.topic.schema) {
                continue;
            }
            let Ok(decoder) = &message.topic.decoder else {
                continue;
            };
            let Ok(decoded) = decoder.decode(&message.data) else {
                continue;
            };
            let many: Vec<&Value> = match decoded.get("transforms") {
                Some(Value::Array(items)) => items.iter().collect(),
                _ => vec![&decoded],
            };
            for one in many {
                let Some((parent, child, translation, rotation, stamp_ns)) = read_one(one)
                else {
                    continue;
                };
                let count = frames.get(&child).map_or(0, |was| was.count);
                frames.insert(
                    child,
                    Frame {
                        parent,
                        translation,
                        rotation,
                        stamp_ns,
                        received_ns: message.received_ns,
                        topic: Arc::clone(&message.topic.name),
                        count: count + 1,
                    },
                );
            }
        }
    }

    fn restart(&self, _: &Restart) {
        lock(&self.frames).clear();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        let frames = lock(&self.frames);
        let mut shown: BTreeMap<String, Json> = BTreeMap::new();
        for (child, frame) in frames.iter() {
            if !question.topics.iter().any(|t| **t == *frame.topic) {
                continue;
            }
            shown.insert(
                child.clone(),
                json!({
                    "frame": child,
                    "parent": frame.parent,
                    "translation": frame.translation,
                    "rotation": frame.rotation,
                    "stamp_ns": frame.stamp_ns.to_string(),
                    "received_ns": frame.received_ns.to_string(),
                    "topic": &*frame.topic,
                    "count": frame.count,
                }),
            );
        }
        // Roots: parents that are no frame's child.
        let parents: Vec<String> = shown
            .values()
            .filter_map(|frame| frame["parent"].as_str().map(str::to_string))
            .collect();
        for parent in parents {
            shown.entry(parent.clone()).or_insert_with(|| {
                json!({
                    "frame": parent,
                    "parent": null,
                    "translation": null,
                    "rotation": null,
                    "stamp_ns": null,
                    "received_ns": null,
                    "topic": null,
                    "count": 0,
                })
            });
        }
        Ok(Answer::Json(
            json!({ "frames": shown.into_values().collect::<Vec<_>>() }),
        ))
    }
}
