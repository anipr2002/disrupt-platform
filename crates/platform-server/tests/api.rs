//! The server's API through a real socket: uploads, listings by device and time, topics,
//! devices, deletion, and what it refuses, each said in words.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

mod support;

use base64::Engine;
use disrupt_platform_api::{
    ClientError, ImportStatus, RecordingQuery, SortOrder, TopicQuery, UploadRequest,
};
use std::time::Duration;

use disrupt_platform_server::{Bucket, Config, ServerError, UPLOAD_LIFETIME, start};
use support::{SECOND, Server, T0, file, mcap_file, request};

fn upload_as(
    server: &Server,
    name: &str,
    device: &str,
    start: u64,
) -> disrupt_platform_api::Recording {
    let path = file(server.folder.path(), name, &mcap_file(start, 10, 4096));
    server
        .client()
        .upload(
            &path,
            &UploadRequest {
                filename: name.into(),
                device_name: Some(device.into()),
                ..UploadRequest::default()
            },
        )
        .expect("uploaded")
}

#[test]
fn an_uploaded_recording_should_be_listed_with_its_device_and_time_range() {
    let server = Server::start();
    let bytes = mcap_file(T0, 10, 4096);
    let path = file(server.folder.path(), "drive.mcap", &bytes);

    let uploaded = server
        .client()
        .upload(
            &path,
            &UploadRequest {
                filename: "runs/drive.mcap".into(),
                device_name: Some("rover-1".into()),
                ..UploadRequest::default()
            },
        )
        .expect("uploaded");

    let listed = server
        .client()
        .recordings(&RecordingQuery::default())
        .expect("listed");
    assert_eq!(listed, std::slice::from_ref(&uploaded));
    assert!(uploaded.id.starts_with("rec_"), "{}", uploaded.id);
    assert_eq!(uploaded.path, "runs/drive.mcap");
    assert_eq!(uploaded.size, bytes.len() as u64);
    assert_eq!(uploaded.start, "2025-11-24T16:00:00Z");
    assert_eq!(uploaded.end, "2025-11-24T16:00:09.990Z");
    assert_eq!(uploaded.import_status, ImportStatus::Complete);
    assert_eq!(
        uploaded.device.as_ref().map(|d| d.name.as_str()),
        Some("rover-1")
    );
    let device = server.client().devices().expect("devices");
    assert_eq!(device.len(), 1);
    assert_eq!(Some(&device[0].id), uploaded.device.as_ref().map(|d| &d.id));
    assert_eq!(
        server.bucket(),
        [
            format!("recordings/{}.indexes", uploaded.id),
            format!("recordings/{}.mcap", uploaded.id)
        ]
    );
}

#[test]
fn recordings_should_be_listed_by_device_and_by_time() {
    let server = Server::start();
    let hour = 3600 * SECOND;
    upload_as(&server, "a.mcap", "rover-1", T0);
    upload_as(&server, "b.mcap", "rover-2", T0 + hour);
    upload_as(&server, "c.mcap", "rover-1", T0 + 2 * hour);
    let client = server.client();
    let paths = |query: RecordingQuery| -> Vec<String> {
        client
            .recordings(&query)
            .expect("listed")
            .into_iter()
            .map(|r| r.path)
            .collect()
    };

    let rover_1 = paths(RecordingQuery {
        device_name: Some("rover-1".into()),
        sort_by: Some("start".into()),
        ..RecordingQuery::default()
    });
    let newest_first = paths(RecordingQuery {
        sort_by: Some("start".into()),
        sort_order: Some(SortOrder::Desc),
        ..RecordingQuery::default()
    });
    // From five seconds into the first, which runs ten, to half an hour past the start
    // of the second: both have data then, the third none.
    let overlapping = paths(RecordingQuery {
        start: Some("2025-11-24T16:00:05Z".into()),
        end: Some("2025-11-24T17:30:00Z".into()),
        sort_by: Some("start".into()),
        ..RecordingQuery::default()
    });
    let by_device_id = paths(RecordingQuery {
        device_id: Some(client.devices().expect("devices")[1].id.clone()),
        ..RecordingQuery::default()
    });

    assert_eq!(rover_1, ["a.mcap", "c.mcap"]);
    assert_eq!(newest_first, ["c.mcap", "b.mcap", "a.mcap"]);
    assert_eq!(overlapping, ["a.mcap", "b.mcap"]);
    assert_eq!(by_device_id, ["b.mcap"]);
}

