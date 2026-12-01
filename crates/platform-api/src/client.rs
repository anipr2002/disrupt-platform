//! A blocking client of the API, for the app's engine and for tests and scripts.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::types::{
    ApiError, Device, Link, Recording, RecordingQuery, StreamRequest, Topic, TopicQuery,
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

/// A server, reached over HTTP. Every call blocks.
#[derive(Debug, Clone)]
pub struct Client {
    base: String,
    agent: ureq::Agent,
    uploads: ureq::Agent,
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
        })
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
        let response = self
            .agent
            .get(self.url(path))
            .query_pairs(query)
            .call()
            .map_err(|error| self.unreachable(&error))?;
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
        let response = self
            .agent
            .post(self.url(path))
            .header("Content-Type", "application/json")
            .send(json)
            .map_err(|error| self.unreachable(&error))?;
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
    /// (`POST /data/upload`), then sends the file there whole. Answers with the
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
