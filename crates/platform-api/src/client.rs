//! A blocking client of the API, for the app's engine and for tests and scripts.

use std::fs::File;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::types::{
    ApiError, Device, Link, Recording, RecordingQuery, SignIn, StreamRequest, Topic, TopicQuery,
    UploadRequest,
};

/// How long a request about the catalogue may take, from connecting to its last byte.
const ASK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long connecting may take; an upload itself may take as long as the file needs.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest answer read: two thousand recordings, or topics with their schemas.
const MOST_ANSWER: u64 = 64 << 20;

/// Why a request to a server came to nothing.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ClientError {
    /// The address is not one a server can be reached at.
    #[error("`{address}` is not a server's address: give one such as http://127.0.0.1:4890")]
    Address {
        /// The address as given.
        address: String,
    },
    /// Nothing answered, or the connection failed.
    #[error("nothing answers at {address}: {why}")]
    Unreachable {
        /// The server's address.
        address: String,
        /// What went wrong, as the connection said.
        why: String,
    },
    /// The server answered with an error.
    #[error("{address} refused: {message}")]
    Refused {
        /// The server's address.
        address: String,
        /// The HTTP status it answered with.
        status: u16,
        /// What it said was wrong.
        message: String,
    },
    /// The server's answer could not be read.
    #[error("{address} answered with something that is not the platform's API: {why}")]
    Malformed {
        /// The server's address.
        address: String,
        /// What could not be read.
        why: String,
    },
    /// A file to upload could not be read.
    #[error("cannot read {path}: {why}")]
    File {
        /// The file.
        path: String,
        /// What went wrong.
        why: String,
    },
}

/// `address` as a base URL: `http://` put in front when no scheme is given, and any
/// trailing `/` taken off. `None` for an address no server is reached at.
pub fn normalise_address(address: &str) -> Option<String> {
    let trimmed = address.trim();
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((scheme @ ("http" | "https"), rest)) => (scheme, rest),
        Some(_) => return None,
        None => ("http", trimmed),
    };
    let rest = rest.trim_end_matches('/');
    let host = rest.split('/').next().unwrap_or("");
    (!host.is_empty() && !rest.contains(char::is_whitespace)).then(|| format!("{scheme}://{rest}"))
}

/// What a client signs in to a server with sign-in by. Neither is ever printed.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    /// An organisation's API key, as its admin made it in the sign-in service.
    ApiKey(String),
    /// A session's token, such as a program signed in by a code typed elsewhere has.
    Session(String),
}

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ApiKey(_) => "ApiKey(…)",
            Self::Session(_) => "Session(…)",
        })
    }
}

/// A token for the server is asked for again this long before it expires.
const RENEW_BEFORE: Duration = Duration::from_secs(60);

/// The client ID the app signs in by, as the sign-in service knows it
/// (`apps/platform-auth`'s `DEVICE_CLIENT_ID`).
pub const DEVICE_CLIENT: &str = "disrupt-app";

/// A code to sign in by (RFC 8628), for a person to type on the sign-in service's page.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct DeviceCode {
    /// What the program asks for its session with; never shown.
    pub device_code: String,
    /// What the person types.
    pub user_code: String,
    /// The page they type it on.
    pub verification_uri: String,
    /// The same page with the code filled in, if the service gives one.
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    /// How long the code works, in seconds.
    pub expires_in: u64,
    /// How long to wait between asks, in seconds.
    #[serde(default = "five")]
    pub interval: u64,
}

fn five() -> u64 {
    5
}

/// What asking for a code's session answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePoll {
    /// Nobody has typed the code yet.
    Waiting,
    /// Asked too often: wait longer between asks.
    SlowDown,
    /// Let in: the session, to sign in with from now on.
    SignedIn(Credential),
    /// The person refused it.
    Refused,
    /// The code expired, or was never one the service gave.
    Expired,
}

/// Who a credential signs in as, as the sign-in service says when it gives a token.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Holder {
    /// Their role in the server's organisation: `viewer`, `member` or `admin`.
    pub role: String,
    /// Their email, for a person; none for an API key.
    pub email: Option<String>,
    /// Their name, or an API key's.
    pub name: Option<String>,
}

