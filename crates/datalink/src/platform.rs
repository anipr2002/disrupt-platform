//! A data platform server on the data link: its recordings listed, and where one is read
//! from, for the renderer to open as files (`disrupt_platform_api`).
//!
//! The engine reaches the server, not the window, so nothing the window's security
//! policy allows changes, and a server's token will be kept here when sign-in exists.
//! Every request blocks on HTTP, so each is answered on a thread that may block, out of
//! order, as the source's requests are.

use std::borrow::Cow;

use disrupt_platform_api::{Client, ClientError, MOST_LISTED, RecordingQuery, SortOrder};
use serde::Deserialize;
use serde_json::json;

use crate::protocol::Reply;

/// Every request of this module, by `type`.
const TYPES: [&str; 2] = ["platform_recordings", "platform_link"];

/// One request about a data platform server.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
    /// The server's recordings, newest first, and its devices.
    PlatformRecordings {
        id: u32,
        server: String,
        /// Only this device's.
        #[serde(default)]
        device_id: Option<String>,
        /// Only those with data at or after this time, RFC 3339.
        #[serde(default)]
        start: Option<String>,
        /// Only those with data at or before this time, RFC 3339.
        #[serde(default)]
        end: Option<String>,
    },
    /// Where a recording is read from.
    PlatformLink {
        id: u32,
        server: String,
        recording: String,
    },
}

/// The request in `text`, if it is one of this module's: `None` for any other.
pub(crate) fn parse(text: &str) -> Option<Result<Request, Reply>> {
    #[derive(Deserialize)]
    struct Tag<'a> {
        #[serde(rename = "type", borrow)]
        kind: Cow<'a, str>,
        #[serde(default)]
        id: Option<u32>,
    }
    let tag: Tag<'_> = serde_json::from_str(text).ok()?;
    if !TYPES.contains(&tag.kind.as_ref()) {
        return None;
    }
    Some(serde_json::from_str(text).map_err(|e| error(tag.id, &format!("malformed request: {e}"))))
}

fn error(id: Option<u32>, message: &str) -> Reply {
    Reply::Text(json!({"type": "error", "id": id, "message": message}).to_string())
}

/// Answers `request`, on a thread that may block.
pub(crate) async fn answer(request: Request) -> Reply {
    let id = match &request {
        Request::PlatformRecordings { id, .. } | Request::PlatformLink { id, .. } => *id,
    };
    tokio::task::spawn_blocking(move || answer_now(request))
        .await
        .unwrap_or_else(|_| error(Some(id), "asking the server failed"))
}

