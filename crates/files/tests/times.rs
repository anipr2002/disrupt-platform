//! When every message on each topic was logged, read without decoding: from an MCAP
//! file's message indexes, and from every other format's blocks.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use disrupt_files::{FileError, Recording, Source, Times, Topics};
use mcap::records::MessageHeader;
use mcap::{WriteOptions, Writer};
use support::fixture;

/// Writes an MCAP file of `(topic, log time)` in small chunks, each message `size`
/// bytes, with or without message indexes.
fn mcap_file(path: &Path, messages: &[(&str, u64)], size: usize, indexes: bool) {
    write_mcap(
        path,
        messages,
        size,
        WriteOptions::new()
            .chunk_size(Some(256))
            .emit_message_indexes(indexes),
    );
}

fn write_mcap(path: &Path, messages: &[(&str, u64)], size: usize, options: WriteOptions) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer = Writer::with_options(file, options).expect("writer");
    let mut channels = BTreeMap::new();
    let data = vec![7u8; size];
    for (topic, log_time) in messages {
        let channel = *channels.entry(*topic).or_insert_with(|| {
            writer
                .add_channel(0, topic, "json", &BTreeMap::new())
                .expect("channel")
        });
        writer
            .write_to_known_channel(
                &MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: *log_time,
                    publish_time: *log_time,
                },
                &data,
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}

/// Messages on two topics, one of them written out of order across chunks.
const WRITTEN: &[(&str, u64)] = &[
    ("/a", 10),
    ("/b", 15),
    ("/a", 20),
    ("/a", 40),
    ("/b", 35),
    ("/a", 30),
    ("/b", 55),
    ("/a", 50),
];

fn expected() -> Times {
    Times::from([
        ("/a".to_owned(), vec![10, 20, 30, 40, 50]),
        ("/b".to_owned(), vec![15, 35, 55]),
    ])
}

/// What reading every message says, by topic, in order: what times must agree with.
fn read_times(recording: &Recording) -> Times {
    let mut times = Times::new();
    for message in recording.messages(&Topics::All, ..) {
        let message = message.expect("read");
        times
            .entry(message.channel.topic.clone())
            .or_default()
            .push(message.log_time);
    }
    times
}

#[test]
fn times_should_list_each_topics_log_times_in_order_from_the_message_indexes() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("indexed.mcap");
    mcap_file(&path, WRITTEN, 64, true);

    let recording = Recording::open(&path).expect("opened");

    assert_eq!(recording.times().expect("times"), expected());
}

#[test]
fn times_should_be_read_from_the_messages_when_the_file_has_no_message_indexes() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("unindexed.mcap");
    mcap_file(&path, WRITTEN, 64, false);

    let recording = Recording::open(&path).expect("opened");

    assert_eq!(recording.times().expect("times"), expected());
}

#[test]
fn times_should_not_read_the_chunks_of_a_file_with_message_indexes() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("spoilt.mcap");
    // Stored plain, each message far larger than its index entry, so its bytes are
    // easy to find.
    write_mcap(
        &path,
        &[("/a", 10), ("/a", 20)],
        4_000,
        WriteOptions::new().compression(None),
    );
    let mut bytes = std::fs::read(&path).expect("read");
    let first = bytes
        .windows(64)
        .position(|w| w.iter().all(|&b| b == 7))
        .expect("a message's bytes");
    // The chunk's messages are spoilt, its index is not: the chunk's records no longer
    // parse, but nothing that lists times is touched.
    bytes[first - 30..first + 64].fill(0xff);
    std::fs::write(&path, &bytes).expect("written");

    let recording = Recording::open(&path).expect("opened");

    assert!(
        recording.messages(&Topics::All, ..).any(|m| m.is_err()),
        "the chunk should be spoilt"
    );
    assert_eq!(
        recording.times().expect("times"),
        Times::from([("/a".to_owned(), vec![10, 20])])
    );
}

#[test]
fn times_should_say_where_a_message_index_is_damaged() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("damaged.mcap");
    mcap_file(&path, &[("/a", 10), ("/a", 20)], 16, true);
    let mut bytes = std::fs::read(&path).expect("read");
    // The first message index record follows the first chunk: opcode 0x07, then a length.
    let at = bytes
        .windows(3)
        .position(|w| w[0] == 0x07 && w[1] > 0 && w[2] == 0)
        .expect("a message index");
    bytes[at] = 0x05;
    std::fs::write(&path, &bytes).expect("written");

    let recording = Recording::open(&path).expect("opened");

    assert!(matches!(
        recording.times(),
        Err(FileError::Damaged { what, .. }) if what.contains("among the message indexes")
    ));
}

