//! PX4 ULog files from pyulog's own tests, read back and compared with what pyulog read
//! from them (`fixtures/ulog/README.md` says where they come from), and files written by
//! hand as PX4 never writes them.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use disrupt_decode::{Decoder, Value};
use disrupt_files::{FileError, Format, Message, Recording, Topics, Unindexed, Unreadable};
use support::ulog::Ulog;
use support::{fixture, seen};

const SMALL: &str = "sample_log_small.ulg";
const APPENDED: &str = "sample_appended_multiple.ulg";

fn open(name: &str) -> Recording {
    Recording::open(fixture(&format!("ulog/{name}"))).expect("opens")
}

/// What pyulog read from a fixture.
#[derive(Debug, Default)]
struct Pyulog {
    /// Per topic: how many samples, and the times of the first and last, in microseconds.
    counts: BTreeMap<String, (u64, u64, u64)>,
    /// Per topic, `first` or `last`: each field's value, as written.
    values: BTreeMap<(String, String), BTreeMap<String, String>>,
    /// Strings logged: when, the level and the text.
    logs: Vec<(u64, u8, String)>,
}

/// A topic as named here: its format, and its instance after an underscore if not 0.
fn topic(name: &str, multi: &str) -> String {
    match multi {
        "0" => name.to_owned(),
        n => format!("{name}_{n}"),
    }
}

fn pyulog(name: &str) -> Pyulog {
    let text = std::fs::read_to_string(fixture(&format!("ulog/{name}.pyulog.tsv")))
        .expect("what pyulog read");
    let mut read = Pyulog::default();
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "count" => {
                read.counts.insert(
                    topic(f[1], f[2]),
                    (
                        f[3].parse().expect("a count"),
                        f[4].parse().expect("a time"),
                        f[5].parse().expect("a time"),
                    ),
                );
            }
            "value" => {
                read.values
                    .entry((topic(f[1], f[2]), f[3].to_owned()))
                    .or_default()
                    .insert(f[4].to_owned(), f[5].to_owned());
            }
            "log" => read.logs.push((
                f[1].parse().expect("a time"),
                f[2].parse().expect("a level"),
                f[3].to_owned(),
            )),
            other => panic!("a line of {other}"),
        }
    }
    read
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
    .unwrap_or_else(|e| panic!("{} decodes: {e}", message.channel.topic))
}

/// A decoded sample's fields as pyulog names them (`q[0]`, `current.lat`), each a number.
fn flattened(prefix: &str, value: &Value, out: &mut BTreeMap<String, f64>) {
    let name = |field: &str| {
        if prefix.is_empty() {
            field.to_owned()
        } else {
            format!("{prefix}.{field}")
        }
    };
    match value {
        Value::Message(fields) => {
            for (field, value) in fields {
                flattened(&name(field), value, out);
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                flattened(&format!("{prefix}[{i}]"), item, out);
            }
        }
        Value::Bytes(bytes) => {
            for (i, byte) in bytes.iter().enumerate() {
                out.insert(format!("{prefix}[{i}]"), f64::from(*byte));
            }
        }
        Value::Bool(b) => {
            out.insert(prefix.to_owned(), f64::from(u8::from(*b)));
        }
        Value::Int(n) => {
            out.insert(prefix.to_owned(), *n as f64);
        }
        Value::UInt(n) => {
            out.insert(prefix.to_owned(), *n as f64);
        }
        Value::Float(x) => {
            out.insert(prefix.to_owned(), *x);
        }
        other => panic!("{prefix} is {other:?}"),
    }
}

/// Every message on every topic, by topic, in log-time order.
fn by_topic(recording: &Recording) -> BTreeMap<String, Vec<Message>> {
    let mut topics: BTreeMap<String, Vec<Message>> = BTreeMap::new();
    for message in recording.messages(&Topics::All, ..) {
        let message = message.expect("reads");
        topics
            .entry(message.channel.topic.clone())
            .or_default()
            .push(message);
    }
    topics
}

fn counts_should_be_pyulogs(name: &str) {
    let read = pyulog(name);
    let recording = open(name);

    let counts: BTreeMap<String, u64> = recording
        .summary()
        .channels
        .iter()
        .filter(|c| c.channel.topic != "Log")
        .filter_map(|c| Some((c.channel.topic.clone(), c.message_count?)))
        .filter(|(_, count)| *count > 0)
        .collect();

    assert_eq!(
        counts,
        read.counts
            .iter()
            .map(|(topic, (count, _, _))| (topic.clone(), *count))
            .collect()
    );
}

