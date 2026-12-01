//! Recordings compared: the second placed on the first's clock, its topics apart.

#![expect(clippy::expect_used, reason = "tests")]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use disrupt_files::{Placing, Recording, Source, Times, Topics};
use mcap::records::MessageHeader;
use mcap::{WriteOptions, Writer};

/// Writes an MCAP file of `(topic, log time)`, in small chunks.
fn mcap_file(path: &Path, messages: &[(&str, u64)]) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer =
        Writer::with_options(file, WriteOptions::new().chunk_size(Some(64))).expect("writer");
    let mut channels = BTreeMap::new();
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
                b"{}",
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}

/// A first run of `/a` at 10, 30 and 50, and a second of `/a` at 1000 and 1020 and `/b`
/// at 1010, placed so it starts with the first, behind `//B`.
fn compared() -> (tempfile::TempDir, Source) {
    let folder = tempfile::tempdir().expect("folder");
    let first = folder.path().join("first.mcap");
    let second = folder.path().join("second.mcap");
    mcap_file(&first, &[("/a", 10), ("/a", 30), ("/a", 50)]);
    mcap_file(&second, &[("/a", 1000), ("/b", 1010), ("/a", 1020)]);
    let source = Source::compared(vec![
        (
            vec![Recording::open(&first).expect("opens")],
            Placing::default(),
        ),
        (
            vec![Recording::open(&second).expect("opens")],
            Placing {
                prefix: "//B".into(),
                shift_ns: -990,
            },
        ),
    ]);
    (folder, source)
}

fn seen(source: &Source, topics: &Topics, range: std::ops::RangeInclusive<u64>) -> Vec<String> {
    source
        .messages(topics, range)
        .map(|m| {
            let m = m.expect("read");
            format!("{}@{}", m.channel.topic, m.log_time)
        })
        .collect()
}

fn times(pairs: &[(&str, &[u64])]) -> Times {
    pairs
        .iter()
        .map(|(topic, list)| ((*topic).to_owned(), list.to_vec()))
        .collect()
}

#[test]
fn a_compared_recording_should_be_listed_behind_its_prefix_over_the_first_ones_time() {
    let (_folder, source) = compared();

    let summary = source.summary();

    let topics: Vec<&str> = summary
        .channels
        .iter()
        .map(|c| c.channel.topic.as_str())
        .collect();
    assert_eq!(topics, ["/a", "//B/a", "//B/b"]);
    assert_eq!(summary.time, Some(10..=50));
    assert_eq!(
        source
            .placings()
            .map(|(_, placing)| placing.shift_ns)
            .collect::<Vec<_>>(),
        [0, -990]
    );
}

#[test]
fn messages_of_recordings_compared_should_merge_on_the_first_ones_clock() {
    let (_folder, source) = compared();

    assert_eq!(
        seen(&source, &Topics::All, 0..=u64::MAX),
        [
            "/a@10", "//B/a@10", "//B/b@20", "/a@30", "//B/a@30", "/a@50"
        ]
    );
    // A topic of the second, asked for by the name it has here, over a time of the first.
    assert_eq!(
        seen(&source, &Topics::only(["//B/a"]), 15..=40),
        ["//B/a@30"]
    );
}

#[test]
fn the_latest_of_recordings_compared_should_be_each_ones_own() {
    let (_folder, source) = compared();

    let latest: Vec<String> = source
        .latest(&Topics::only(["/a", "//B/a", "//B/b"]), 25)
        .expect("read")
        .iter()
        .map(|m| format!("{}@{}", m.channel.topic, m.log_time))
        .collect();

    assert_eq!(latest, ["//B/a@10", "//B/b@20", "/a@10"]);
}

#[test]
fn times_of_recordings_compared_should_be_placed_as_their_messages_are() {
    let (_folder, source) = compared();
    let all = times(&[
        ("/a", &[10, 30, 50]),
        ("//B/a", &[10, 30]),
        ("//B/b", &[20]),
    ]);

    assert_eq!(source.times().expect("read"), all);
    let mut in_order = Times::new();
    source
        .times_in_order(1, |part| {
            for (topic, list) in part {
                in_order.entry(topic).or_default().extend(list);
            }
            true
        })
        .expect("read");
    assert_eq!(in_order, all);
    assert_eq!(
        source
            .times_between(&Topics::only(["//B/a"]), 0..25)
            .expect("read"),
        times(&[("//B/a", &[10])])
    );
}
