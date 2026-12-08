//! A server with sign-in, through a real socket: which requests it takes, by whose token
//! and role, and which it refuses and why. The sign-in service is stood in for by a
//! small server publishing one Ed25519 key, as Better Auth's `/api/auth/jwks` does, and
//! tokens are signed here with its private half.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

mod support;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use disrupt_platform_api::{ClientError, Credential, RecordingQuery, UploadRequest};
use disrupt_platform_server::{AUDIENCE, Auth, Bucket};
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};
use support::{Answer, SECOND, Server, T0, file, mcap_file, request};

const ORGANISATION: &str = "org_robots";
const KEY_ID: &str = "key-1";

fn enc(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// The API key the stand-in service takes, for a member.
const API_KEY: &str = "dsp_rover_key";

/// The sign-in service as the server sees it: its keys, at `/api/auth/jwks`; and as a
/// program does: a token for [`API_KEY`] at `/platform/token`.
struct Keys {
    pair: Arc<Ed25519KeyPair>,
    url: String,
    fetched: Arc<AtomicU64>,
    /// Tokens given.
    given: Arc<AtomicU64>,
}

impl Keys {
    fn publish() -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Arc::new(Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap());
        let document = json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "kid": KEY_ID,
            "x": enc(pair.public_key().as_ref()),
        }]})
        .to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let fetched = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&fetched);
        let given = Arc::new(AtomicU64::new(0));
        let giving = Arc::clone(&given);
        let signer = Arc::clone(&pair);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut first = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                reader.read_line(&mut first).unwrap();
                let mut api_key = None;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("x-api-key")
                    {
                        api_key = Some(value.trim().to_owned());
                    }
                }
                let token;
                let (status, body) = if first.starts_with("GET /api/auth/jwks ") {
                    counted.fetch_add(1, Ordering::SeqCst);
                    ("200 OK", document.as_str())
                } else if first.starts_with(&format!(
                    "POST /platform/token?organizationId={ORGANISATION} "
                )) {
                    if api_key.as_deref() == Some(API_KEY) {
                        giving.fetch_add(1, Ordering::SeqCst);
                        let claims = claims("apikey:key_1", "member", ORGANISATION, now() + 900);
                        token = json!({"token": signed(&signer, &claims), "expiresIn": 900})
                            .to_string();
                        ("200 OK", token.as_str())
                    } else {
                        (
                            "401 Unauthorized",
                            r#"{"error":"the API key is not one this sign-in gave"}"#,
                        )
                    }
                } else {
                    ("404 Not Found", "{}")
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self {
            pair,
            url,
            fetched,
            given,
        }
    }

    /// Sign-in as a program on another computer reaches it: at its own address.
    fn reachable(&self) -> Auth {
        Auth {
            public_url: self.url.clone(),
            ..self.auth()
        }
    }

    fn auth(&self) -> Auth {
        Auth {
            url: self.url.clone(),
            public_url: "https://sign-in.example.com".into(),
            issuer: "https://sign-in.example.com".into(),
            organization: ORGANISATION.into(),
        }
    }

    /// A token of `claims`, signed by the published key.
    fn sign(&self, claims: &Value) -> String {
        signed(&self.pair, claims)
    }

    /// A token for `user` in the organisation with `role`, good for fifteen minutes.
    fn token(&self, user: &str, role: &str) -> String {
        self.sign(&claims(user, role, ORGANISATION, now() + 900))
    }
}

/// A token of `claims`, signed by `pair`.
fn signed(pair: &Ed25519KeyPair, claims: &Value) -> String {
    let head = enc(json!({"alg": "EdDSA", "kid": KEY_ID, "typ": "JWT"})
        .to_string()
        .as_bytes());
    let body = enc(claims.to_string().as_bytes());
    let signature = pair.sign(format!("{head}.{body}").as_bytes());
    format!("{head}.{body}.{}", enc(signature.as_ref()))
}

fn claims(user: &str, role: &str, organisation: &str, expires: u64) -> Value {
    json!({
        "sub": user, "iss": "https://sign-in.example.com", "aud": AUDIENCE,
        "org": organisation, "role": role, "iat": now() - 5, "exp": expires,
    })
}

