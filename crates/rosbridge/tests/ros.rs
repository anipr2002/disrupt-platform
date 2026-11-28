//! The client against real rosbridge: 2.7 on ROS 2 Jazzy and 0.11 on ROS 1 Noetic, in the
//! containers of `scripts/ros/`, beside nodes whose messages, service and topics are known
//! in advance. What arrives is checked against the bytes rclpy and rospy wrote, the same
//! bytes `crates/foxglove-ws/tests/ros.rs` checks through foxglove_bridge, and the
//! definitions rosapi gives are read with `crates/decode`.
//!
//! The containers are started once for these tests and left running; `docker compose -f
//! scripts/ros/compose.yaml down` stops them. With `DISRUPT_SKIP_ROS=1` set, these tests
//! pass without running, for a computer that cannot run containers.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::time::Duration;

use disrupt_decode::{Decoder, Value};
use disrupt_rosbridge::{ClientError, Event, Options, Request, RosVersion, connect};
use serde_json::json;
use support::{
    Bridge, ROS1, ROS2, WAIT, assert_cdr_message, bridge, bridge_with, cdr_string, pose_values,
    ros, ros1_string, run_in,
};

#[tokio::test]
async fn ros2_rosbridge_should_list_topics_with_full_ros2_definitions() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(ROS2).await;

    let pose = ros2.topic("/fixture/pose").await;

    assert_eq!(ros2.client.ros_version(), RosVersion::Ros2);
    assert_eq!(pose.encoding, "cdr");
    let schema = pose.schema.as_ref().expect("a schema");
    assert_eq!(
        (schema.name.as_str(), schema.encoding.as_str()),
        ("geometry_msgs/msg/PoseStamped", "ros2msg")
    );
    let definition = String::from_utf8_lossy(&schema.data);
    for part in [
        "std_msgs/Header header",
        "MSG: geometry_msgs/Pose",
        "MSG: builtin_interfaces/Time",
    ] {
        assert!(definition.contains(part), "{part} in {definition}");
    }
}

#[tokio::test]
async fn ros1_rosbridge_should_list_topics_with_full_ros1_definitions() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(ROS1).await;

    let pose = ros1.topic("/fixture/pose").await;

    assert_eq!(ros1.client.ros_version(), RosVersion::Ros1);
    assert_eq!(pose.encoding, "ros1");
    let schema = pose.schema.as_ref().expect("a schema");
    assert_eq!(
        (schema.name.as_str(), schema.encoding.as_str()),
        ("geometry_msgs/PoseStamped", "ros1msg")
    );
    let definition = String::from_utf8_lossy(&schema.data);
    for part in [
        "Header header",
        "MSG: std_msgs/Header",
        "MSG: geometry_msgs/Pose",
    ] {
        assert!(definition.contains(part), "{part} in {definition}");
    }
}

#[tokio::test]
async fn every_definition_rosapi_lists_should_be_read_by_the_decoders() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        let ros = bridge(url).await;
        let channels = ros.client.channels();
        assert!(channels.len() >= 8, "{url}: {channels:?}");

        for channel in channels {
            let schema = channel.schema.as_ref().expect("a schema");
            if let Err(error) = Decoder::new(
                &channel.encoding,
                &schema.name,
                &schema.encoding,
                &schema.data,
            ) {
                panic!("{url} {}: {error}", channel.topic);
            }
        }
    }
}

#[tokio::test]
async fn ros2_greeting_should_arrive_as_the_bytes_rclpy_wrote() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(ROS2).await;
    let subscription = ros2.subscribe("/fixture/greeting").await;

    let data = ros2.message(subscription).await;

    assert_cdr_message(&data, &cdr_string("hello from ros 2"));
}

#[tokio::test]
async fn ros2_pose_should_arrive_with_its_doubles_aligned_to_eight_bytes() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(ROS2).await;
    let subscription = ros2.subscribe("/fixture/pose").await;

    let data = ros2.message(subscription).await;

    // Header, stamp (int32 sec, uint32 nanosec), frame_id "map" with its NUL ending at
    // byte 12 of the body, then the doubles aligned to 8 from there.
    let mut expected = vec![0x00, 0x01, 0x00, 0x00];
    expected.extend_from_slice(&1i32.to_le_bytes());
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&4u32.to_le_bytes());
    expected.extend_from_slice(b"map\0");
    expected.extend_from_slice(&pose_values());
    assert_cdr_message(&data, &expected);
}