fn times_should_be_pyulogs(name: &str) {
    let read = pyulog(name);

    let times: BTreeMap<String, (u64, u64)> = by_topic(&open(name))
        .into_iter()
        .filter(|(topic, _)| topic != "Log")
        .map(|(topic, messages)| {
            let first = messages.first().expect("one").log_time;
            let last = messages.last().expect("one").log_time;
            (topic, (first, last))
        })
        .collect();

    assert_eq!(
        times,
        read.counts
            .iter()
            .map(|(topic, (_, first, last))| (topic.clone(), (first * 1_000, last * 1_000)))
            .collect()
    );
}

fn values_should_be_pyulogs(name: &str) {
    let read = pyulog(name);
    let topics = by_topic(&open(name));
    let mut wrong = Vec::new();

    for ((topic, which), fields) in &read.values {
        let messages = &topics[topic];
        let message = if which == "first" {
            messages.first()
        } else {
            messages.last()
        };
        let mut ours = BTreeMap::new();
        flattened("", &decoded(message.expect("one")), &mut ours);
        for (field, value) in fields {
            let expected: f64 = value.parse().expect("a number");
            let same = ours
                .get(field)
                .is_some_and(|ours| *ours == expected || (ours.is_nan() && expected.is_nan()));
            if !same {
                wrong.push(format!(
                    "{topic} {which} {field}: {:?}, pyulog {value}",
                    ours.get(field)
                ));
            }
        }
    }

    assert_eq!(wrong, Vec::<String>::new());
}