fn signed_in(keys: &Keys) -> Server {
    Server::start_on("127.0.0.1:0", Bucket::Folder, Some(keys.auth()))
}

fn ask(server: &Server, method: &str, path: &str, token: Option<&str>, body: &[u8]) -> Answer {
    let bearer = token.map(|t| format!("Bearer {t}"));
    let mut headers = vec![("Content-Type", "application/json")];
    if let Some(bearer) = &bearer {
        headers.push(("Authorization", bearer));
    }
    request(server.address, method, path, &headers, body)
}

/// Adds the device `rover-1` as `token`'s holder, answering its ID.
fn add_rover(server: &Server, token: &str) -> Answer {
    ask(
        server,
        "POST",
        "/v1/devices",
        Some(token),
        br#"{"name":"rover-1"}"#,
    )
}

/// Uploads a small recording as `token`'s holder, answering its ID.
fn upload(server: &Server, token: &str) -> String {
    let link = ask(
        server,
        "POST",
        "/v1/data/upload",
        Some(token),
        br#"{"filename":"drive.mcap","deviceName":"rover-1"}"#,
    );
    assert_eq!(link.status, 200, "{}", link.text());
    let link = link.json()["link"].as_str().unwrap().to_owned();
    let path = link
        .split_once("/v1/")
        .map(|(_, p)| format!("/v1/{p}"))
        .unwrap();
    let file = mcap_file(T0, 2, SECOND);
    // The upload's own link carries its permission: no token is sent with the file.
    let sent = request(server.address, "PUT", &path, &[], &file);
    assert_eq!(sent.status, 200, "{}", sent.text());
    sent.json()["id"].as_str().unwrap().to_owned()
}

#[test]
fn a_request_with_no_token_should_be_told_to_sign_in() {
    let keys = Keys::publish();
    let server = signed_in(&keys);

    let answer = ask(&server, "GET", "/v1/recordings", None, b"");

    assert_eq!(answer.status, 401, "{}", answer.text());
    assert_eq!(
        answer.headers.get("www-authenticate").map(String::as_str),
        Some("Bearer realm=\"disrupt-platform\"")
    );
    assert!(answer.text().contains("sign in"), "{}", answer.text());
}

#[test]
fn a_request_with_a_token_from_the_service_should_be_answered() {
    let keys = Keys::publish();
    let server = signed_in(&keys);

    let answer = ask(
        &server,
        "GET",
        "/v1/recordings",
        Some(&keys.token("usr_ada", "viewer")),
        b"",
    );

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json(), json!([]));
}

#[test]
fn an_expired_token_should_be_refused() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let expired = keys.sign(&claims("usr_ada", "admin", ORGANISATION, now() - 120));

    let answer = ask(&server, "GET", "/v1/recordings", Some(&expired), b"");

    assert_eq!(answer.status, 401, "{}", answer.text());
    assert!(answer.text().contains("expired"), "{}", answer.text());
}

#[test]
fn a_token_for_another_organisation_should_be_refused() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let elsewhere = keys.sign(&claims("usr_ada", "admin", "org_other", now() + 900));

    let answer = ask(&server, "GET", "/v1/recordings", Some(&elsewhere), b"");

    assert_eq!(answer.status, 403, "{}", answer.text());
    assert!(answer.text().contains("organisation"), "{}", answer.text());
}

#[test]
fn a_token_signed_by_a_key_the_service_never_published_should_be_refused() {
    let keys = Keys::publish();
    let impostor = Keys::publish();
    let server = signed_in(&keys);

    let answer = ask(
        &server,
        "GET",
        "/v1/recordings",
        Some(&impostor.token("usr_eve", "admin")),
        b"",
    );

    assert_eq!(answer.status, 401, "{}", answer.text());
}

#[test]
fn the_keys_should_be_fetched_once_for_many_requests() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let token = keys.token("usr_ada", "viewer");

    for _ in 0..5 {
        assert_eq!(
            ask(&server, "GET", "/v1/devices", Some(&token), b"").status,
            200
        );
    }

    assert_eq!(keys.fetched.load(Ordering::SeqCst), 1);
}

