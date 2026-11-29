//! ROS 2 bags in SQLite recorded with `ros2 bag record -s sqlite3` in the Jazzy container
//! (`scripts/ros/`), read back and compared with what rosbag2's own reader read from them
//! (`fixtures/db3/README.md` says how each was made), and bags written by hand as older
//! versions of rosbag2 and damaged ones would leave them.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::path::{Path, PathBuf};

use disrupt_decode::{Decoder, Value};
use disrupt_files::{FileError, Format, Message, Recording, Topics, Unreadable};
use rusqlite::Connection;
use support::{Seen, as_seen, fixture, read_tsv, seen};

const GREETING: &str = "/fixture/greeting";
const POSE: &str = "/fixture/pose";

fn open(name: &str) -> Recording {
    Recording::open(fixture(&format!("db3/{name}"))).expect("opens")
}

fn rosbag2_read(name: &str) -> Vec<Seen> {
    as_seen(&read_tsv(&format!("db3/{name}.messages.tsv")))
}

fn everything(recording: &Recording) -> Vec<Seen> {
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

/// A copy of the fixture `name`, changed by `sql`, in a folder of its own.
fn changed(name: &str, sql: &str) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join(name);
    std::fs::copy(fixture(&format!("db3/{name}")), &path).expect("copied");
    Connection::open(&path)
        .expect("opens")
        .execute_batch(sql)
        .expect("changed");
    (folder, path)
}

/// A database made by `sql`, in a folder of its own.
fn made(sql: &str) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("made.db3");
    Connection::open(&path)
        .expect("opens")
        .execute_batch(sql)
        .expect("made");
    (folder, path)
}

/// The tables of a bag as rosbag2 for Humble makes them: no definitions, no metadata, no
/// hashes of types.
const HUMBLE: &str = "
    CREATE TABLE schema(schema_version INTEGER PRIMARY KEY,ros_distro TEXT NOT NULL);
    INSERT INTO schema VALUES (3, 'humble');
    CREATE TABLE topics(id INTEGER PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,serialization_format TEXT NOT NULL,offered_qos_profiles TEXT NOT NULL);
    CREATE TABLE messages(id INTEGER PRIMARY KEY,topic_id INTEGER NOT NULL,timestamp INTEGER NOT NULL, data BLOB NOT NULL);
    CREATE INDEX timestamp_idx ON messages (timestamp ASC);
    INSERT INTO topics VALUES (1, '/chatter', 'std_msgs/msg/String', 'cdr', '- history: keep_last');
    INSERT INTO messages VALUES (1, 1, 100, x'0001000006000000686f6c610000');
    INSERT INTO messages VALUES (2, 1, 200, x'000100000500000063686f610000');
";

fn summary_of<'a>(recording: &'a Recording, topic: &str) -> &'a disrupt_files::ChannelSummary {
    recording
        .summary()
        .channels
        .iter()
        .find(|c| c.channel.topic == topic)
        .expect("the topic")
}

fn open_error(path: &Path) -> FileError {
    Recording::open(path).expect_err("refused")
}

#[test]
fn a_db3_should_read_back_as_rosbag2_reads_it() {
    assert_eq!(everything(&open("plain.db3")), rosbag2_read("plain.db3"));
}

#[test]
fn a_db3_compressed_message_by_message_should_read_back_decompressed() {
    assert_eq!(everything(&open("zstd.db3")), rosbag2_read("zstd.db3"));
}

#[test]
fn a_db3_should_be_opened_as_a_ros_2_bag() {
    let recording = open("plain.db3");

    assert_eq!(
        (recording.format(), recording.summary().read_through.clone()),
        (Format::Db3, Vec::new())
    );
}

#[test]
fn a_db3_summary_should_count_each_topic_and_span_its_messages() {
    let recording = open("plain.db3");
    let read = rosbag2_read("plain.db3");
    let summary = recording.summary();

    assert_eq!(
        (
            summary
                .channels
                .iter()
                .map(|c| (c.channel.topic.as_str(), c.message_count))
                .collect::<Vec<_>>(),
            summary.message_count,
            summary.time.clone()
        ),
        (
            vec![(GREETING, Some(36)), (POSE, Some(36))],
            Some(72),
            Some(read[0].log_time..=read[read.len() - 1].log_time)
        )
    );
}

