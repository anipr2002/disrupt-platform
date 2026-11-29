//! ROS 1 bags recorded with `rosbag record` in the Noetic container (`scripts/ros/`),
//! read back and compared with what ROS's own `rosbag` Python API read from them
//! (`fixtures/bags/README.md` says how each was made).

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use disrupt_decode::{Decoder, Value};
use disrupt_files::{Format, Message, Recording, Topics, Unindexed};
use support::{as_seen, fixture, rosbag_read, seen};

fn open(name: &str) -> Recording {
    Recording::open(fixture(&format!("bags/{name}"))).expect("opens")
}

fn everything(recording: &Recording) -> Vec<support::Seen> {
    seen(recording.messages(&Topics::All, ..))
}

fn decoded(message: &Message) -> Value {
    let schema = message.channel.schema.as_ref().expect("a schema");
    Decoder::new(
        &message.channel.message_encoding,
        &schema.name,
        &schema.encoding,
        &schema.data,
    )
    .expect("a decoder")
    .decode(&message.data)
    .expect("decodes")
}

fn number(value: &Value, path: &[&str]) -> f64 {
    value
        .at(path)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("{path:?} in {value:?}"))
}

#[test]
fn a_plain_bag_should_read_back_as_rosbag_reads_it() {
    assert_eq!(
        everything(&open("plain.bag")),
        as_seen(&rosbag_read("plain.bag"))
    );
}

#[test]
fn a_bz2_bag_should_read_back_as_rosbag_reads_it() {
    assert_eq!(
        everything(&open("bz2.bag")),
        as_seen(&rosbag_read("bz2.bag"))
    );
}

#[test]
fn an_lz4_bag_should_read_back_as_rosbag_reads_it() {
    assert_eq!(
        everything(&open("lz4.bag")),
        as_seen(&rosbag_read("lz4.bag"))
    );
}

#[test]
fn a_bag_should_be_opened_by_its_index() {
    let recording = open("bz2.bag");

    assert_eq!(
        (recording.format(), recording.summary().read_through.clone()),
        (Format::Bag, Vec::new())
    );
}

#[test]
fn a_bag_summary_should_count_each_topic_and_span_its_messages() {
    let recording = open("plain.bag");
    let read = rosbag_read("plain.bag");
    let summary = recording.summary();

    let mut counts: Vec<(&str, Option<u64>)> = summary
        .channels
        .iter()
        .map(|c| (c.channel.topic.as_str(), c.message_count))
        .collect();
    counts.sort_unstable();
    assert_eq!(
        (counts, summary.message_count, summary.time.clone()),
        (
            vec![("/fixture/greeting", Some(18)), ("/fixture/pose", Some(18))],
            Some(36),
            Some(read[0].time..=read[read.len() - 1].time)
        )
    );
}

#[test]
fn a_bag_channel_should_carry_ros1_and_its_type_and_definition() {
    let recording = open("lz4.bag");
    let pose = &recording
        .summary()
        .channels
        .iter()
        .find(|c| c.channel.topic == "/fixture/pose")
        .expect("a pose topic")
        .channel;
    let schema = pose.schema.as_ref().expect("a schema");

    assert_eq!(
        (
            pose.message_encoding.as_str(),
            schema.name.as_str(),
            schema.encoding.as_str(),
            schema.data.starts_with(b"# A Pose with reference coordinate frame and timestamp\nHeader header\nPose pose\n"),
            pose.metadata.get("md5sum").map(String::as_str),
        ),
        (
            "ros1",
            "geometry_msgs/PoseStamped",
            "ros1msg",
            true,
            Some("d3812c3cbc69362b77dc0b19b345f8f5")
        )
    );
}

#[test]
fn a_bag_greeting_should_decode_to_what_the_fixture_node_published() {
    let recording = open("bz2.bag");
    let greeting = recording
        .messages(&Topics::only(["/fixture/greeting"]), ..)
        .next()
        .expect("a greeting")
        .expect("reads");

    assert_eq!(
        decoded(&greeting).get("data"),
        Some(&Value::String("hello from ros 1".to_owned()))
    );
}

