//! MCAP files written by the Foxglove SDK's own MCAP writer (the `foxglove` crate), read
//! back message for message. Some tests damage chunks after writing, to show which chunks
//! a query reads: a damaged chunk that is read fails the query, one that is not cannot.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use disrupt_files::{FileError, Format, Recording, Topics};
use foxglove::{Context, McapCompression, McapWriteOptions, PartialMetadata, Schema};
use support::{Seen, seen};

/// 2023-11-14, so times look like real ones.
const T0: u64 = 1_700_000_000_000_000_000;
const MS: u64 = 1_000_000;

/// A message to log on `topic` at `log_time`.
#[derive(Debug, Clone)]
struct Logged {
    topic: &'static str,
    log_time: u64,
    data: Vec<u8>,
}

/// Bytes that differ from message to message and compress a little, as real data does.
fn bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut state = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    (0..len)
        .map(|i| {
            if i % 4 == 0 {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
            }
            (state >> (8 * (i % 4) + 32)) as u8
        })
        .collect()
}

/// Five seconds of a robot: an IMU at 200 Hz, a camera at 10 Hz logged at the same
/// instants as IMU readings, a log line each second with no schema, and a map published
/// once at the start, as a latched topic is.
fn robot() -> Vec<Logged> {
    let mut logged = vec![Logged {
        topic: "/map",
        log_time: T0,
        data: bytes(0, 300),
    }];
    for i in 0..1_000u64 {
        let t = T0 + i * 5 * MS;
        logged.push(Logged {
            topic: "/imu",
            log_time: t,
            data: bytes(i + 1, 64),
        });
        if i % 20 == 0 {
            logged.push(Logged {
                topic: "/camera",
                log_time: t,
                data: bytes(i + 10_000, 20_000),
            });
        }
        if i % 200 == 100 {
            logged.push(Logged {
                topic: "/log",
                log_time: t,
                data: format!("{{\"line\":{i}}}").into_bytes(),
            });
        }
    }
    logged
}

fn schema(topic: &str) -> Option<Schema> {
    match topic {
        "/imu" => Some(Schema::new(
            "Imu",
            "jsonschema",
            br#"{"type":"object"}"#.to_vec(),
        )),
        "/camera" => Some(Schema::new(
            "foxglove.CompressedImage",
            "protobuf",
            vec![0x0a, 0x1b, 0x00, 0xff, 0x10],
        )),
        "/map" => Some(Schema::new(
            "Map",
            "jsonschema",
            br#"{"title":"map"}"#.to_vec(),
        )),
        _ => None,
    }
}

/// Writes `logged` with the SDK, in small chunks so the file has many.
fn write(path: &Path, compression: Option<McapCompression>, logged: &[Logged]) {
    let context = Context::new();
    let options = McapWriteOptions::new()
        .chunk_size(Some(64 * 1024))
        .compression(compression);
    let handle = context
        .mcap_writer_with_options(options)
        .create_new_buffered_file(path)
        .expect("writer");
    let mut channels = std::collections::BTreeMap::new();
    for message in logged {
        let channel = channels.entry(message.topic).or_insert_with(|| {
            let encoding = if message.topic == "/camera" {
                "protobuf"
            } else {
                "json"
            };
            context
                .channel_builder(message.topic)
                .message_encoding(encoding)
                .schema(schema(message.topic))
                .build_raw()
                .expect("channel")
        });
        channel.log_with_meta(
            &message.data,
            PartialMetadata::with_log_time(message.log_time),
        );
    }
    handle.close().expect("closed");
}

/// What a reader should give back: every message in log-time order, those logged at the
/// same time in the order logged.
fn expected(logged: &[Logged], keep: impl Fn(&Logged) -> bool) -> Vec<Seen> {
    let mut expected: Vec<Seen> = logged
        .iter()
        .filter(|l| keep(l))
        .map(|l| Seen {
            topic: l.topic.to_owned(),
            log_time: l.log_time,
            publish_time: l.log_time,
            data: l.data.clone(),
        })
        .collect();
    expected.sort_by_key(|s| s.log_time);
    expected
}

struct Written {
    _folder: tempfile::TempDir,
    path: PathBuf,
    logged: Vec<Logged>,
}

