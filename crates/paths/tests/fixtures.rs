//! Paths read from messages the real bridges sent (`crates/decode/fixtures`): for every
//! path below and every captured message, a compiled reader must give exactly what
//! evaluating the decoded message gives. Some answers are also known from what the fixture
//! nodes in `scripts/ros/` publish, and from what was captured.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use disrupt_paths::{Path, Variables};
use serde_json::{Value as Json, json};
use support::{captured, json as to_json};

/// Each path's answer for each captured message, after checking that compiled and
/// evaluated agree on it.
fn agree(folder: &str, paths: &[&str]) -> Vec<Vec<Vec<Json>>> {
    let captured = captured(folder);
    let definitions = captured.decoder.definitions();
    let vars = Variables::new();
    paths
        .iter()
        .map(|path| {
            let checked = Path::parse(path)
                .unwrap()
                .check(definitions)
                .unwrap_or_else(|e| panic!("{folder} {path}: {e}"));
            let reader = checked.compile(captured.format.encoding());
            captured
                .messages
                .iter()
                .map(|bytes| {
                    let decoded = captured.decoder.decode(bytes).unwrap();
                    let evaluated = to_json(&checked.evaluate(&decoded, &vars));
                    let read = to_json(&reader.read(bytes, &vars).unwrap());
                    assert_eq!(
                        read, evaluated,
                        "{folder} {path}: compiled and evaluated differ"
                    );
                    evaluated
                })
                .collect()
        })
        .collect()
}

/// The answer for the first captured message.
fn first(folder: &str, path: &str) -> Vec<Json> {
    agree(folder, &[path]).remove(0).remove(0)
}

fn offset(folder: &str, path: &str) -> Option<usize> {
    let captured = captured(folder);
    Path::parse(path)
        .unwrap()
        .check(captured.decoder.definitions())
        .unwrap()
        .compile(captured.format.encoding())
        .offset()
}

const POSE_PATHS: &[&str] = &[
    "/p",
    "/p.header",
    "/p.header.stamp",
    "/p.header.frame_id",
    "/p.pose",
    "/p.pose.position",
    "/p.pose.position.x",
    "/p.pose.position.y",
    "/p.pose.position.z",
    "/p.pose.orientation.x",
    "/p.pose.orientation.w",
    "/p.pose.orientation.@rpy",
    "/p.pose.orientation.@ypr.yaw.@degrees",
    "/p.pose.orientation.@yrp.pitch",
    "/p.pose.position.@norm",
    "/p.pose.position.x.@mul(2).@add(1)",
    "/p{header.frame_id==\"map\"}.pose.position.x",
    "/p{header.frame_id!=\"map\"}.pose",
    "/p{pose.position.x>0.5}{pose.position.y<=2}.header.frame_id",
    "/p{pose.orientation.w==1}.pose.orientation",
];

#[test]
fn ros2_pose_should_read_the_same_compiled_and_evaluated() {
    let mut paths = POSE_PATHS.to_vec();
    paths.extend([
        "/p.header.stamp.sec",
        "/p.header.stamp.nanosec",
        "/p{header.stamp.nanosec==2}.header",
    ]);
    agree("ros2/fixture_pose", &paths);
}

#[test]
fn ros1_pose_should_read_the_same_compiled_and_evaluated() {
    let mut paths = POSE_PATHS.to_vec();
    paths.extend([
        "/p.header.seq",
        "/p.header.stamp.sec",
        "/p.header.stamp.nsec",
        "/p{header.stamp.sec>=1}.header.seq",
        "/p{header.seq>0}",
    ]);
    agree("ros1/fixture_pose", &paths);
}

#[test]
fn ros2_pose_should_give_what_the_fixture_node_published() {
    let folder = "ros2/fixture_pose";
    assert_eq!(first(folder, "/p.pose.position.x"), [json!(1.0)]);
    assert_eq!(first(folder, "/p.pose.position.z"), [json!(3.0)]);
    assert_eq!(first(folder, "/p.pose.orientation.w"), [json!(1.0)]);
    assert_eq!(first(folder, "/p.header.frame_id"), [json!("map")]);
    assert_eq!(
        first(folder, "/p.header.stamp"),
        [json!({ "sec": 1, "nanosec": 2 })]
    );
    assert_eq!(
        first(folder, "/p{header.frame_id==\"map\"}.pose.position.y"),
        [json!(2.0)]
    );
    assert!(first(folder, "/p{header.frame_id==\"odom\"}.pose.position.y").is_empty());
    assert_eq!(
        first(folder, "/p.pose.orientation.@rpy"),
        [json!({ "roll": 0.0, "pitch": 0.0, "yaw": 0.0 })]
    );
}

#[test]
fn ros1_pose_should_give_what_the_fixture_node_published() {
    let folder = "ros1/fixture_pose";
    assert_eq!(first(folder, "/p.pose.position.y"), [json!(2.0)]);
    assert_eq!(
        first(folder, "/p.header.stamp"),
        [json!({ "sec": 1, "nsec": 2 })]
    );
    assert_eq!(first(folder, "/p.header.stamp.nsec"), [json!(2)]);
    // rospy counts `seq` up for each message.
    let seqs = agree(folder, &["/p.header.seq"]).remove(0);
    assert_eq!(
        seqs[1][0].as_u64().unwrap(),
        seqs[0][0].as_u64().unwrap() + 1
    );
}

