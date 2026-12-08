//! Recordings read over HTTP from a server started in each test on this computer's
//! loopback (`support/server.rs`), which honours `Range` and can be slow, ignore ranges
//! or fail, and says what it was asked for.

#![expect(clippy::expect_used, reason = "tests")]

mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use disrupt_files::{FileError, Http, Recording, Topics};
use support::server::{Behaviour, Server};
use support::{as_seen, fixture, rosbag_read, seen};

const T0: u64 = 1_700_000_000_000_000_000;
const MS: u64 = 1_000_000;

/// An MCAP file of `chunks` zstd chunks of about `chunk` bytes, two topics in each: an
/// IMU at 1 kHz and a log line every 10 ms, of bytes that do not compress.
fn mcap(chunks: usize, chunk: u64) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = mcap::Writer::with_options(
        &mut out,
        mcap::WriteOptions::new()
            .chunk_size(Some(chunk))
            .compression(Some(mcap::Compression::Zstd)),
    )
    .expect("writer");
    let schema = writer
        .add_schema("Blob", "jsonschema", b"{}")
        .expect("schema");
    let imu = writer
        .add_channel(schema, "/imu", "json", &BTreeMap::new())
        .expect("channel");
    let log = writer
        .add_channel(schema, "/log", "json", &BTreeMap::new())
        .expect("channel");
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut written = 0u64;
    let mut i = 0u64;
    while written < chunks as u64 * chunk {
        let data: Vec<u8> = (0..1_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                seed as u8
            })
            .collect();
        let channel = if i % 10 == 9 { log } else { imu };
        let header = mcap::records::MessageHeader {
            channel_id: channel,
            sequence: 0,
            log_time: T0 + i * MS,
            publish_time: T0 + i * MS,
        };
        writer
            .write_to_known_channel(&header, &data)
            .expect("written");
        written += data.len() as u64;
        i += 1;
    }
    writer.finish().expect("finished");
    drop(writer);
    out.into_inner()
}

/// The same bytes as a file on disk, to read them the usual way.
fn on_disk(bytes: &[u8]) -> (tempfile::TempDir, Recording) {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("local.mcap");
    std::fs::write(&path, bytes).expect("written");
    let recording = Recording::open(&path).expect("opens");
    (folder, recording)
}

fn options(page: u64) -> Http {
    Http {
        page,
        ..Http::default()
    }
}

/// The pages each request the server answered covered, in order.
fn pages(server: &Server, page: u64) -> Vec<Vec<u64>> {
    server
        .served()
        .iter()
        .filter_map(|served| served.range)
        .map(|(first, last)| (first / page..=last / page).collect())
        .collect()
}

#[test]
fn a_remote_mcap_should_read_back_as_the_same_file_on_disk() {
    let bytes = mcap(20, 64 << 10);
    let (_folder, local) = on_disk(&bytes);
    let server = Server::start(bytes, Behaviour::default());

    let remote = Recording::open_url(&server.url, &options(16 << 10)).expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        seen(local.messages(&Topics::All, ..))
    );
}

#[test]
fn a_remote_bag_should_read_back_as_rosbag_reads_it() {
    let bytes = std::fs::read(fixture("bags/lz4.bag")).expect("read");
    let server = Server::start(bytes, Behaviour::default());

    let remote = Recording::open_url(&server.url, &options(4 << 10)).expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        as_seen(&rosbag_read("lz4.bag"))
    );
}

#[test]
fn a_remote_ulog_should_read_back_as_the_same_file_on_disk() {
    let path = fixture("ulog/sample_log_small.ulg");
    let local = Recording::open(&path).expect("opens");
    let server = Server::start(std::fs::read(&path).expect("read"), Behaviour::default());

    let remote = Recording::open_url(&server.url, &Http::default()).expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        seen(local.messages(&Topics::All, ..))
    );
}

#[test]
fn a_remote_recording_should_say_where_it_was_read_from() {
    let server = Server::start(mcap(2, 64 << 10), Behaviour::default());

    let remote = Recording::open_url(&server.url, &Http::default()).expect("opens");

    assert_eq!(remote.path(), Path::new(&server.url));
}

