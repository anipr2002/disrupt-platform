//! A stand-in for the platform's sign-in service (`apps/platform-auth`), for tests of
//! what signs in to it: the server, the client and the engine. It answers what Better
//! Auth and the service's own routes answer, on a port of its own on this computer's
//! loopback, with what a test sets up in place of people and passwords:
//!
//! - `GET /api/auth/jwks`: one Ed25519 key, which signs every token it gives;
//! - `POST /api/auth/device/code` and `/api/auth/device/token`: signing in by a code
//!   (RFC 8628), the code let in or refused by the test ([`StandIn::approve`]);
//! - `POST /platform/token?organizationId=`: a token for the platform's server, for a
//!   session (`Authorization: Bearer`) or an API key (`x-api-key`);
//! - `POST /api/auth/sign-out`: a session ended.
//!
//! Only for tests: built with the `stand-in` feature.

#![allow(
    clippy::expect_used,
    clippy::missing_panics_doc,
    reason = "a stand-in for tests, which fails loudly"
)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{Value, json};

/// The audience of the platform's tokens, as its server checks them.
pub const AUDIENCE: &str = "disrupt-platform";
/// The key's ID in the published keys.
const KEY_ID: &str = "stand-in-key";

/// Someone the stand-in signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Their ID, the tokens' `sub`.
    pub id: String,
    /// Their email.
    pub email: String,
    /// Their name.
    pub name: String,
    /// Their role in the organisation: `viewer`, `member` or `admin`.
    pub role: String,
}

impl Person {
    /// Someone called `name`, at `name@example.com`, with `role`.
    pub fn new(name: &str, role: &str) -> Self {
        Self {
            id: format!("user_{name}"),
            email: format!("{name}@example.com"),
            name: name.to_owned(),
            role: role.to_owned(),
        }
    }
}

/// A code shown to sign in by, and what became of it.
#[derive(Debug)]
struct Code {
    device_code: String,
    user_code: String,
    let_in: Option<Person>,
    refused: bool,
    /// Whether its session was given, after which it is no more.
    used: bool,
    expires: Instant,
}

#[derive(Debug, Default)]
struct State {
    codes: Vec<Code>,
    sessions: HashMap<String, Person>,
    api_keys: HashMap<String, Person>,
    next: u64,
    /// Platform tokens given.
    given: u64,
    /// Polls of a code's token.
    polls: u64,
    /// How long platform tokens last, in seconds.
    lifetime: u64,
}

/// A running stand-in. It stops when the test process ends.
pub struct StandIn {
    /// Where it listens, such as `http://127.0.0.1:50123`; also its tokens' issuer.
    pub url: String,
    /// The one organisation it knows.
    pub organization: String,
    pair: Arc<Ed25519KeyPair>,
    state: Arc<Mutex<State>>,
}