fn logs_should_be_pyulogs(name: &str) {
    let read = pyulog(name);

    let logs: Vec<(u64, i64, String)> = open(name)
        .messages(&Topics::only(["Log"]), ..)
        .map(|m| {
            let message = m.expect("reads");
            let value = decoded(&message);
            let level = match value.get("level") {
                Some(Value::Int(level)) => *level,
                other => panic!("a level, not {other:?}"),
            };
            let Some(Value::String(text)) = value.get("msg") else {
                panic!("a message");
            };
            (message.log_time, level, text.clone())
        })
        .collect();

    assert_eq!(
        logs,
        read.logs
            .iter()
            .map(|(time, level, text)| {
                let rosout = match level {
                    b'4' => 4,
                    b'6' => 2,
                    other => panic!("a level {other} the fixtures do not have"),
                };
                (time * 1_000, rosout, text.clone())
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_ulog_should_be_read_through_and_say_it_has_no_index() {
    let recording = open(SMALL);

    assert_eq!(
        (
            recording.format(),
            recording
                .summary()
                .read_through
                .iter()
                .map(|r| (r.why.clone(), r.unread))
                .collect::<Vec<_>>()
        ),
        (Format::Ulog, vec![(Unindexed::NoIndex, 0)])
    );
}

#[test]
fn a_ulog_should_count_each_topic_as_pyulog_does() {
    counts_should_be_pyulogs(SMALL);
}

#[test]
fn a_ulog_with_data_appended_should_count_each_topic_as_pyulog_does() {
    counts_should_be_pyulogs(APPENDED);
}

#[test]
fn a_ulog_topic_should_span_the_times_pyulog_reads() {
    times_should_be_pyulogs(SMALL);
}

#[test]
fn a_ulog_with_data_appended_should_span_the_times_pyulog_reads() {
    times_should_be_pyulogs(APPENDED);
}

#[test]
fn every_field_of_a_ulog_sample_should_decode_as_pyulog_reads_it() {
    values_should_be_pyulogs(SMALL);
}

#[test]
fn every_field_of_a_ulog_with_data_appended_should_decode_as_pyulog_reads_it() {
    values_should_be_pyulogs(APPENDED);
}

#[test]
fn strings_logged_should_come_back_on_log_as_rosgraph_messages() {
    logs_should_be_pyulogs(SMALL);
}

#[test]
fn strings_logged_in_a_ulog_with_data_appended_should_come_back_on_log() {
    logs_should_be_pyulogs(APPENDED);
}

#[test]
fn a_second_instance_of_a_topic_should_be_named_with_its_number() {
    let recording = open(SMALL);

    let accel: Vec<(String, Option<String>)> = recording
        .summary()
        .channels
        .iter()
        .filter(|c| c.channel.topic.starts_with("sensor_accel"))
        .map(|c| {
            (
                c.channel.topic.clone(),
                c.channel.metadata.get("multi_id").cloned(),
            )
        })
        .collect();

    assert_eq!(
        accel,
        [
            ("sensor_accel".to_owned(), Some("0".to_owned())),
            ("sensor_accel_1".to_owned(), Some("1".to_owned())),
            ("sensor_accel_2".to_owned(), Some("2".to_owned()))
        ]
    );
}

#[test]
fn a_ulog_topic_should_carry_ros1_and_a_definition_made_from_its_format() {
    let recording = open(SMALL);
    let triplet = recording
        .summary()
        .channels
        .iter()
        .find(|c| c.channel.topic == "position_setpoint_triplet")
        .expect("the topic");
    let schema = triplet.channel.schema.as_ref().expect("a schema");
    let text = std::str::from_utf8(&schema.data).expect("text");

    assert_eq!(
        (
            triplet.channel.message_encoding.as_str(),
            schema.name.as_str(),
            schema.encoding.as_str(),
            text.starts_with("uint64 timestamp\n"),
            text.contains("\npx4/position_setpoint current\n"),
            text.contains("\nMSG: px4/position_setpoint\n"),
        ),
        (
            "ros1",
            "px4/position_setpoint_triplet",
            "ros1msg",
            true,
            true,
            true
        )
    );
}

#[test]
fn the_latest_in_a_ulog_should_be_the_last_sample_on_each_topic_by_then() {
    let recording = open(SMALL);
    let topics = by_topic(&recording);
    let at = 23_000_000_000;

    let latest: BTreeMap<String, u64> = recording
        .latest(
            &Topics::only(["vehicle_attitude", "sensor_accel_1", "Log"]),
            at,
        )
        .expect("reads")
        .iter()
        .map(|m| (m.channel.topic.clone(), m.log_time))
        .collect();

    let last = |topic: &str| {
        topics[topic]
            .iter()
            .rfind(|m| m.log_time <= at)
            .map(|m| m.log_time)
            .expect("one by then")
    };
    assert_eq!(
        latest,
        ["Log", "sensor_accel_1", "vehicle_attitude"]
            .map(|t| (t.to_owned(), last(t)))
            .into()
    );
}

#[test]
fn a_ulog_range_should_hold_only_samples_logged_within_it() {
    let recording = open(SMALL);
    let (from, to) = (22_000_000_000, 22_500_000_000);
    let everything = seen(recording.messages(&Topics::All, ..));

    assert_eq!(
        seen(recording.messages(&Topics::All, from..to)),
        everything
            .into_iter()
            .filter(|s| (from..to).contains(&s.log_time))
            .collect::<Vec<_>>()
    );
}

/// A file of `ulog`'s bytes, in a folder of its own.
fn written(ulog: &Ulog) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("hand.ulg");
    std::fs::write(&path, &ulog.bytes).expect("written");
    (folder, path)
}

fn reopened(ulog: &Ulog) -> (tempfile::TempDir, Recording) {
    let (folder, path) = written(ulog);
    (folder, Recording::open(&path).expect("opens"))
}

fn only(recording: &Recording, topic: &str) -> Vec<Message> {
    recording
        .messages(&Topics::only([topic]), ..)
        .collect::<Result<_, _>>()
        .expect("reads")
}

fn unreadable(recording: &Recording, topic: &str) -> Option<Unreadable> {
    recording
        .summary()
        .channels
        .iter()
        .find(|c| c.channel.topic == topic)
        .expect("the topic")
        .unreadable
        .clone()
}

#[test]
fn text_in_a_sample_should_read_as_strings_cut_at_their_first_nul() {
    let ulog = Ulog::default()
        .format("note:uint64_t timestamp;char[8] text;uint8_t level;char letter;")
        .subscribe(0, 3, "note")
        .sample(3, 5, b"hi\0\0junk\x07Z");
    let (_folder, recording) = reopened(&ulog);

    let value = decoded(&only(&recording, "note")[0]);

    assert_eq!(
        (value.get("text"), value.get("level"), value.get("letter")),
        (
            Some(&Value::String("hi".to_owned())),
            Some(&Value::UInt(7)),
            Some(&Value::String("Z".to_owned()))
        )
    );
}

#[test]
fn text_in_a_nested_format_should_read_as_strings() {
    let ulog = Ulog::default()
        .format("name:char[3] text;uint8_t _padding0[1];")
        .format("names:uint64_t timestamp;name[2] names;")
        .subscribe(0, 1, "names")
        .sample(1, 5, b"ab\0\0cde\0");
    let (_folder, recording) = reopened(&ulog);

    let value = decoded(&only(&recording, "names")[0]);

    assert_eq!(
        value.at(&["names"]).map(|names| match names {
            Value::Array(items) => items
                .iter()
                .map(|item| item.get("text").cloned())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        }),
        Some(vec![
            Some(Value::String("ab".to_owned())),
            Some(Value::String("cde".to_owned()))
        ])
    );
}

#[test]
fn a_sample_without_its_end_padding_should_decode() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;uint16_t count;uint8_t[6] _padding0;")
        .subscribe(0, 1, "tick")
        .sample(1, 5, &9u16.to_le_bytes());
    let (_folder, recording) = reopened(&ulog);

    let value = decoded(&only(&recording, "tick")[0]);

    assert_eq!(value.get("count"), Some(&Value::UInt(9)));
}

#[test]
fn a_sample_with_its_end_padding_should_decode_as_without() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;uint16_t count;uint8_t[6] _padding0;")
        .subscribe(0, 1, "tick")
        .sample(1, 5, &[9, 0, 0, 0, 0, 0, 0, 0]);
    let (_folder, recording) = reopened(&ulog);

    let value = decoded(&only(&recording, "tick")[0]);

    assert_eq!(
        (value.get("count"), value.get("_padding0")),
        (Some(&Value::UInt(9)), None)
    );
}

#[test]
fn a_sample_without_text_should_come_back_as_stored() {
    let stored = [9, 0, 1, 2, 3, 4, 5, 6];
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;uint16_t count;uint8_t[6] _padding0;")
        .subscribe(0, 1, "tick")
        .sample(1, 5, &stored);
    let (_folder, recording) = reopened(&ulog);

    let mut expected = 5u64.to_le_bytes().to_vec();
    expected.extend(stored);
    assert_eq!(only(&recording, "tick")[0].data.as_ref(), expected);
}

#[test]
fn the_last_of_two_formats_with_one_name_should_be_used_as_pyulog_uses_it() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .format("tick:uint64_t timestamp;uint8_t count;")
        .subscribe(0, 1, "tick");
    let (_folder, recording) = reopened(&ulog);

    let schema = recording.summary().channels[0]
        .channel
        .schema
        .clone()
        .expect("a schema");
    assert_eq!(&schema.data[..], b"uint64 timestamp\nuint8 count\n");
}

