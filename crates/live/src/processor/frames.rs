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

/// One transform as read: parent, child, translation, rotation (x y z w) and stamp in
/// nanoseconds.
type Read = (String, String, [f64; 3], [f64; 4], i64);

/// One transform, from ROS's `TransformStamped` or Foxglove's `FrameTransform`.
fn read_one(value: &Value) -> Option<Read> {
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
                let Some((parent, child, translation, rotation, stamp_ns)) = read_one(one) else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Ros1};

    /// `tf2_msgs/TFMessage` as ROS 1 defines it.
    const TF: &str = "geometry_msgs/TransformStamped[] transforms\n\
        ================================================================================\n\
        MSG: geometry_msgs/TransformStamped\nHeader header\nstring child_frame_id\nTransform transform\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n\
        ================================================================================\n\
        MSG: geometry_msgs/Transform\nVector3 translation\nQuaternion rotation\n\
        ================================================================================\n\
        MSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n\
        ================================================================================\n\
        MSG: geometry_msgs/Quaternion\nfloat64 x\nfloat64 y\nfloat64 z\nfloat64 w\n";

    fn tf(name: &str) -> Arc<crate::topic::Topic> {
        testing::ros1_topic(name, "tf2_msgs/TFMessage", TF)
    }

    /// Transforms of (parent, child, x) stamped `stamp_ns`.
    fn transforms(stamp_ns: u64, each: &[(&str, &str, f64)]) -> Vec<u8> {
        let mut message = Ros1::default().len(each.len());
        for (parent, child, x) in each {
            message = message
                .u32(0)
                .time(stamp_ns)
                .string(parent)
                .string(child)
                .f64(*x)
                .f64(2.0)
                .f64(3.0)
                .f64(0.0)
                .f64(0.0)
                .f64(0.0)
                .f64(1.0);
        }
        message.done()
    }

    fn frames() -> Arc<dyn Processor> {
        make(&testing::context(&testing::feed()))
    }

    fn tree(answer: &Json) -> Vec<(String, Json)> {
        answer["frames"]
            .as_array()
            .expect("frames")
            .iter()
            .map(|f| {
                (
                    f["frame"].as_str().expect("a name").to_string(),
                    f["parent"].clone(),
                )
            })
            .collect()
    }

    #[test]
    fn every_frame_should_be_listed_with_its_parent_and_roots_with_none() {
        let frames = frames();
        frames.take(&[testing::message(
            &tf("/tf"),
            5,
            transforms(7, &[("map", "odom", 1.0), ("odom", "base_link", 0.5)]),
        )]);

        let answer = testing::ask_json(&*frames, json!({"topics": ["/tf"]}));

        assert_eq!(
            tree(&answer),
            [
                ("base_link".into(), json!("odom")),
                ("map".into(), Json::Null),
                ("odom".into(), json!("map")),
            ]
        );
        let odom = &answer["frames"][2];
        assert_eq!(odom["translation"], json!([1.0, 2.0, 3.0]));
        assert_eq!(odom["rotation"], json!([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(odom["stamp_ns"], "7");
        assert_eq!(odom["received_ns"], "5");
        assert_eq!(odom["topic"], "/tf");
        assert_eq!(odom["count"], 1);
        assert_eq!(answer["frames"][1]["count"], 0);
    }

    #[test]
    fn frame_given_a_new_parent_should_keep_only_the_newest() {
        let frames = frames();
        frames.take(&[
            testing::message(&tf("/tf"), 1, transforms(1, &[("odom", "base_link", 1.0)])),
            testing::message(&tf("/tf"), 2, transforms(2, &[("map", "base_link", 4.0)])),
        ]);

        let answer = testing::ask_json(&*frames, json!({"topics": ["/tf"]}));

        assert_eq!(
            tree(&answer),
            [
                ("base_link".into(), json!("map")),
                ("map".into(), Json::Null)
            ]
        );
        assert_eq!(answer["frames"][0]["count"], 2);
        assert_eq!(answer["frames"][0]["translation"][0], 4.0);
    }

    #[test]
    fn frames_of_topics_not_asked_for_should_be_left_out() {
        let frames = frames();
        frames.take(&[
            testing::message(&tf("/tf"), 1, transforms(1, &[("odom", "base_link", 1.0)])),
            testing::message(
                &tf("/tf_static"),
                1,
                transforms(1, &[("base_link", "camera", 1.0)]),
            ),
        ]);

        let answer = testing::ask_json(&*frames, json!({"topics": ["/tf_static"]}));

        assert_eq!(
            tree(&answer),
            [
                ("base_link".into(), Json::Null),
                ("camera".into(), json!("base_link"))
            ]
        );
    }

    #[test]
    fn foxglove_frame_transform_should_be_read_by_its_fields() {
        let frames = frames();
        let topic = testing::json_topic("/frames", "foxglove.FrameTransform");
        let message = json!({
            "timestamp": {"sec": 1, "nsec": 2},
            "parent_frame_id": "world",
            "child_frame_id": "arm",
            "translation": {"x": 1.0, "y": 0.0, "z": 0.0},
            "rotation": {"x": 0.0, "y": 0.0, "z": 0.0, "w": 1.0},
        });
        frames.take(&[testing::message(
            &topic,
            3,
            message.to_string().into_bytes(),
        )]);

        let answer = testing::ask_json(&*frames, json!({"topics": ["/frames"]}));

        assert_eq!(
            tree(&answer),
            [("arm".into(), json!("world")), ("world".into(), Json::Null)]
        );
        assert_eq!(answer["frames"][0]["stamp_ns"], "1000000002");
    }

    #[test]
    fn messages_that_are_not_transforms_should_be_passed_over() {
        let frames = frames();
        let other = testing::json_topic("/frames", "foxglove.PoseInFrame");
        let message = json!({"parent_frame_id": "a", "child_frame_id": "b", "translation": {}, "rotation": {}});
        frames.take(&[testing::message(
            &other,
            1,
            message.to_string().into_bytes(),
        )]);

        let answer = testing::ask_json(&*frames, json!({"topics": ["/frames"]}));

        assert_eq!(answer["frames"], json!([]));
    }

    #[test]
    fn restart_should_forget_every_frame() {
        let frames = frames();
        frames.take(&[testing::message(
            &tf("/tf"),
            1,
            transforms(1, &[("odom", "base_link", 1.0)]),
        )]);

        frames.restart(&Restart {
            why: crate::processor::Why::Opened,
            at_ns: None,
            epoch: 2,
        });

        assert_eq!(
            testing::ask_json(&*frames, json!({"topics": ["/tf"]}))["frames"],
            json!([])
        );
    }
}