#[test]
fn a_viewer_should_read_but_not_add() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let viewer = keys.token("usr_vic", "viewer");

    let listed = ask(&server, "GET", "/v1/devices", Some(&viewer), b"");
    let added = add_rover(&server, &viewer);

    assert_eq!(listed.status, 200);
    assert_eq!(added.status, 403, "{}", added.text());
    assert!(added.text().contains("member"), "{}", added.text());
}

#[test]
fn a_member_should_add_and_upload_but_not_delete() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let member = keys.token("usr_mo", "member");

    assert_eq!(add_rover(&server, &member).status, 200);
    let id = upload(&server, &member);
    let deleted = ask(
        &server,
        "DELETE",
        &format!("/v1/recordings/{id}"),
        Some(&member),
        b"",
    );

    assert_eq!(deleted.status, 403, "{}", deleted.text());
    assert!(deleted.text().contains("admin"), "{}", deleted.text());
}

#[test]
fn an_admin_should_delete() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let admin = keys.token("usr_ann", "admin");
    let id = upload(&server, &admin);

    let deleted = ask(
        &server,
        "DELETE",
        &format!("/v1/recordings/{id}"),
        Some(&admin),
        b"",
    );

    assert_eq!(deleted.status, 200, "{}", deleted.text());
}

#[test]
fn a_recordings_bytes_should_need_a_token_too() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let member = keys.token("usr_mo", "member");
    let id = upload(&server, &member);
    let link = ask(
        &server,
        "POST",
        "/v1/data/stream",
        Some(&member),
        format!(r#"{{"recordingId":"{id}"}}"#).as_bytes(),
    );
    let link = link.json()["link"].as_str().unwrap().to_owned();
    let path = link
        .split_once("/v1/")
        .map(|(_, p)| format!("/v1/{p}"))
        .unwrap();

    let without = request(server.address, "GET", &path, &[("Range", "bytes=0-7")], b"");
    let bearer = format!("Bearer {member}");
    let with = request(
        server.address,
        "GET",
        &path,
        &[("Range", "bytes=0-7"), ("Authorization", &bearer)],
        b"",
    );

    assert_eq!(without.status, 401, "{}", without.text());
    assert_eq!(with.status, 206, "{}", with.text());
    assert_eq!(with.body, b"\x89MCAP0\r\n");
}

#[test]
fn where_to_sign_in_should_be_said_to_anyone() {
    let keys = Keys::publish();
    let server = signed_in(&keys);

    let answer = ask(&server, "GET", "/v1/sign-in", None, b"");

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.json(),
        json!({"signIn": "https://sign-in.example.com", "organization": ORGANISATION})
    );
}

#[test]
fn a_server_with_no_sign_in_should_say_it_has_none() {
    let server = Server::start();

    let answer = ask(&server, "GET", "/v1/sign-in", None, b"");

    assert_eq!(answer.json(), json!({"signIn": null, "organization": null}));
}

#[test]
fn a_server_with_sign_in_should_answer_under_any_host_name() {
    let keys = Keys::publish();
    let server = Server::start_on("0.0.0.0:0", Bucket::Folder, Some(keys.auth()));
    let bearer = format!("Bearer {}", keys.token("usr_ada", "viewer"));
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], server.address.port()));

    let answer = request(
        address,
        "GET",
        "/v1/devices",
        &[("Host", "platform.example.com"), ("Authorization", &bearer)],
        b"",
    );
    let no_token = request(
        address,
        "GET",
        "/v1/devices",
        &[("Host", "platform.example.com")],
        b"",
    );

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(no_token.status, 401, "{}", no_token.text());
}

#[test]
fn a_web_page_should_be_refused_even_signed_in() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let bearer = format!("Bearer {}", keys.token("usr_ada", "admin"));

    let answer = request(
        server.address,
        "GET",
        "/v1/recordings",
        &[
            ("Origin", "https://evil.example.com"),
            ("Authorization", &bearer),
        ],
        b"",
    );

    assert_eq!(answer.status, 403, "{}", answer.text());
}