#[test]
fn a_bag_pose_should_decode_to_what_the_fixture_node_published() {
    let recording = open("lz4.bag");
    let pose = recording
        .messages(&Topics::only(["/fixture/pose"]), ..)
        .next()
        .expect("a pose")
        .expect("reads");
    let value = decoded(&pose);

    assert_eq!(
        (
            number(&value, &["header", "stamp", "sec"]),
            number(&value, &["header", "stamp", "nsec"]),
            value.at(&["header", "frame_id"]),
            ["x", "y", "z"].map(|axis| number(&value, &["pose", "position", axis])),
            ["x", "y", "z", "w"].map(|axis| number(&value, &["pose", "orientation", axis])),
        ),
        (
            1.0,
            2.0,
            Some(&Value::String("map".to_owned())),
            [1.0, 2.0, 3.0],
            [0.0, 0.0, 0.0, 1.0]
        )
    );
}

#[test]
fn a_bag_range_should_hold_only_the_messages_logged_within_it() {
    let recording = open("plain.bag");
    let read = rosbag_read("plain.bag");

    assert_eq!(
        seen(recording.messages(&Topics::All, read[5].time..read[20].time)),
        as_seen(&read[5..20])
    );
}

#[test]
fn a_bag_topic_should_be_read_on_its_own() {
    let recording = open("bz2.bag");
    let read = rosbag_read("bz2.bag");
    let poses: Vec<_> = read
        .into_iter()
        .filter(|r| r.topic == "/fixture/pose")
        .collect();

    assert_eq!(
        seen(recording.messages(&Topics::only(["/fixture/pose"]), ..)),
        as_seen(&poses)
    );
}

#[test]
fn the_latest_in_a_bag_should_be_the_last_message_on_each_topic_by_then() {
    let recording = open("lz4.bag");
    let read = rosbag_read("lz4.bag");
    let at = read[10].time;
    let last = |topic: &str| {
        read.iter()
            .rfind(|r| r.topic == topic && r.time <= at)
            .cloned()
            .expect("one by then")
    };

    let latest: Vec<_> = recording
        .latest(&Topics::All, at)
        .expect("reads")
        .iter()
        .map(support::Seen::from)
        .collect();

    assert_eq!(
        latest,
        as_seen(&[last("/fixture/greeting"), last("/fixture/pose")])
    );
}

#[test]
fn a_bag_cut_off_should_be_read_through_and_say_so() {
    let recording = open("cut.bag.active");
    let read_through = &recording.summary().read_through;

    assert_eq!(
        read_through
            .iter()
            .map(|r| (r.why.clone(), r.unread, r.bytes))
            .collect::<Vec<_>>(),
        [(Unindexed::CutOff, 0, 11237)]
    );
}

#[test]
fn a_bag_cut_off_should_read_its_closed_chunks_as_rosbag_reindex_does() {
    let messages = everything(&open("cut.bag.active"));
    let reindexed = as_seen(&rosbag_read("cut.bag.active"));

    assert_eq!(messages[..reindexed.len()], reindexed);
}

#[test]
fn a_bag_cut_off_should_also_read_the_chunk_left_open() {
    let recording = open("cut.bag.active");
    let reindexed = rosbag_read("cut.bag.active");
    let last_closed = reindexed[reindexed.len() - 1].time;

    let rest: Vec<Message> = recording
        .messages(&Topics::All, last_closed + 1..)
        .collect::<Result<_, _>>()
        .expect("reads");

    let texts: Vec<Option<Value>> = rest
        .iter()
        .filter(|m| m.channel.topic == "/fixture/greeting")
        .map(|m| decoded(m).get("data").cloned())
        .collect();
    assert_eq!(
        (rest.len(), recording.summary().message_count, texts),
        (
            7,
            Some(45),
            vec![Some(Value::String("hello from ros 1".to_owned())); 4]
        )
    );
}

#[test]
fn an_lz4_bag_cut_off_should_read_its_closed_chunks_and_count_what_was_lost() {
    let recording = open("cutlz4.bag.active");

    assert_eq!(
        (
            everything(&recording),
            recording
                .summary()
                .read_through
                .iter()
                .map(|r| (r.why.clone(), r.unread))
                .collect::<Vec<_>>()
        ),
        (
            as_seen(&rosbag_read("cutlz4.bag.active")),
            vec![(Unindexed::CutOff, 7)]
        )
    );
}
