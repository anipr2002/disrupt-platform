//! A recording read in place from the server, by range requests: by the app's own reader
//! (`disrupt-files`), exactly as it reads the same file on disk, and byte for byte as
//! each request asks.

#![allow(clippy::expect_used, reason = "tests")]

mod support;

use disrupt_files::{Http, Message, Recording, Topics};
use disrupt_platform_api::UploadRequest;
use support::{SECOND, Server, T0, file, incompressible_mcap, mcap_file, request};

/// Uploads `bytes` as `name` and answers the path of the link it is read from.
fn uploaded(server: &Server, name: &str, bytes: &[u8]) -> String {
    let path = file(server.folder.path(), name, bytes);
    let recording = server
        .client()
        .upload(
            &path,
            &UploadRequest {
                filename: name.into(),
                device_name: Some("rover-1".into()),
                ..UploadRequest::default()
            },
        )
        .expect("uploaded");
    server.client().stream_link(&recording.id).expect("a link")
}

fn seen(
    messages: impl Iterator<Item = Result<Message, disrupt_files::FileError>>,
) -> Vec<(String, u64, Vec<u8>)> {
    messages
        .map(|m| {
            let m = m.expect("a message");
            (m.channel.topic.clone(), m.log_time, m.data.to_vec())
        })
        .collect()
}

#[test]
fn a_recording_read_from_the_server_should_be_what_the_same_file_is_on_disk() {
    let server = Server::start();
    let bytes = mcap_file(T0, 60, 16 * 1024);
    let link = uploaded(&server, "drive.mcap", &bytes);
    let local = file(server.folder.path(), "local.mcap", &bytes);
    let on_disk = Recording::open(&local).expect("opened from disk");
    // Small pages, so reads cross many of them and the cache is exercised.
    let options = Http {
        page: 64 * 1024,
        ..Http::default()
    };

    let remote = Recording::open_url(&link, &options).expect("opened from the server");

    assert_eq!(remote.summary().channels, on_disk.summary().channels);
    assert_eq!(remote.summary().time, on_disk.summary().time);
    assert_eq!(remote.summary().message_count, Some(6000));
    assert!(remote.summary().read_through.is_empty());
    let whole = T0..T0 + 60 * SECOND;
    assert_eq!(
        seen(remote.messages(&Topics::All, whole.clone())),
        seen(on_disk.messages(&Topics::All, whole))
    );
    let middle = T0 + 30 * SECOND..T0 + 31 * SECOND;
    let imu = Topics::only(["/imu"]);
    let read = seen(remote.messages(&imu, middle.clone()));
    assert_eq!(read.len(), 10);
    assert_eq!(read, seen(on_disk.messages(&imu, middle)));
    assert_eq!(
        remote
            .latest(&Topics::All, T0 + 45 * SECOND)
            .expect("latest"),
        on_disk
            .latest(&Topics::All, T0 + 45 * SECOND)
            .expect("latest")
    );
    assert_eq!(
        remote.times().expect("times"),
        on_disk.times().expect("times")
    );
}

#[test]
fn a_range_should_be_answered_with_those_bytes_and_where_they_are() {
    let server = Server::start();
    let bytes = mcap_file(T0, 5, 4096);
    let len = bytes.len();
    let link = uploaded(&server, "drive.mcap", &bytes);
    let path = link
        .split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned();
    let get = |range: &str| request(server.address, "GET", &path, &[("Range", range)], b"");

    let part = get("bytes=100-199");
    let suffix = get("bytes=-37");
    let open = get(&format!("bytes={}-", len - 10));
    let outside = get(&format!("bytes={len}-"));

    assert_eq!(part.status, 206);
    assert_eq!(
        part.headers["content-range"],
        format!("bytes 100-199/{len}")
    );
    assert_eq!(part.body, &bytes[100..200]);
    assert_eq!(
        suffix.headers["content-range"],
        format!("bytes {}-{}/{len}", len - 37, len - 1)
    );
    assert_eq!(suffix.body, &bytes[len - 37..]);
    assert_eq!(open.body, &bytes[len - 10..]);
    assert_eq!(outside.status, 416);
    assert_eq!(outside.headers["content-range"], format!("bytes */{len}"));
}

#[test]
fn a_request_with_no_range_should_be_answered_with_the_whole_file() {
    let server = Server::start();
    let bytes = mcap_file(T0, 5, 4096);
    let link = uploaded(&server, "drive.mcap", &bytes);
    let path = link
        .split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned();

    let whole = request(server.address, "GET", &path, &[], b"");
    let head = request(
        server.address,
        "HEAD",
        &path,
        &[("Range", "bytes=0-9")],
        b"",
    );

    assert_eq!(whole.status, 200);
    assert_eq!(whole.headers["accept-ranges"], "bytes");
    assert_eq!(whole.headers["content-length"], bytes.len().to_string());
    assert_eq!(whole.body, bytes);
    assert_eq!(head.status, 206);
    assert_eq!(head.headers["content-length"], "10");
    assert!(head.body.is_empty());
}

#[test]
fn a_range_longer_than_one_read_should_be_streamed_whole() {
    let server = Server::start();
    // Longer than the 8 MiB the server reads in one go, so it is sent in pieces.
    let bytes = incompressible_mcap(12);
    let link = uploaded(&server, "large.mcap", &bytes);
    let path = link
        .split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned();

    // Short of the end, so a piece read past the range would show.
    let last = bytes.len() - 1000;
    let answer = request(
        server.address,
        "GET",
        &path,
        &[("Range", &format!("bytes=1-{last}"))],
        b"",
    );

    assert_eq!(answer.status, 206);
    assert_eq!(answer.body.len(), last);
    assert!(
        answer.body == bytes[1..=last],
        "the streamed bytes differ from the file's"
    );
}

#[test]
fn the_link_should_end_with_the_files_name_for_whoever_reads_it() {
    let server = Server::start();

    let link = uploaded(&server, "drive 1.mcap", &mcap_file(T0, 1, 4096));

    assert!(
        link.starts_with(&format!("http://{}/v1/recordings/rec_", server.address)),
        "{link}"
    );
    assert!(link.ends_with("/bytes/drive%201.mcap"), "{link}");
}