#[test]
fn a_pose_should_be_read_by_walking_past_its_frame_id() {
    // The frame id comes first and varies, so position.x is at no fixed offset.
    assert_eq!(offset("ros2/fixture_pose", "/p.pose.position.x"), None);
    // The stamp before it is fixed.
    assert_eq!(
        offset("ros2/fixture_pose", "/p.header.stamp.nanosec"),
        Some(8)
    );
    assert_eq!(offset("ros1/fixture_pose", "/p.header.stamp.nsec"), Some(8));
    assert_eq!(offset("ros1/fixture_pose", "/p.header.seq"), Some(0));
}

#[test]
fn ros2_log_should_read_the_same_compiled_and_evaluated() {
    agree(
        "ros2/rosout",
        &[
            "/rosout",
            "/rosout.stamp.sec",
            "/rosout.stamp.nanosec",
            "/rosout.level",
            "/rosout.name",
            "/rosout.msg",
            "/rosout.file",
            "/rosout.function",
            "/rosout.line",
            "/rosout{level==INFO}.msg",
            "/rosout{level>=WARN}.msg",
            "/rosout{level==20}{line>1000}.function",
            "/rosout{function==\"subscribe\"}.line",
            "/rosout{name<\"z\"}.level.@sign",
        ],
    );
}

#[test]
fn ros2_log_should_filter_by_level_names() {
    let folder = "ros2/rosout";
    let info = agree(
        folder,
        &["/rosout{level==INFO}.line", "/rosout{level==ERROR}.line"],
    );
    assert_eq!(info[0], [vec![json!(1033)], vec![json!(932)]]);
    assert_eq!(info[1], [Vec::<Json>::new(), vec![]]);
    assert_eq!(first(folder, "/rosout.name"), [json!("foxglove_bridge")]);
    assert_eq!(
        agree(folder, &["/rosout{function==\"subscribe\"}.line"]).remove(0),
        [vec![], vec![json!(932)]]
    );
}

#[test]
fn a_log_level_should_sit_at_a_fixed_offset() {
    // builtin_interfaces/Time, then the level: nothing before it varies.
    assert_eq!(offset("ros2/rosout", "/rosout.level"), Some(4 + 8));
    assert_eq!(offset("ros2/rosout", "/rosout.line"), None);
}

#[test]
fn ros1_log_should_read_the_same_compiled_and_evaluated() {
    agree(
        "ros1/rosout",
        &[
            "/rosout",
            "/rosout.header.seq",
            "/rosout.header.stamp.nsec",
            "/rosout.level",
            "/rosout.name",
            "/rosout.msg",
            "/rosout.line",
            "/rosout.topics",
            "/rosout.topics[0]",
            "/rosout.topics[-1]",
            "/rosout.topics[:]",
            "/rosout.topics[1:]",
            "/rosout.topics.@length",
            "/rosout{level==INFO}.topics[:]",
            "/rosout{level==ERROR}.msg",
            "/rosout{header.seq>632}.line",
        ],
    );
}

#[test]
fn ros1_log_should_give_what_was_captured() {
    let folder = "ros1/rosout";
    // rosgraph_msgs/Log writes its levels as `byte`: in ROS 1, int8.
    assert_eq!(
        agree(folder, &["/rosout{level==INFO}.line"]).remove(0),
        [vec![json!(251)], vec![json!(251)]]
    );
    assert_eq!(
        first(folder, "/rosout.topics[:]"),
        [json!("/rosout"), json!("/foxglove_nodelet_manager/bond")]
    );
    assert_eq!(first(folder, "/rosout.topics.@length"), [json!(2)]);
    assert_eq!(
        agree(folder, &["/rosout{header.seq>632}.header.seq"]).remove(0),
        [vec![], vec![json!(633)]]
    );
}

#[test]
fn ros2_parameter_event_should_read_the_same_compiled_and_evaluated() {
    agree(
        "ros2/parameter_events",
        &[
            "/pe",
            "/pe.stamp.nanosec",
            "/pe.node",
            "/pe.new_parameters",
            "/pe.new_parameters.@length",
            "/pe.changed_parameters",
            "/pe.changed_parameters[0]",
            "/pe.changed_parameters[0].name",
            "/pe.changed_parameters[-1].value",
            "/pe.changed_parameters[:].value.type",
            "/pe.changed_parameters[:]{value.type==4}.value.string_value",
            "/pe.changed_parameters[:]{name==\"greeting\"}.value.bool_value",
            "/pe.changed_parameters[0].value.byte_array_value",
            "/pe.changed_parameters[0].value.double_array_value.@length",
            "/pe.changed_parameters[0].value.string_array_value[:]",
            "/pe.deleted_parameters[:].name",
            "/pe{node==\"/fixture\"}.changed_parameters[0].value.integer_value",
        ],
    );
}

#[test]
fn ros2_parameter_event_should_give_the_value_set_by_hand() {
    let folder = "ros2/parameter_events";
    assert_eq!(first(folder, "/pe.node"), [json!("/fixture")]);
    assert_eq!(
        first(folder, "/pe.changed_parameters[0].name"),
        [json!("greeting")]
    );
    assert_eq!(
        first(
            folder,
            "/pe.changed_parameters[:]{value.type==4}.value.string_value"
        ),
        [json!("a parameter, set by hand")]
    );
    assert!(first(folder, "/pe.changed_parameters[:]{value.type==2}.name").is_empty());
    assert_eq!(first(folder, "/pe.new_parameters.@length"), [json!(0)]);
}

#[test]
fn greetings_should_read_the_same_compiled_and_evaluated() {
    assert_eq!(
        first("ros2/fixture_greeting", "/g.data"),
        [json!("hello from ros 2")]
    );
    assert_eq!(
        first("ros1/fixture_greeting", "/g.data"),
        [json!("hello from ros 1")]
    );
    agree(
        "ros2/fixture_greeting",
        &["/g", "/g{data==\"hello from ros 2\"}"],
    );
}
