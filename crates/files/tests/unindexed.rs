//! MCAP files whose index cannot be used, or that differ from what the Foxglove SDK
//! writes: written with the `mcap` crate's own writer in each of its variants, cut off at
//! several places, patched, or written record by record by hand.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use disrupt_files::{FileError, Recording, Topics, Unindexed};
use mcap::records::{MessageHeader, Metadata};
use mcap::{WriteOptions, Writer};
use support::records::{self, chunk, cut_off, message, record};
use support::{Seen, seen};

const T0: u64 = 1_700_000_000_000_000_000;
const MS: u64 = 1_000_000;

/// A message: on `/a` (with a schema) when `on_a`, else on `/b` (with none).
#[derive(Debug, Clone)]
struct Sent {
    on_a: bool,
    log_time: u64,
    publish_time: u64,
    data: Vec<u8>,
}

/// Three hundred messages a millisecond apart, alternating between two topics, each
/// published 7 ns before it was logged.
fn sent(count: u64, len: usize) -> Vec<Sent> {
    (0..count)
        .map(|i| Sent {
            on_a: i % 2 == 0,
            log_time: T0 + i * MS,
            publish_time: T0 + i * MS - 7,
            data: (0..len + (i as usize % 50))
                .map(|j| (i as usize * 31 + j) as u8)
                .collect(),
        })
        .collect()
}

fn expected(sent: &[Sent]) -> Vec<Seen> {
    sent.iter()
        .map(|s| Seen {
            topic: if s.on_a { "/a" } else { "/b" }.to_owned(),
            log_time: s.log_time,
            publish_time: s.publish_time,
            data: s.data.clone(),
        })
        .collect()
}

/// Something to write between two messages, and after which message.
type Between<'a> = Option<(usize, &'a dyn Fn(&mut Writer<BufWriter<File>>))>;

struct Written {
    _folder: tempfile::TempDir,
    path: PathBuf,
    sent: Vec<Sent>,
}

