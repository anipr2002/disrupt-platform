//! Several recordings opened as one source, merged by log time.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use disrupt_files::{FileError, Source, Topics, Unindexed};
use mcap::records::MessageHeader;
use mcap::{WriteOptions, Writer};
use support::bag::{Bag, Connection, Sent};
use support::{Seen, fixture, seen};

/// Writes an MCAP file of `(topic, log time, data)`, in small chunks.
fn mcap_file(path: &Path, messages: &[(&str, u64, &[u8])]) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer =
        Writer::with_options(file, WriteOptions::new().chunk_size(Some(256))).expect("writer");
    let mut channels = BTreeMap::new();
    for (topic, log_time, data) in messages {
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
                data,
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}

fn seen_of(topic: &str, log_time: u64, data: &[u8]) -> Seen {
    Seen {
        topic: topic.to_owned(),
        log_time,
        publish_time: log_time,
        data: data.to_vec(),
    }
}

struct Files {
    _folder: tempfile::TempDir,
    paths: Vec<PathBuf>,
}

/// Two MCAP files whose messages interleave in time, one with a message logged at the
/// same time as one in the other.
fn two_files() -> Files {
    let folder = tempfile::tempdir().expect("folder");
    let first = folder.path().join("first.mcap");
    let second = folder.path().join("second.mcap");
    mcap_file(
        &first,
        &[("/a", 10, b"a10"), ("/a", 30, b"a30"), ("/a", 50, b"a50")],
    );
    mcap_file(
        &second,
        &[("/b", 20, b"b20"), ("/b", 30, b"b30"), ("/b", 60, b"b60")],
    );
    Files {
        _folder: folder,
        paths: vec![first, second],
    }
}

#[test]
fn messages_of_several_files_should_merge_in_log_time_order() {
    let files = two_files();
    let source = Source::open(&files.paths).expect("opens");

    assert_eq!(
        seen(source.messages(&Topics::All, ..)),
        [
            seen_of("/a", 10, b"a10"),
            seen_of("/b", 20, b"b20"),
            seen_of("/a", 30, b"a30"),
            seen_of("/b", 30, b"b30"),
            seen_of("/a", 50, b"a50"),
            seen_of("/b", 60, b"b60"),
        ]
    );
}

#[test]
fn messages_logged_at_once_in_two_files_should_come_in_the_order_the_files_were_given() {
    let files = two_files();
    let reversed: Vec<&PathBuf> = files.paths.iter().rev().collect();
    let source = Source::open(reversed).expect("opens");

    let at_30: Vec<Seen> = seen(source.messages(&Topics::All, 30..=30));

    assert_eq!(
        at_30,
        [seen_of("/b", 30, b"b30"), seen_of("/a", 30, b"a30")]
    );
}

#[test]
fn a_range_and_topics_should_apply_to_every_file() {
    let files = two_files();
    let source = Source::open(&files.paths).expect("opens");

    assert_eq!(
        seen(source.messages(&Topics::only(["/b"]), 25..)),
        [seen_of("/b", 30, b"b30"), seen_of("/b", 60, b"b60")]
    );
}

#[test]
fn a_bag_and_an_mcap_file_should_merge_as_one() {
    let folder = tempfile::tempdir().expect("folder");
    let mcap = folder.path().join("around.mcap");
    // Around the bag's first two messages.
    let read = support::rosbag_read("plain.bag");
    let (first, second) = (read[0].time, read[1].time);
    mcap_file(
        &mcap,
        &[
            ("/x", first - 1, b"before"),
            ("/x", (first + second) / 2, b"between"),
        ],
    );
    let source = Source::open([fixture("bags/plain.bag"), mcap]).expect("opens");

    let topics: Vec<String> = seen(source.messages(&Topics::All, ..=second))
        .into_iter()
        .map(|s| s.topic)
        .collect();

    assert_eq!(
        topics,
        ["/x", read[0].topic.as_str(), "/x", read[1].topic.as_str()]
    );
}

#[test]
fn the_summary_of_several_files_should_cover_them_all() {
    let files = two_files();
    let source = Source::open(&files.paths).expect("opens");

    let summary = source.summary();

    assert_eq!(
        (
            summary
                .channels
                .iter()
                .map(|c| (c.channel.topic.as_str(), c.message_count))
                .collect::<Vec<_>>(),
            summary.time,
            summary.message_count,
            source.recordings().len()
        ),
        (
            vec![("/a", Some(3)), ("/b", Some(3))],
            Some(10..=60),
            Some(6),
            2
        )
    );
}

#[test]
fn the_summary_should_gather_every_file_that_was_read_through() {
    let source = Source::open([
        fixture("bags/cut.bag.active"),
        fixture("bags/plain.bag"),
        fixture("bags/cutlz4.bag.active"),
    ])
    .expect("opens");

    assert_eq!(
        source
            .summary()
            .read_through
            .iter()
            .map(|r| (r.path.clone(), r.why.clone()))
            .collect::<Vec<_>>(),
        [
            (fixture("bags/cut.bag.active"), Unindexed::CutOff),
            (fixture("bags/cutlz4.bag.active"), Unindexed::CutOff)
        ]
    );
}

#[test]
fn the_latest_across_files_should_be_the_last_on_each_topic() {
    let files = two_files();
    let source = Source::open(&files.paths).expect("opens");

    let latest: Vec<Seen> = source
        .latest(&Topics::All, 55)
        .expect("reads")
        .iter()
        .map(Seen::from)
        .collect();

    assert_eq!(
        latest,
        [seen_of("/a", 50, b"a50"), seen_of("/b", 30, b"b30")]
    );
}