/// A token held: the token, when to renew it, and who it is for.
#[derive(Debug)]
struct Held {
    token: String,
    renew_at: Instant,
    holder: Holder,
}

/// The token for the server a credential was exchanged for, and when to renew it.
#[derive(Debug)]
struct Tokens {
    credential: Credential,
    held: Mutex<Option<Held>>,
}

/// A server, reached over HTTP. Every call blocks.
#[derive(Debug, Clone)]
pub struct Client {
    base: String,
    agent: ureq::Agent,
    uploads: ureq::Agent,
    signed_in: Option<Arc<Tokens>>,
}

impl Client {
    /// The server at `address`, such as `http://127.0.0.1:4890`; nothing is sent yet.
    pub fn new(address: &str) -> Result<Self, ClientError> {
        let base = normalise_address(address).ok_or_else(|| ClientError::Address {
            address: address.to_owned(),
        })?;
        let agent = |global: Option<Duration>| -> ureq::Agent {
            ureq::Agent::config_builder()
                .timeout_global(global)
                .timeout_connect(Some(CONNECT_TIMEOUT))
                .http_status_as_error(false)
                .build()
                .into()
        };
        Ok(Self {
            base,
            agent: agent(Some(ASK_TIMEOUT)),
            uploads: agent(None),
            signed_in: None,
        })
    }

    /// The same server, asked as whoever `credential` signs in: each request carries a
    /// token for the server, which the sign-in service the server names
    /// (`GET /v1/sign-in`) gives for the credential, renewed before it expires.
    #[must_use]
    pub fn signed_in_with(mut self, credential: Credential) -> Self {
        self.signed_in = Some(Arc::new(Tokens {
            credential,
            held: Mutex::new(None),
        }));
        self
    }

    /// Where to sign in to the server, or that it has no sign-in (`GET /v1/sign-in`).
    pub fn sign_in(&self) -> Result<SignIn, ClientError> {
        let response = self
            .agent
            .get(self.url("/sign-in"))
            .call()
            .map_err(|error| self.unreachable(&error))?;
        self.read(response)
    }

