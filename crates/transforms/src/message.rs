//! Transforms read from decoded messages: `tf2_msgs/TFMessage` (and ROS 1's
//! `tf/tfMessage`), `geometry_msgs/TransformStamped`, and `foxglove.FrameTransform` and
//! `foxglove.FrameTransforms` in any encoding, as Foxglove's 3D panel takes them. A field a
//! message left out reads as Foxglove reads it: numbers as zero, `w` as one, names empty.

use disrupt_decode::Value;

use crate::buffer::{Buffer, Inserted, Kind, TransformStamped};
use crate::error::Refused;
use crate::transform::Transform;

/// Why a message gave no transforms.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    /// Its schema is not one that carries transforms.
    #[error("messages of \"{0}\" do not carry transforms")]
    NotTransforms(String),
}

#[derive(Clone, Copy)]
enum Shape {
    /// A list of `TransformStamped` under `transforms`.
    TfList,
    /// One `TransformStamped`.
    Tf,
    /// One `FrameTransform`.
    Frame,
    /// A list of `FrameTransform` under `transforms`.
    FrameList,
}

fn shape(schema: &str) -> Option<Shape> {
    // ROS 2 writes `pkg/msg/Type`, ROS 1 `pkg/Type`, protobuf and others `foxglove.Type`.
    let name = schema.replacen("/msg/", "/", 1);
    match name.as_str() {
        "tf2_msgs/TFMessage" | "tf/tfMessage" => Some(Shape::TfList),
        "geometry_msgs/TransformStamped" => Some(Shape::Tf),
        "foxglove.FrameTransform" | "foxglove_msgs/FrameTransform" => Some(Shape::Frame),
        "foxglove.FrameTransforms" | "foxglove_msgs/FrameTransforms" => Some(Shape::FrameList),
        _ => None,
    }
}

/// Whether messages of this schema carry transforms.
pub fn carries_transforms(schema: &str) -> bool {
    shape(schema).is_some()
}

/// Whether a topic's transforms are static, by Foxglove's rule: its name ends in
/// `tf_static` or `static_transform`.
pub fn is_static_topic(topic: &str) -> bool {
    topic.ends_with("tf_static") || topic.ends_with("static_transform")
}

/// The transforms a decoded message carries, in the order it carries them.
pub fn transforms_from(
    schema: &str,
    message: &Value,
) -> Result<Vec<TransformStamped>, MessageError> {
    let Some(shape) = shape(schema) else {
        return Err(MessageError::NotTransforms(schema.to_owned()));
    };
    let list = || match message.get("transforms") {
        Some(Value::Array(items)) => items.as_slice(),
        _ => &[],
    };
    Ok(match shape {
        Shape::Tf => vec![from_tf(message)],
        Shape::Frame => vec![from_frame(message)],
        Shape::TfList => list().iter().map(from_tf).collect(),
        Shape::FrameList => list().iter().map(from_frame).collect(),
    })
}

impl Buffer {
    /// Keeps every transform a message on `topic` carries, static if the topic's name says
    /// so ([`is_static_topic`]), and says what became of each.
    pub fn insert_message(
        &mut self,
        topic: &str,
        schema: &str,
        message: &Value,
    ) -> Result<Vec<Result<Inserted, Refused>>, MessageError> {
        let kind = if is_static_topic(topic) {
            Kind::Static
        } else {
            Kind::Dynamic
        };
        Ok(transforms_from(schema, message)?
            .iter()
            .map(|t| self.insert(t, kind))
            .collect())
    }
}

fn from_tf(tf: &Value) -> TransformStamped {
    let header = tf.get("header");
    let transform = tf.get("transform");
    TransformStamped {
        parent: text(header.and_then(|h| h.get("frame_id"))),
        child: text(tf.get("child_frame_id")),
        stamp: stamp(header.and_then(|h| h.get("stamp"))),
        transform: Transform::new(
            vector(transform.and_then(|t| t.get("translation"))),
            quaternion(transform.and_then(|t| t.get("rotation"))),
        ),
    }
}