#[test]
fn a_db3_channel_should_carry_cdr_and_its_type_and_definition() {
    let recording = open("plain.db3");
    let pose = summary_of(&recording, POSE);
    let schema = pose.channel.schema.as_ref().expect("a schema");

    assert_eq!(
        (
            pose.channel.message_encoding.as_str(),
            schema.name.as_str(),
            schema.encoding.as_str(),
            schema
                .data
                .starts_with(b"# A Pose with reference coordinate frame and timestamp"),
            pose.unreadable.clone()
        ),
        (
            "cdr",
            "geometry_msgs/msg/PoseStamped",
            "ros2msg",
            true,
            None
        )
    );
}

#[test]
fn a_db3_channel_should_carry_its_qos_profiles_and_type_hash() {
    let recording = open("plain.db3");
    let metadata = &summary_of(&recording, POSE).channel.metadata;

    assert_eq!(
        (
            metadata
                .get("offered_qos_profiles")
                .is_some_and(|q| q.contains("reliability: reliable")),
            metadata.get("type_description_hash").map(String::as_str)
        ),
        (
            true,
            Some("RIHS01_10f3786d7d40fd2b54367835614bff85d4ad3b5dab62bf8bca0cc232d73b4cd8")
        )
    );
}

#[test]
fn a_db3_greeting_should_decode_to_what_the_fixture_node_published() {
    let greeting = open("plain.db3")
        .messages(&Topics::only([GREETING]), ..)
        .next()
        .expect("a greeting")
        .expect("reads");

    assert_eq!(
        decoded(&greeting).get("data"),
        Some(&Value::String("hello from ros 2".to_owned()))
    );
}

#[test]
fn a_db3_pose_should_decode_to_what_the_fixture_node_published() {
    let pose = open("zstd.db3")
        .messages(&Topics::only([POSE]), ..)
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
fn a_db3_range_should_hold_only_the_messages_logged_within_it() {
    let read = rosbag2_read("plain.db3");
    let (from, to) = (read[10].log_time, read[40].log_time);

    assert_eq!(
        seen(open("plain.db3").messages(&Topics::All, from..to)),
        read.into_iter()
            .filter(|s| (from..to).contains(&s.log_time))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_db3_topic_should_be_read_on_its_own() {
    assert_eq!(
        seen(open("plain.db3").messages(&Topics::only([POSE]), ..)),
        rosbag2_read("plain.db3")
            .into_iter()
            .filter(|s| s.topic == POSE)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_db3_topic_read_on_its_own_should_leave_the_others_unread() {
    // The greetings cannot be decompressed; reading only the poses never fetches them.
    let (_folder, path) = changed(
        "zstd.db3",
        "UPDATE messages SET data = x'28b52ffd0000' WHERE topic_id = 1;",
    );
    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        seen(recording.messages(&Topics::only([POSE]), ..)),
        rosbag2_read("zstd.db3")
            .into_iter()
            .filter(|s| s.topic == POSE)
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_latest_in_a_db3_should_be_the_last_message_on_each_topic_by_then() {
    let read = rosbag2_read("zstd.db3");
    let at = read[30].log_time;
    let last = |topic: &str| {
        read.iter()
            .rfind(|s| s.topic == topic && s.log_time <= at)
            .cloned()
            .expect("one by then")
    };

    let latest: Vec<Seen> = open("zstd.db3")
        .latest(&Topics::All, at)
        .expect("reads")
        .iter()
        .map(Seen::from)
        .collect();

    assert_eq!(latest, vec![last(GREETING), last(POSE)]);
}

#[test]
fn the_latest_in_a_db3_before_anything_was_logged_should_be_nothing() {
    let first = rosbag2_read("plain.db3")[0].log_time;

    assert!(
        open("plain.db3")
            .latest(&Topics::All, first - 1)
            .expect("reads")
            .is_empty()
    );
}

#[test]
fn the_latest_of_messages_logged_at_once_in_a_db3_should_be_the_last_written() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, 1, 200, x'00010000020000006200');"
    ));

    let latest = Recording::open(&path)
        .expect("opens")
        .latest(&Topics::All, 200)
        .expect("reads");

    assert_eq!(latest[0].data.as_ref(), [0, 1, 0, 0, 2, 0, 0, 0, b'b', 0]);
}

#[test]
fn messages_logged_at_once_in_a_db3_should_come_in_the_order_written() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, 1, 100, x'00');"
    ));

    let data: Vec<Vec<u8>> = Recording::open(&path)
        .expect("opens")
        .messages(&Topics::All, 100..=100)
        .map(|m| m.expect("reads").data.to_vec())
        .collect();

    assert_eq!(data, [hex("0001000006000000686f6c610000"), vec![0]]);
}

