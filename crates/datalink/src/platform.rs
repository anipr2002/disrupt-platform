//! A data platform server on the data link: its recordings listed, and where one is read
//! from, for the renderer to open as files (`disrupt_platform_api`); and signing in to
//! it by a code typed on its sign-in page, and out.
//!
//! The engine reaches the server, not the window, so nothing the window's security
//! policy allows changes. The engine alone holds each server's session, kept in the
//! system's keychain (or only in memory when `DISRUPT_PLATFORM_KEYCHAIN` is `memory`, as
//! the end-to-end tests run it), and the tokens it is exchanged for: the window is told
//! only where it stands and as whom. The reader of recordings is told of each origin
//! signed in to (`disrupt_files::authorize_origin`), so a recording on a server with
//! sign-in opens as any other.
//!
//! Every request blocks on HTTP, so each is answered on a thread that may block, out of
//! order, as the source's requests are.

use std::borrow::Cow;
use std::sync::{Arc, LazyLock};

use disrupt_platform_api::{
    Accounts, ClientError, MOST_LISTED, MemoryVault, Reach, RecordingQuery, SortOrder, Standing,
    Vault,
};
use serde::Deserialize;
use serde_json::json;

use crate::protocol::Reply;

/// Every request of this module, by `type`.
const TYPES: [&str; 6] = [
    "platform_recordings",
    "platform_link",
    "platform_account",
    "platform_sign_in",
    "platform_sign_out",
    "platform_open_page",
];

/// Opens a web page in the system's browser, or says why it could not.
type Opener = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Opens `url` in the system's browser: `open` on macOS, `xdg-open` elsewhere. Only
/// `http` and `https` pages are opened. Blocks until the opener returns.
fn open_in_browser(url: &str) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("{url} is not a web page"));
    }
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let status = std::process::Command::new(program)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("`{program}` could not be run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{program}` could not open it ({status})"))
    }
}

/// The app's accounts on platform servers, for the life of the engine.
static ACCOUNTS: LazyLock<Arc<Accounts>> = LazyLock::new(|| Accounts::new(vault(), reach()));

/// Where sessions are kept: the system's keychain, or memory when
/// `DISRUPT_PLATFORM_KEYCHAIN` says `memory`.
fn vault() -> Box<dyn Vault> {
    if std::env::var("DISRUPT_PLATFORM_KEYCHAIN").is_ok_and(|v| v.trim() == "memory") {
        Box::new(MemoryVault::default())
    } else {
        Box::new(disrupt_platform_api::Keychain)
    }
}

/// Tells the reader of recordings of each origin signed in to, with its tokens, and of
/// each signed out of.
pub(crate) fn reach() -> Reach {
    Box::new(|origin, client| match client {
        Some(client) => {
            let client = client.clone();
            disrupt_files::authorize_origin(
                origin,
                Arc::new(move |refused| client.bearer(refused).ok().flatten()),
            );
        }
        None => disrupt_files::forget_origin(origin),
    })
}

/// One request about a data platform server.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
#[expect(
    clippy::enum_variant_names,
    reason = "each is named as its request's type is on the wire, platform_ and all"
)]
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
    /// Where the app stands with the server: open, signed out, waiting for a code to be
    /// typed, or signed in and as whom.
    PlatformAccount { id: u32, server: String },
    /// Starts signing in by a code, answered with the code and its page.
    PlatformSignIn { id: u32, server: String },
    /// Signs out: the session ended at the sign-in and forgotten here.
    PlatformSignOut { id: u32, server: String },
    /// Opens the page the waiting code is typed on in the system's browser; only that
    /// page, which the server's sign-in service gave.
    PlatformOpenPage { id: u32, server: String },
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
    answer_with(Arc::clone(&ACCOUNTS), Arc::new(open_in_browser), request).await
}

/// Answers `request` with `accounts`, opening pages with `open`, on a thread that may
/// block.
async fn answer_with(accounts: Arc<Accounts>, open: Opener, request: Request) -> Reply {
    let id = match &request {
        Request::PlatformRecordings { id, .. }
        | Request::PlatformLink { id, .. }
        | Request::PlatformAccount { id, .. }
        | Request::PlatformSignIn { id, .. }
        | Request::PlatformSignOut { id, .. }
        | Request::PlatformOpenPage { id, .. } => *id,
    };
    tokio::task::spawn_blocking(move || answer_now(&accounts, &open, request))
        .await
        .unwrap_or_else(|_| error(Some(id), "asking the server failed"))
}

