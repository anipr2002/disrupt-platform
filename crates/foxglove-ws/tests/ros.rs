//! The client against real ROS: foxglove_bridge on ROS 2 Jazzy and on ROS 1 Noetic, each
//! in a container beside a node whose messages, service and parameter are known in
//! advance (`scripts/ros/`). What arrives is checked against the bytes rclpy and rospy
//! wrote, worked out here by hand, which is also the first record of the layouts the
//! decoders must read.
//!
//! The containers are started once for these tests and left running, so the next run
//! starts in seconds; `docker compose -f scripts/ros/compose.yaml down` stops them. They
//! need Docker (on macOS, OrbStack or Docker Desktop). With `DISRUPT_SKIP_ROS=1` set,
//! these tests pass without running, for a computer that cannot run containers.

#![allow(
    clippy::expect_used,
    reason = "test setup should fail loudly; helpers outside #[test] functions are not covered by clippy.toml"
)]

mod support;

use std::time::Duration;

use disrupt_foxglove_ws::{Capability, Event, Parameter, ParameterValue, Subprotocol};
use support::{
    JAZZY, JAZZY_DEEP, NOETIC, WAIT, bridge, cdr_string, ros, ros1_string, string_schema,
};

/// The fixture's pose after its header's stamp and frame: position (1, 2, 3) and the
/// identity orientation (0, 0, 0, 1), as packed little-endian doubles.
fn pose_values() -> Vec<u8> {
    [1.0f64, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// CDR may pad a message to a multiple of four bytes. Padding holds whatever was in the
/// serializer's memory, not zeros (a SetBool response came with `ff 00 00` after its
/// bool), so it is counted and never compared.
fn assert_cdr_message(data: &[u8], expected: &[u8]) {
    assert!(
        data.len() >= expected.len() && data[..expected.len()] == *expected,
        "expected {expected:02x?}\n     got {data:02x?}"
    );
    let padding = data.len() - expected.len();
    assert!(
        padding < 4,
        "{padding} bytes after the message, more than padding: {data:02x?}"
    );
}

#[tokio::test]
async fn ros2_bridge_should_speak_an_sdk_version_and_describe_topics_in_ros2msg() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(JAZZY).await;

    let greeting = ros2.topic("/fixture/greeting").await;

    assert!(
        matches!(
            ros2.client.subprotocol(),
            Subprotocol::SdkV1 | Subprotocol::SdkV1_1
        ),
        "{:?}",
        ros2.client.subprotocol()
    );
    let info = ros2.client.server_info();
    assert_eq!(
        info.metadata.get("ROS_DISTRO").map(String::as_str),
        Some("jazzy")
    );
    for capability in [
        Capability::ClientPublish,
        Capability::Services,
        Capability::Parameters,
    ] {
        assert!(
            info.has(capability),
            "{capability:?} in {:?}",
            info.capabilities
        );
    }
    assert_eq!(greeting.encoding, "cdr");
    let schema = greeting.schema.as_ref().expect("a schema");
    assert_eq!(
        (schema.name.as_str(), schema.encoding.as_str()),
        ("std_msgs/msg/String", "ros2msg")
    );
    assert!(String::from_utf8_lossy(&schema.data).contains("string data"));
}

#[tokio::test]
async fn ros2_greeting_should_arrive_as_the_bytes_rclpy_wrote() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(JAZZY).await;
    let subscription = ros2.subscribe("/fixture/greeting").await;

    let data = ros2.message(subscription).await;

    assert_cdr_message(&data, &cdr_string("hello from ros 2"));
}

#[tokio::test]
async fn ros2_pose_should_arrive_with_its_doubles_aligned_to_eight_bytes() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(JAZZY).await;
    let subscription = ros2.subscribe("/fixture/pose").await;

    let data = ros2.message(subscription).await;

    // Header, then stamp (int32 sec, uint32 nanosec), then frame_id "map" with its NUL,
    // which ends at byte 12 after the encapsulation header; the doubles that follow are
    // aligned to 8 counted from there, which 12 + 4 already is.
    let mut expected = vec![0x00, 0x01, 0x00, 0x00];
    expected.extend_from_slice(&1i32.to_le_bytes());
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&4u32.to_le_bytes());
    expected.extend_from_slice(b"map\0");
    expected.extend_from_slice(&pose_values());
    assert_cdr_message(&data, &expected);
}

