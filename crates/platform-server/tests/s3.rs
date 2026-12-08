//! Recordings kept in a bucket of a real S3-compatible store, MinIO in Docker
//! (`support/minio.rs`): uploaded through the server, and read by the app's own reader
//! (`disrupt-files`) straight from the store by the presigned link the server hands out,
//! the store reached through a proxy that counts what it is asked, as the app reaches
//! MinIO at another address than the server does under Docker Compose.

#![allow(clippy::expect_used, reason = "tests")]

mod support;

use std::time::Duration;

use disrupt_files::{Http, Message, Recording, Topics};
use disrupt_platform_api::UploadRequest;
use disrupt_platform_server::{Bucket, S3};
use support::minio::minio;
use support::{Proxy, SECOND, Server, T0, file, mcap_file, request};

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

/// Uploads `bytes` as `name`, answering the recording's ID and the link it is read from.
fn uploaded(server: &Server, name: &str, bytes: &[u8]) -> (String, String) {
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
    let link = server.client().stream_link(&recording.id).expect("a link");
    (recording.id, link)
}

#[test]
fn a_recording_should_be_kept_in_the_bucket_with_its_message_indexes_beside_it() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("kept");
    let server = Server::start_with(minio.s3(&bucket, None));

    let (id, _) = uploaded(&server, "drive.mcap", &mcap_file(T0, 5, 4096));

    assert_eq!(
        minio.objects(&bucket),
        [
            format!("recordings/{id}.indexes"),
            format!("recordings/{id}.mcap")
        ]
    );
    assert!(
        !server.folder.path().join("bucket").exists(),
        "nothing is kept on the server's own disk"
    );
}

#[test]
fn a_recording_should_be_read_straight_from_the_store_as_the_same_file_on_disk() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("read");
    let store = Proxy::to(minio.address);
    let public = format!("http://{}", store.address);
    let server = Server::start_with(minio.s3(&bucket, Some(public.clone())));
    let bytes = mcap_file(T0, 10, 4096);
    let local = file(server.folder.path(), "local.mcap", &bytes);
    let (_, link) = uploaded(&server, "drive.mcap", &bytes);
    let local = Recording::open(&local).expect("opens");
    let before = request(server.address, "GET", "/v1/devices", &[], b"");
    assert_eq!(before.status, 200);

    let remote = Recording::open_url(&link, &Http::default()).expect("opens from the store");

    assert!(
        link.starts_with(&format!("{public}/{bucket}/recordings/")),
        "{link}"
    );
    assert!(link.contains("X-Amz-Signature="), "{link}");
    assert_eq!(
        seen(remote.messages(&Topics::All, ..)),
        seen(local.messages(&Topics::All, ..))
    );
    assert_eq!(
        seen(remote.messages(&Topics::only(["/imu"]), T0 + 2 * SECOND..T0 + 3 * SECOND)),
        seen(local.messages(&Topics::only(["/imu"]), T0 + 2 * SECOND..T0 + 3 * SECOND))
    );
    assert!(store.counts().0 > 0, "the store was asked");
}

#[test]
fn every_messages_time_should_come_from_the_index_object_in_one_request() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("times");
    let store = Proxy::to(minio.address);
    let server = Server::start_with(minio.s3(&bucket, Some(format!("http://{}", store.address))));
    // Many small chunks, each with its message indexes after it.
    let bytes = mcap_file(T0, 30, 2048);
    let local = file(server.folder.path(), "local.mcap", &bytes);
    let (_, link) = uploaded(&server, "drive.mcap", &bytes);
    let chunks = mcap::Summary::read(&bytes)
        .expect("a summary")
        .expect("one")
        .chunk_indexes
        .len();
    assert!(link.contains("#disrupt-index=http"), "{link}");

    let remote = Recording::open_url(&link, &Http::default()).expect("opens");
    let opened = store.counts().0;
    let times = remote.times().expect("times");

    assert_eq!(
        times,
        Recording::open(&local)
            .expect("opens")
            .times()
            .expect("times")
    );
    assert!(chunks > 50, "{chunks} chunks");
    assert_eq!(
        store.counts().0 - opened,
        1,
        "one request for {chunks} chunks"
    );
}

#[test]
fn a_deleted_recording_should_take_its_objects_with_it() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("deleted");
    let server = Server::start_with(minio.s3(&bucket, None));
    let (id, _) = uploaded(&server, "drive.mcap", &mcap_file(T0, 2, 4096));

    let answer = request(
        server.address,
        "DELETE",
        &format!("/v1/recordings/{id}"),
        &[],
        b"",
    );

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(
        minio.objects(&bucket).is_empty(),
        "{:?}",
        minio.objects(&bucket)
    );
}

#[test]
fn a_file_that_is_not_mcap_should_leave_nothing_in_the_bucket() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("refused");
    let server = Server::start_with(minio.s3(&bucket, None));
    let path = file(server.folder.path(), "notes.txt", b"not a recording at all");

    let refused = server.client().upload(
        &path,
        &UploadRequest {
            filename: "notes.txt".into(),
            device_name: Some("rover-1".into()),
            ..UploadRequest::default()
        },
    );

    assert!(refused.is_err(), "{refused:?}");
    assert!(
        minio.objects(&bucket).is_empty(),
        "{:?}",
        minio.objects(&bucket)
    );
}

#[test]
fn a_link_should_stop_working_when_its_lifetime_is_over() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("expired");
    let Bucket::S3(s3) = minio.s3(&bucket, None) else {
        unreachable!()
    };
    let server = Server::start_with(Bucket::S3(S3 {
        link_lifetime: Duration::from_secs(1),
        ..s3
    }));
    let (_, link) = uploaded(&server, "drive.mcap", &mcap_file(T0, 2, 4096));
    std::thread::sleep(Duration::from_secs(2));

    let refused = Recording::open_url(&link, &Http::default());

    assert!(
        matches!(&refused, Err(error) if error.to_string().contains("403")),
        "{refused:?}"
    );
}

#[test]
fn a_link_whose_signature_was_changed_should_be_refused() {
    let Some(minio) = minio() else { return };
    let bucket = minio.bucket("forged");
    let server = Server::start_with(minio.s3(&bucket, None));
    let (id, link) = uploaded(&server, "drive.mcap", &mcap_file(T0, 2, 4096));
    // The same signature for another object.
    let forged = link.replace(&id, "rec_0000000000000000");

    let refused = Recording::open_url(&forged, &Http::default());

    assert!(
        matches!(&refused, Err(error) if error.to_string().contains("403")),
        "{refused:?}"
    );
}

#[test]
fn a_bucket_that_does_not_exist_should_refuse_uploads_saying_why() {
    let Some(minio) = minio() else { return };
    let server = Server::start_with(minio.s3("never-made", None));
    let path = file(server.folder.path(), "drive.mcap", &mcap_file(T0, 1, 4096));

    let refused = server.client().upload(
        &path,
        &UploadRequest {
            filename: "drive.mcap".into(),
            device_name: Some("rover-1".into()),
            ..UploadRequest::default()
        },
    );

    assert!(
        matches!(&refused, Err(error) if error.to_string().contains("bucket")),
        "{refused:?}"
    );
}