/// Writes `sent` with the `mcap` crate, in chunks of 8 KiB unless `options` says
/// otherwise, calling `between` after the message numbered `between.0`.
fn written_with(options: WriteOptions, sent: Vec<Sent>, between: Between<'_>) -> Written {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("written.mcap");
    let file = BufWriter::new(File::create(&path).expect("created"));
    let mut writer = Writer::with_options(file, options).expect("writer");
    let schema = writer
        .add_schema("A", "jsonschema", br#"{"type":"object"}"#)
        .expect("schema");
    let a = writer
        .add_channel(schema, "/a", "json", &BTreeMap::new())
        .expect("channel");
    let b = writer
        .add_channel(0, "/b", "json", &BTreeMap::new())
        .expect("channel");
    for (i, s) in sent.iter().enumerate() {
        writer
            .write_to_known_channel(
                &MessageHeader {
                    channel_id: if s.on_a { a } else { b },
                    sequence: 0,
                    log_time: s.log_time,
                    publish_time: s.publish_time,
                },
                &s.data,
            )
            .expect("written");
        if let Some((after, call)) = &between
            && i == *after
        {
            call(&mut writer);
        }
    }
    writer.finish().expect("finished");
    drop(writer);
    Written {
        _folder: folder,
        path,
        sent,
    }
}

fn chunked() -> WriteOptions {
    WriteOptions::new().chunk_size(Some(8 * 1024))
}

fn written(options: WriteOptions) -> Written {
    written_with(options, sent(300, 100), None)
}

fn open(path: &Path) -> Recording {
    Recording::open(path).expect("opens")
}

fn why(recording: &Recording) -> Vec<Unindexed> {
    recording
        .summary()
        .read_through
        .iter()
        .map(|r| r.why.clone())
        .collect()
}

fn truncate(path: &Path, len: usize) {
    let bytes = std::fs::read(path).expect("read");
    std::fs::write(path, &bytes[..len]).expect("written");
}

fn patch(path: &Path, at: usize, with: &[u8]) {
    let mut bytes = std::fs::read(path).expect("read");
    bytes[at..at + with.len()].copy_from_slice(with);
    std::fs::write(path, bytes).expect("written");
}

/// Where the footer starts.
fn footer(path: &Path) -> usize {
    std::fs::metadata(path).expect("there").len() as usize - 37
}

/// Where the summary starts, as the footer says.
fn summary_start(path: &Path) -> usize {
    let bytes = std::fs::read(path).expect("read");
    let at = footer(path) + 9;
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes")) as usize
}

/// Where the body of the first summary record of kind `opcode` starts.
fn summary_record(path: &Path, opcode: u8) -> usize {
    let bytes = std::fs::read(path).expect("read");
    let mut at = summary_start(path);
    loop {
        let len = u64::from_le_bytes(bytes[at + 1..at + 9].try_into().expect("8 bytes")) as usize;
        if bytes[at] == opcode {
            return at + 9;
        }
        at += 9 + len;
    }
}

/// Where each chunk record starts, and the log time of its first message.
fn chunk_starts(path: &Path) -> Vec<(usize, u64)> {
    let bytes = std::fs::read(path).expect("read");
    mcap::Summary::read(&bytes)
        .expect("a summary")
        .expect("one is there")
        .chunk_indexes
        .iter()
        .map(|c| (c.chunk_start_offset as usize, c.message_start_time))
        .collect()
}

fn hand_written(records: &[Vec<u8>]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("hand.mcap");
    std::fs::write(&path, cut_off(records)).expect("written");
    (folder, path)
}

fn open_error(path: &Path) -> FileError {
    Recording::open(path).expect_err("does not open")
}

#[test]
fn publish_times_should_come_back_as_written() {
    let file = written(chunked());

    assert_eq!(
        seen(open(&file.path).messages(&Topics::All, ..)),
        expected(&file.sent)
    );
}

#[test]
fn a_file_without_a_summary_should_be_read_through_and_say_why() {
    let file = written(
        chunked()
            .emit_summary_records(false)
            .emit_summary_offsets(false)
            .emit_statistics(false)
            .emit_chunk_indexes(false)
            .emit_attachment_indexes(false)
            .emit_metadata_indexes(false),
    );

    let recording = open(&file.path);

    assert_eq!(
        (
            why(&recording),
            seen(recording.messages(&Topics::All, ..)) == expected(&file.sent)
        ),
        (vec![Unindexed::NoIndex], true)
    );
}

#[test]
fn a_file_read_through_should_count_exactly() {
    let file = written(chunked().emit_chunk_indexes(false));

    let summary = open(&file.path).summary().clone();

    assert_eq!(
        (
            summary
                .channels
                .iter()
                .map(|c| (c.channel.topic.clone(), c.message_count))
                .collect::<Vec<_>>(),
            summary.message_count,
            summary.time,
            summary.read_through[0].unread,
        ),
        (
            vec![("/a".to_owned(), Some(150)), ("/b".to_owned(), Some(150))],
            Some(300),
            Some(T0..=T0 + 299 * MS),
            0
        )
    );
}

#[test]
fn a_file_without_chunk_indexes_should_be_read_through() {
    let file = written(chunked().emit_chunk_indexes(false));

    assert_eq!(why(&open(&file.path)), [Unindexed::NoIndex]);
}

#[test]
fn a_file_without_message_indexes_should_still_read_one_topic() {
    let file = written(chunked().emit_message_indexes(false));
    let recording = open(&file.path);
    let on_b: Vec<Sent> = file.sent.iter().filter(|s| !s.on_a).cloned().collect();

    assert_eq!(
        (
            why(&recording),
            seen(recording.messages(&Topics::only(["/b"]), ..))
        ),
        (Vec::new(), expected(&on_b))
    );
}

#[test]
fn the_latest_should_be_found_without_message_indexes() {
    let file = written(chunked().emit_message_indexes(false));
    let at = T0 + 150 * MS;

    let latest: Vec<Seen> = open(&file.path)
        .latest(&Topics::All, at)
        .expect("reads")
        .iter()
        .map(Seen::from)
        .collect();

    // By topic: `/a`'s latest was logged at `at`, `/b`'s a millisecond before.
    assert_eq!(
        latest,
        expected(&[file.sent[150].clone(), file.sent[149].clone()])
    );
}

#[test]
fn a_summary_without_statistics_should_span_its_chunks_but_count_nothing() {
    let file = written(chunked().emit_statistics(false));

    let summary = open(&file.path).summary().clone();

    assert_eq!(
        (
            summary
                .channels
                .iter()
                .map(|c| c.message_count)
                .collect::<Vec<_>>(),
            summary.message_count,
            summary.time,
            summary.read_through.len()
        ),
        (vec![None, None], None, Some(T0..=T0 + 299 * MS), 0)
    );
}

#[test]
fn an_empty_file_should_be_opened_by_its_summary() {
    let file = written_with(chunked(), Vec::new(), None);

    let summary = open(&file.path).summary().clone();

    assert_eq!(
        (
            summary.topics().len(),
            summary.message_count,
            summary.time,
            summary.read_through.len()
        ),
        (2, Some(0), None, 0)
    );
}

#[test]
fn an_unchunked_file_should_be_read_through() {
    let file = written(WriteOptions::new().use_chunks(false));
    let recording = open(&file.path);

    assert_eq!(
        (
            why(&recording),
            seen(recording.messages(&Topics::All, ..)) == expected(&file.sent)
        ),
        (vec![Unindexed::NoIndex], true)
    );
}

#[test]
fn an_unchunked_file_should_read_one_topic_over_a_range() {
    let file = written(WriteOptions::new().use_chunks(false));
    let wanted: Vec<Sent> = file.sent[100..200]
        .iter()
        .filter(|s| s.on_a)
        .cloned()
        .collect();

    assert_eq!(
        seen(open(&file.path).messages(&Topics::only(["/a"]), T0 + 100 * MS..T0 + 200 * MS)),
        expected(&wanted)
    );
}

#[test]
fn an_unchunked_file_should_be_read_in_runs_not_all_at_once() {
    // Six megabytes of messages outside chunks, so more than one run.
    let file = written_with(
        WriteOptions::new().use_chunks(false),
        sent(60, 100_000),
        None,
    );
    let recording = open(&file.path);
    // Break the records near the end, after opening: only reads of that run can fail.
    let len = std::fs::metadata(&file.path).expect("there").len() as usize;
    patch(&file.path, len * 4 / 5, &[0xff; 250_000]);

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..T0 + 10 * MS)),
            recording
                .messages(&Topics::All, ..)
                .any(|r| matches!(r, Err(FileError::Damaged { .. })))
        ),
        (expected(&file.sent[..10]), true)
    );
}