#[tokio::test]
async fn ros1_greeting_should_arrive_as_the_bytes_rospy_wrote() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(ROS1).await;
    let subscription = ros1.subscribe("/fixture/greeting").await;

    let data = ros1.message(subscription).await;

    assert_eq!(&data[..], &ros1_string("hello from ros 1")[..]);
}

#[tokio::test]
async fn ros1_pose_should_arrive_packed_with_no_alignment() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(ROS1).await;
    let subscription = ros1.subscribe("/fixture/pose").await;

    let data = ros1.message(subscription).await;

    // uint32 seq (counts up, so not checked), time stamp, frame_id with no NUL, then the
    // seven doubles with no padding.
    let mut expected = Vec::new();
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&ros1_string("map"));
    expected.extend_from_slice(&pose_values());
    assert_eq!(&data[4..], &expected[..]);
}

#[tokio::test]
async fn messages_should_decode_with_the_definitions_rosapi_gave() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        let mut ros = bridge(url).await;
        let channel = ros.topic("/fixture/pose").await;
        let subscription = ros.subscribe("/fixture/pose").await;
        let data = ros.message(subscription).await;
        let schema = channel.schema.as_ref().expect("a schema");
        let decoder = Decoder::new(
            &channel.encoding,
            &schema.name,
            &schema.encoding,
            &schema.data,
        )
        .expect("reads the definition");

        let pose = decoder.decode(&data).expect("decodes");

        assert_eq!(
            pose.at(&["pose", "position", "z"]).and_then(Value::as_f64),
            Some(3.0),
            "{url}"
        );
        assert_eq!(
            pose.at(&["header", "frame_id"]),
            Some(&Value::String("map".into())),
            "{url}"
        );
    }
}

#[tokio::test]
async fn first_message_should_be_announced_with_the_time_since_subscribing() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        let mut ros = bridge(url).await;
        let subscription = ros.subscribe("/fixture/greeting").await;

        let after = ros
            .until("the first message", |_, event| match event {
                Event::Receiving {
                    subscription: s,
                    after,
                } if s == subscription => Some(after),
                Event::Message(m) if m.subscription == subscription => {
                    panic!("a message came before it was announced")
                }
                _ => None,
            })
            .await;

        // The node publishes at 10 Hz; the rest is rosbridge making its ROS subscription.
        eprintln!("{url}: first message {after:?} after subscribing");
        assert!(after < Duration::from_secs(5), "{url}: {after:?}");
    }
}

/// Publishes until the node echoes the message back, since a message published before ROS
/// matches rosbridge's new publisher with the node's subscriber is lost.
async fn echo(ros: &mut Bridge, type_name: &str) -> bytes::Bytes {
    let echoed = ros.subscribe("/fixture/echo_out").await;
    let publication = ros
        .client
        .advertise("/fixture/echo_in", type_name)
        .await
        .expect("advertises");
    let message = json!({"data": "ping"});
    tokio::time::timeout(WAIT, async {
        loop {
            ros.client
                .publish(publication, &message)
                .await
                .expect("publishes");
            let reply = tokio::time::timeout(Duration::from_millis(300), async {
                loop {
                    match ros.events.recv().await {
                        Some(Event::Message(m)) if m.subscription == echoed => return m.data,
                        Some(Event::Refused { request, reason }) => {
                            panic!("{request:?} refused: {reason}")
                        }
                        Some(_) => continue,
                        None => panic!("the connection closed"),
                    }
                }
            })
            .await;
            if let Ok(data) = reply {
                return data;
            }
        }
    })
    .await
    .expect("the node echoed the message")
}

#[tokio::test]
async fn ros2_message_published_here_should_reach_the_node() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(ROS2).await;

    let back = echo(&mut ros2, "std_msgs/msg/String").await;

    assert_cdr_message(&back, &cdr_string("echo: ping"));
}

#[tokio::test]
async fn ros1_message_published_here_should_reach_the_node() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(ROS1).await;

    let back = echo(&mut ros1, "std_msgs/String").await;

    assert_eq!(&back[..], &ros1_string("echo: ping")[..]);
}

#[tokio::test]
async fn service_should_answer_a_call_written_in_json() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        let ros = bridge(url).await;

        let answer = ros
            .client
            .call_service("/fixture/set_flag", &json!({"data": true}))
            .await
            .expect("answers");

        assert_eq!(
            answer,
            json!({"success": true, "message": "flag on"}),
            "{url}"
        );
    }
}