#[test]
fn offsets_of_data_appended_should_be_passed_over_without_their_flag() {
    // The offset points into the middle of the second sample; without the flag that
    // says data was appended, it means nothing.
    let start = Ulog::default()
        .flags([0; 8], [0; 3])
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .sample(1, 7, &[]);
    let middle = start.len() + 4;
    let mut ulog = start.sample(1, 8, &[]);
    ulog.bytes[16 + 3 + 16..16 + 3 + 24].copy_from_slice(&middle.to_le_bytes());
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(only(&recording, "tick").len(), 2);
}

#[test]
fn a_tagged_string_should_come_back_on_log() {
    let ulog = Ulog::default().tagged(b'3', 77, 2_000_001, "[mc] motor 2 failed");
    let (_folder, recording) = reopened(&ulog);

    let log = &only(&recording, "Log")[0];
    let value = decoded(log);

    assert_eq!(
        (
            log.log_time,
            value.get("level"),
            value.get("msg"),
            value.at(&["header", "stamp", "sec"]),
            value.at(&["header", "stamp", "nsec"])
        ),
        (
            2_000_001_000,
            Some(&Value::Int(8)),
            Some(&Value::String("[mc] motor 2 failed".to_owned())),
            Some(&Value::Int(2)),
            Some(&Value::UInt(1_000))
        )
    );
}

#[test]
fn a_file_without_strings_logged_should_have_no_log_topic() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .sample(1, 5, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert!(!recording.summary().topics().contains("Log"));
}

