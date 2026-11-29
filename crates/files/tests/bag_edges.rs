//! ROS 1 bags written by hand (`support::bag`) and then damaged, cut off or patched, to
//! try what rosbag itself never writes.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::path::PathBuf;

use disrupt_files::{FileError, Recording, Topics, Unindexed};
use support::bag::{Bag, Connection, Sent, record, two_chunks};
use support::{Seen, seen};

struct File {
    _folder: tempfile::TempDir,
    path: PathBuf,
}

fn file_of(bytes: &[u8]) -> File {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("hand.bag");
    std::fs::write(&path, bytes).expect("written");
    File {
        _folder: folder,
        path,
    }
}

/// Where `needle` first appears in `bytes` at or after `from`.
fn find(bytes: &[u8], needle: &[u8], from: usize) -> usize {
    from + bytes[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("found")
}

/// Overwrites the value of the first field `name=` at or after `from`.
fn set_field(bytes: &mut [u8], name: &str, from: usize, value: &[u8]) {
    let at = find(bytes, format!("{name}=").as_bytes(), from) + name.len() + 1;
    bytes[at..at + value.len()].copy_from_slice(value);
}

/// What a bag written by `two_chunks` holds, in order.
fn two_chunks_seen() -> Vec<Seen> {
    let topic = |conn| if conn == 0 { "/a" } else { "/b" };
    let mut sent: Vec<Sent> = two_chunks("none").chunks.concat();
    sent.sort_by_key(Sent::ns);
    sent.iter()
        .map(|s| Seen {
            topic: topic(s.conn).to_owned(),
            log_time: s.ns(),
            publish_time: s.ns(),
            data: s.data.clone(),
        })
        .collect()
}

/// A bag of two chunks stored plain, whose header says it has no index, as when its
/// recording was killed.
fn unindexed() -> Vec<u8> {
    let mut bytes = two_chunks("none").write().bytes;
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    bytes
}

fn open(file: &File) -> Recording {
    Recording::open(&file.path).expect("opens")
}

fn open_error(file: &File) -> FileError {
    Recording::open(&file.path).expect_err("does not open")
}

fn why(recording: &Recording) -> Vec<Unindexed> {
    recording
        .summary()
        .read_through
        .iter()
        .map(|r| r.why.clone())
        .collect()
}

fn read_error(recording: &Recording) -> FileError {
    recording
        .messages(&Topics::All, ..)
        .find_map(Result::err)
        .expect("an error")
}

#[test]
fn a_hand_written_bag_should_read_back_by_its_index() {
    let file = file_of(&two_chunks("bz2").write().bytes);
    let recording = open(&file);

    assert_eq!(
        (why(&recording), seen(recording.messages(&Topics::All, ..))),
        (Vec::new(), two_chunks_seen())
    );
}

#[test]
fn a_bag_without_an_index_should_be_read_through_message_for_message() {
    let file = file_of(&unindexed());
    let recording = open(&file);

    assert_eq!(
        (why(&recording), seen(recording.messages(&Topics::All, ..))),
        (vec![Unindexed::CutOff], two_chunks_seen())
    );
}

#[test]
fn a_bag_read_through_should_find_the_latest_on_each_topic() {
    let file = file_of(&unindexed());
    let expected = two_chunks_seen();

    let latest: Vec<Seen> = open(&file)
        .latest(&Topics::All, 2_500_000_000)
        .expect("reads")
        .iter()
        .map(Seen::from)
        .collect();

    // `/a` was last logged at 2 s, `/b` at 1.000000005 s.
    assert_eq!(latest, [expected[2].clone(), expected[1].clone()]);
}

#[test]
fn a_bag_whose_index_is_missing_should_be_read_through() {
    let written = two_chunks("none").write();
    let file = file_of(&written.bytes[..written.index_pos]);

    assert_eq!(why(&open(&file)), [Unindexed::CutOff]);
}

#[test]
fn a_bag_whose_index_is_cut_off_should_be_read_through() {
    let bytes = two_chunks("none").write().bytes;
    let file = file_of(&bytes[..bytes.len() - 3]);
    let recording = open(&file);

    assert_eq!(
        (why(&recording), seen(recording.messages(&Topics::All, ..))),
        (vec![Unindexed::CutOff], two_chunks_seen())
    );
}

#[test]
fn a_bag_whose_index_lists_too_few_chunks_should_be_read_through() {
    let mut bytes = two_chunks("none").write().bytes;
    set_field(&mut bytes, "chunk_count", 0, &5u32.to_le_bytes());

    let recording = open(&file_of(&bytes));

    assert!(
        matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("2 of 5 chunks")),
        "{:?}",
        why(&recording)
    );
}

