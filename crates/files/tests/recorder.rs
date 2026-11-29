//! A recording made by this repository's own recorder (`crates/recorder`), read back and
//! compared message for message with what the `mcap` crate's linear reader finds in it
//! (`fixtures/mcap/README.md` says how it was made).

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use disrupt_files::{Recording, Topics};
use support::{Seen, fixture, seen};

const RECORDING: &str = "mcap/recorder.mcap";

/// A message as the `mcap` crate's linear reader finds it, with what its channel says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    seen: Seen,
    encoding: String,
    schema: Option<(String, String, Vec<u8>)>,
}

/// Every message in the file in the order written, as the `mcap` crate reads it.
fn read_in_order() -> Vec<Found> {
    let bytes = std::fs::read(fixture(RECORDING)).expect("read");
    mcap::MessageStream::new(&bytes)
        .expect("a stream")
        .map(|message| {
            let message = message.expect("reads");
            Found {
                seen: Seen {
                    topic: message.channel.topic.clone(),
                    log_time: message.log_time,
                    publish_time: message.publish_time,
                    data: message.data.to_vec(),
                },
                encoding: message.channel.message_encoding.clone(),
                schema: message
                    .channel
                    .schema
                    .as_ref()
                    .map(|s| (s.name.clone(), s.encoding.clone(), s.data.to_vec())),
            }
        })
        .collect()
}

/// The same, in log-time order: messages logged at once keep the order written.
fn in_log_time_order() -> Vec<Found> {
    let mut found = read_in_order();
    found.sort_by_key(|f| f.seen.log_time);
    found
}

fn open() -> Recording {
    Recording::open(fixture(RECORDING)).expect("opens")
}

#[test]
fn a_recording_should_read_back_as_the_mcap_crate_reads_it() {
    let expected: Vec<Seen> = in_log_time_order().into_iter().map(|f| f.seen).collect();

    assert_eq!(seen(open().messages(&Topics::All, ..)), expected);
}

#[test]
fn each_message_should_carry_the_encoding_and_schema_the_recorder_wrote() {
    let ours: Vec<Found> = open()
        .messages(&Topics::All, ..)
        .map(|message| {
            let message = message.expect("reads");
            Found {
                seen: Seen::from(&message),
                encoding: message.channel.message_encoding.clone(),
                schema: message
                    .channel
                    .schema
                    .as_ref()
                    .map(|s| (s.name.clone(), s.encoding.clone(), s.data.to_vec())),
            }
        })
        .collect();

    assert_eq!(ours, in_log_time_order());
}

#[test]
fn a_recording_should_be_opened_by_its_summary_with_every_message_counted() {
    let recording = open();
    let summary = recording.summary();

    assert_eq!(
        (
            summary.read_through.len(),
            summary.message_count,
            summary.time.clone()
        ),
        (
            0,
            Some(read_in_order().len() as u64),
            Some(
                in_log_time_order()[0].seen.log_time
                    ..=in_log_time_order().last().expect("messages").seen.log_time
            )
        )
    );
}

#[test]
fn a_recorded_sample_should_hold_the_value_written() {
    let first = open()
        .messages(&Topics::only(["/signals/motor1/position"]), ..)
        .take(2)
        .map(|m| String::from_utf8(m.expect("reads").data.to_vec()).expect("JSON text"))
        .collect::<Vec<_>>();

    assert_eq!(
        first,
        [
            r#"{"value":0.0}"#.to_owned(),
            format!(r#"{{"value":{}}}"#, 0.05f64.sin())
        ]
    );
}

#[test]
fn a_recorded_log_entry_should_be_found_as_the_latest_on_its_topic() {
    let recording = open();
    let end = *recording.summary().time.as_ref().expect("a time").end();

    let latest = recording
        .latest(&Topics::only(["/machine/log"]), end)
        .expect("reads");

    assert!(
        latest.len() == 1 && String::from_utf8_lossy(&latest[0].data).contains("motor1 is hot"),
        "{latest:?}"
    );
}