#[test]
fn topics_of_one_type_in_a_db3_should_share_its_schema() {
    let (_folder, path) = changed(
        "plain.db3",
        "INSERT INTO topics VALUES (3, '/fixture/other', 'std_msgs/msg/String', 'cdr', '', '');",
    );
    let recording = Recording::open(&path).expect("opens");
    let schema = |topic: &str| {
        summary_of(&recording, topic)
            .channel
            .schema
            .clone()
            .expect("a schema")
    };

    assert!(std::sync::Arc::ptr_eq(
        &schema(GREETING),
        &schema("/fixture/other")
    ));
}

#[test]
fn the_latest_of_a_topic_on_two_ids_in_a_db3_should_be_the_later() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO topics VALUES (2, '/chatter', 'std_msgs/msg/String', 'cdr', '');
         INSERT INTO messages VALUES (3, 2, 150, x'00');"
    ));

    let latest = Recording::open(&path)
        .expect("opens")
        .latest(&Topics::All, 180)
        .expect("reads");

    assert_eq!(
        latest
            .iter()
            .map(|m| (m.channel.topic.as_str(), m.log_time))
            .collect::<Vec<_>>(),
        [("/chatter", 150)]
    );
}

#[test]
fn an_empty_db3_should_count_no_messages() {
    // Its only metadata is what rosbag2 wrote as it started, which counts none.
    let (_folder, path) = changed(
        "plain.db3",
        "DELETE FROM messages; DELETE FROM metadata WHERE id = (SELECT max(id) FROM metadata);",
    );

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(recording.summary().message_count, Some(0));
}

#[test]
fn a_db3_without_definitions_should_list_its_topics_as_unreadable() {
    let (_folder, path) = changed("plain.db3", "DROP TABLE message_definitions;");

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        recording
            .summary()
            .channels
            .iter()
            .map(|c| (
                c.channel.topic.as_str(),
                c.channel.schema.is_none(),
                c.unreadable.clone()
            ))
            .collect::<Vec<_>>(),
        [
            (GREETING, true, Some(Unreadable::NoDefinition)),
            (POSE, true, Some(Unreadable::NoDefinition))
        ]
    );
}

#[test]
fn a_db3_without_definitions_should_still_read_its_messages_as_bytes() {
    let (_folder, path) = changed("plain.db3", "DROP TABLE message_definitions;");

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(everything(&recording), rosbag2_read("plain.db3"));
}

#[test]
fn a_type_rosbag2_found_no_definition_for_should_be_unreadable_alone() {
    let (_folder, path) = changed(
        "plain.db3",
        "UPDATE message_definitions SET encoding = 'unknown', encoded_message_definition = '' \
         WHERE topic_type = 'std_msgs/msg/String';",
    );

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        [GREETING, POSE].map(|topic| summary_of(&recording, topic).unreadable.clone()),
        [Some(Unreadable::NoDefinition), None]
    );
}