#[test]
fn a_format_that_does_not_start_with_its_time_should_be_unreadable_and_not_read() {
    let ulog = Ulog::default()
        .format("odd:uint32_t count;uint64_t timestamp;")
        .subscribe(0, 1, "odd")
        .sample(1, 5, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(
        (unreadable(&recording, "odd"), only(&recording, "odd").len()),
        (
            Some(Unreadable::Format(
                "`odd` does not start with its time".to_owned()
            )),
            0
        )
    );
}

#[test]
fn a_format_holding_one_never_given_should_be_unreadable_but_read_as_bytes() {
    let ulog = Ulog::default()
        .format("holder:uint64_t timestamp;missing inner;")
        .subscribe(0, 1, "holder")
        .sample(1, 5, b"xyz");
    let (_folder, recording) = reopened(&ulog);

    let messages = only(&recording, "holder");

    assert_eq!(
        (
            unreadable(&recording, "holder"),
            messages.iter().map(|m| m.data.len()).collect::<Vec<_>>(),
            messages[0].channel.schema.is_none()
        ),
        (
            Some(Unreadable::Format(
                "no format `missing` is given".to_owned()
            )),
            vec![11],
            true
        )
    );
}

#[test]
fn a_format_holding_itself_should_be_unreadable() {
    let ulog = Ulog::default()
        .format("loop:uint64_t timestamp;loop again;")
        .subscribe(0, 1, "loop");
    let (_folder, recording) = reopened(&ulog);

    assert!(matches!(
        unreadable(&recording, "loop"),
        Some(Unreadable::Format(what)) if what.contains("nests too deep")
    ));
}

#[test]
fn a_format_larger_than_a_sample_can_be_should_be_unreadable() {
    let ulog = Ulog::default()
        .format("block:uint8_t[60000] bytes;")
        .format("huge:uint64_t timestamp;block[2] blocks;")
        .subscribe(0, 1, "huge");
    let (_folder, recording) = reopened(&ulog);

    assert!(matches!(
        unreadable(&recording, "huge"),
        Some(Unreadable::Format(what)) if what.contains("larger than a sample can be")
    ));
}

#[test]
fn a_format_nesting_many_empty_ones_should_be_laid_out_at_once() {
    // Repeating nothing 2^64 times must not take 2^64 steps.
    let ulog = Ulog::default()
        .format("nothing:")
        .format("many:uint64_t timestamp;nothing[18446744073709551615] lots;")
        .subscribe(0, 1, "many")
        .sample(1, 5, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(only(&recording, "many").len(), 1);
}

#[test]
fn a_format_nesting_many_empty_arrays_should_be_laid_out_at_once() {
    let ulog = Ulog::default()
        .format("empty:uint8_t[0] none;")
        .format("many:uint64_t timestamp;empty[18446744073709551615] lots;")
        .subscribe(0, 1, "many")
        .sample(1, 5, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(only(&recording, "many").len(), 1);
}

#[test]
fn a_format_of_more_texts_than_a_sample_can_hold_should_be_unreadable() {
    let ulog = Ulog::default()
        .format("blank:char[0] text;")
        .format("many:uint64_t timestamp;blank[70000] blanks;")
        .subscribe(0, 1, "many");
    let (_folder, recording) = reopened(&ulog);

    assert!(matches!(
        unreadable(&recording, "many"),
        Some(Unreadable::Format(what)) if what.contains("larger than a sample can be")
    ));
}

#[test]
fn the_first_of_two_subscriptions_with_one_number_should_be_kept() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .format("tock:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .subscribe(0, 1, "tock");
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(
        recording.summary().topics().into_iter().collect::<Vec<_>>(),
        ["tick"]
    );
}

#[test]
fn a_sample_too_short_to_hold_its_time_should_be_passed_over() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .message(b'D', &[1, 0, 9, 9, 9])
        .sample(1, 7, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(
        only(&recording, "tick")
            .iter()
            .map(|m| m.log_time)
            .collect::<Vec<_>>(),
        [7_000]
    );
}

#[test]
fn a_sample_on_no_subscription_should_be_passed_over() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .sample(9, 5, &[])
        .sample(1, 7, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(recording.summary().message_count, Some(1));
}

#[test]
fn a_sample_with_text_shorter_than_its_format_should_be_damage_when_read() {
    let ulog = Ulog::default()
        .format("note:uint64_t timestamp;char[8] text;")
        .subscribe(0, 1, "note")
        .sample(1, 5, b"hi");
    let (_folder, recording) = reopened(&ulog);

    let result: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Damaged { what, .. }) if what.contains("shorter than its format")),
        "{result:?}"
    );
}

#[test]
fn messages_of_kinds_not_read_should_be_passed_over() {
    let ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .message(b'I', b"\x0cchar[3] sysname PX4")
        .subscribe(0, 1, "tick")
        .message(b'S', &[0x2f, 0x73, 0x13, 0x20, 0x25, 0x0c, 0xbb, 0x12])
        .message(b'O', &100u16.to_le_bytes())
        .sample(1, 7, &[]);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(recording.summary().message_count, Some(1));
}