#[test]
fn opening_a_remote_mcap_should_fetch_only_its_first_page_and_its_summary() {
    let bytes = mcap(40, 64 << 10);
    let len = bytes.len() as u64;
    let page = 4 << 10;
    let server = Server::start(bytes, Behaviour::default());

    let remote = Recording::open_url(&server.url, &options(page)).expect("opens");

    let fetched: u64 = server
        .served()
        .iter()
        .filter_map(|s| s.range)
        .map(|(first, last)| last.min(len - 1) - first + 1)
        .sum();
    assert!(
        remote.summary().topics().len() == 2 && fetched < len / 20,
        "fetched {fetched} of {len} bytes in {:?}",
        server.served()
    );
}

#[test]
fn opening_a_remote_mcap_should_fetch_its_first_bytes_footer_and_summary_exactly() {
    let bytes = mcap(40, 64 << 10);
    let len = bytes.len() as u64;
    // The footer, 37 bytes from the end, says where the summary starts.
    let at = bytes.len() - 37 + 9;
    let summary_start = u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
    let server = Server::start(bytes, Behaviour::default());

    Recording::open_url(&server.url, &Http::default()).expect("opens");

    assert_eq!(
        server
            .served()
            .iter()
            .map(|s| s.range.expect("one range"))
            .collect::<Vec<_>>(),
        [
            (0, (64 << 10) - 1),
            (len - 37, len - 1),
            (summary_start, len - 1)
        ]
    );
}

#[test]
fn a_remote_topic_should_fetch_only_the_pages_its_range_needs() {
    let bytes = mcap(40, 64 << 10);
    let len = bytes.len() as u64;
    let server = Server::start(bytes, Behaviour::default());
    let remote = Recording::open_url(&server.url, &options(4 << 10)).expect("opens");

    let read = seen(remote.messages(&Topics::only(["/imu"]), T0..T0 + 100 * MS));

    let fetched: u64 = server
        .served()
        .iter()
        .filter_map(|s| s.range)
        .map(|(first, last)| last.min(len - 1) - first + 1)
        .sum();
    assert!(
        read.len() == 90 && fetched < len / 5,
        "read {} messages, fetched {fetched} of {len} bytes",
        read.len()
    );
}

#[test]
fn pages_side_by_side_should_be_fetched_in_one_request() {
    let page = 4 << 10;
    let server = Server::start(mcap(10, 64 << 10), Behaviour::default());
    let remote = Recording::open_url(&server.url, &options(page)).expect("opens");
    let opened = server.served().len();

    seen(remote.messages(&Topics::All, ..).read_ahead(0));

    let reads = &pages(&server, page)[opened..];
    let fetched: usize = reads.iter().map(Vec::len).sum();
    assert!(
        reads.len() * 4 < fetched,
        "{} requests for {fetched} pages",
        reads.len()
    );
}

#[test]
fn topics_read_at_once_should_fetch_each_page_once() {
    let page = 4 << 10;
    let server = Server::start(mcap(20, 64 << 10), Behaviour::default());
    let remote = Arc::new(Recording::open_url(&server.url, &options(page)).expect("opens"));
    let opened = server.served().len();

    let readers: Vec<_> = ["/imu", "/log", "/imu", "/log"]
        .into_iter()
        .map(|topic| {
            let remote = remote.clone();
            std::thread::spawn(move || seen(remote.messages(&Topics::only([topic]), ..)).len())
        })
        .collect();
    let counts: Vec<usize> = readers
        .into_iter()
        .map(|reader| reader.join().expect("read"))
        .collect();

    let mut fetched: Vec<u64> = pages(&server, page)[opened..]
        .iter()
        .flatten()
        .copied()
        .collect();
    let all = fetched.len();
    fetched.sort_unstable();
    fetched.dedup();
    assert!(
        counts[0] == counts[2] && counts[1] == counts[3] && fetched.len() == all,
        "{counts:?}, {all} pages fetched, {} of them different",
        fetched.len()
    );
}