#[test]
fn why_a_topic_cannot_be_read_should_be_said_in_words() {
    assert_eq!(
        Unreadable::NoDefinition.to_string(),
        "the recording holds no definition of its message type, so its messages cannot be decoded"
    );
}

#[test]
fn a_db3_whose_recording_was_killed_should_not_count_its_messages() {
    // A killed recording keeps only the metadata written as it started, which counts none.
    let (_folder, path) = changed(
        "plain.db3",
        "DELETE FROM metadata WHERE id = (SELECT max(id) FROM metadata);",
    );

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        (
            recording
                .summary()
                .channels
                .iter()
                .map(|c| c.message_count)
                .collect::<Vec<_>>(),
            recording.summary().message_count
        ),
        (vec![None, None], None)
    );
}

#[test]
fn a_db3_from_before_iron_should_list_its_topics_with_their_qos_profiles() {
    let (_folder, path) = made(HUMBLE);

    let recording = Recording::open(&path).expect("opens");
    let chatter = summary_of(&recording, "/chatter");

    assert_eq!(
        (
            chatter.channel.metadata.clone(),
            chatter.unreadable.clone(),
            chatter.message_count
        ),
        (
            [(
                "offered_qos_profiles".to_owned(),
                "- history: keep_last".to_owned()
            )]
            .into(),
            Some(Unreadable::NoDefinition),
            None
        )
    );
}

#[test]
fn a_db3_from_before_iron_should_read_its_messages() {
    let (_folder, path) = made(HUMBLE);

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        everything(&recording)
            .iter()
            .map(|s| (s.topic.as_str(), s.log_time))
            .collect::<Vec<_>>(),
        [("/chatter", 100), ("/chatter", 200)]
    );
}

#[test]
fn a_db3_topic_with_empty_qos_profiles_should_carry_none() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO topics VALUES (2, '/quiet', 'std_msgs/msg/String', 'cdr', '');"
    ));

    let recording = Recording::open(&path).expect("opens");

    assert!(summary_of(&recording, "/quiet").channel.metadata.is_empty());
}

#[test]
fn a_db3_without_qos_profiles_should_carry_no_metadata() {
    let (_folder, path) = made(
        "CREATE TABLE topics(id INTEGER PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,serialization_format TEXT NOT NULL);
         CREATE TABLE messages(id INTEGER PRIMARY KEY,topic_id INTEGER NOT NULL,timestamp INTEGER NOT NULL, data BLOB NOT NULL);
         INSERT INTO topics VALUES (1, '/chatter', 'std_msgs/msg/String', 'cdr');",
    );

    let recording = Recording::open(&path).expect("opens");

    assert!(
        summary_of(&recording, "/chatter")
            .channel
            .metadata
            .is_empty()
    );
}

#[test]
fn a_db3_without_messages_should_span_no_time_and_read_nothing() {
    let (_folder, path) = changed("plain.db3", "DELETE FROM messages;");

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(
        (recording.summary().time.clone(), everything(&recording)),
        (None, Vec::new())
    );
}

#[test]
fn a_db3_compressed_without_saying_so_should_be_decompressed_by_the_look_of_its_messages() {
    let (_folder, path) = changed("zstd.db3", "DROP TABLE metadata;");

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(everything(&recording), rosbag2_read("zstd.db3"));
}

#[test]
fn a_message_that_only_looks_compressed_should_be_left_as_it_is_when_none_are() {
    let (_folder, path) = changed(
        "plain.db3",
        "UPDATE messages SET data = x'28b52ffd00' WHERE id = 1;",
    );

    let first = Recording::open(&path)
        .expect("opens")
        .messages(&Topics::All, ..)
        .next()
        .expect("one")
        .expect("reads");

    assert_eq!(first.data.as_ref(), [0x28, 0xb5, 0x2f, 0xfd, 0]);
}