#[test]
fn a_bag_whose_index_puts_a_chunk_past_its_end_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    set_field(
        &mut bytes,
        "chunk_pos",
        written.index_pos,
        &u64::MAX.to_le_bytes(),
    );

    let recording = open(&file_of(&bytes));

    assert!(
        matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("past the end")),
        "{:?}",
        why(&recording)
    );
}

#[test]
fn chunk_information_of_another_version_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    set_field(&mut bytes, "ver", written.index_pos, &2u32.to_le_bytes());

    assert!(matches!(
        &why(&open(&file_of(&bytes)))[..],
        [Unindexed::BadIndex(_)]
    ));
}

#[test]
fn chunk_information_counting_more_connections_than_it_holds_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    let count = find(&bytes, b"\x0a\x00\x00\x00count=", written.index_pos) + 10;
    bytes[count..count + 4].copy_from_slice(&9u32.to_le_bytes());

    assert!(matches!(
        &why(&open(&file_of(&bytes)))[..],
        [Unindexed::BadIndex(_)]
    ));
}

#[test]
fn a_connection_in_the_index_without_a_type_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    let at = find(&bytes, b"type=", written.index_pos);
    bytes[at..at + 5].copy_from_slice(b"typo=");
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            matches!(&why(&recording)[..], [Unindexed::BadIndex(what)] if what.contains("`type`")),
            seen(recording.messages(&Topics::All, ..))
        ),
        (true, two_chunks_seen())
    );
}

#[test]
fn a_record_in_the_index_that_cannot_be_read_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    // The first connection's header: its first field loses its `=`.
    let at = find(&bytes, b"op=", written.index_pos);
    bytes[at + 2] = b'_';

    assert!(matches!(
        &why(&open(&file_of(&bytes)))[..],
        [Unindexed::BadIndex(_)]
    ));
}

#[test]
fn records_of_other_kinds_in_the_index_should_be_passed_over() {
    let mut bytes = two_chunks("none").write().bytes;
    bytes.extend(record(&[("op", &[0x04])], b"index data"));

    assert_eq!(why(&open(&file_of(&bytes))), Vec::new());
}

#[test]
fn a_bag_header_that_is_not_one_should_be_read_through() {
    let mut bytes = two_chunks("none").write().bytes;
    set_field(&mut bytes, "op", 0, &[0x04]);

    assert_eq!(
        why(&open(&file_of(&bytes))),
        [Unindexed::BadIndex(
            "the bag does not start with its header".into()
        )]
    );
}

#[test]
fn a_bag_header_without_where_its_index_is_should_be_read_through() {
    let mut bytes = two_chunks("none").write().bytes;
    let at = find(&bytes, b"index_pos=", 0);
    bytes[at..at + 9].copy_from_slice(b"index_pas");

    assert!(matches!(
        &why(&open(&file_of(&bytes)))[..],
        [Unindexed::BadIndex(_)]
    ));
}

#[test]
fn a_bag_cut_off_in_its_header_should_be_empty_and_say_so() {
    let mut bytes = b"#ROSBAG V2.0\n".to_vec();
    bytes.extend(9_999u32.to_le_bytes());
    bytes.extend(b"op=");
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            why(&recording),
            recording.summary().message_count,
            recording.summary().read_through[0].unread
        ),
        (vec![Unindexed::CutOff], Some(0), 7)
    );
}

#[test]
fn a_bag_of_only_its_magic_should_be_empty_and_cut_off() {
    let recording = open(&file_of(b"#ROSBAG V2.0\n"));

    assert_eq!(
        (why(&recording), recording.summary().channels.len()),
        (vec![Unindexed::CutOff], 0)
    );
}

#[test]
fn a_chunk_compressed_another_way_should_be_named_when_read() {
    let recording = open(&file_of(&two_chunks("xz").write().bytes));

    assert!(matches!(
        read_error(&recording),
        FileError::Compression { compression, .. } if compression == "xz"
    ));
}