#[test]
fn a_sign_in_service_that_cannot_be_reached_should_be_said_and_nothing_answered() {
    let keys = Keys::publish();
    let mut auth = keys.auth();
    // A port nothing listens on: bound, then let go.
    let gone = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    auth.url = format!("http://{gone}");
    let server = Server::start_on("127.0.0.1:0", Bucket::Folder, Some(auth));

    let answer = ask(
        &server,
        "GET",
        "/v1/recordings",
        Some(&keys.token("usr_ada", "admin")),
        b"",
    );

    assert_eq!(answer.status, 503, "{}", answer.text());
}

#[test]
fn the_audit_log_should_say_who_did_what_and_be_read_only_by_an_admin() {
    let keys = Keys::publish();
    let server = signed_in(&keys);
    let member = keys.token("usr_mo", "member");
    let admin = keys.token("usr_ann", "admin");
    assert_eq!(add_rover(&server, &member).status, 200);
    let id = upload(&server, &member);
    let streamed = ask(
        &server,
        "POST",
        "/v1/data/stream",
        Some(&admin),
        format!(r#"{{"recordingId":"{id}"}}"#).as_bytes(),
    );
    assert_eq!(streamed.status, 200);
    assert_eq!(
        ask(
            &server,
            "DELETE",
            &format!("/v1/recordings/{id}"),
            Some(&admin),
            b""
        )
        .status,
        200
    );

    let by_member = ask(&server, "GET", "/v1/audit-log", Some(&member), b"");
    let log = ask(&server, "GET", "/v1/audit-log", Some(&admin), b"");

    assert_eq!(by_member.status, 403, "{}", by_member.text());
    assert_eq!(log.status, 200, "{}", log.text());
    let entries: Vec<(String, String)> = log
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["actor"].as_str().unwrap().to_owned(),
                e["action"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let said = |actor: &str, action: &str| (actor.to_owned(), action.to_owned());
    assert_eq!(
        entries,
        [
            said("usr_mo", "device.add"),
            said("usr_mo", "recording.add"),
            said("usr_ann", "recording.stream"),
            said("usr_ann", "recording.delete"),
        ]
    );
}

#[test]
fn a_program_with_an_api_key_should_upload_and_list_through_the_client() {
    let keys = Keys::publish();
    let server = Server::start_on("127.0.0.1:0", Bucket::Folder, Some(keys.reachable()));
    let client = server
        .client()
        .signed_in_with(Credential::ApiKey(API_KEY.into()));
    let path = file(
        server.folder.path(),
        "drive.mcap",
        &mcap_file(T0, 2, SECOND),
    );

    let recording = client
        .upload(
            &path,
            &UploadRequest {
                filename: "drive.mcap".into(),
                device_name: Some("rover-1".into()),
                ..UploadRequest::default()
            },
        )
        .unwrap();
    let listed = client.recordings(&RecordingQuery::default()).unwrap();
    let devices = client.devices().unwrap();

    assert_eq!(listed, [recording]);
    assert_eq!(devices.len(), 1);
    // One token, kept for every request until it is about to expire.
    assert_eq!(keys.given.load(Ordering::SeqCst), 1);
}

#[test]
fn a_program_with_a_wrong_api_key_should_be_told_the_sign_in_refused_it() {
    let keys = Keys::publish();
    let server = Server::start_on("127.0.0.1:0", Bucket::Folder, Some(keys.reachable()));
    let client = server
        .client()
        .signed_in_with(Credential::ApiKey("dsp_wrong".into()));

    let refused = client.devices();

    assert!(
        matches!(&refused, Err(ClientError::Refused { status: 401, message, .. })
            if message.contains("the sign-in refused")),
        "{refused:?}"
    );
}

#[test]
fn a_program_without_a_credential_should_be_refused_by_a_server_with_sign_in() {
    let keys = Keys::publish();
    let server = Server::start_on("127.0.0.1:0", Bucket::Folder, Some(keys.reachable()));

    let refused = server.client().devices();

    assert!(
        matches!(&refused, Err(ClientError::Refused { status: 401, .. })),
        "{refused:?}"
    );
}