#[test]
fn a_db3_compressed_as_a_whole_file_should_not_have_its_messages_decompressed() {
    // rosbag2 compresses a bag in file mode after it is written, so its messages are
    // plain, and one that happens to look compressed is left as it is.
    let (_folder, path) = changed(
        "plain.db3",
        "UPDATE metadata SET metadata = replace(replace(metadata, \
           'compression_format: \"\"', 'compression_format: zstd'), \
           'compression_mode: \"\"', 'compression_mode: FILE');
         UPDATE messages SET data = x'28b52ffd00' WHERE id = 1;",
    );

    let first = Recording::open(&path)
        .expect("opens")
        .messages(&Topics::All, ..)
        .next()
        .expect("one")
        .expect("reads");

    assert_eq!(first.data.as_ref(), [0x28, 0xb5, 0x2f, 0xfd, 0]);
}

#[test]
fn the_latest_in_a_db3_should_read_nothing_after_its_time() {
    let read = rosbag2_read("zstd.db3");
    let at = read[30].log_time;
    // Every message after `at` is damaged, in the same block as those before it.
    let (_folder, path) = changed(
        "zstd.db3",
        &format!("UPDATE messages SET data = x'28b52ffd0000' WHERE timestamp > {at};"),
    );

    let latest = Recording::open(&path)
        .expect("opens")
        .latest(&Topics::All, at)
        .expect("reads only what came before");

    assert_eq!(latest.len(), 2);
}

#[test]
fn a_compressed_message_that_cannot_be_decompressed_should_be_damage() {
    let (_folder, path) = changed(
        "zstd.db3",
        "UPDATE messages SET data = x'28b52ffd0000' WHERE id = 5;",
    );
    let recording = Recording::open(&path).expect("opens");

    let result: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Damaged { what, .. }) if what.contains("cannot be decompressed")),
        "{result:?}"
    );
}

#[test]
fn a_message_received_before_1970_should_be_damage() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, 1, -5, x'00');"
    ));

    let error = open_error(&path);

    assert!(
        matches!(&error, FileError::Damaged { what, .. } if what.contains("before 1970")),
        "{error:?}"
    );
}

#[test]
fn a_message_on_a_topic_id_that_cannot_be_one_should_be_damage() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, -1, 150, x'00');"
    ));
    let recording = Recording::open(&path).expect("opens");

    let result: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Damaged { what, .. }) if what.contains("topic -1")),
        "{result:?}"
    );
}

#[test]
fn a_message_on_a_topic_never_described_should_be_damage() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, 9, 150, x'00');"
    ));
    let recording = Recording::open(&path).expect("opens");

    let result: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Damaged { what, .. }) if what.contains("never describes")),
        "{result:?}"
    );
}

#[test]
fn a_topic_whose_id_cannot_be_one_should_be_damage() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO topics VALUES (-2, '/odd', 'std_msgs/msg/String', 'cdr', '');"
    ));

    let error = open_error(&path);

    assert!(
        matches!(&error, FileError::Damaged { what, .. } if what.contains("id -2")),
        "{error:?}"
    );
}

#[test]
fn a_message_whose_bytes_are_not_a_blob_should_be_a_database_error() {
    let (_folder, path) = made(&format!(
        "{HUMBLE} INSERT INTO messages VALUES (3, 1, 150, 'words');"
    ));
    let recording = Recording::open(&path).expect("opens");

    let result: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Database { path: p, .. }) if *p == path),
        "{result:?}"
    );
}

#[test]
fn a_sqlite_database_that_is_not_a_bag_should_be_refused() {
    let (_folder, path) = made("CREATE TABLE notes(id INTEGER PRIMARY KEY, text TEXT);");

    assert!(matches!(open_error(&path), FileError::Unrecognised { .. }));
}

#[test]
fn a_damaged_sqlite_file_should_be_a_database_error() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("damaged.db3");
    let mut bytes = std::fs::read(fixture("db3/plain.db3")).expect("read");
    bytes[16..4096].fill(0xff);
    std::fs::write(&path, bytes).expect("written");

    assert!(matches!(open_error(&path), FileError::Database { .. }));
}