#[test]
fn records_between_messages_outside_chunks_should_be_passed_over() {
    let write_metadata = |writer: &mut Writer<BufWriter<File>>| {
        writer
            .write_metadata(&Metadata {
                name: "between".to_owned(),
                metadata: BTreeMap::from([("k".to_owned(), "v".to_owned())]),
            })
            .expect("metadata");
    };
    let file = written_with(
        WriteOptions::new().use_chunks(false),
        sent(300, 100),
        Some((120, &write_metadata)),
    );

    assert_eq!(
        seen(open(&file.path).messages(&Topics::All, ..)),
        expected(&file.sent)
    );
}

#[test]
fn a_file_cut_off_in_its_summary_should_read_every_message() {
    let file = written(chunked());
    truncate(&file.path, summary_start(&file.path) + 10);
    let recording = open(&file.path);

    assert_eq!(
        (
            why(&recording),
            seen(recording.messages(&Topics::All, ..)) == expected(&file.sent)
        ),
        (vec![Unindexed::CutOff], true)
    );
}

#[test]
fn a_file_cut_off_inside_a_chunk_should_read_the_chunks_before_it() {
    let file = written(chunked());
    let (last, first_in_it) = *chunk_starts(&file.path).last().expect("chunks");
    truncate(&file.path, last + 20);
    let recording = open(&file.path);
    let before: Vec<Sent> = file
        .sent
        .iter()
        .filter(|s| s.log_time < first_in_it)
        .cloned()
        .collect();

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..)),
            recording.summary().read_through[0].unread
        ),
        (expected(&before), 20)
    );
}

