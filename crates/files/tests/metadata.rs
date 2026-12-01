//! MCAP metadata records, read from files written by MCAP's own writer.

#![expect(clippy::expect_used, reason = "tests")]

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use disrupt_files::{Metadata, Recording, Source};
use mcap::records::MessageHeader;
use mcap::{WriteOptions, Writer};

fn record(name: &str, pairs: &[(&str, &str)]) -> Metadata {
    Metadata {
        name: name.to_owned(),
        metadata: pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

/// An MCAP file of three messages on `/a` with `records` written between them.
fn written(path: &Path, records: &[Metadata]) {
    let file = BufWriter::new(File::create(path).expect("created"));
    let mut writer =
        Writer::with_options(file, WriteOptions::new().chunk_size(Some(64))).expect("writer");
    let channel = writer
        .add_channel(0, "/a", "json", &BTreeMap::new())
        .expect("channel");
    for (i, time) in [10_u64, 20, 30].into_iter().enumerate() {
        writer
            .write_to_known_channel(
                &MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: time,
                    publish_time: time,
                },
                b"{}",
            )
            .expect("written");
        if let Some(each) = records.get(i) {
            writer
                .write_metadata(&mcap::records::Metadata {
                    name: each.name.clone(),
                    metadata: each.metadata.clone(),
                })
                .expect("metadata");
        }
    }
    writer.finish().expect("finished");
}

fn two_records() -> Vec<Metadata> {
    vec![
        record(
            "event",
            &[("name", "lift"), ("start_ns", "15"), ("end_ns", "25")],
        ),
        record("disrupt", &[("machine", "bench:8080")]),
    ]
}

#[test]
fn metadata_of_an_mcap_should_be_read_where_its_summary_says_in_order() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("run.mcap");
    written(&path, &two_records());

    let recording = Recording::open(&path).expect("opens");

    assert!(recording.summary().read_through.is_empty());
    assert_eq!(recording.metadata().expect("read"), two_records());
}

#[test]
fn metadata_of_an_mcap_read_through_should_be_the_records_found_on_the_way() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("cut.mcap");
    written(&path, &two_records());
    // Cut short, as a recording killed while writing is: no footer, so no summary.
    let bytes = std::fs::read(&path).expect("read");
    std::fs::write(&path, &bytes[..bytes.len() - 40]).expect("cut");

    let recording = Recording::open(&path).expect("opens");

    assert_eq!(recording.summary().read_through.len(), 1);
    assert_eq!(recording.metadata().expect("read"), two_records());
}

#[test]
fn metadata_of_several_recordings_should_come_in_the_order_they_were_given() {
    let folder = tempfile::tempdir().expect("folder");
    let first = folder.path().join("first.mcap");
    let second = folder.path().join("second.mcap");
    written(&first, &[record("one", &[])]);
    written(&second, &[record("two", &[("k", "v")])]);

    let source = Source::open([&second, &first]).expect("opens");

    assert_eq!(
        source.metadata().expect("read"),
        [record("two", &[("k", "v")]), record("one", &[])]
    );
}

#[test]
fn a_bag_should_hold_no_metadata() {
    let bag = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bags/plain.bag");

    let recording = Recording::open(&bag).expect("opens");

    assert_eq!(recording.metadata().expect("read"), []);
}