/// A bag of many megabytes, so its time is cut into many blocks: two topics, one with
/// a message every 10 µs and one every 30 µs, of 1,000 bytes each, some received at
/// once, written by id out of order of time.
/// A message written by hand: its topic's id, its time and its bytes.
type Written = (u32, u64, Vec<u8>);

fn large() -> (tempfile::TempDir, PathBuf, Vec<Written>) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("large.db3");
    let mut connection = Connection::open(&path).expect("opens");
    connection
        .execute_batch(HUMBLE.split("INSERT INTO topics").next().expect("tables"))
        .expect("tables");
    connection
        .execute_batch(
            "INSERT INTO topics VALUES (1, '/fast', 't/msg/A', 'cdr', '');
             INSERT INTO topics VALUES (2, '/slow', 't/msg/B', 'cdr', '');",
        )
        .expect("topics");
    let mut written = Vec::new();
    for i in 0..30_000u64 {
        let (topic, time) = if i % 4 == 3 {
            (2, (i / 4) * 30_000)
        } else {
            (1, i * 10_000)
        };
        // Every 64th message is written a little late, as a slow subscriber's are.
        let time = if i % 64 == 0 {
            time.saturating_sub(25_000)
        } else {
            time
        };
        let data: Vec<u8> = (0..1_000).map(|j| (i * 7 + j) as u8).collect();
        written.push((topic, time, data));
    }
    let transaction = connection.transaction().expect("transaction");
    for (id, (topic, time, data)) in written.iter().enumerate() {
        transaction
            .execute(
                "INSERT INTO messages VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![id as i64 + 1, topic, *time as i64, data],
            )
            .expect("inserted");
    }
    transaction.commit().expect("committed");
    (folder, path, written)
}

/// What a reader should give back of `written`: by time, then as written.
fn in_order(written: &[Written], topic: Option<u32>) -> Vec<(u64, Vec<u8>)> {
    let mut expected: Vec<(u64, Vec<u8>)> = written
        .iter()
        .filter(|(t, _, _)| topic.is_none_or(|topic| topic == *t))
        .map(|(_, time, data)| (*time, data.clone()))
        .collect();
    expected.sort_by_key(|(time, _)| *time);
    expected
}

fn times_and_bytes(
    messages: impl Iterator<Item = Result<Message, FileError>>,
) -> Vec<(u64, Vec<u8>)> {
    messages
        .map(|m| m.map(|m| (m.log_time, m.data.to_vec())))
        .collect::<Result<_, _>>()
        .expect("reads")
}

#[test]
fn a_large_db3_should_read_back_in_order_of_time_across_its_blocks() {
    let (_folder, path, written) = large();

    let read = times_and_bytes(
        Recording::open(&path)
            .expect("opens")
            .messages(&Topics::All, ..),
    );

    assert_eq!(read, in_order(&written, None));
}

#[test]
fn a_large_db3_should_read_one_topic_across_its_blocks() {
    let (_folder, path, written) = large();

    let read = times_and_bytes(
        Recording::open(&path)
            .expect("opens")
            .messages(&Topics::only(["/slow"]), ..),
    );

    assert_eq!(read, in_order(&written, Some(2)));
}

#[test]
fn a_large_db3_should_read_the_same_one_block_at_a_time() {
    let (_folder, path, written) = large();

    let read = times_and_bytes(
        Recording::open(&path)
            .expect("opens")
            .messages(&Topics::All, ..)
            .read_ahead(0),
    );

    assert_eq!(read, in_order(&written, None));
}

#[test]
fn the_latest_in_a_large_db3_should_find_a_topic_long_before() {
    let (_folder, path, written) = large();
    let slow_last = written
        .iter()
        .filter(|(topic, _, _)| *topic == 2)
        .map(|(_, time, _)| *time)
        .filter(|&time| time <= 150_000_000)
        .max();

    let latest = Recording::open(&path)
        .expect("opens")
        .latest(&Topics::only(["/slow"]), 150_000_000)
        .expect("reads");

    assert_eq!(latest.iter().map(|m| m.log_time).max(), slow_last);
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}