#[test]
fn a_file_cut_off_inside_a_record_head_should_say_what_was_left() {
    let file = written(chunked());
    truncate(&file.path, 8 + 5);

    let recording = open(&file.path);

    assert_eq!(
        (
            recording.summary().message_count,
            recording.summary().read_through[0].unread
        ),
        (Some(0), 5)
    );
}

#[test]
fn a_file_of_only_its_magic_should_be_cut_off_and_empty() {
    let (_folder, path) = hand_written(&[]);
    truncate(&path, 8);

    let recording = open(&path);

    assert_eq!(
        (why(&recording), recording.summary().channels.len()),
        (vec![Unindexed::CutOff], 0)
    );
}

#[test]
fn a_file_that_does_not_end_in_a_footer_should_be_read_through() {
    let file = written(chunked());
    patch(&file.path, footer(&file.path), &[0x0f]);

    assert_eq!(
        why(&open(&file.path)),
        [Unindexed::BadIndex(
            "the file does not end with a footer".into()
        )]
    );
}

#[test]
fn a_footer_that_points_outside_the_file_should_be_read_through() {
    let file = written(chunked());
    patch(&file.path, footer(&file.path) + 9, &u64::MAX.to_le_bytes());

    let recording = open(&file.path);

    assert!(
        matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("outside the file")),
        "{:?}",
        why(&recording)
    );
}

#[test]
fn a_summary_that_cannot_be_read_should_be_read_through() {
    let file = written(chunked());
    patch(
        &file.path,
        summary_start(&file.path) + 1,
        &(u64::MAX / 2).to_le_bytes(),
    );
    let recording = open(&file.path);

    assert_eq!(
        (
            matches!(&why(&recording)[..], [Unindexed::BadIndex(_)]),
            seen(recording.messages(&Topics::All, ..)) == expected(&file.sent)
        ),
        (true, true)
    );
}

#[test]
fn a_summary_that_indexes_too_few_chunks_should_be_read_through() {
    let file = written(chunked().calculate_summary_section_crc(false));
    // Statistics: message, schema, channel, attachment and metadata counts, then chunks.
    let chunk_count = summary_record(&file.path, 0x0b) + 8 + 2 + 4 + 4 + 4;
    patch(&file.path, chunk_count, &1_000u32.to_le_bytes());

    let recording = open(&file.path);

    assert!(
        matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("of the 1000 chunks")),
        "{:?}",
        why(&recording)
    );
}

#[test]
fn a_chunk_index_outside_the_file_should_be_read_through() {
    let file = written(chunked().calculate_summary_section_crc(false));
    // A chunk index: its first and last message times, then where its chunk starts.
    let chunk_start = summary_record(&file.path, 0x08) + 16;
    patch(&file.path, chunk_start, &(u64::MAX - 100).to_le_bytes());

    let recording = open(&file.path);

    assert_eq!(
        (
            matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("does not fit")),
            recording.summary().message_count
        ),
        (true, Some(300))
    );
}

#[test]
fn a_file_neither_mcap_nor_bag_should_be_refused() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("notes.txt");
    std::fs::write(&path, "not a recording").expect("written");

    assert!(matches!(open_error(&path), FileError::Unrecognised { .. }));
}

#[test]
fn an_empty_file_should_be_refused() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("empty.mcap");
    std::fs::write(&path, "").expect("written");

    assert!(matches!(open_error(&path), FileError::Unrecognised { .. }));
}