#[test]
fn a_chunk_whose_bytes_are_not_its_compression_should_be_damage_when_read() {
    let written = two_chunks("lz4").write();
    let file = file_of(&written.bytes);
    let recording = open(&file);
    // Garbles the first chunk's stored bytes, after the bag was opened by its index.
    let mut bytes = written.bytes;
    let data = find(&bytes, b"size=", written.chunk_positions[0]) + 5 + 4 + 4;
    bytes[data..data + 8].fill(0xff);
    std::fs::write(&file.path, bytes).expect("written");

    assert!(matches!(read_error(&recording), FileError::Damaged { .. }));
}

#[test]
fn an_index_that_points_at_another_kind_of_record_should_be_damage_when_read() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    // The bag header, at byte 13, is a record but not a chunk.
    set_field(
        &mut bytes,
        "chunk_pos",
        written.index_pos,
        &13u64.to_le_bytes(),
    );

    let recording = open(&file_of(&bytes));

    assert!(matches!(
        read_error(&recording),
        FileError::Damaged { what, offset: 13, .. } if what.contains("another kind of record")
    ));
}

#[test]
fn a_bag_cut_off_inside_a_chunk_should_read_the_chunks_before_it() {
    let written = two_chunks("bz2").write();
    let mut bytes = written.bytes[..written.chunk_positions[1] + 60].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..)),
            recording.summary().read_through[0].unread
        ),
        (two_chunks_seen()[..2].to_vec(), 60)
    );
}

#[test]
fn a_bag_cut_off_inside_a_record_header_should_say_what_was_left() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes[..written.chunk_positions[1] + 10].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());

    let recording = open(&file_of(&bytes));

    assert_eq!(recording.summary().read_through[0].unread, 10);
}

#[test]
fn a_bag_cut_off_between_a_header_and_its_data_length_should_say_what_was_left() {
    let written = two_chunks("none").write();
    let header_len = u32::from_le_bytes(
        written.bytes[written.chunk_positions[1]..written.chunk_positions[1] + 4]
            .try_into()
            .expect("4 bytes"),
    ) as usize;
    let mut bytes = written.bytes[..written.chunk_positions[1] + 4 + header_len + 2].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());

    let recording = open(&file_of(&bytes));

    assert_eq!(
        recording.summary().read_through[0].unread,
        4 + header_len as u64 + 2
    );
}

#[test]
fn a_bag_cut_off_in_a_record_outside_its_chunks_should_say_what_was_left() {
    // The index section's first connection, cut off: it is read through like the rest.
    let written = two_chunks("none").write();
    let mut bytes = written.bytes[..written.index_pos + 70].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..)),
            recording.summary().read_through[0].unread
        ),
        (two_chunks_seen(), 70)
    );
}

#[test]
fn a_bag_cut_off_in_a_record_it_passes_over_should_say_what_was_left() {
    let mut bytes = unindexed();
    let at = bytes.len();
    bytes.extend(record(&[("op", &[0x04])], &[0; 40]));
    bytes.truncate(at + 30);

    let recording = open(&file_of(&bytes));

    assert_eq!(recording.summary().read_through[0].unread, 30);
}

#[test]
fn a_connection_only_in_the_index_should_be_taken_from_it() {
    // A connection with no messages appears in no chunk, only in the index.
    let mut bag = two_chunks("none");
    bag.connections.push(Connection::new(7, "/quiet"));
    let mut bytes = bag.write().bytes;
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());

    let recording = open(&file_of(&bytes));

    assert_eq!(
        recording
            .summary()
            .channels
            .iter()
            .map(|c| (c.channel.topic.as_str(), c.message_count))
            .collect::<Vec<_>>(),
        [("/a", Some(2)), ("/b", Some(2)), ("/quiet", Some(0))]
    );
}