#[test]
fn a_slow_server_should_be_asked_for_several_parts_at_once() {
    let page = 64 << 10;
    let delay = Duration::from_millis(100);
    let server = Server::start(
        mcap(24, 128 << 10),
        Behaviour {
            delay,
            ..Behaviour::default()
        },
    );
    let remote = Recording::open_url(&server.url, &options(page)).expect("opens");
    let opened = server.served().len();

    let started = Instant::now();
    seen(remote.messages(&Topics::All, ..));
    let took = started.elapsed();

    let requests = server.served().len() - opened;
    assert!(
        requests >= 12 && took < delay * requests as u32 / 3,
        "{requests} requests of {delay:?} each in {took:?}"
    );
}

#[test]
fn reading_one_block_at_a_time_from_a_slow_server_should_wait_for_each_request() {
    let page = 64 << 10;
    let delay = Duration::from_millis(50);
    let server = Server::start(
        mcap(8, 128 << 10),
        Behaviour {
            delay,
            ..Behaviour::default()
        },
    );
    let remote = Recording::open_url(&server.url, &options(page)).expect("opens");
    let opened = server.served().len();

    let started = Instant::now();
    seen(remote.messages(&Topics::All, ..).read_ahead(0));
    let took = started.elapsed();

    let requests = server.served().len() - opened;
    assert!(
        requests >= 4 && took >= delay * requests as u32,
        "{requests} requests of {delay:?} each in {took:?}"
    );
}

#[test]
fn pages_used_longest_ago_should_be_dropped_beyond_the_cache() {
    let page = 4 << 10;
    let server = Server::start(mcap(10, 64 << 10), Behaviour::default());
    let remote = Recording::open_url(
        &server.url,
        &Http {
            page,
            cache: 8 * page,
            ..Http::default()
        },
    )
    .expect("opens");

    seen(remote.messages(&Topics::All, ..).read_ahead(0));
    seen(
        remote
            .messages(&Topics::All, T0..T0 + 10 * MS)
            .read_ahead(0),
    );

    let mut fetched: Vec<u64> = pages(&server, page).into_iter().flatten().collect();
    let all = fetched.len();
    fetched.sort_unstable();
    fetched.dedup();
    assert!(fetched.len() < all, "no page was fetched twice");
}

#[test]
fn a_read_should_keep_the_pages_it_needs_whatever_the_cache_holds() {
    let bytes = mcap(4, 256 << 10);
    let (_folder, local) = on_disk(&bytes);
    let server = Server::start(bytes, Behaviour::default());

    let remote = Recording::open_url(
        &server.url,
        &Http {
            page: 4 << 10,
            cache: 0,
            ..Http::default()
        },
    )
    .expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        seen(local.messages(&Topics::All, ..))
    );
}

#[test]
fn a_server_that_sends_whole_files_should_be_refused() {
    let server = Server::start(
        mcap(4, 64 << 10),
        Behaviour {
            whole: true,
            ..Behaviour::default()
        },
    );

    let error = Recording::open_url(&server.url, &options(4 << 10)).expect_err("refused");

    assert!(
        matches!(&error, FileError::Http { what, .. } if what.contains("whole files")),
        "{error:?}"
    );
}

#[test]
fn a_file_no_longer_than_a_page_may_come_whole() {
    let bytes = std::fs::read(fixture("bags/plain.bag")).expect("read");
    let server = Server::start(
        bytes,
        Behaviour {
            whole: true,
            ..Behaviour::default()
        },
    );

    let remote = Recording::open_url(&server.url, &options(1 << 20)).expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        as_seen(&rosbag_read("plain.bag"))
    );
}

#[test]
fn a_server_that_sends_less_than_was_asked_for_should_be_refused() {
    let server = Server::start(
        mcap(4, 64 << 10),
        Behaviour {
            most: Some(1_000),
            ..Behaviour::default()
        },
    );

    let error = Recording::open_url(&server.url, &options(4 << 10)).expect_err("refused");

    assert!(
        matches!(&error, FileError::Http { what, .. } if what.contains("asked for bytes 0 to 4095")),
        "{error:?}"
    );
}

#[test]
fn a_server_that_answers_not_found_should_say_so() {
    let server = Server::start(
        Vec::new(),
        Behaviour {
            status: Some(404),
            ..Behaviour::default()
        },
    );

    let error = Recording::open_url(&server.url, &Http::default()).expect_err("refused");

    assert!(
        matches!(&error, FileError::Http { url, what } if *url == server.url && what.contains("404")),
        "{error:?}"
    );
}