/// Answers `request`. Blocks.
fn answer_now(request: Request) -> Reply {
    match request {
        Request::PlatformRecordings {
            id,
            server,
            device_id,
            start,
            end,
        } => {
            let listed = (|| -> Result<_, ClientError> {
                let client = Client::new(&server)?;
                let recordings = client.recordings(&RecordingQuery {
                    device_id,
                    start,
                    end,
                    sort_by: Some("start".into()),
                    sort_order: Some(SortOrder::Desc),
                    limit: Some(MOST_LISTED),
                    ..RecordingQuery::default()
                })?;
                let devices = client.devices()?;
                Ok((client.address().to_owned(), recordings, devices))
            })();
            match listed {
                Ok((server, recordings, devices)) => Reply::Text(
                    json!({
                        "type": "platform_recordings",
                        "id": id,
                        "server": server,
                        "recordings": recordings,
                        "devices": devices,
                        "most": MOST_LISTED,
                    })
                    .to_string(),
                ),
                Err(e) => error(Some(id), &e.to_string()),
            }
        }
        Request::PlatformLink {
            id,
            server,
            recording,
        } => match Client::new(&server).and_then(|client| client.stream_link(&recording)) {
            Ok(link) => {
                Reply::Text(json!({"type": "platform_link", "id": id, "link": link}).to_string())
            }
            Err(e) => error(Some(id), &e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use disrupt_platform_api::UploadRequest;
    use disrupt_platform_server::{Config, start};
    use serde_json::Value;

    use super::*;

    fn json_of(reply: Reply) -> Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
            Reply::Binary(_) => Value::Null,
        }
    }

    #[test]
    fn parse_should_leave_other_requests_alone() {
        assert!(parse(r#"{"type":"source","id":1}"#).is_none());
        assert!(parse("not JSON").is_none());
    }

    #[test]
    fn parse_should_take_its_own_requests() {
        let parsed = parse(
            r#"{"type":"platform_recordings","id":7,"server":"127.0.0.1:4890","device_id":"dev_1"}"#,
        );

        assert!(matches!(
            parsed,
            Some(Ok(Request::PlatformRecordings { id: 7, ref server, device_id: Some(ref device), start: None, end: None }))
                if server == "127.0.0.1:4890" && device == "dev_1"
        ));
    }

    #[test]
    fn a_malformed_request_should_say_what_is_wrong_naming_its_id() {
        let Some(Err(reply)) = parse(r#"{"type":"platform_link","id":8,"server":"x"}"#) else {
            panic!("not refused");
        };

        let said = json_of(reply);

        assert_eq!(said["id"], 8);
        assert!(
            said["message"]
                .as_str()
                .is_some_and(|m| m.contains("recording")),
            "{said}"
        );
    }

    #[tokio::test]
    async fn a_server_that_is_not_there_should_be_said_to_be_unreachable() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .unwrap_or(9);

        let said = json_of(
            answer(Request::PlatformRecordings {
                id: 3,
                server: format!("127.0.0.1:{port}"),
                device_id: None,
                start: None,
                end: None,
            })
            .await,
        );

        assert_eq!(said["type"], "error");
        assert!(
            said["message"]
                .as_str()
                .is_some_and(|m| m.contains("nothing answers")),
            "{said}"
        );
    }

    /// An MCAP file of one JSON topic, a message a second for `seconds` from `start`.
    fn recording(start: u64, seconds: u64) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let Ok(mut writer) = mcap::Writer::new(&mut out) else {
            return Vec::new();
        };
        let channel = writer
            .add_channel(0, "/odom", "json", &Default::default())
            .unwrap_or_default();
        for i in 0..seconds {
            let at = start + i * 1_000_000_000;
            let _ = writer.write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channel,
                    sequence: 0,
                    log_time: at,
                    publish_time: at,
                },
                b"{}",
            );
        }
        let _ = writer.finish();
        drop(writer);
        out.into_inner()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_servers_recordings_should_be_listed_newest_first_and_each_found_by_its_link() {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let running = start(Config {
            listen: "127.0.0.1:0".parse().unwrap_or_else(|_| unreachable!()),
            data: folder.path().to_owned(),
            bucket: Default::default(),
            auth: None,
            upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
            database: None,
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let server = running.url();
        let t0: u64 = 1_764_000_000_000_000_000;
        for (name, device, start) in [
            ("old.mcap", "rover-1", t0),
            ("new.mcap", "rover-2", t0 + 3_600_000_000_000),
        ] {
            let path = folder.path().join(name);
            std::fs::write(&path, recording(start, 5)).unwrap_or_else(|e| panic!("{e}"));
            let address = server.clone();
            tokio::task::spawn_blocking(move || {
                Client::new(&address)
                    .and_then(|c| {
                        c.upload(
                            &path,
                            &UploadRequest {
                                filename: name.into(),
                                device_name: Some(device.into()),
                                ..UploadRequest::default()
                            },
                        )
                    })
                    .unwrap_or_else(|e| panic!("{e}"))
            })
            .await
            .unwrap_or_else(|e| panic!("{e}"));
        }

        let listed = json_of(
            answer(Request::PlatformRecordings {
                id: 4,
                server: server.trim_start_matches("http://").to_owned(),
                device_id: None,
                start: None,
                end: None,
            })
            .await,
        );
        let newest = listed["recordings"][0]["id"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let linked = json_of(
            answer(Request::PlatformLink {
                id: 5,
                server: server.clone(),
                recording: newest,
            })
            .await,
        );
        running.stop().await;

        assert_eq!(listed["type"], "platform_recordings");
        assert_eq!(listed["server"], server.as_str());
        let paths: Vec<&str> = listed["recordings"]
            .as_array()
            .map(|all| all.iter().filter_map(|r| r["path"].as_str()).collect())
            .unwrap_or_default();
        assert_eq!(paths, ["new.mcap", "old.mcap"]);
        assert_eq!(listed["recordings"][0]["device"]["name"], "rover-2");
        assert_eq!(listed["devices"].as_array().map(Vec::len), Some(2));
        let link = linked["link"].as_str().unwrap_or("");
        assert!(
            link.starts_with(&format!("{server}/v1/recordings/rec_")),
            "{linked}"
        );
        assert!(link.ends_with("/new.mcap"), "{link}");
    }
}