#[tokio::test]
async fn ros2_message_published_here_should_reach_the_node() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(JAZZY).await;
    let echoed = ros2.subscribe("/fixture/echo_out").await;
    let channel = ros2
        .client
        .advertise(
            "/fixture/echo_in",
            "cdr",
            Some(string_schema("std_msgs/msg/String", "ros2msg")),
        )
        .await
        .expect("advertises");

    // DDS takes a moment to match the bridge's new publisher with the node's subscriber,
    // and a message published before then is lost, so publish until one comes back.
    let sent = cdr_string("ping");
    let expected = cdr_string("echo: ping");
    let back = tokio::time::timeout(WAIT, async {
        loop {
            ros2.client
                .publish(channel, &sent)
                .await
                .expect("publishes");
            let reply = tokio::time::timeout(Duration::from_millis(300), async {
                loop {
                    match ros2.events.recv().await {
                        Some(Event::Message(m)) if m.subscription == echoed => return m.data,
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
    .expect("the node echoed the message");

    assert_cdr_message(&back, &expected);
}

#[tokio::test]
async fn ros2_service_should_answer_a_call_written_in_cdr() {
    if !ros().await {
        return;
    }
    let mut ros2 = bridge(JAZZY).await;
    let service = ros2.service("/fixture/set_flag").await;

    // std_srvs/SetBool request: the encapsulation header, then `bool data`, padded.
    let answer = ros2
        .client
        .call_service(service, "cdr", &[0x00, 0x01, 0x00, 0x00, 1, 0, 0, 0])
        .await
        .expect("answers");

    // Response: the header and `bool success`; three bytes of padding, whatever their
    // value, so that `string message` starts aligned to four; then the string.
    assert_eq!(answer.encoding, "cdr");
    let payload = &answer.payload[..];
    assert_eq!(
        &payload[..5],
        &[0x00, 0x01, 0x00, 0x00, 1],
        "{payload:02x?}"
    );
    let mut message = 8u32.to_le_bytes().to_vec();
    message.extend_from_slice(b"flag on\0");
    assert_cdr_message(&payload[8..], &message);
}

#[tokio::test]
async fn ros2_parameter_set_here_should_be_read_back() {
    if !ros().await {
        return;
    }
    let ros2 = bridge(JAZZY).await;
    let name = "/fixture.greeting".to_string();
    let wanted = format!("set at {:?}", std::time::SystemTime::now());

    ros2.client
        .set_parameters(&[Parameter {
            name: name.clone(),
            value: Some(ParameterValue::String(wanted.clone())),
        }])
        .await
        .expect("sets");
    let read = ros2
        .client
        .get_parameters(std::slice::from_ref(&name))
        .await
        .expect("gets");

    assert_eq!(
        read,
        vec![Parameter {
            name,
            value: Some(ParameterValue::String(wanted))
        }]
    );
}

#[tokio::test]
async fn ros1_bridge_should_speak_the_original_version_with_ros1_schemas() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(NOETIC).await;

    let greeting = ros1.topic("/fixture/greeting").await;

    assert_eq!(ros1.client.subprotocol(), Subprotocol::WebsocketV1);
    assert_eq!(greeting.encoding, "ros1");
    let schema = greeting.schema.as_ref().expect("a schema");
    // The ROS 1 bridge leaves the schema encoding out; it follows from `ros1`.
    assert_eq!(
        (schema.name.as_str(), schema.encoding.as_str()),
        ("std_msgs/String", "ros1msg")
    );
    assert!(String::from_utf8_lossy(&schema.data).contains("string data"));
}

#[tokio::test]
async fn ros1_greeting_should_arrive_as_the_bytes_rospy_wrote() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(NOETIC).await;
    let subscription = ros1.subscribe("/fixture/greeting").await;

    let data = ros1.message(subscription).await;

    assert_eq!(&data[..], &ros1_string("hello from ros 1")[..]);
}

#[tokio::test]
async fn ros1_pose_should_arrive_packed_with_no_alignment() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(NOETIC).await;
    let subscription = ros1.subscribe("/fixture/pose").await;

    let data = ros1.message(subscription).await;

    // Header: uint32 seq (counts up, so not checked), time stamp (uint32 secs, uint32
    // nsecs), string frame_id with no NUL; then seven doubles with no padding before them.
    let mut expected = Vec::new();
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&ros1_string("map"));
    expected.extend_from_slice(&pose_values());
    assert_eq!(&data[4..], &expected[..]);
}

#[tokio::test]
async fn ros1_message_published_here_should_reach_the_node() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(NOETIC).await;
    let echoed = ros1.subscribe("/fixture/echo_out").await;
    let channel = ros1
        .client
        .advertise(
            "/fixture/echo_in",
            "ros1",
            Some(string_schema("std_msgs/String", "ros1msg")),
        )
        .await
        .expect("advertises");

    let sent = ros1_string("ping");
    let back = tokio::time::timeout(WAIT, async {
        loop {
            ros1.client
                .publish(channel, &sent)
                .await
                .expect("publishes");
            let reply = tokio::time::timeout(Duration::from_millis(300), async {
                loop {
                    match ros1.events.recv().await {
                        Some(Event::Message(m)) if m.subscription == echoed => return m.data,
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
    .expect("the node echoed the message");

    assert_eq!(&back[..], &ros1_string("echo: ping")[..]);
}

#[tokio::test]
async fn ros1_service_should_answer_a_call_written_in_ros1() {
    if !ros().await {
        return;
    }
    let mut ros1 = bridge(NOETIC).await;
    let service = ros1.service("/fixture/set_flag").await;

    let answer = ros1
        .client
        .call_service(service, "ros1", &[1])
        .await
        .expect("answers");

    let mut expected = vec![1];
    expected.extend_from_slice(&ros1_string("flag on"));
    assert_eq!(&answer.payload[..], &expected[..]);
}

#[tokio::test]
async fn ros2_bridge_should_say_how_many_messages_it_keeps_per_topic() {
    if !ros().await {
        return;
    }
    // A bridge that keeps one message per topic loses every burst without a word, so the app
    // asks. A bridge leaves its own parameters out of the protocol's parameters, but answers
    // ROS 2's own `get_parameters` service, which it lists among the services it offers.
    for (url, node, keeps) in [
        (JAZZY, "foxglove_bridge", 1i64),
        (JAZZY_DEEP, "foxglove_bridge_deep", 1_000),
    ] {
        let mut ros2 = bridge(url).await;
        let service = ros2.service(&format!("/{node}/get_parameters")).await;

        // rcl_interfaces/srv/GetParameters request: `string[] names`, one name.
        let mut request = vec![0x00, 0x01, 0x00, 0x00];
        request.extend_from_slice(&1u32.to_le_bytes());
        request.extend_from_slice(&14u32.to_le_bytes());
        request.extend_from_slice(b"min_qos_depth\0");
        request.extend_from_slice(&[0, 0]);
        let answer = ros2
            .client
            .call_service(service, "cdr", &request)
            .await
            .expect("answers");

        // Response: `ParameterValue[] values`: the count, then `uint8 type` (2 is an
        // integer), `bool bool_value`, padding to eight, `int64 integer_value`.
        let payload = &answer.payload[..];
        assert_eq!(
            u32::from_le_bytes(payload[4..8].try_into().expect("4 bytes")),
            1,
            "{url}"
        );
        assert_eq!(payload[8], 2, "{url}: an integer");
        assert_eq!(
            i64::from_le_bytes(payload[12..20].try_into().expect("8 bytes")),
            keeps,
            "{url}"
        );
    }
}