#[test]
fn a_recordings_topics_should_be_listed_with_their_schemas_when_asked_for() {
    let server = Server::start();
    let recording = upload_as(&server, "a.mcap", "rover-1", T0);

    let topics = server
        .client()
        .topics(&TopicQuery {
            recording_id: Some(recording.id),
            include_schemas: true,
            ..TopicQuery::default()
        })
        .expect("topics");

    let shown: Vec<_> = topics
        .iter()
        .map(|t| {
            (
                t.topic.as_str(),
                t.encoding.as_str(),
                t.schema_name.as_str(),
                t.schema_encoding.as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("/imu", "json", "Imu", "jsonschema"),
            ("/pose", "json", "Pose", "jsonschema")
        ]
    );
    let schema = base64::engine::general_purpose::STANDARD
        .decode(topics[0].schema.as_deref().expect("a schema"))
        .expect("base64");
    assert_eq!(schema, br#"{"type":"object","title":"imu"}"#);
}

#[test]
fn a_file_that_is_not_mcap_should_be_refused_saying_why_and_nothing_kept() {
    let server = Server::start();
    let path = file(server.folder.path(), "notes.txt", b"not a recording at all");

    let refused = server.client().upload(
        &path,
        &UploadRequest {
            filename: "notes.txt".into(),
            device_name: Some("rover-1".into()),
            ..UploadRequest::default()
        },
    );

    assert!(
        matches!(&refused, Err(ClientError::Refused { status: 415, message, .. }) if message.contains("not an MCAP file")),
        "{refused:?}"
    );
    assert!(
        server
            .client()
            .recordings(&RecordingQuery::default())
            .expect("listed")
            .is_empty()
    );
    assert!(server.bucket().is_empty(), "{:?}", server.bucket());
}

#[test]
fn an_mcap_file_cut_off_should_be_refused_saying_why_and_nothing_kept() {
    let server = Server::start();
    let bytes = mcap_file(T0, 10, 4096);
    let path = file(server.folder.path(), "cut.mcap", &bytes[..bytes.len() / 2]);

    let refused = server.client().upload(
        &path,
        &UploadRequest {
            filename: "cut.mcap".into(),
            device_name: Some("rover-1".into()),
            ..UploadRequest::default()
        },
    );

    assert!(
        matches!(&refused, Err(ClientError::Refused { status: 422, message, .. }) if message.contains("cut off")),
        "{refused:?}"
    );
    assert!(server.bucket().is_empty(), "{:?}", server.bucket());
}

#[test]
fn an_upload_link_should_take_one_file() {
    let server = Server::start();
    let bytes = mcap_file(T0, 1, 4096);
    let link = request(
        server.address,
        "POST",
        "/v1/data/upload",
        &[("Content-Type", "application/json")],
        br#"{"filename":"a.mcap","deviceName":"rover-1"}"#,
    )
    .json()["link"]
        .as_str()
        .expect("a link")
        .to_owned();
    let path = link
        .split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned();

    let first = request(server.address, "PUT", &path, &[], &bytes);
    let again = request(server.address, "PUT", &path, &[], &bytes);

    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(first.json()["path"], "a.mcap");
    assert_eq!(again.status, 404, "{}", again.text());
    assert!(again.text().contains("used already"), "{}", again.text());
}

/// The path of a new upload link, given out by `server`, for a file called `name`.
fn upload_path(server: &Server, name: &str) -> String {
    let link = request(
        server.address,
        "POST",
        "/v1/data/upload",
        &[("Content-Type", "application/json")],
        format!(r#"{{"filename":"{name}","deviceName":"rover-1"}}"#).as_bytes(),
    )
    .json()["link"]
        .as_str()
        .expect("a link")
        .to_owned();
    link.split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned()
}

#[test]
fn an_upload_link_used_after_its_time_should_be_refused_and_nothing_kept() {
    let server = Server::start_from(Config {
        listen: "127.0.0.1:0".parse().expect("address"),
        data: Default::default(),
        bucket: Bucket::Folder,
        database: None,
        auth: None,
        upload_lifetime: Duration::from_millis(200),
    });
    let path = upload_path(&server, "late.mcap");
    std::thread::sleep(Duration::from_millis(400));

    let late = request(server.address, "PUT", &path, &[], &mcap_file(T0, 1, 4096));

    assert_eq!(late.status, 410, "{}", late.text());
    assert!(late.text().contains("expired"), "{}", late.text());
    assert!(server.bucket().is_empty(), "{:?}", server.bucket());
    assert_eq!(
        server.client().recordings(&Default::default()),
        Ok(Vec::new())
    );
}

#[test]
fn an_upload_link_should_work_for_fifteen_minutes_unless_told_otherwise() {
    assert_eq!(UPLOAD_LIFETIME, Duration::from_secs(15 * 60));
    let server = Server::start();
    let path = upload_path(&server, "soon.mcap");

    let soon = request(server.address, "PUT", &path, &[], &mcap_file(T0, 1, 4096));

    assert_eq!(soon.status, 200, "{}", soon.text());
}

#[test]
fn an_upload_should_name_a_device_or_a_key_as_foxgloves_api_asks() {
    let server = Server::start();

    let answer = request(
        server.address,
        "POST",
        "/v1/data/upload",
        &[("Content-Type", "application/json")],
        br#"{"filename":"a.mcap"}"#,
    );

    assert_eq!(answer.status, 400);
    assert!(
        answer.json()["error"]
            .as_str()
            .unwrap()
            .contains("deviceName")
    );
}

#[test]
fn a_key_should_name_one_recording_and_find_it() {
    let server = Server::start();
    let path = file(server.folder.path(), "a.mcap", &mcap_file(T0, 1, 4096));
    let keyed = UploadRequest {
        filename: "a.mcap".into(),
        key: Some("drive-2025-11-24".into()),
        ..UploadRequest::default()
    };
    let uploaded = server.client().upload(&path, &keyed).expect("uploaded");

    let again = server.client().upload(&path, &keyed);
    let found = server
        .client()
        .recording("drive-2025-11-24")
        .expect("found");

    assert!(
        matches!(again, Err(ClientError::Refused { status: 409, .. })),
        "{again:?}"
    );
    assert_eq!(found, uploaded);
    assert_eq!(found.device, None);
}

#[test]
fn a_deleted_recording_should_be_gone_with_its_file() {
    let server = Server::start();
    let recording = upload_as(&server, "a.mcap", "rover-1", T0);
    let link = server.client().stream_link(&recording.id).expect("a link");
    let path = link
        .split_once(&server.address.to_string())
        .expect("on the server")
        .1
        .to_owned();

    let deleted = request(
        server.address,
        "DELETE",
        &format!("/v1/recordings/{}", recording.id),
        &[],
        b"",
    );

    assert_eq!(deleted.status, 200, "{}", deleted.text());
    assert!(
        server
            .client()
            .recordings(&RecordingQuery::default())
            .expect("listed")
            .is_empty()
    );
    assert!(server.bucket().is_empty(), "{:?}", server.bucket());
    assert_eq!(request(server.address, "GET", &path, &[], b"").status, 404);
}

#[test]
fn a_device_should_be_added_and_found_by_its_name_or_id() {
    let server = Server::start();

    let added = request(
        server.address,
        "POST",
        "/v1/devices",
        &[("Content-Type", "application/json")],
        br#"{"name":"arm-3","properties":{"site":"bench"}}"#,
    );
    let id = added.json()["id"].as_str().expect("an id").to_owned();
    let by_name = request(server.address, "GET", "/v1/devices/arm-3", &[], b"");
    let by_id = request(
        server.address,
        "GET",
        &format!("/v1/devices/{id}"),
        &[],
        b"",
    );
    let taken = request(
        server.address,
        "POST",
        "/v1/devices",
        &[("Content-Type", "application/json")],
        br#"{"name":"arm-3"}"#,
    );

    assert_eq!(added.status, 200, "{}", added.text());
    assert_eq!(by_name.json()["properties"]["site"], "bench");
    assert_eq!(by_id.json()["name"], "arm-3");
    assert_eq!(taken.status, 409);
}

#[test]
fn a_request_from_a_web_page_should_be_refused() {
    let server = Server::start();

    let answer = request(
        server.address,
        "GET",
        "/v1/recordings",
        &[("Origin", "https://evil.example")],
        b"",
    );

    assert_eq!(answer.status, 403);
    assert!(answer.text().contains("not web pages"), "{}", answer.text());
}

#[test]
fn a_request_naming_another_host_should_be_refused() {
    let server = Server::start();

    let answer = request(
        server.address,
        "GET",
        "/v1/recordings",
        &[("Host", "rebound.evil.example:4890")],
        b"",
    );

    assert_eq!(answer.status, 403);
}

#[test]
fn json_sent_without_saying_so_should_be_refused() {
    let server = Server::start();

    // A web page may send this much without asking first; the server takes none of it.
    let answer = request(
        server.address,
        "POST",
        "/v1/data/upload",
        &[("Content-Type", "text/plain")],
        br#"{"filename":"a.mcap","deviceName":"rover-1"}"#,
    );

    assert_eq!(answer.status, 415);
}

#[test]
fn a_listing_of_more_than_foxglove_allows_should_be_refused() {
    let server = Server::start();

    let answer = request(server.address, "GET", "/v1/recordings?limit=2001", &[], b"");
    let sorted = request(
        server.address,
        "GET",
        "/v1/recordings?sortBy=size",
        &[],
        b"",
    );
    let timed = request(
        server.address,
        "GET",
        "/v1/recordings?start=yesterday",
        &[],
        b"",
    );

    assert_eq!(
        (answer.status, sorted.status, timed.status),
        (400, 400, 400)
    );
    assert!(timed.text().contains("not a time"), "{}", timed.text());
}

#[test]
fn a_stream_of_part_of_a_recording_should_be_refused_until_it_is_served() {
    let server = Server::start();
    let recording = upload_as(&server, "a.mcap", "rover-1", T0);

    let answer = request(
        server.address,
        "POST",
        "/v1/data/stream",
        &[("Content-Type", "application/json")],
        format!(r#"{{"recordingId":"{}","topics":["/imu"]}}"#, recording.id).as_bytes(),
    );

    assert_eq!(answer.status, 400);
    assert!(
        answer.text().contains("not served yet"),
        "{}",
        answer.text()
    );
}

#[test]
fn a_route_that_does_not_exist_should_say_so() {
    let server = Server::start();

    let answer = request(server.address, "GET", "/v1/sessions", &[], b"");

    assert_eq!(answer.status, 404);
    assert!(
        answer.text().contains("no route GET /v1/sessions"),
        "{}",
        answer.text()
    );
}

#[test]
fn the_server_should_refuse_to_listen_beyond_this_computer() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let folder = tempfile::tempdir().unwrap();

    let started = runtime.block_on(start(Config {
        listen: "0.0.0.0:0".parse().unwrap(),
        data: folder.path().to_owned(),
        bucket: Default::default(),
        auth: None,
        upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
        database: None,
    }));

    assert!(
        matches!(started, Err(ServerError::NotLoopback(_))),
        "{started:?}"
    );
}

#[test]
fn recordings_should_still_be_listed_after_the_server_starts_again() {
    let folder = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let config = Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        bucket: Default::default(),
        auth: None,
        upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
        database: None,
        data: folder.path().to_owned(),
    };
    let path = file(folder.path(), "a.mcap", &mcap_file(T0, 1, 4096));
    let first = runtime.block_on(start(config.clone())).unwrap();
    let url = first.url();
    let uploaded = std::thread::spawn(move || {
        disrupt_platform_api::Client::new(&url)
            .unwrap()
            .upload(
                &path,
                &UploadRequest {
                    filename: "a.mcap".into(),
                    device_name: Some("rover-1".into()),
                    ..UploadRequest::default()
                },
            )
            .unwrap()
    })
    .join()
    .unwrap();
    runtime.block_on(first.stop());

    let again = runtime.block_on(start(config)).unwrap();
    let url = again.url();
    let listed = std::thread::spawn(move || {
        disrupt_platform_api::Client::new(&url)
            .unwrap()
            .recordings(&RecordingQuery::default())
            .unwrap()
    })
    .join()
    .unwrap();
    runtime.block_on(again.stop());

    assert_eq!(listed, [uploaded]);
}