fn written(compression: Option<McapCompression>, logged: Vec<Logged>) -> Written {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("robot.mcap");
    write(&path, compression, &logged);
    Written {
        _folder: folder,
        path,
        logged,
    }
}

fn robot_file() -> Written {
    written(Some(McapCompression::Zstd), robot())
}

fn open(written: &Written) -> Recording {
    Recording::open(&written.path).expect("opens")
}

/// The chunks of an MCAP file: where each one's compressed bytes are, how long, and the
/// times its messages span, as its summary says.
fn chunks(path: &Path) -> Vec<(usize, usize, u64, u64)> {
    let bytes = std::fs::read(path).expect("read");
    let summary = mcap::Summary::read(&bytes)
        .expect("a summary")
        .expect("one is there");
    summary
        .chunk_indexes
        .iter()
        .map(|c| {
            (
                usize::try_from(c.compressed_data_offset().expect("offset")).expect("fits"),
                usize::try_from(c.compressed_size).expect("fits"),
                c.message_start_time,
                c.message_end_time,
            )
        })
        .collect()
}

/// Overwrites the compressed bytes of the chunks `which` picks, so reading them fails.
fn damage_chunks(path: &Path, which: impl Fn(usize, u64, u64) -> bool) -> usize {
    let mut bytes = std::fs::read(path).expect("read");
    let mut damaged = 0;
    for (i, (offset, len, start, end)) in chunks(path).into_iter().enumerate() {
        if which(i, start, end) {
            bytes[offset..offset + len].fill(0xff);
            damaged += 1;
        }
    }
    std::fs::write(path, bytes).expect("written");
    damaged
}

fn is_damage(result: Result<Vec<disrupt_files::Message>, FileError>) -> bool {
    matches!(result, Err(FileError::Damaged { .. }))
}

#[test]
fn a_zstd_file_should_read_back_message_for_message() {
    let file = robot_file();

    assert_eq!(
        seen(open(&file).messages(&Topics::All, ..)),
        expected(&file.logged, |_| true)
    );
}

#[test]
fn an_lz4_file_should_read_back_message_for_message() {
    let file = written(Some(McapCompression::Lz4), robot());

    assert_eq!(
        seen(open(&file).messages(&Topics::All, ..)),
        expected(&file.logged, |_| true)
    );
}

#[test]
fn an_uncompressed_file_should_read_back_message_for_message() {
    let file = written(None, robot());

    assert_eq!(
        seen(open(&file).messages(&Topics::All, ..)),
        expected(&file.logged, |_| true)
    );
}

#[test]
fn messages_logged_out_of_order_should_come_back_in_log_time_order() {
    // A topic stamped 300 ms in the past, as a slow driver does, so chunks overlap in time.
    let mut logged = robot();
    for (i, message) in logged.iter_mut().enumerate() {
        if message.topic == "/camera" {
            message.log_time -= 300 * MS + (i as u64 % 7);
        }
    }
    let file = written(Some(McapCompression::Zstd), logged);

    assert_eq!(
        seen(open(&file).messages(&Topics::All, ..)),
        expected(&file.logged, |_| true)
    );
}

#[test]
fn a_file_should_be_opened_by_its_summary() {
    let recording = open(&robot_file());

    assert_eq!(
        (recording.format(), recording.summary().read_through.clone()),
        (Format::Mcap, Vec::new())
    );
}

#[test]
fn the_summary_should_count_each_topic_and_span_every_message() {
    let file = robot_file();
    let summary = open(&file).summary().clone();

    let mut counts: Vec<(String, Option<u64>)> = summary
        .channels
        .iter()
        .map(|c| (c.channel.topic.clone(), c.message_count))
        .collect();
    counts.sort_unstable();
    assert_eq!(
        (counts, summary.message_count, summary.time),
        (
            vec![
                ("/camera".to_owned(), Some(50)),
                ("/imu".to_owned(), Some(1_000)),
                ("/log".to_owned(), Some(5)),
                ("/map".to_owned(), Some(1)),
            ],
            Some(1_056),
            Some(T0..=T0 + 999 * 5 * MS)
        )
    );
}