#[test]
fn a_hand_written_zstd_chunk_should_read_back() {
    let (_folder, path) = hand_written(&[chunk(
        "zstd",
        &[
            records::schema(1, "S", "jsonschema", b"{}"),
            records::channel(1, 1, "/x", "json"),
            message(1, 5, 4, b"first"),
            message(1, 6, 6, b"second"),
        ]
        .concat(),
    )]);

    assert_eq!(
        seen(open(&path).messages(&Topics::All, ..))
            .iter()
            .map(|s| (s.log_time, s.publish_time, s.data.clone()))
            .collect::<Vec<_>>(),
        [(5, 4, b"first".to_vec()), (6, 6, b"second".to_vec())]
    );
}

#[test]
fn a_channel_described_twice_should_keep_its_first_description() {
    let (_folder, path) = hand_written(&[
        records::schema(1, "First", "jsonschema", b"{}"),
        records::schema(1, "Second", "jsonschema", b"{}"),
        records::channel(1, 1, "/first", "json"),
        records::channel(1, 0, "/second", "json"),
        message(1, 5, 5, b"x"),
    ]);

    let channel = open(&path).summary().channels[0].channel.clone();

    assert_eq!(
        (
            channel.topic.as_str(),
            channel.schema.as_ref().map(|s| s.name.as_str())
        ),
        ("/first", Some("First"))
    );
}