#[test]
fn an_empty_remote_file_should_not_be_a_recording() {
    let server = Server::start(Vec::new(), Behaviour::default());

    let error = Recording::open_url(&server.url, &Http::default()).expect_err("refused");

    assert!(matches!(error, FileError::Unrecognised { .. }), "{error:?}");
}

#[test]
fn a_server_that_cannot_be_reached_should_say_so() {
    let error = Recording::open_url("http://127.0.0.1:9/nothing.mcap", &Http::default())
        .expect_err("refused");

    assert!(matches!(error, FileError::Http { .. }), "{error:?}");
}

#[test]
fn a_remote_file_that_changes_while_it_is_read_should_be_refused() {
    let server = Server::start(mcap(10, 64 << 10), Behaviour::default());
    let remote = Recording::open_url(&server.url, &options(4 << 10)).expect("opens");
    server.replace(mcap(12, 64 << 10));

    let result: Result<Vec<_>, _> = remote.messages(&Topics::All, ..).collect();

    assert!(
        matches!(&result, Err(FileError::Http { what, .. }) if what.contains("changed")),
        "{:?}",
        result.as_ref().map(Vec::len)
    );
}

#[test]
fn a_remote_ros_2_bag_should_be_refused() {
    let bytes = std::fs::read(fixture("db3/plain.db3")).expect("read");
    let server = Server::start(bytes, Behaviour::default());

    let error = Recording::open_url(&server.url, &Http::default()).expect_err("refused");

    assert!(matches!(error, FileError::Unsupported { .. }), "{error:?}");
}

#[test]
fn a_fetch_that_fails_should_leave_its_pages_for_the_next_read() {
    let page = 4 << 10;
    let server = Server::start(mcap(6, 64 << 10), Behaviour::default());
    let remote = Recording::open_url(&server.url, &options(page)).expect("opens");
    server.fail_next();

    let first: Result<Vec<_>, _> = remote.messages(&Topics::All, ..).read_ahead(0).collect();
    let second = seen(remote.messages(&Topics::All, ..).read_ahead(0));

    assert!(
        matches!(&first, Err(FileError::Http { what, .. }) if what.contains("500"))
            && second.len() > 300,
        "{:?}, then {} messages",
        first.as_ref().map(Vec::len),
        second.len()
    );
}

#[test]
fn a_read_waiting_on_a_fetch_that_fails_should_fetch_the_pages_itself() {
    let server = Server::start(
        mcap(6, 64 << 10),
        Behaviour {
            delay: Duration::from_millis(300),
            ..Behaviour::default()
        },
    );
    let remote = Arc::new(Recording::open_url(&server.url, &options(4 << 10)).expect("opens"));
    server.fail_next();
    let first_read = |remote: Arc<Recording>| {
        std::thread::spawn(move || {
            remote
                .messages(&Topics::All, ..)
                .read_ahead(0)
                .next()
                .expect("a message")
                .map(|m| m.log_time)
        })
    };

    // The first asks, and its request fails; the second asks while it is in flight.
    let first = first_read(remote.clone());
    std::thread::sleep(Duration::from_millis(100));
    let second = first_read(remote);
    let results = [first, second].map(|reader| reader.join().expect("read"));

    assert!(
        matches!(&results, [Err(FileError::Http { .. }), Ok(T0)]),
        "{results:?}"
    );
}

/// Where each chunk's message indexes are in an MCAP file, as its summary says, but
/// those wholly within the first 64 KiB, which opening the file fetched.
fn indexes(file: &[u8]) -> Vec<(u64, u64)> {
    summary(file)
        .chunk_indexes
        .iter()
        .filter_map(|c| {
            let offset = *c.message_index_offsets.values().min()?;
            (offset + c.message_index_length > 64 << 10).then_some((offset, c.message_index_length))
        })
        .collect()
}

/// How many chunks of an MCAP file have message indexes to fetch.
fn chunks(file: &[u8]) -> usize {
    indexes(file).len()
}

/// How many bytes of message indexes an MCAP file has to fetch.
fn index_bytes(file: &[u8]) -> u64 {
    indexes(file).iter().map(|(_, len)| len).sum()
}