fn from_frame(frame: &Value) -> TransformStamped {
    TransformStamped {
        parent: text(frame.get("parent_frame_id")),
        child: text(frame.get("child_frame_id")),
        stamp: stamp(frame.get("timestamp")),
        transform: Transform::new(
            vector(frame.get("translation")),
            quaternion(frame.get("rotation")),
        ),
    }
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn number(value: Option<&Value>, name: &str, default: f64) -> f64 {
    value
        .and_then(|v| v.get(name))
        .and_then(Value::as_f64)
        .unwrap_or(default)
}

fn vector(value: Option<&Value>) -> [f64; 3] {
    ["x", "y", "z"].map(|n| number(value, n, 0.0))
}

fn quaternion(value: Option<&Value>) -> [f64; 4] {
    [
        number(value, "x", 0.0),
        number(value, "y", 0.0),
        number(value, "z", 0.0),
        number(value, "w", 1.0),
    ]
}

/// A `{sec, nsec}` time in nanoseconds; ROS 2's `nanosec` is read too, should a message
/// carry it under that name. Saturates rather than wrapping.
fn stamp(value: Option<&Value>) -> i64 {
    let part = |name: &str| match value.and_then(|v| v.get(name)) {
        Some(Value::Int(i)) => *i,
        Some(Value::UInt(u)) => i64::try_from(*u).unwrap_or(i64::MAX),
        Some(other) => other.as_f64().map_or(0, |f| f as i64),
        None => 0,
    };
    let nsec = if value.and_then(|v| v.get("nsec")).is_some() {
        part("nsec")
    } else {
        part("nanosec")
    };
    part("sec")
        .saturating_mul(1_000_000_000)
        .saturating_add(nsec)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn message(fields: Vec<(&str, Value)>) -> Value {
        Value::Message(fields.into_iter().map(|(n, v)| (Arc::from(n), v)).collect())
    }

    fn xyz(x: f64, y: f64, z: f64) -> Value {
        message(vec![
            ("x", Value::Float(x)),
            ("y", Value::Float(y)),
            ("z", Value::Float(z)),
        ])
    }

    fn time(sec: i64, nsec: u64) -> Value {
        message(vec![("sec", Value::Int(sec)), ("nsec", Value::UInt(nsec))])
    }

    fn transform_stamped(parent: &str, child: &str) -> Value {
        message(vec![
            (
                "header",
                message(vec![
                    ("stamp", time(3, 5)),
                    ("frame_id", Value::String(parent.into())),
                ]),
            ),
            ("child_frame_id", Value::String(child.into())),
            (
                "transform",
                message(vec![
                    ("translation", xyz(1.0, 2.0, 3.0)),
                    (
                        "rotation",
                        message(vec![
                            ("x", Value::Float(0.0)),
                            ("y", Value::Float(0.0)),
                            ("z", Value::Float(1.0)),
                            ("w", Value::Float(0.0)),
                        ]),
                    ),
                ]),
            ),
        ])
    }

    fn frame_transform(parent: &str, child: &str) -> Value {
        message(vec![
            ("timestamp", time(7, 9)),
            ("parent_frame_id", Value::String(parent.into())),
            ("child_frame_id", Value::String(child.into())),
            ("translation", xyz(4.0, 5.0, 6.0)),
        ])
    }

    #[test]
    fn transforms_from_should_read_a_tf_message() {
        let tf = message(vec![(
            "transforms",
            Value::Array(vec![
                transform_stamped("map", "base"),
                transform_stamped("base", "arm"),
            ]),
        )]);

        let read = transforms_from("tf2_msgs/msg/TFMessage", &tf);

        assert_eq!(
            read.map(|v| v
                .into_iter()
                .map(|t| (t.parent, t.child))
                .collect::<Vec<_>>()),
            Ok(vec![
                ("map".into(), "base".into()),
                ("base".into(), "arm".into())
            ])
        );
    }

    #[test]
    fn transforms_from_should_read_every_field_of_a_transform_stamped() {
        let read = transforms_from(
            "geometry_msgs/TransformStamped",
            &transform_stamped("map", "base"),
        );

        assert_eq!(
            read,
            Ok(vec![TransformStamped {
                parent: "map".into(),
                child: "base".into(),
                stamp: 3_000_000_005,
                transform: Transform::new([1.0, 2.0, 3.0], [0.0, 0.0, 1.0, 0.0]),
            }])
        );
    }

    #[test]
    fn transforms_from_should_read_a_frame_transform_with_the_rotation_left_out_as_identity() {
        let read = transforms_from(
            "foxglove.FrameTransform",
            &frame_transform("world", "robot"),
        );

        assert_eq!(
            read,
            Ok(vec![TransformStamped {
                parent: "world".into(),
                child: "robot".into(),
                stamp: 7_000_000_009,
                transform: Transform::new([4.0, 5.0, 6.0], [0.0, 0.0, 0.0, 1.0]),
            }])
        );
    }

    #[test]
    fn transforms_from_should_read_frame_transforms() {
        let frames = message(vec![(
            "transforms",
            Value::Array(vec![frame_transform("a", "b"), frame_transform("b", "c")]),
        )]);

        let read = transforms_from("foxglove_msgs/msg/FrameTransforms", &frames);

        assert_eq!(read.map(|v| v.len()), Ok(2));
    }

    #[test]
    fn transforms_from_should_read_ros1s_old_tf_message() {
        let tf = message(vec![(
            "transforms",
            Value::Array(vec![transform_stamped("map", "base")]),
        )]);

        assert_eq!(transforms_from("tf/tfMessage", &tf).map(|v| v.len()), Ok(1));
    }

    #[test]
    fn transforms_from_should_read_ros2s_nanosec() {
        let mut frame = frame_transform("a", "b");
        if let Value::Message(fields) = &mut frame {
            fields[0].1 = message(vec![("sec", Value::Int(1)), ("nanosec", Value::UInt(2))]);
        }

        let read = transforms_from("foxglove.FrameTransform", &frame);

        assert_eq!(read.map(|v| v[0].stamp), Ok(1_000_000_002));
    }

    #[test]
    fn transforms_from_should_refuse_another_schema() {
        assert_eq!(
            transforms_from("geometry_msgs/msg/PoseStamped", &Value::Null),
            Err(MessageError::NotTransforms(
                "geometry_msgs/msg/PoseStamped".into()
            ))
        );
    }

    #[test]
    fn transforms_from_should_read_a_message_with_nothing_in_it_as_empty() {
        let read = transforms_from("tf2_msgs/TFMessage", &Value::Null);

        assert_eq!(read, Ok(vec![]));
    }

    #[test]
    fn is_static_topic_should_follow_foxgloves_names() {
        assert!(is_static_topic("/tf_static"));
        assert!(is_static_topic("/robot/static_transform"));
        assert!(!is_static_topic("/tf"));
    }

    #[test]
    fn carries_transforms_should_know_each_schema() {
        assert!(carries_transforms("tf2_msgs/msg/TFMessage"));
        assert!(carries_transforms("foxglove.FrameTransforms"));
        assert!(!carries_transforms("std_msgs/String"));
    }

    #[test]
    fn insert_message_should_keep_a_static_topics_transforms_forever() {
        let mut b = Buffer::new();
        let tf = message(vec![(
            "transforms",
            Value::Array(vec![transform_stamped("map", "base")]),
        )]);

        let results = b.insert_message("/tf_static", "tf2_msgs/msg/TFMessage", &tf);

        assert_eq!(results.map(|r| r.len()), Ok(1));
        assert!(b.lookup("map", "base", 1_000_000_000_000).is_ok());
    }
}