#[test]
fn a_connection_outside_chunks_without_a_type_should_be_damage() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes[..written.chunk_positions[0]].to_vec();
    bytes.extend(&written.bytes[written.index_pos..]);
    let at = find(&bytes, b"type=", written.chunk_positions[0]);
    bytes[at..at + 5].copy_from_slice(b"typo=");
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_connection_in_a_chunk_without_a_type_should_be_damage() {
    let mut bytes = unindexed();
    let at = find(&bytes, b"type=", 0);
    bytes[at..at + 5].copy_from_slice(b"typo=");

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_message_in_a_chunk_without_a_time_should_be_damage() {
    let mut bytes = unindexed();
    let at = find(&bytes, b"time=", 0);
    bytes[at..at + 5].copy_from_slice(b"tame=");

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_chunk_whose_records_run_past_it_should_be_damage() {
    let mut bytes = unindexed();
    // The first message's data length, made larger than its chunk.
    let at = find(&bytes, b"time=", 0) + 5 + 8;
    bytes[at..at + 4].copy_from_slice(&9_999u32.to_le_bytes());

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_record_whose_header_cannot_be_read_should_be_damage() {
    let mut bytes = unindexed();
    let at = find(&bytes, b"compression=", 0);
    bytes[at + 11] = b'_';

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_record_without_an_op_should_be_damage() {
    let mut bytes = unindexed();
    let at = find(&bytes, b"op=", 20);
    bytes[at..at + 3].copy_from_slice(b"oq=");

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_chunk_without_its_size_should_be_damage() {
    let mut bytes = unindexed();
    let at = find(&bytes, b"size=", 0);
    bytes[at..at + 5].copy_from_slice(b"sizz=");

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn a_compressed_chunk_that_cannot_be_decompressed_should_be_damage() {
    let written = two_chunks("bz2").write();
    let mut bytes = written.bytes;
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    let data = find(&bytes, b"size=", written.chunk_positions[0]) + 5 + 4 + 4;
    bytes[data..data + 8].fill(0xff);

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn an_open_chunk_stored_plain_should_be_read_up_to_where_it_stops() {
    let bag = Bag {
        compression: "none",
        connections: vec![Connection::new(0, "/a")],
        chunks: vec![vec![Sent::new(0, 1, 0, b"x")]],
    };
    let written = bag.write();
    let mut bytes = written.bytes[..written.index_pos].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    // The chunk, as rosbag leaves it while open: sizes of zero, its records after it.
    set_field(
        &mut bytes,
        "size",
        written.chunk_positions[0],
        &0u32.to_le_bytes(),
    );
    let data_len = find(&bytes, b"size=", written.chunk_positions[0]) + 5 + 4;
    bytes[data_len..data_len + 4].copy_from_slice(&0u32.to_le_bytes());
    bytes.extend(&Sent::new(0, 2, 0, b"y").record()[..10]);
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..))
                .iter()
                .map(|s| s.data.clone())
                .collect::<Vec<_>>(),
            recording.summary().read_through[0].unread
        ),
        (vec![b"x".to_vec()], 10)
    );
}

#[test]
fn an_open_chunk_holding_a_damaged_record_should_be_damage() {
    let bag = Bag {
        compression: "none",
        connections: vec![Connection::new(0, "/a")],
        chunks: vec![vec![Sent::new(0, 1, 0, b"x")]],
    };
    let written = bag.write();
    let mut bytes = written.bytes[..written.index_pos].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    set_field(
        &mut bytes,
        "size",
        written.chunk_positions[0],
        &0u32.to_le_bytes(),
    );
    let data_len = find(&bytes, b"size=", written.chunk_positions[0]) + 5 + 4;
    bytes[data_len..data_len + 4].copy_from_slice(&0u32.to_le_bytes());
    let at = find(&bytes, b"op=", data_len);
    bytes[at + 2] = b'_';

    assert!(matches!(
        open_error(&file_of(&bytes)),
        FileError::Damaged { .. }
    ));
}

#[test]
fn an_open_chunk_stored_compressed_should_count_what_follows_as_lost() {
    let written = two_chunks("lz4").write();
    let second = written.chunk_positions[1];
    let mut bytes = written.bytes[..second].to_vec();
    // The second chunk, as rosbag leaves a compressed one while open: its header only.
    bytes.extend(record(
        &[
            ("op", &[0x05]),
            ("compression", b"lz4"),
            ("size", &0u32.to_le_bytes()),
        ],
        b"",
    ));
    bytes.extend([1, 2, 3]);
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            seen(recording.messages(&Topics::All, ..)),
            recording.summary().read_through[0].unread
        ),
        (two_chunks_seen()[..2].to_vec(), 3)
    );
}

#[test]
fn an_index_position_inside_a_record_should_not_stop_reading_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    let inside = u64::try_from(written.chunk_positions[0] + 1).expect("fits");
    set_field(&mut bytes, "index_pos", 0, &inside.to_le_bytes());
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            recording.summary().read_through.len(),
            seen(recording.messages(&Topics::All, ..))
        ),
        (1, two_chunks_seen())
    );
}