#[test]
fn the_latest_of_a_topic_in_two_files_should_be_the_later_one() {
    let folder = tempfile::tempdir().expect("folder");
    let (early, late, again) = (
        folder.path().join("early.mcap"),
        folder.path().join("late.mcap"),
        folder.path().join("again.mcap"),
    );
    mcap_file(&early, &[("/a", 10, b"early")]);
    mcap_file(&late, &[("/a", 20, b"late")]);
    mcap_file(&again, &[("/a", 20, b"again")]);
    let source = Source::open([&late, &early, &again]).expect("opens");

    let latest = source.latest(&Topics::All, 100).expect("reads");

    // Logged at the same time in two files, the one given last is the latest.
    assert_eq!(
        latest.iter().map(Seen::from).collect::<Vec<_>>(),
        [seen_of("/a", 20, b"again")]
    );
}

#[test]
fn a_file_that_cannot_be_opened_should_say_which() {
    let files = two_files();
    let missing = files.paths[0].with_file_name("missing.mcap");

    let error = Source::open([&files.paths[0], &missing]).expect_err("one is missing");

    assert!(matches!(&error, FileError::Io { path, .. } if *path == missing));
}

/// Overwrites the stored bytes of every chunk of an MCAP file after the first.
fn damage_after_first_chunk(path: &Path) {
    let mut bytes = std::fs::read(path).expect("read");
    let summary = mcap::Summary::read(&bytes)
        .expect("a summary")
        .expect("one is there");
    for chunk in &summary.chunk_indexes[1..] {
        let at = chunk.compressed_data_offset().expect("offset") as usize;
        bytes[at..at + chunk.compressed_size as usize].fill(0xff);
    }
    std::fs::write(path, bytes).expect("written");
}

#[test]
fn a_damaged_file_should_end_the_merge_after_what_came_before_it() {
    let folder = tempfile::tempdir().expect("folder");
    let (good, bad) = (
        folder.path().join("good.mcap"),
        folder.path().join("bad.mcap"),
    );
    mcap_file(&good, &[("/a", 10, b"a"), ("/a", 40, b"a")]);
    let filler = [0u8; 300];
    mcap_file(&bad, &[("/b", 20, &filler), ("/b", 30, &filler)]);
    damage_after_first_chunk(&bad);
    let source = Source::open([&good, &bad]).expect("opens");

    let results: Vec<_> = source.messages(&Topics::All, ..).collect();

    assert_eq!(
        results
            .iter()
            .map(|r| r.as_ref().map(|m| m.log_time).map_err(|_| "damaged"))
            .collect::<Vec<_>>(),
        [Ok(10), Ok(20), Err("damaged")]
    );
}

#[test]
fn a_file_damaged_from_its_start_should_end_the_merge_at_once() {
    let folder = tempfile::tempdir().expect("folder");
    let (good, bad) = (
        folder.path().join("good.mcap"),
        folder.path().join("bad.mcap"),
    );
    mcap_file(&good, &[("/a", 10, b"a")]);
    mcap_file(&bad, &[("/b", 20, b"b")]);
    let mut bytes = std::fs::read(&bad).expect("read");
    let summary = mcap::Summary::read(&bytes)
        .expect("a summary")
        .expect("there");
    let chunk = &summary.chunk_indexes[0];
    let at = chunk.compressed_data_offset().expect("offset") as usize;
    bytes[at..at + chunk.compressed_size as usize].fill(0xff);
    std::fs::write(&bad, bytes).expect("written");
    let source = Source::open([&good, &bad]).expect("opens");

    let results: Vec<bool> = source
        .messages(&Topics::All, ..)
        .map(|r| r.is_ok())
        .collect();

    assert_eq!(results, [false]);
}

#[test]
fn a_bag_of_many_publishers_on_one_topic_should_keep_each_connection() {
    let bag = Bag {
        compression: "none",
        connections: vec![Connection::new(0, "/a"), Connection::new(1, "/a")],
        chunks: vec![vec![
            Sent::new(0, 1, 0, b"first"),
            Sent::new(1, 1, 1, b"second"),
        ]],
    };
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("two.bag");
    std::fs::write(&path, bag.write().bytes).expect("written");
    let source = Source::open([&path]).expect("opens");

    let latest = source.latest(&Topics::All, u64::MAX).expect("reads");

    assert_eq!(
        (
            source.summary().channels.len(),
            latest.iter().map(Seen::from).collect::<Vec<_>>()
        ),
        (2, vec![seen_of("/a", 1_000_000_001, b"second")])
    );
}

#[test]
fn connections_of_one_type_in_a_bag_should_share_its_schema() {
    let bag = Bag {
        compression: "none",
        connections: vec![Connection::new(0, "/a"), Connection::new(1, "/b")],
        chunks: vec![vec![Sent::new(0, 1, 0, b"a"), Sent::new(1, 1, 1, b"b")]],
    };
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("shared.bag");
    std::fs::write(&path, bag.write().bytes).expect("written");
    let source = Source::open([&path]).expect("opens");

    let summary = source.summary();
    let schema = |i: usize| {
        summary.channels[i]
            .channel
            .schema
            .clone()
            .expect("a schema")
    };

    assert!(std::sync::Arc::ptr_eq(&schema(0), &schema(1)));
}