#[test]
fn times_of_a_bag_should_agree_with_its_messages() {
    let recording = Recording::open(fixture("bags/lz4.bag")).expect("opened");

    let times = recording.times().expect("times");

    assert!(!times.is_empty());
    assert_eq!(times, read_times(&recording));
}

#[test]
fn times_of_a_ros2_bag_should_agree_with_its_messages() {
    let recording = Recording::open(fixture("db3/zstd.db3")).expect("opened");

    let times = recording.times().expect("times");

    assert!(!times.is_empty());
    assert_eq!(times, read_times(&recording));
}

#[test]
fn times_of_a_ulog_file_should_agree_with_its_messages() {
    let recording = Recording::open(fixture("ulog/sample_log_small.ulg")).expect("opened");

    let times = recording.times().expect("times");

    assert!(!times.is_empty());
    assert_eq!(times, read_times(&recording));
}

#[test]
fn times_of_several_files_should_be_merged_in_order_by_topic() {
    let folder = tempfile::tempdir().expect("folder");
    let (one, two) = (folder.path().join("1.mcap"), folder.path().join("2.mcap"));
    mcap_file(&one, &[("/a", 10), ("/a", 30), ("/b", 5)], 8, true);
    mcap_file(&two, &[("/a", 20), ("/c", 25)], 8, true);

    let source = Source::open([&one, &two]).expect("opened");

    assert_eq!(
        source.times().expect("times"),
        Times::from([
            ("/a".to_owned(), vec![10, 20, 30]),
            ("/b".to_owned(), vec![5]),
            ("/c".to_owned(), vec![25]),
        ])
    );
}

/// Every part `times_in_order` hands over, read `batch` blocks at a time.
fn parts_in_order(source: &Source, batch: usize) -> Vec<Times> {
    let mut parts = Vec::new();
    source
        .times_in_order(batch, |part| {
            parts.push(part);
            true
        })
        .expect("times");
    parts
}

/// Messages whose first blocks hold times later than the blocks after them, as a
/// recorder that writes a slow topic late does.
const OVERLAPPING: &[(&str, u64)] = &[
    ("/a", 10),
    ("/b", 100),
    ("/b", 110),
    ("/a", 20),
    ("/a", 30),
    ("/a", 40),
    ("/a", 50),
    ("/b", 60),
    ("/a", 70),
];

#[test]
fn times_in_order_should_hand_over_every_time_in_order_a_part_at_a_time() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("indexed.mcap");
    mcap_file(&path, OVERLAPPING, 64, true);
    let source = Source::open([&path]).expect("opened");

    // One block at a time, from blocks written out of order.
    let parts = parts_in_order(&source, 1);

    assert!(parts.len() > 1, "{parts:?}");
    let mut joined = Times::new();
    for part in parts {
        for (topic, list) in part {
            let kept = joined.entry(topic).or_default();
            // Never before what was handed over already.
            assert!(
                kept.last().is_none_or(|&last| list[0] >= last),
                "{kept:?} then {list:?}"
            );
            assert!(list.is_sorted());
            kept.extend(list);
        }
    }
    assert_eq!(
        joined,
        Times::from([
            ("/a".to_owned(), vec![10, 20, 30, 40, 50, 70]),
            ("/b".to_owned(), vec![60, 100, 110]),
        ])
    );
}

#[test]
fn times_in_order_should_stop_when_told() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("indexed.mcap");
    mcap_file(&path, WRITTEN, 64, true);
    let source = Source::open([&path]).expect("opened");
    let mut parts = 0;

    source
        .times_in_order(1, |_| {
            parts += 1;
            false
        })
        .expect("times");

    assert_eq!(parts, 1);
}

#[test]
fn times_between_should_list_only_the_times_asked_about_of_the_topics_asked() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("indexed.mcap");
    mcap_file(&path, WRITTEN, 64, true);
    let source = Source::open([&path]).expect("opened");

    let times = source
        .times_between(&Topics::only(["/a"]), 20..50)
        .expect("times");

    assert_eq!(times, Times::from([("/a".to_owned(), vec![20, 30, 40])]));
}