    /// The token requests carry, asked for when there is none or it is about to expire.
    fn token(&self) -> Result<Option<String>, ClientError> {
        let Some(tokens) = &self.signed_in else {
            return Ok(None);
        };
        let mut held = tokens.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Held {
            token, renew_at, ..
        }) = &*held
            && Instant::now() < *renew_at
        {
            return Ok(Some(token.clone()));
        }
        let sign_in = self.sign_in()?;
        let (Some(service), Some(organization)) = (sign_in.sign_in, sign_in.organization) else {
            return Err(ClientError::Refused {
                address: self.base.clone(),
                status: 400,
                message: "this server has no sign-in, so it answers only programs on its own computer, signed in or not".into(),
            });
        };
        let url = format!(
            "{}/platform/token?organizationId={}",
            service.trim_end_matches('/'),
            encode(&organization)
        );
        let request = self.agent.post(&url);
        let request = match &tokens.credential {
            Credential::ApiKey(key) => request.header("x-api-key", key),
            Credential::Session(session) => {
                request.header("Authorization", &format!("Bearer {session}"))
            }
        };
        let response = request
            .send_empty()
            .map_err(|error| ClientError::Unreachable {
                address: service.clone(),
                why: error.to_string(),
            })?;
        let given: Given = self.read(response).map_err(|error| match error {
            ClientError::Refused {
                status, message, ..
            } => ClientError::Refused {
                address: service.clone(),
                status,
                message: format!("the sign-in refused: {message}"),
            },
            other => other,
        })?;
        // Renewed a minute early, or halfway through a token that lasts less than two.
        let lasts = Duration::from_secs(given.expires_in);
        let lasts = lasts
            .checked_sub(RENEW_BEFORE)
            .filter(|left| *left >= RENEW_BEFORE)
            .unwrap_or(lasts / 2);
        *held = Some(Held {
            token: given.token.clone(),
            renew_at: Instant::now() + lasts,
            holder: Holder {
                role: given.role.unwrap_or_default(),
                email: given.email,
                name: given.name,
            },
        });
        Ok(Some(given.token))
    }

    /// The token requests carry, for a reader of the server's recordings to send as
    /// `Authorization: Bearer`; renewed when `refused` is the one held, unless another
    /// renewed it already. `None` when the client is not signed in.
    pub fn bearer(&self, refused: Option<&str>) -> Result<Option<String>, ClientError> {
        if let (Some(refused), Some(tokens)) = (refused, &self.signed_in) {
            let mut held = tokens.held.lock().unwrap_or_else(PoisonError::into_inner);
            if held.as_ref().is_some_and(|held| held.token == refused) {
                *held = None;
            }
        }
        self.token()
    }

    /// Who the client is signed in as, asking for a token if none is held; `None` when
    /// it is not signed in.
    pub fn holder(&self) -> Result<Option<Holder>, ClientError> {
        self.token()?;
        Ok(self.signed_in.as_ref().and_then(|tokens| {
            let held = tokens.held.lock().unwrap_or_else(PoisonError::into_inner);
            held.as_ref().map(|held| held.holder.clone())
        }))
    }

    /// The sign-in service the server names, or why there is none.
    fn service(&self) -> Result<String, ClientError> {
        let sign_in = self.sign_in()?;
        sign_in
            .sign_in
            .map(|s| s.trim_end_matches('/').to_owned())
            .ok_or_else(|| ClientError::Refused {
                address: self.base.clone(),
                status: 400,
                message:
                    "this server has no sign-in, so it answers only programs on its own computer"
                        .into(),
            })
    }

    /// Asks the server's sign-in service for a code to sign in by (RFC 8628's device
    /// authorization). Answers the service's address and the code.
    pub fn device_code(&self) -> Result<(String, DeviceCode), ClientError> {
        let service = self.service()?;
        let response = self
            .agent
            .post(&format!("{service}/api/auth/device/code"))
            .header("Origin", &service)
            .header("Content-Type", "application/json")
            .send(&serde_json::json!({ "client_id": DEVICE_CLIENT }).to_string())
            .map_err(|error| ClientError::Unreachable {
                address: service.clone(),
                why: error.to_string(),
            })?;
        let code = self.read_from(&service, response)?;
        Ok((service, code))
    }

    /// Asks the sign-in service at `service` whether the code `device_code` was let in,
    /// once: call it again after [`DeviceCode::interval`] while it answers
    /// [`DevicePoll::Waiting`].
    pub fn device_poll(&self, service: &str, device_code: &str) -> Result<DevicePoll, ClientError> {
        let body = serde_json::json!({
            "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
            "device_code": device_code,
            "client_id": DEVICE_CLIENT,
        });
        let response = self
            .agent
            .post(&format!("{service}/api/auth/device/token"))
            .header("Origin", service)
            .header("Content-Type", "application/json")
            .send(&body.to_string())
            .map_err(|error| ClientError::Unreachable {
                address: service.to_owned(),
                why: error.to_string(),
            })?;
        if response.status().as_u16() == 400 {
            #[derive(serde::Deserialize)]
            struct Refusal {
                error: String,
            }
            let refusal: Refusal = self.read_any(service, response)?;
            return match refusal.error.as_str() {
                "authorization_pending" => Ok(DevicePoll::Waiting),
                "slow_down" => Ok(DevicePoll::SlowDown),
                "access_denied" => Ok(DevicePoll::Refused),
                "expired_token" | "invalid_grant" => Ok(DevicePoll::Expired),
                other => Err(ClientError::Refused {
                    address: service.to_owned(),
                    status: 400,
                    message: format!("the sign-in refused the code: {other}"),
                }),
            };
        }
        #[derive(serde::Deserialize)]
        struct Session {
            access_token: String,
        }
        let session: Session = self.read_from(service, response)?;
        Ok(DevicePoll::SignedIn(Credential::Session(
            session.access_token,
        )))
    }

    /// Ends the client's session at the server's sign-in service, so its token works no
    /// more, and forgets the token held. Nothing is sent for an API key, which only its
    /// organisation's admin revokes.
    pub fn sign_out(&self) -> Result<(), ClientError> {
        self.forget_token();
        let Some(Credential::Session(session)) = self.signed_in.as_ref().map(|t| &t.credential)
        else {
            return Ok(());
        };
        let service = self.service()?;
        let response = self
            .agent
            .post(&format!("{service}/api/auth/sign-out"))
            .header("Origin", &service)
            .header("Authorization", &format!("Bearer {session}"))
            .header("Content-Type", "application/json")
            .send("{}")
            .map_err(|error| ClientError::Unreachable {
                address: service.clone(),
                why: error.to_string(),
            })?;
        let _: serde_json::Value = self.read_from(&service, response)?;
        Ok(())
    }

    /// Reads an answer from `address`, which is not the server: `T` from a success, its
    /// reason from a failure.
    fn read_from<T: DeserializeOwned>(
        &self,
        address: &str,
        response: ureq::http::Response<ureq::Body>,
    ) -> Result<T, ClientError> {
        self.read(response).map_err(|error| match error {
            ClientError::Refused {
                status, message, ..
            } => ClientError::Refused {
                address: address.to_owned(),
                status,
                message,
            },
            ClientError::Malformed { why, .. } => ClientError::Malformed {
                address: address.to_owned(),
                why,
            },
            other => other,
        })
    }

    /// Reads `T` from an answer from `address`, whatever its status.
    fn read_any<T: DeserializeOwned>(
        &self,
        address: &str,
        mut response: ureq::http::Response<ureq::Body>,
    ) -> Result<T, ClientError> {
        let text = response
            .body_mut()
            .with_config()
            .limit(MOST_ANSWER)
            .read_to_string()
            .map_err(|error| ClientError::Unreachable {
                address: address.to_owned(),
                why: error.to_string(),
            })?;
        serde_json::from_str(&text).map_err(|error| ClientError::Malformed {
            address: address.to_owned(),
            why: error.to_string(),
        })
    }

    /// Forgets the token held, so the next request asks for another.
    fn forget_token(&self) {
        if let Some(tokens) = &self.signed_in {
            *tokens.held.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// Sends what `make` makes with the token, if signed in; once again with a new token
    /// if the server refuses the one held, which it does once the sign-in's keys change.
    fn send(
        &self,
        make: impl Fn(Option<&str>) -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<ureq::http::Response<ureq::Body>, ClientError> {
        let token = self.token()?;
        let response = make(token.as_deref()).map_err(|error| self.unreachable(&error))?;
        if response.status().as_u16() != 401 || token.is_none() {
            return Ok(response);
        }
        self.forget_token();
        let token = self.token()?;
        make(token.as_deref()).map_err(|error| self.unreachable(&error))
    }

    /// The server's address, as requests are sent to it.
    pub fn address(&self) -> &str {
        &self.base
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1{path}", self.base)
    }

    fn unreachable(&self, error: &ureq::Error) -> ClientError {
        ClientError::Unreachable {
            address: self.base.clone(),
            why: error.to_string(),
        }
    }

    /// Reads an answer: `T` from a success, the server's reason from a failure.
    fn read<T: DeserializeOwned>(
        &self,
        mut response: ureq::http::Response<ureq::Body>,
    ) -> Result<T, ClientError> {
        let status = response.status().as_u16();
        let text = response
            .body_mut()
            .with_config()
            .limit(MOST_ANSWER)
            .read_to_string()
            .map_err(|error| self.unreachable(&error))?;
        if !(200..300).contains(&status) {
            let message = serde_json::from_str::<ApiError>(&text)
                .map(|error| error.error)
                .unwrap_or_else(|_| format!("it answered {status}"));
            return Err(ClientError::Refused {
                address: self.base.clone(),
                status,
                message,
            });
        }
        serde_json::from_str(&text).map_err(|error| ClientError::Malformed {
            address: self.base.clone(),
            why: error.to_string(),
        })
    }

    fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: Vec<(&'static str, String)>,
    ) -> Result<T, ClientError> {
        let response = self.send(|token| {
            let request = self.agent.get(self.url(path)).query_pairs(query.clone());
            match token {
                Some(token) => request
                    .header("Authorization", &format!("Bearer {token}"))
                    .call(),
                None => request.call(),
            }
        })?;
        self.read(response)
    }

    fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<T, ClientError> {
        let json = serde_json::to_string(body).map_err(|error| ClientError::Malformed {
            address: self.base.clone(),
            why: error.to_string(),
        })?;
        let response = self.send(|token| {
            let request = self
                .agent
                .post(self.url(path))
                .header("Content-Type", "application/json");
            match token {
                Some(token) => request
                    .header("Authorization", &format!("Bearer {token}"))
                    .send(&json),
                None => request.send(&json),
            }
        })?;
        self.read(response)
    }

    /// The recordings `query` asks for (`GET /recordings`).
    pub fn recordings(&self, query: &RecordingQuery) -> Result<Vec<Recording>, ClientError> {
        self.get("/recordings", query.pairs())
    }

    /// One recording, by its key or ID (`GET /recordings/{keyOrId}`).
    pub fn recording(&self, key_or_id: &str) -> Result<Recording, ClientError> {
        self.get(&format!("/recordings/{}", encode(key_or_id)), Vec::new())
    }

    /// Every device (`GET /devices`).
    pub fn devices(&self) -> Result<Vec<Device>, ClientError> {
        self.get("/devices", Vec::new())
    }

    /// The topics `query` asks for (`GET /data/topics`).
    pub fn topics(&self, query: &TopicQuery) -> Result<Vec<Topic>, ClientError> {
        self.get("/data/topics", query.pairs())
    }

    /// Where the recording `recording_id` is read from, by range requests
    /// (`POST /data/stream`).
    pub fn stream_link(&self, recording_id: &str) -> Result<String, ClientError> {
        let link: Link = self.post(
            "/data/stream",
            &StreamRequest {
                recording_id: Some(recording_id.to_owned()),
                ..StreamRequest::default()
            },
        )?;
        Ok(link.link)
    }

    /// Uploads the file at `path` as `request` describes it: asks for a link
    /// (`POST /data/upload`), then sends the file there whole, with no token: the link
    /// is the permission. Answers with the
    /// recording once the server has read its summary.
    pub fn upload(&self, path: &Path, request: &UploadRequest) -> Result<Recording, ClientError> {
        let file = File::open(path).map_err(|error| ClientError::File {
            path: path.display().to_string(),
            why: error.to_string(),
        })?;
        let link: Link = self.post("/data/upload", request)?;
        let response = self
            .uploads
            .put(&link.link)
            .header("Content-Type", "application/octet-stream")
            .send(file)
            .map_err(|error| self.unreachable(&error))?;
        self.read(response)
    }
}

/// What the sign-in service gives for a credential.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Given {
    token: String,
    expires_in: u64,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// A path segment, with what would end or split it percent-encoded.
fn encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_without_a_scheme_should_be_reached_over_http() {
        assert_eq!(
            normalise_address(" 127.0.0.1:4890/ ").as_deref(),
            Some("http://127.0.0.1:4890")
        );
    }

    #[test]
    fn an_address_with_a_scheme_should_keep_it() {
        assert_eq!(
            normalise_address("https://data.example.org/").as_deref(),
            Some("https://data.example.org")
        );
    }

    #[test]
    fn an_address_that_is_not_http_should_be_refused() {
        assert_eq!(
            [
                normalise_address("ws://127.0.0.1:8765"),
                normalise_address(""),
                normalise_address("http://"),
                normalise_address("http://my server"),
            ],
            [None, None, None, None]
        );
    }

    #[test]
    fn a_segment_should_be_percent_encoded_where_it_would_split_a_path() {
        assert_eq!(encode("run 1/a?b"), "run%201%2Fa%3Fb");
        assert_eq!(encode("rec_0dHYwkGj9g7eA9DE"), "rec_0dHYwkGj9g7eA9DE");
    }

    #[test]
    fn a_server_that_is_not_there_should_be_said_to_be_unreachable() {
        // A port bound and let go is one nothing listens on.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|listener| listener.local_addr())
            .map(|address| address.port())
            .unwrap_or(9);
        let client = Client::new(&format!("127.0.0.1:{port}"));

        let answer = client.map(|client| client.devices());

        assert!(
            matches!(answer, Ok(Err(ClientError::Unreachable { .. }))),
            "{answer:?}"
        );
    }
}
