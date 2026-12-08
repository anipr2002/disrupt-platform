//! A server keeping its catalogue in a real PostgreSQL, through a real socket: what it
//! keeps and answers is what it keeps and answers with SQLite, and it is still there
//! when the server starts again.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

mod support;

use disrupt_platform_api::{RecordingQuery, UploadRequest};
use disrupt_platform_server::Bucket;
use support::postgres::postgres;
use support::{SECOND, Server, T0, file, mcap_file, request};

#[test]
fn a_recording_should_be_listed_read_and_deleted_with_its_catalogue_in_postgresql() {
    let Some(postgres) = postgres() else { return };
    let database = postgres.database();
    let server = Server::start_in("127.0.0.1:0", Bucket::Folder, None, Some(database.clone()));
    let path = file(
        server.folder.path(),
        "drive.mcap",
        &mcap_file(T0, 3, SECOND),
    );

    let recording = server
        .client()
        .upload(
            &path,
            &UploadRequest {
                filename: "drive.mcap".into(),
                device_name: Some("rover-1".into()),
                ..UploadRequest::default()
            },
        )
        .unwrap();
    let listed = server
        .client()
        .recordings(&RecordingQuery::default())
        .unwrap();
    let link = server.client().stream_link(&recording.id).unwrap();
    let path_of = |link: &str| {
        link.split_once("/v1/")
            .map(|(_, p)| format!("/v1/{p}"))
            .unwrap()
    };
    let head = request(
        server.address,
        "GET",
        &path_of(&link),
        &[("Range", "bytes=0-7")],
        b"",
    );

    assert_eq!(listed, std::slice::from_ref(&recording));
    assert_eq!(head.status, 206);
    assert_eq!(head.body, b"\x89MCAP0\r\n");

    // Started again on the same database, it knows the recording still.
    drop(server);
    let again = Server::start_in("127.0.0.1:0", Bucket::Folder, None, Some(database));
    assert_eq!(
        again.client().recording(&recording.id).unwrap().path,
        "drive.mcap"
    );
    let deleted = request(
        again.address,
        "DELETE",
        &format!("/v1/recordings/{}", recording.id),
        &[],
        b"",
    );
    assert_eq!(deleted.status, 200, "{}", deleted.text());
    let log = request(again.address, "GET", "/v1/audit-log", &[], b"").json();
    let actions: Vec<&str> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        [
            "device.add",
            "recording.add",
            "recording.stream",
            "recording.delete"
        ]
    );
}