#[test]
fn a_channel_before_its_schema_should_be_damage() {
    let (_folder, path) = hand_written(&[
        records::channel(1, 5, "/x", "json"),
        records::schema(5, "S", "jsonschema", b"{}"),
    ]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_channel_in_a_chunk_before_its_schema_should_be_damage() {
    let (_folder, path) = hand_written(&[chunk("", &records::channel(1, 5, "/x", "json"))]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_schema_record_that_cannot_be_read_should_be_damage() {
    let (_folder, path) = hand_written(&[record(0x03, &[1])]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_message_on_a_channel_never_described_should_be_damage_when_read() {
    let (_folder, path) = hand_written(&[message(9, 5, 5, b"x")]);
    let recording = open(&path);

    let read: Result<Vec<_>, _> = recording.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&read, Err(FileError::Damaged { what, .. }) if what.contains("channel 9")),
        "{read:?}"
    );
}

#[test]
fn a_message_too_short_for_its_header_should_be_damage() {
    let (_folder, path) = hand_written(&[record(0x05, &[0; 5])]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_chunk_holding_a_message_too_short_for_its_header_should_be_damage() {
    let (_folder, path) = hand_written(&[chunk("", &record(0x05, &[0; 5]))]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_chunk_whose_records_run_past_it_should_be_damage() {
    let mut records = message(1, 5, 5, b"abc");
    records.pop();
    let (_folder, path) = hand_written(&[chunk("", &records)]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_chunk_whose_header_cannot_be_read_should_be_damage() {
    let (_folder, path) = hand_written(&[record(0x06, &[0; 10])]);

    assert!(matches!(open_error(&path), FileError::Damaged { .. }));
}

#[test]
fn a_chunk_compressed_another_way_should_be_named() {
    let (_folder, path) = hand_written(&[chunk("xz", &message(1, 5, 5, b"x"))]);

    assert!(
        matches!(open_error(&path), FileError::Compression { compression, .. } if compression == "xz")
    );
}

#[test]
fn a_chunk_with_no_messages_should_hold_no_time() {
    let (_folder, path) = hand_written(&[chunk("", &records::schema(1, "S", "jsonschema", b"{}"))]);

    let summary = open(&path).summary().clone();

    assert_eq!((summary.time, summary.message_count), (None, Some(0)));
}

#[test]
fn a_schema_and_channel_between_messages_outside_chunks_should_be_passed_over() {
    let (_folder, path) = hand_written(&[
        records::channel(1, 0, "/x", "json"),
        message(1, 5, 5, b"first"),
        records::schema(2, "S", "jsonschema", b"{}"),
        records::channel(2, 2, "/y", "json"),
        message(2, 6, 6, b"second"),
    ]);

    assert_eq!(
        seen(open(&path).messages(&Topics::All, ..))
            .iter()
            .map(|s| (s.topic.clone(), s.data.clone()))
            .collect::<Vec<_>>(),
        [
            ("/x".to_owned(), b"first".to_vec()),
            ("/y".to_owned(), b"second".to_vec())
        ]
    );
}

#[test]
fn records_of_other_kinds_in_a_chunk_should_be_passed_over() {
    let (_folder, path) = hand_written(&[chunk(
        "",
        &[
            records::channel(1, 0, "/x", "json"),
            record(0x80, b"private"),
            message(1, 5, 5, b"x"),
        ]
        .concat(),
    )]);

    assert_eq!(seen(open(&path).messages(&Topics::All, ..)).len(), 1);
}

#[test]
fn an_empty_range_should_read_nothing() {
    let file = written(chunked());

    assert_eq!(
        seen(open(&file.path).messages(&Topics::All, T0 + 5 * MS..T0 + 5 * MS)),
        Vec::new()
    );
}

#[test]
fn a_range_between_two_messages_should_read_nothing() {
    let file = written(chunked());

    assert_eq!(
        seen(open(&file.path).messages(&Topics::All, T0 + MS / 2..=T0 + MS * 3 / 4)),
        Vec::new()
    );
}

#[test]
fn the_latest_on_a_topic_not_in_the_file_should_be_nothing() {
    let file = written(chunked());

    assert!(
        open(&file.path)
            .latest(&Topics::only(["/nowhere"]), u64::MAX)
            .expect("reads")
            .is_empty()
    );
}

#[test]
fn a_recording_should_say_which_file_it_is() {
    let file = written(chunked());

    assert_eq!(open(&file.path).path(), file.path);
}

#[test]
fn opening_a_folder_should_say_it_could_not_be_read() {
    let folder = tempfile::tempdir().expect("folder");

    assert!(matches!(
        open_error(folder.path()),
        FileError::Io { path, .. } if path == folder.path()
    ));
}

#[test]
fn messages_logged_at_once_in_overlapping_chunks_should_keep_the_files_order() {
    // The first chunk starts later than the second, which holds a message from before
    // it and one logged at the same time as the first chunk's.
    let (_folder, path) = hand_written(&[
        records::channel(1, 0, "/x", "json"),
        chunk("", &message(1, 20, 20, b"first at 20")),
        chunk(
            "",
            &[
                message(1, 10, 10, b"at 10"),
                message(1, 20, 20, b"second at 20"),
            ]
            .concat(),
        ),
    ]);

    assert_eq!(
        seen(open(&path).messages(&Topics::All, ..))
            .into_iter()
            .map(|s| s.data)
            .collect::<Vec<_>>(),
        [
            b"at 10".to_vec(),
            b"first at 20".to_vec(),
            b"second at 20".to_vec()
        ]
    );
}

#[test]
fn a_chunk_index_just_past_the_end_of_the_file_should_be_read_through() {
    let file = written(chunked().calculate_summary_section_crc(false));
    let len = std::fs::metadata(&file.path).expect("there").len();
    let chunk_start = summary_record(&file.path, 0x08) + 16;
    patch(&file.path, chunk_start, &len.to_le_bytes());

    assert!(matches!(
        &why(&open(&file.path))[..],
        [Unindexed::BadIndex(what)] if what.contains("does not fit")
    ));
}

#[test]
fn a_channel_read_through_without_a_schema_should_have_none() {
    let (_folder, path) = hand_written(&[
        records::schema(1, "S", "jsonschema", b"{}"),
        records::channel(1, 0, "/x", "json"),
        message(1, 5, 5, b"x"),
    ]);

    assert_eq!(open(&path).summary().channels[0].channel.schema, None);
}