fn encoded(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl StandIn {
    /// Starts one for the organisation `organization`.
    pub fn start(organization: &str) -> Self {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("a key");
        let pair = Arc::new(Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("a key"));
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let state = Arc::new(Mutex::new(State {
            lifetime: 900,
            ..State::default()
        }));
        let stand_in = Self {
            url,
            organization: organization.to_owned(),
            pair,
            state,
        };
        let shared = stand_in.shared();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let shared = shared.clone();
                std::thread::spawn(move || shared.answer(stream));
            }
        });
        stand_in
    }

    fn shared(&self) -> Shared {
        Shared {
            url: self.url.clone(),
            organization: self.organization.clone(),
            pair: Arc::clone(&self.pair),
            state: Arc::clone(&self.state),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets in the code `user_code` as `person`, as they would on the device page.
    /// Answers whether such a code was waiting.
    pub fn approve(&self, user_code: &str, person: &Person) -> bool {
        let mut state = self.state();
        let Some(code) = state.codes.iter_mut().find(|c| c.user_code == user_code) else {
            return false;
        };
        code.let_in = Some(person.clone());
        true
    }

    /// Refuses the code `user_code`, as someone would who did not ask for it.
    pub fn refuse(&self, user_code: &str) {
        if let Some(code) = self
            .state()
            .codes
            .iter_mut()
            .find(|c| c.user_code == user_code)
        {
            code.refused = true;
        }
    }

    /// The codes shown so far, oldest first, whatever became of them.
    pub fn codes(&self) -> Vec<String> {
        self.state()
            .codes
            .iter()
            .map(|c| c.user_code.clone())
            .collect()
    }

    /// Ends every session, as an admin who revokes them does.
    pub fn end_sessions(&self) {
        self.state().sessions.clear();
    }

    /// How many sessions are open.
    pub fn sessions(&self) -> usize {
        self.state().sessions.len()
    }

    /// An API key for `person`, named after them.
    pub fn api_key(&self, key: &str, person: &Person) {
        self.state().api_keys.insert(key.to_owned(), person.clone());
    }

    /// How many platform tokens it has given.
    pub fn given(&self) -> u64 {
        self.state().given
    }

    /// Platform tokens last `seconds` from now on.
    pub fn token_lifetime(&self, seconds: u64) {
        self.state().lifetime = seconds;
    }

    /// A platform token for `person`, lasting `seconds`, signed by the published key.
    pub fn token(&self, person: &Person, seconds: u64) -> String {
        self.shared().token(person, seconds)
    }
}

/// What every connection shares.
#[derive(Clone)]
struct Shared {
    url: String,
    organization: String,
    pair: Arc<Ed25519KeyPair>,
    state: Arc<Mutex<State>>,
}

/// A request, as read.
struct Asked {
    line: String,
    headers: HashMap<String, String>,
    body: Value,
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 || header == "\r\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).ok()?;
    Some(Asked {
        line: line.trim().to_owned(),
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    })
}

impl Shared {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn token(&self, person: &Person, seconds: u64) -> String {
        // Each token its own, as two given in the same second would otherwise be.
        let jti = {
            let mut state = self.state();
            state.next += 1;
            state.next
        };
        let head = encoded(
            json!({"alg": "EdDSA", "kid": KEY_ID, "typ": "JWT"})
                .to_string()
                .as_bytes(),
        );
        let now = now();
        let claims = json!({
            "sub": person.id, "iss": self.url, "aud": AUDIENCE, "org": self.organization,
            "role": person.role, "iat": now.saturating_sub(5), "exp": now + seconds,
            "jti": jti.to_string(),
        });
        let body = encoded(claims.to_string().as_bytes());
        let signature = self.pair.sign(format!("{head}.{body}").as_bytes());
        format!("{head}.{body}.{}", encoded(signature.as_ref()))
    }

    fn answer(&self, mut stream: TcpStream) {
        let Some(asked) = read(&stream) else { return };
        let (status, body) = self.route(&asked);
        let body = body.to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    }

    fn route(&self, asked: &Asked) -> (&'static str, Value) {
        let bearer = asked
            .headers
            .get("authorization")
            .and_then(|a| a.strip_prefix("Bearer "))
            .map(str::to_owned);
        let mut parts = asked.line.split(' ');
        let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let pending = |error: &str| ("400 Bad Request", json!({"error": error}));
        match (method, path) {
            ("GET", "/api/auth/jwks") => (
                "200 OK",
                json!({"keys": [{
                    "kty": "OKP", "crv": "Ed25519", "alg": "EdDSA", "kid": KEY_ID,
                    "x": encoded(self.pair.public_key().as_ref()),
                }]}),
            ),
            ("POST", "/api/auth/device/code") => {
                if asked.body["client_id"] != "disrupt-app" {
                    return pending("invalid_client");
                }
                let mut state = self.state();
                state.next += 1;
                let n = state.next;
                let user_code = format!("CODE{n:04}");
                state.codes.push(Code {
                    device_code: format!("device-{n}"),
                    user_code: user_code.clone(),
                    let_in: None,
                    refused: false,
                    used: false,
                    expires: Instant::now() + Duration::from_secs(600),
                });
                (
                    "200 OK",
                    json!({
                        "device_code": format!("device-{n}"),
                        "user_code": user_code,
                        "verification_uri": format!("{}/device", self.url),
                        "verification_uri_complete":
                            format!("{}/device?user_code={user_code}", self.url),
                        "expires_in": 600,
                        "interval": 0,
                    }),
                )
            }
            ("POST", "/api/auth/device/token") => {
                if asked.body["client_id"] != "disrupt-app"
                    || asked.body["grant_type"] != "urn:ietf:params:oauth:grant-type:device_code"
                {
                    return pending("invalid_request");
                }
                let mut state = self.state();
                state.polls += 1;
                let Some(at) = state
                    .codes
                    .iter()
                    .position(|c| !c.used && asked.body["device_code"] == c.device_code.as_str())
                else {
                    return pending("invalid_grant");
                };
                let code = &state.codes[at];
                if code.expires < Instant::now() {
                    return pending("expired_token");
                }
                if code.refused {
                    return pending("access_denied");
                }
                let Some(person) = code.let_in.clone() else {
                    return pending("authorization_pending");
                };
                state.codes[at].used = true;
                state.next += 1;
                let session = format!("session-{}", state.next);
                state.sessions.insert(session.clone(), person);
                (
                    "200 OK",
                    json!({"access_token": session, "token_type": "Bearer", "expires_in": 604_800}),
                )
            }
            ("POST", "/api/auth/sign-out") => {
                let ended = bearer.and_then(|b| self.state().sessions.remove(&b));
                ("200 OK", json!({"success": ended.is_some()}))
            }
            ("POST", path) if path.starts_with("/platform/token") => {
                let organization = path
                    .split_once("organizationId=")
                    .map_or("", |(_, o)| o.split('&').next().unwrap_or(""));
                let mut state = self.state();
                let (person, by_key) = match (asked.headers.get("x-api-key"), &bearer) {
                    (Some(key), _) => (state.api_keys.get(key).cloned(), true),
                    (None, Some(session)) => (state.sessions.get(session).cloned(), false),
                    (None, None) => (None, false),
                };
                let Some(person) = person else {
                    return (
                        "401 Unauthorized",
                        json!({"error": "sign in first: send a session's token as Authorization: Bearer"}),
                    );
                };
                if organization != self.organization {
                    return (
                        "403 Forbidden",
                        json!({"error": "you are not a member of that organisation"}),
                    );
                }
                state.given += 1;
                let lifetime = state.lifetime;
                drop(state);
                let (email, name) = if by_key {
                    (Value::Null, json!(person.name))
                } else {
                    (json!(person.email), json!(person.name))
                };
                (
                    "200 OK",
                    json!({
                        "token": self.token(&person, lifetime), "expiresIn": lifetime,
                        "role": person.role, "email": email, "name": name,
                    }),
                )
            }
            _ => ("404 Not Found", json!({"error": "no such route"})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_should_be_encoded_as_base64url_without_padding() {
        assert_eq!(
            [
                encoded(b""),
                encoded(b"f"),
                encoded(b"fo"),
                encoded(b"foo"),
                encoded(&[0xfb, 0xff])
            ],
            ["", "Zg", "Zm8", "Zm9v", "-_8"]
        );
    }
}