#[test]
fn each_channel_should_carry_its_encoding_and_schema_as_written() {
    let file = robot_file();
    let recording = open(&file);
    let channel = |topic: &str| {
        recording
            .summary()
            .channels
            .iter()
            .find(|c| c.channel.topic == topic)
            .map(|c| c.channel.clone())
            .expect("the topic")
    };
    let camera = channel("/camera");
    let schema = camera.schema.as_ref().expect("a schema");

    assert_eq!(
        (
            camera.message_encoding.as_str(),
            schema.name.as_str(),
            schema.encoding.as_str(),
            &schema.data[..],
            channel("/log").schema.is_none()
        ),
        (
            "protobuf",
            "foxglove.CompressedImage",
            "protobuf",
            &[0x0a, 0x1b, 0x00, 0xff, 0x10][..],
            true
        )
    );
}

#[test]
fn channels_with_the_same_schema_should_share_it() {
    let file = robot_file();
    let recording = open(&file);
    let first = recording
        .messages(&Topics::only(["/imu"]), ..)
        .next()
        .expect("one")
        .expect("reads");
    let again = recording
        .latest(&Topics::only(["/imu"]), u64::MAX)
        .expect("reads");

    assert!(Arc::ptr_eq(&first.channel, &again[0].channel));
}

#[test]
fn a_range_should_hold_only_the_messages_logged_within_it() {
    let file = robot_file();
    let (from, to) = (T0 + 1_234 * MS, T0 + 2_500 * MS);

    assert_eq!(
        seen(open(&file).messages(&Topics::All, from..to)),
        expected(&file.logged, |l| (from..to).contains(&l.log_time))
    );
}

#[test]
fn a_topic_should_be_read_on_its_own() {
    let file = robot_file();

    assert_eq!(
        seen(open(&file).messages(&Topics::only(["/camera", "/log"]), ..)),
        expected(&file.logged, |l| l.topic == "/camera" || l.topic == "/log")
    );
}

#[test]
fn a_topic_not_in_the_file_should_read_nothing() {
    let file = robot_file();

    assert_eq!(
        seen(open(&file).messages(&Topics::only(["/nowhere"]), ..)),
        Vec::new()
    );
}

#[test]
fn no_topics_should_read_nothing() {
    let file = robot_file();

    assert_eq!(
        seen(open(&file).messages(&Topics::only(Vec::<String>::new()), ..)),
        Vec::new()
    );
}

#[test]
fn opening_should_read_only_the_summary() {
    let file = robot_file();
    damage_chunks(&file.path, |_, _, _| true);

    let recording = open(&file);

    assert_eq!(
        (
            recording.summary().topics().len(),
            recording.summary().read_through.len(),
            is_damage(recording.messages(&Topics::All, ..).collect())
        ),
        (4, 0, true)
    );
}

#[test]
fn a_range_should_read_only_the_chunks_it_needs() {
    let file = robot_file();
    let (from, to) = (T0 + 2_000 * MS, T0 + 2_100 * MS);
    let damaged = damage_chunks(&file.path, |_, start, end| end < from || start > to);

    let recording = open(&file);

    assert!(damaged > 5, "only {damaged} chunks damaged");
    assert_eq!(
        seen(recording.messages(&Topics::All, from..=to)),
        expected(&file.logged, |l| (from..=to).contains(&l.log_time))
    );
}

#[test]
fn a_topic_should_read_only_the_chunks_that_hold_it() {
    let file = robot_file();
    // Lines are logged at 0.5 s, 1.5 s and so on; the chunks between hold none.
    let lines: Vec<u64> = (0..5).map(|i| T0 + (500 + i * 1_000) * MS).collect();
    let damaged = damage_chunks(&file.path, |_, start, end| {
        !lines.iter().any(|t| (start..=end).contains(t))
    });

    let recording = open(&file);

    assert!(damaged > 5, "only {damaged} chunks damaged");
    assert_eq!(
        seen(recording.messages(&Topics::only(["/log"]), ..)),
        expected(&file.logged, |l| l.topic == "/log")
    );
}

#[test]
fn a_damaged_chunk_should_end_the_messages_with_where_it_is() {
    let file = robot_file();
    damage_chunks(&file.path, |i, _, _| i == 1);

    let results: Vec<_> = open(&file).messages(&Topics::All, ..).collect();

    let errors: Vec<&FileError> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(
        matches!(errors[..], [FileError::Damaged { path, .. }] if *path == file.path)
            && results.last().is_some_and(Result::is_err),
        "{errors:?}"
    );
}