/// How many bytes of message indexes the first chunk with some to fetch has.
fn first_index(file: &[u8]) -> u64 {
    indexes(file)[0].1
}

fn summary(file: &[u8]) -> mcap::Summary {
    mcap::Summary::read(file)
        .expect("a summary")
        .expect("one is there")
}

/// What `times` asked a server for after the file was opened: the requests, and how many
/// bytes they asked for in all.
fn times_asked(server: &Server, file: &[u8]) -> (Vec<support::server::Served>, u64) {
    let (_folder, local) = on_disk(file);
    let remote = Recording::open_url(&server.url, &Http::default()).expect("opens");
    let opened = server.served().len();

    assert_eq!(
        remote.times().expect("times"),
        local.times().expect("times")
    );

    let asked: Vec<_> = server.served()[opened..].to_vec();
    let bytes = asked.iter().map(support::server::Served::asked).sum();
    (asked, bytes)
}

#[test]
fn every_time_should_be_read_in_one_request_of_only_the_message_indexes_when_the_server_answers_several_ranges()
 {
    let file = mcap(40, 64 << 10);
    let server = Server::start(
        file.clone(),
        Behaviour {
            multi: true,
            ..Behaviour::default()
        },
    );

    let (asked, bytes) = times_asked(&server, &file);

    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].ranges.len(), chunks(&file));
    assert_eq!(bytes, index_bytes(&file));
}

#[test]
fn every_time_should_be_read_in_as_many_requests_as_the_ranges_need_when_there_are_many() {
    let file = mcap(250, 16 << 10);
    let server = Server::start(
        file.clone(),
        Behaviour {
            multi: true,
            ..Behaviour::default()
        },
    );

    let (asked, _) = times_asked(&server, &file);

    // Asked for at once, so in either order.
    let mut ranges: Vec<usize> = asked.iter().map(|a| a.ranges.len()).collect();
    ranges.sort_unstable();
    assert_eq!(ranges.len(), 2, "{ranges:?}");
    assert_eq!(ranges[1], 200);
    assert_eq!(ranges.iter().sum::<usize>(), chunks(&file));
}

#[test]
fn every_time_should_be_read_a_range_a_request_when_the_server_sends_whole_files_for_several() {
    let file = mcap(20, 64 << 10);
    let server = Server::start(file.clone(), Behaviour::default());

    let (asked, bytes) = times_asked(&server, &file);

    // One request for several ranges, answered with the whole file and left unread, then
    // each range alone.
    assert!(asked[0].ranges.len() >= 20, "{:?}", asked[0]);
    assert!(asked[1..].iter().all(|a| a.range.is_some()), "{asked:?}");
    assert_eq!(asked.len() - 1, asked[0].ranges.len());
    assert_eq!(bytes - asked[0].asked(), index_bytes(&file));
}

/// What a second `times` asks a server behaving as `behaviour` says for.
fn asked_again(behaviour: Behaviour) -> Vec<support::server::Served> {
    let server = Server::start(mcap(20, 64 << 10), behaviour);
    let remote = Recording::open_url(&server.url, &Http::default()).expect("opens");
    remote.times().expect("times");
    let before = server.served().len();

    remote.times().expect("times");

    server.served()[before..].to_vec()
}

#[test]
fn a_server_that_sends_whole_files_for_several_ranges_should_be_asked_for_one_at_a_time_after() {
    let asked = asked_again(Behaviour::default());

    assert!(asked.iter().all(|a| a.range.is_some()), "{asked:?}");
}

#[test]
fn a_server_that_sends_only_the_first_of_several_ranges_should_be_asked_for_one_at_a_time_after() {
    let asked = asked_again(Behaviour {
        first: true,
        ..Behaviour::default()
    });

    assert!(asked.iter().all(|a| a.range.is_some()), "{asked:?}");
}

#[test]
fn a_server_that_answers_several_ranges_should_be_asked_for_them_together_again() {
    let asked = asked_again(Behaviour {
        multi: true,
        ..Behaviour::default()
    });

    assert_eq!(asked.len(), 1, "{asked:?}");
}