#[test]
fn a_ulog_cut_off_in_a_message_should_say_how_much_was_left() {
    let mut ulog = Ulog::default()
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .sample(1, 7, &[])
        .sample(1, 8, &[]);
    ulog.bytes.truncate(ulog.bytes.len() - 4);
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(
        (
            recording.summary().message_count,
            recording
                .summary()
                .read_through
                .iter()
                .map(|r| r.unread)
                .collect::<Vec<_>>()
        ),
        (Some(1), vec![9])
    );
}

#[test]
fn a_ulog_of_only_its_header_should_hold_nothing() {
    let (_folder, recording) = reopened(&Ulog::default());

    assert_eq!(
        (
            recording.summary().channels.len(),
            recording.summary().time.clone()
        ),
        (0, None)
    );
}

#[test]
fn data_appended_should_be_read_after_the_log_that_stopped_part_way() {
    // The log stops in the middle of a sample; data appended after it is read from the
    // offset the flags give.
    let start = Ulog::default()
        .flags([1, 0, 0, 0, 0, 0, 0, 0], [0; 3])
        .format("tick:uint64_t timestamp;")
        .subscribe(0, 1, "tick")
        .sample(1, 7, &[]);
    let mut ulog = start.clone().sample(1, 8, &[]);
    ulog.bytes.truncate(ulog.bytes.len() - 5);
    let appended_at = ulog.len();
    let mut ulog = ulog.sample(1, 9, &[]);
    // The flags sit just after the header: 3 bytes of head, 8 of compatible flags, 8 of
    // incompatible ones, then the offsets.
    ulog.bytes[16 + 3 + 16..16 + 3 + 24].copy_from_slice(&appended_at.to_le_bytes());
    let (_folder, recording) = reopened(&ulog);

    assert_eq!(
        only(&recording, "tick")
            .iter()
            .map(|m| m.log_time)
            .collect::<Vec<_>>(),
        [7_000, 9_000]
    );
}

#[test]
fn flags_this_reader_does_not_know_should_be_refused() {
    let ulog = Ulog::default().flags([0, 2, 0, 0, 0, 0, 0, 0], [0; 3]);
    let (_folder, path) = written(&ulog);

    let error = Recording::open(&path).expect_err("refused");

    assert!(matches!(error, FileError::Unsupported { .. }), "{error:?}");
}

#[test]
fn an_unknown_flag_beside_data_appended_should_be_refused() {
    let ulog = Ulog::default().flags([3, 0, 0, 0, 0, 0, 0, 0], [0; 3]);
    let (_folder, path) = written(&ulog);

    let error = Recording::open(&path).expect_err("refused");

    assert!(matches!(error, FileError::Unsupported { .. }), "{error:?}");
}

/// The error opening a file whose flags say data was appended at `offsets`, after
/// enough messages that each offset is in the file.
fn appended_error(offsets: [u64; 3]) -> String {
    let ulog = Ulog::default()
        .flags([1, 0, 0, 0, 0, 0, 0, 0], offsets)
        .message(b'I', &[0; 200]);
    let (_folder, path) = written(&ulog);
    match Recording::open(&path).expect_err("refused") {
        FileError::Damaged { what, .. } => what,
        other => panic!("{other:?}"),
    }
}

#[test]
fn data_appended_at_offsets_out_of_order_should_be_damage() {
    assert!(appended_error([80, 60, 0]).starts_with("data appended at offsets out of order"));
}

#[test]
fn data_appended_past_the_end_should_be_damage() {
    assert!(appended_error([1_000, 0, 0]).starts_with("data appended past the end of the file"));
}

#[test]
fn data_appended_inside_the_header_should_be_damage() {
    assert!(appended_error([8, 0, 0]).starts_with("data appended inside the header"));
}

#[test]
fn flags_too_short_to_hold_their_offsets_should_be_damage() {
    let ulog = Ulog::default().message(b'B', &[0; 20]);
    let (_folder, path) = written(&ulog);

    let error = Recording::open(&path).expect_err("refused");

    assert!(
        matches!(&error, FileError::Damaged { what, .. } if what.contains("too short")),
        "{error:?}"
    );
}

#[test]
fn a_format_without_a_name_should_be_damage() {
    let ulog = Ulog::default().format("uint64_t timestamp;");
    let (_folder, path) = written(&ulog);

    assert!(matches!(
        Recording::open(&path).expect_err("refused"),
        FileError::Damaged { .. }
    ));
}