#[test]
fn a_damaged_chunk_read_ahead_should_fail_only_in_its_place() {
    let file = robot_file();
    let start = chunks(&file.path)[10].2;
    damage_chunks(&file.path, |i, _, _| i == 10);

    let results: Vec<_> = open(&file).messages(&Topics::All, ..).collect();

    let (read, failed) = results.split_at(results.len() - 1);
    assert_eq!(
        (
            read.iter()
                .map(|r| Seen::from(r.as_ref().expect("read before the damage")))
                .collect::<Vec<_>>(),
            matches!(failed, [Err(FileError::Damaged { .. })])
        ),
        (expected(&file.logged, |l| l.log_time < start), true)
    );
}

#[test]
fn reading_one_block_at_a_time_should_give_the_same_messages() {
    let mut logged = robot();
    for (i, message) in logged.iter_mut().enumerate() {
        if message.topic == "/camera" {
            message.log_time -= 300 * MS + (i as u64 % 7);
        }
    }
    let file = written(Some(McapCompression::Zstd), logged);

    assert_eq!(
        seen(open(&file).messages(&Topics::All, ..).read_ahead(0)),
        expected(&file.logged, |_| true)
    );
}

#[test]
fn messages_should_outlive_their_recording() {
    let file = robot_file();
    let messages = open(&file).messages(&Topics::only(["/log"]), ..);

    assert_eq!(
        seen(messages),
        expected(&file.logged, |l| l.topic == "/log")
    );
}

#[test]
fn the_latest_should_be_the_last_message_on_each_topic_by_then() {
    let file = robot_file();
    let at = T0 + 2_222 * MS;
    let last = |topic: &str| {
        expected(&file.logged, |l| l.topic == topic && l.log_time <= at)
            .pop()
            .expect("one by then")
    };

    let latest: Vec<Seen> = open(&file)
        .latest(&Topics::All, at)
        .expect("reads")
        .iter()
        .map(Seen::from)
        .collect();

    assert_eq!(
        latest,
        ["/camera", "/imu", "/log", "/map"].map(last).to_vec()
    );
}

#[test]
fn the_latest_should_leave_out_a_topic_with_nothing_by_then() {
    let file = robot_file();

    let latest = open(&file)
        .latest(&Topics::only(["/log", "/imu"]), T0 + 10 * MS)
        .expect("reads");

    assert_eq!(
        latest
            .iter()
            .map(|m| m.channel.topic.as_str())
            .collect::<Vec<_>>(),
        ["/imu"]
    );
}

#[test]
fn the_latest_before_anything_was_logged_should_be_nothing() {
    let file = robot_file();

    assert!(
        open(&file)
            .latest(&Topics::All, T0 - 1)
            .expect("reads")
            .is_empty()
    );
}

#[test]
fn a_latched_message_should_be_found_long_after_reading_only_its_chunk() {
    let file = robot_file();
    // The map is in the first chunk; everything after it is damaged.
    damage_chunks(&file.path, |i, _, _| i > 0);

    let latest = open(&file)
        .latest(&Topics::only(["/map"]), T0 + 4_000 * MS)
        .expect("reads only the first chunk");

    assert_eq!(
        latest.iter().map(Seen::from).collect::<Vec<_>>(),
        expected(&file.logged, |l| l.topic == "/map")
    );
}

#[test]
fn the_latest_should_read_back_only_as_far_as_it_needs() {
    let file = robot_file();
    let at = T0 + 3_000 * MS;
    // The IMU's latest is in the chunk that holds `at`; every other chunk is damaged.
    damage_chunks(&file.path, |_, start, end| !(start..=end).contains(&at));

    let latest = open(&file)
        .latest(&Topics::only(["/imu"]), at)
        .expect("reads one chunk");

    assert_eq!(
        latest.iter().map(Seen::from).collect::<Vec<_>>(),
        expected(&file.logged, |l| l.topic == "/imu" && l.log_time == at)
    );
}

#[test]
fn the_latest_of_messages_logged_at_once_should_be_the_last_written() {
    let logged: Vec<Logged> = (0..3)
        .map(|i| Logged {
            topic: "/imu",
            log_time: T0,
            data: vec![i],
        })
        .collect();
    let file = written(Some(McapCompression::Zstd), logged);

    let latest = open(&file).latest(&Topics::All, T0).expect("reads");

    assert_eq!(latest[0].data.as_ref(), [2]);
}