#[test]
fn every_time_should_be_read_when_the_server_sends_only_the_first_of_several_ranges() {
    let file = mcap(20, 64 << 10);
    let server = Server::start(
        file.clone(),
        Behaviour {
            first: true,
            ..Behaviour::default()
        },
    );

    let (asked, bytes) = times_asked(&server, &file);

    // The first range came with the request for all of them; the rest come alone.
    assert_eq!(asked.len(), chunks(&file), "{asked:?}");
    assert_eq!(
        bytes - asked[0].asked(),
        index_bytes(&file) - first_index(&file)
    );
}

#[test]
fn a_file_longer_than_the_first_request_but_no_longer_than_a_page_may_come_whole() {
    let bytes = mcap(3, 64 << 10);
    assert!(bytes.len() > 64 << 10 && bytes.len() < 1 << 20);
    let (_folder, local) = on_disk(&bytes);
    let server = Server::start(
        bytes,
        Behaviour {
            whole: true,
            ..Behaviour::default()
        },
    );

    let remote = Recording::open_url(&server.url, &options(1 << 20)).expect("opens");

    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        seen(local.messages(&Topics::All, ..))
    );
    assert_eq!(server.served().len(), 1, "{:?}", server.served());
}

/// An extract of `file` holding every chunk's message indexes, as the data platform's
/// server keeps one beside each recording (`crates/platform-server/src/extract.rs`).
fn index_extract(file: &[u8]) -> Vec<u8> {
    let runs: Vec<(u64, u64)> = summary(file)
        .chunk_indexes
        .iter()
        .filter_map(|c| {
            Some((
                *c.message_index_offsets.values().min()?,
                c.message_index_length,
            ))
        })
        .collect();
    let mut out = b"DIX1".to_vec();
    out.extend_from_slice(&(file.len() as u64).to_le_bytes());
    out.extend_from_slice(&(runs.len() as u32).to_le_bytes());
    for (at, len) in &runs {
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
    }
    for (at, len) in &runs {
        out.extend_from_slice(&file[*at as usize..(*at + *len) as usize]);
    }
    out
}

/// `url` with its extract at `extract` named in its fragment.
fn with_extract(url: &str, extract: &str) -> String {
    let encoded: String = extract
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("{url}#disrupt-index={encoded}")
}

#[test]
fn times_should_come_from_the_extract_a_url_names_and_not_the_file() {
    // A server that answers one range a request, as S3 does.
    let file = mcap(40, 16 << 10);
    let (_folder, local) = on_disk(&file);
    let server = Server::start(file.clone(), Behaviour::default());
    let extract = Server::start(index_extract(&file), Behaviour::default());

    let remote = Recording::open_url(&with_extract(&server.url, &extract.url), &Http::default())
        .expect("opens");
    let opened = server.served().len();
    let fetched_on_opening = extract.served().len();
    let times = remote.times().expect("times");

    assert_eq!(
        fetched_on_opening, 0,
        "opening does not wait for the extract"
    );
    assert_eq!(times, local.times().expect("times"));
    assert_eq!(server.served().len(), opened, "{:?}", server.served());
    assert_eq!(extract.served().len(), 1, "{:?}", extract.served());
}

#[test]
fn times_should_be_read_from_the_file_when_its_extract_cannot_be_fetched() {
    let file = mcap(10, 16 << 10);
    let (_folder, local) = on_disk(&file);
    let server = Server::start(file.clone(), Behaviour::default());
    let extract = Server::start(
        index_extract(&file),
        Behaviour {
            status: Some(403),
            ..Behaviour::default()
        },
    );

    let remote = Recording::open_url(&with_extract(&server.url, &extract.url), &Http::default())
        .expect("opens");

    assert_eq!(
        remote.times().expect("times"),
        local.times().expect("times")
    );
}

#[test]
fn an_extract_of_another_file_should_be_left_unused() {
    let file = mcap(10, 16 << 10);
    let other = mcap(12, 16 << 10);
    let (_folder, local) = on_disk(&file);
    let server = Server::start(file, Behaviour::default());
    let extract = Server::start(index_extract(&other), Behaviour::default());

    let remote = Recording::open_url(&with_extract(&server.url, &extract.url), &Http::default())
        .expect("opens");

    assert_eq!(
        remote.times().expect("times"),
        local.times().expect("times")
    );
}