#[tokio::test]
async fn service_call_rosbridge_cannot_make_should_fail_with_its_reason() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        let ros = bridge(url).await;

        let error = ros
            .client
            .call_service("/fixture/set_flag", &json!({"data": "yes"}))
            .await
            .expect_err("refused");

        assert!(
            matches!(&error, ClientError::ServiceFailed(why) if why.contains("data")),
            "{url}: {error}"
        );
    }
}

#[tokio::test]
async fn advertising_a_topic_as_another_type_should_be_refused_with_rosbridges_reason() {
    if !ros().await {
        return;
    }
    for (url, wrong) in [(ROS2, "std_msgs/msg/Int32"), (ROS1, "std_msgs/Int32")] {
        let mut ros = bridge(url).await;
        assert!(ros.client.watching_log(), "{url}");

        let publication = ros
            .client
            .advertise("/fixture/echo_in", wrong)
            .await
            .expect("sends");

        let reason = ros
            .until(&format!("{url}: the refusal"), |_, event| match event {
                Event::Refused {
                    request: Request::Advertise(id),
                    reason,
                } if id == publication => Some(reason),
                _ => None,
            })
            .await;
        assert!(reason.contains("already established"), "{url}: {reason}");
        assert!(matches!(
            ros.client.publish(publication, &json!({"data": 1})).await,
            Err(ClientError::UnknownPublication(id)) if id == publication
        ));
    }
}

#[tokio::test]
async fn a_message_rosbridge_cannot_publish_should_be_refused_with_its_reason() {
    if !ros().await {
        return;
    }
    for (url, type_name) in [(ROS2, "std_msgs/msg/String"), (ROS1, "std_msgs/String")] {
        let mut ros = bridge(url).await;
        let publication = ros
            .client
            .advertise("/fixture/echo_in", type_name)
            .await
            .expect("advertises");

        ros.client
            .publish(publication, &json!({"data": 5}))
            .await
            .expect("sends");

        let reason = ros
            .until(&format!("{url}: the refusal"), |_, event| match event {
                Event::Refused {
                    request: Request::Publish(id),
                    reason,
                } if id == publication => Some(reason),
                _ => None,
            })
            .await;
        assert!(reason.contains("requires a string"), "{url}: {reason}");
    }
}

#[tokio::test]
async fn time_should_be_taken_from_clock_when_the_robot_publishes_it() {
    if !ros().await {
        return;
    }
    // A clock only for as long as this test needs it; nothing in the containers runs on
    // simulated time, so it changes nothing else.
    run_in(
        "jazzy",
        r#"timeout 25 ros2 topic pub -r 10 /clock rosgraph_msgs/msg/Clock "{clock: {sec: 42, nanosec: 7}}""#,
    );
    run_in(
        "noetic",
        r#"timeout 25 rostopic pub -r 10 /clock rosgraph_msgs/Clock "clock: {secs: 43, nsecs: 8}""#,
    );
    for (url, expected) in [(ROS2, 42_000_000_007u64), (ROS1, 43_000_000_008)] {
        let mut ros = bridge_with(
            url,
            Options {
                refresh_every: Duration::from_millis(500),
                ..Options::default()
            },
        )
        .await;

        let time = ros
            .until("the clock", |_, event| match event {
                Event::Time(time) => Some(time),
                _ => None,
            })
            .await;

        assert_eq!(time, expected, "{url}");
        assert_eq!(ros.client.time(), Some(expected), "{url}");
    }
}

#[tokio::test]
async fn answers_rosbridge_splits_into_fragments_should_be_put_back_together() {
    if !ros().await {
        return;
    }
    for url in [ROS2, ROS1] {
        // Every answer longer than 200 characters comes in fragments from now on, the
        // listing of topics (some 20 kB) among them. The log is not watched, since its lines
        // are messages too, and rosbridge cannot split those (`docs/learnings.md`).
        let ros = bridge_with(
            url,
            Options {
                fragment_size: Some(200),
                watch_log: false,
                ..Options::default()
            },
        )
        .await;

        ros.client.refresh().await.expect("lists again");

        let pose = ros
            .client
            .channels()
            .into_iter()
            .find(|c| c.topic == "/fixture/pose")
            .expect("listed");
        let schema = pose.schema.as_ref().expect("a schema");
        assert!(schema.data.len() > 1_000, "{url}: {}", schema.data.len());
        assert_eq!(ros.client.stats().unreadable, 0, "{url}");
    }
}

#[tokio::test]
async fn connect_should_fail_when_nothing_answers() {
    // A port nothing listens on.
    let error = connect("ws://127.0.0.1:9", Options::default())
        .await
        .expect_err("fails");

    assert!(matches!(error, ClientError::Connect(_)), "{error}");
}