/// Where the app stands with `server`, as the window is told.
fn standing(id: u32, server: &str, standing: Result<Standing, ClientError>) -> Reply {
    match standing {
        Ok(standing) => Reply::Text(
            json!({"type": "platform_account", "id": id, "server": server, "standing": standing})
                .to_string(),
        ),
        Err(e) => error(Some(id), &e.to_string()),
    }
}

/// Answers `request`. Blocks.
fn answer_now(accounts: &Arc<Accounts>, open: &Opener, request: Request) -> Reply {
    match request {
        Request::PlatformOpenPage { id, server } => match accounts.standing(&server) {
            Ok(Standing::Waiting { page, .. }) => match open(&page) {
                Ok(()) => standing(id, &server, accounts.standing(&server)),
                Err(why) => error(Some(id), &format!("the sign-in page did not open: {why}")),
            },
            other => standing(id, &server, other),
        },
        Request::PlatformAccount { id, server } => {
            standing(id, &server, accounts.standing(&server))
        }
        Request::PlatformSignIn { id, server } => standing(id, &server, accounts.sign_in(&server)),
        Request::PlatformSignOut { id, server } => {
            standing(id, &server, accounts.sign_out(&server))
        }
        Request::PlatformRecordings {
            id,
            server,
            device_id,
            start,
            end,
        } => {
            let listed = (|| -> Result<_, ClientError> {
                let client = accounts.client(&server)?;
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
        } => match accounts
            .client(&server)
            .and_then(|client| client.stream_link(&recording))
        {
            Ok(link) => {
                accounts.link(&server, &link);
                Reply::Text(json!({"type": "platform_link", "id": id, "link": link}).to_string())
            }
            Err(e) => error(Some(id), &e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use disrupt_platform_api::stand_in::{Person, StandIn};
    use disrupt_platform_api::{Client, UploadRequest};
    use disrupt_platform_server::{Auth, Config, start};
    use serde_json::Value;

    use super::*;

    /// Accounts kept in memory, telling the reader of recordings as the engine's do.
    fn memory() -> Arc<Accounts> {
        Accounts::new(Box::new(MemoryVault::default()), reach())
    }

    /// An opener that opens nothing, keeping what it was asked to open.
    fn recorder() -> (Opener, Arc<std::sync::Mutex<Vec<String>>>) {
        let opened = Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = Arc::clone(&opened);
        let opener: Opener = Arc::new(move |url: &str| {
            kept.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(url.to_owned());
            Ok(())
        });
        (opener, opened)
    }

    /// Answers `request` as an engine of its own would, its accounts in memory.
    async fn ask(request: Request) -> Reply {
        answer_with(memory(), recorder().0, request).await
    }

    #[test]
    fn only_web_pages_should_be_opened_in_the_browser() {
        let refused = open_in_browser("file:///etc/passwd");

        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.contains("not a web page")),
            "{refused:?}"
        );
    }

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
    fn parse_should_take_the_requests_about_signing_in() {
        assert!(matches!(
            parse(r#"{"type":"platform_sign_in","id":9,"server":"http://a:4890"}"#),
            Some(Ok(Request::PlatformSignIn { id: 9, ref server })) if server == "http://a:4890"
        ));
        assert!(matches!(
            parse(r#"{"type":"platform_account","id":10,"server":"a"}"#),
            Some(Ok(Request::PlatformAccount { id: 10, .. }))
        ));
        assert!(matches!(
            parse(r#"{"type":"platform_sign_out","id":11,"server":"a"}"#),
            Some(Ok(Request::PlatformSignOut { id: 11, .. }))
        ));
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
            ask(Request::PlatformRecordings {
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
            ask(Request::PlatformRecordings {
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
            ask(Request::PlatformLink {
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

    /// Where `accounts` say the app stands with `server`, as the window is told, after
    /// a request of `kind`; pages it opens are kept in `opened`.
    async fn account_opening(
        accounts: &Arc<Accounts>,
        opener: &Opener,
        kind: &str,
        server: &str,
    ) -> Value {
        let request = parse(&json!({"type": kind, "id": 1, "server": server}).to_string());
        let Some(Ok(request)) = request else {
            panic!("{kind} not parsed");
        };
        json_of(answer_with(Arc::clone(accounts), Arc::clone(opener), request).await)
    }

    async fn account(accounts: &Arc<Accounts>, kind: &str, server: &str) -> Value {
        account_opening(accounts, &recorder().0, kind, server).await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_server_with_sign_in_should_be_signed_in_to_by_a_code_read_and_signed_out_of() {
        let stand_in = StandIn::start("org_robots");
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let running = start(Config {
            listen: "127.0.0.1:0".parse().unwrap_or_else(|_| unreachable!()),
            data: folder.path().to_owned(),
            bucket: Default::default(),
            auth: Some(Auth {
                url: stand_in.url.clone(),
                public_url: stand_in.url.clone(),
                issuer: stand_in.url.clone(),
                organization: "org_robots".into(),
            }),
            database: None,
            upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let server = running.url();
        let accounts = memory();

        let before = account(&accounts, "platform_account", &server).await;
        let refused = json_of(
            answer_with(
                Arc::clone(&accounts),
                recorder().0,
                Request::PlatformRecordings {
                    id: 2,
                    server: server.clone(),
                    device_id: None,
                    start: None,
                    end: None,
                },
            )
            .await,
        );
        let waiting = account(&accounts, "platform_sign_in", &server).await;
        let code = waiting["standing"]["code"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let (opener, opened) = recorder();
        account_opening(&accounts, &opener, "platform_open_page", &server).await;
        assert!(stand_in.approve(&code, &Person::new("ada", "admin")));
        let mut signed_in = Value::Null;
        for _ in 0..100 {
            signed_in = account(&accounts, "platform_account", &server).await;
            if signed_in["standing"]["state"] != "waiting" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        // A recording uploaded by a program with its own sign-in, then opened by the app.
        stand_in.api_key("dsp_rover", &Person::new("rover", "member"));
        let path = folder.path().join("drive.mcap");
        std::fs::write(&path, recording(1_764_000_000_000_000_000, 3))
            .unwrap_or_else(|e| panic!("{e}"));
        let address = server.clone();
        let uploaded = tokio::task::spawn_blocking(move || {
            Client::new(&address)
                .map(|c| {
                    c.signed_in_with(disrupt_platform_api::Credential::ApiKey("dsp_rover".into()))
                })
                .and_then(|c| {
                    c.upload(
                        &path,
                        &UploadRequest {
                            filename: "drive.mcap".into(),
                            device_name: Some("rover-1".into()),
                            ..UploadRequest::default()
                        },
                    )
                })
                .unwrap_or_else(|e| panic!("{e}"))
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let linked = json_of(
            answer_with(
                Arc::clone(&accounts),
                recorder().0,
                Request::PlatformLink {
                    id: 3,
                    server: server.clone(),
                    recording: uploaded.id,
                },
            )
            .await,
        );
        let link = linked["link"].as_str().unwrap_or("").to_owned();
        let read_link = link.clone();
        let read = tokio::task::spawn_blocking(move || {
            disrupt_files::Recording::open_url(&read_link, &disrupt_files::Http::default())
                .map(|r| r.messages(&disrupt_files::Topics::All, ..).count())
                .ok()
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        let out = account(&accounts, "platform_sign_out", &server).await;
        let after = tokio::task::spawn_blocking(move || {
            disrupt_files::Recording::open_url(&link, &disrupt_files::Http::default()).is_err()
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));
        running.stop().await;

        assert_eq!(before["type"], "platform_account");
        assert_eq!(
            before["standing"],
            json!({"state": "signed_out", "problem": null})
        );
        assert_eq!(refused["type"], "error");
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|m| m.contains("sign in first")),
            "{refused}"
        );
        assert_eq!(waiting["standing"]["state"], "waiting");
        assert_eq!(
            waiting["standing"]["page"],
            format!("{}/device?user_code={code}", stand_in.url)
        );
        assert_eq!(
            signed_in["standing"],
            json!({"state": "signed_in", "role": "admin", "email": "ada@example.com", "name": "ada", "problem": null})
        );
        assert_eq!(
            *opened
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            [format!("{}/device?user_code={code}", stand_in.url)]
        );
        assert_eq!(read, Some(3), "the recording read with the account's token");
        assert_eq!(
            out["standing"],
            json!({"state": "signed_out", "problem": null})
        );
        assert!(after, "read no more once signed out");
        assert_eq!(stand_in.sessions(), 0);
    }

    #[tokio::test]
    async fn a_server_without_sign_in_should_stand_open() {
        let folder = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let running = start(Config {
            listen: "127.0.0.1:0".parse().unwrap_or_else(|_| unreachable!()),
            data: folder.path().to_owned(),
            bucket: Default::default(),
            auth: None,
            database: None,
            upload_lifetime: disrupt_platform_server::UPLOAD_LIFETIME,
        })
        .await
        .unwrap_or_else(|e| panic!("{e}"));

        let said = account(&memory(), "platform_account", &running.url()).await;
        running.stop().await;

        assert_eq!(said["standing"], json!({"state": "open"}));
    }
}