/// A bag whose one chunk, of `records` after a connection to `/a`, is left open as
/// rosbag leaves a chunk stored plain: sizes of zero, its records after it.
fn left_open(records: &[u8]) -> Vec<u8> {
    let bag = Bag {
        compression: "none",
        connections: vec![Connection::new(0, "/a")],
        chunks: vec![vec![]],
    };
    let written = bag.write();
    let mut bytes = written.bytes[..written.index_pos].to_vec();
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    bytes.extend(Connection::new(0, "/a").record());
    bytes.extend(records);
    bytes
}

#[test]
fn an_open_chunk_holding_a_message_without_a_time_should_be_damage() {
    let mut message = Sent::new(0, 1, 0, b"x").record();
    let at = find(&message, b"time=", 0);
    message[at..at + 5].copy_from_slice(b"tame=");

    assert!(matches!(
        open_error(&file_of(&left_open(&message))),
        FileError::Damaged { .. }
    ));
}

#[test]
fn an_open_chunk_ending_inside_a_length_should_count_it_as_lost() {
    let mut records = Sent::new(0, 1, 0, b"x").record();
    records.extend([7, 0]);
    let recording = open(&file_of(&left_open(&records)));

    assert_eq!(
        (
            recording.summary().message_count,
            recording.summary().read_through[0].unread
        ),
        (Some(1), 2)
    );
}

#[test]
fn records_of_other_kinds_in_a_chunk_should_be_passed_over() {
    let mut records = record(&[("op", &[0x04])], b"index data");
    records.extend(Sent::new(0, 1, 0, b"x").record());
    let recording = open(&file_of(&left_open(&records)));

    assert_eq!(
        seen(recording.messages(&Topics::All, ..))
            .iter()
            .map(|s| s.data.clone())
            .collect::<Vec<_>>(),
        [b"x".to_vec()]
    );
}

#[test]
fn a_chunk_of_no_messages_should_add_its_connections_and_no_time() {
    let recording = open(&file_of(&left_open(&[])));

    assert_eq!(
        (
            recording
                .summary()
                .channels
                .iter()
                .map(|c| (c.channel.topic.as_str(), c.message_count))
                .collect::<Vec<_>>(),
            recording.summary().time.clone()
        ),
        (vec![("/a", Some(0))], None)
    );
}

#[test]
fn a_bag_whose_index_puts_a_chunk_at_its_very_end_should_be_read_through() {
    let written = two_chunks("none").write();
    let mut bytes = written.bytes;
    let len = u64::try_from(bytes.len()).expect("fits");
    set_field(
        &mut bytes,
        "chunk_pos",
        written.index_pos,
        &len.to_le_bytes(),
    );

    assert!(matches!(
        &why(&open(&file_of(&bytes)))[..],
        [Unindexed::BadIndex(what)] if what.contains("past the end")
    ));
}

#[test]
fn a_bag_read_through_should_read_a_range_that_starts_inside_a_chunk() {
    let file = file_of(&unindexed());

    // The second chunk holds `/a` at 2 s and `/b` at 3 s.
    assert_eq!(
        seen(open(&file).messages(&Topics::All, 2_500_000_000..)),
        two_chunks_seen()[3..]
    );
}

#[test]
fn records_after_a_compressed_chunk_left_open_should_count_as_lost() {
    let written = two_chunks("lz4").write();
    let mut bytes = written.bytes[..written.chunk_positions[1]].to_vec();
    bytes.extend(record(
        &[
            ("op", &[0x05]),
            ("compression", b"lz4"),
            ("size", &0u32.to_le_bytes()),
        ],
        b"",
    ));
    // A whole record after it, which a plain chunk would have held.
    let after = Sent::new(0, 9, 0, b"z").record();
    bytes.extend(&after);
    set_field(&mut bytes, "index_pos", 0, &0u64.to_le_bytes());
    let recording = open(&file_of(&bytes));

    assert_eq!(
        (
            recording.summary().message_count,
            recording.summary().read_through[0].unread
        ),
        (Some(2), after.len() as u64)
    );
}
