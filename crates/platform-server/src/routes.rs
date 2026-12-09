//! The API's routes, under `/v1` as Foxglove's are:
//!
//! | Route | What it does |
//! |---|---|
//! | `GET /v1/recordings` | Lists recordings, by device, time, topic and file name |
//! | `GET /v1/recordings/{keyOrId}` | One recording |
//! | `DELETE /v1/recordings/{keyOrId}` | Deletes a recording and its file |
//! | `GET`, `HEAD /v1/recordings/{id}/bytes/{name}` | The recording's file, by range; `name` is the file's, for whoever reads the URL. From an S3 bucket, a GET is sent on to the store by a presigned link (`307`), so the bytes never pass through the server |
//! | `GET /v1/recordings/{id}/indexes` | The recording's message indexes, kept as one object beside it at upload (`src/extract.rs`), sent on to an S3 store the same way |
//! | `GET /v1/devices`, `POST /v1/devices`, `GET /v1/devices/{nameOrId}` | Devices |
//! | `GET /v1/data/topics` | Topics of a recording, or of a device's recordings over a time |
//! | `POST /v1/data/upload` | A link to send a file to |
//! | `PUT /v1/data/upload/{token}` | The file, whole; answered once it is a recording |
//! | `POST /v1/data/stream` | Where a recording is read from, by range: its `bytes`, the same link each time; from an S3 bucket with where its message indexes are as `#disrupt-index=` |
//!
//! | `GET /v1/sign-in` | Where to sign in, or that there is no sign-in |
//! | `GET /v1/audit-log` | What has been done, oldest first, for admins |
//!
//! With no sign-in, the server answers only programs on its own computer: a request
//! must name a loopback host (so a web page cannot reach it under another name) and
//! carry no `Origin` (so a web page cannot reach it at all), and anyone may do anything.
//!
//! With sign-in, the host may be any, but every request must carry a token from the
//! sign-in service (`Authorization: Bearer`) with a role that allows it ([`needs`]),
//! except `GET /v1/sign-in` and an upload's `PUT`, whose token was given only to a
//! member. `Origin` is still refused. A recording's bytes and indexes need a token too,
//! so a link to them is no use to anyone not signed in.

use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;

use crate::auth::{Caller, Gate, Role};
use bytes::Bytes;
use disrupt_platform_api::{
    ApiError, AuditEntry, Device, DeviceSummary, ImportStatus, Link, MOST_LISTED, NewDevice,
    Recording, SignIn, StreamRequest, Topic, UploadRequest,
};
use disrupt_platform_catalogue::{
    Catalogue, CatalogueError, DeviceFilter, DeviceRow, NewRecording, RecordingFilter,
    RecordingRow, Sort, TopicFilter, action, fresh_id,
};
use futures_util::StreamExt;
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, Full, Limited, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{
    ACCEPT_RANGES, AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, HOST,
    HeaderValue, LOCATION, ORIGIN, RANGE, WWW_AUTHENTICATE,
};
use hyper::{Method, Request, Response, StatusCode};
use object_store::buffered::BufWriter;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;

use crate::extract::Walker;
use crate::index::{self, IndexError, MAGIC};
use crate::range::{Wanted, wanted};
use crate::time;

/// A response's body: whole, empty or streamed.
pub(crate) type Body = UnsyncBoxBody<Bytes, std::io::Error>;

/// The longest JSON body taken.
const MOST_JSON: usize = 1 << 20;
/// A range up to this long is read in one go; a longer one is streamed in pieces of
/// [`PIECE`], so a request for a whole large file holds little in memory.
const ONE_READ: u64 = 8 << 20;
/// What a long range is streamed in.
const PIECE: u64 = 4 << 20;
/// How many ranges of an answer of several are read from the bucket at once.
const PARTS_AT_ONCE: usize = 16;

/// What every request reaches.
pub(crate) struct Shared {
    pub(crate) catalogue: Mutex<Catalogue>,
    pub(crate) bucket: Arc<dyn ObjectStore>,
    /// Links straight to the bucket's objects, where it gives them.
    pub(crate) links: crate::bucket::Opened,
    /// Where the server listens, for links when a request names no host.
    pub(crate) address: String,
    /// Checks sign-ins, when the server has them.
    pub(crate) gate: Option<Gate>,
    /// How long an upload link works after it is given out.
    pub(crate) upload_lifetime: std::time::Duration,
}

/// A request refused or failed, with its status and why.
#[derive(Debug)]
struct Failure {
    status: StatusCode,
    message: String,
    /// Whether signing in (again) would help, said in `WWW-Authenticate`.
    sign_in: bool,
}

impl Failure {
    fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            sign_in: false,
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }
}

impl From<CatalogueError> for Failure {
    fn from(error: CatalogueError) -> Self {
        let status = match &error {
            CatalogueError::Invalid(_) => StatusCode::BAD_REQUEST,
            CatalogueError::NotFound { .. } => StatusCode::NOT_FOUND,
            CatalogueError::Conflict(_) => StatusCode::CONFLICT,
            CatalogueError::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, error.to_string())
    }
}

type Answer = Result<Response<Body>, Failure>;

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into())
        .map_err(|never: Infallible| match never {})
        .boxed_unsync()
}

fn empty() -> Body {
    Empty::new()
        .map_err(|never: Infallible| match never {})
        .boxed_unsync()
}

fn json(status: StatusCode, value: &impl Serialize) -> Response<Body> {
    let text = serde_json::to_vec(value).unwrap_or_default();
    let mut response = Response::new(full(text));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn ok(value: &impl Serialize) -> Answer {
    Ok(json(StatusCode::OK, value))
}

/// Answers one request.
pub(crate) async fn respond(
    shared: Arc<Shared>,
    request: Request<Incoming>,
) -> Result<Response<Body>, Infallible> {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let answer = route(shared, request).await;
    Ok(match answer {
        Ok(response) => response,
        Err(failure) => {
            if failure.status.is_server_error() {
                tracing::warn!(%method, %path, status = %failure.status, message = %failure.message);
            } else {
                tracing::debug!(%method, %path, status = %failure.status, message = %failure.message);
            }
            let mut response = json(
                failure.status,
                &ApiError {
                    error: failure.message,
                },
            );
            if failure.sign_in {
                response.headers_mut().insert(
                    WWW_AUTHENTICATE,
                    HeaderValue::from_static("Bearer realm=\"disrupt-platform\""),
                );
            }
            response
        }
    })
}

/// Whether `host`, as a `Host` header gives it, names this computer.
fn is_loopback_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The host links are made with: the one the request named.
fn host_of(shared: &Shared, request: &Request<Incoming>) -> String {
    request
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .map_or_else(|| shared.address.clone(), str::to_owned)
}

/// What a request needs before it is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    /// Nothing: it says how to sign in, or carries its own permission (an upload's
    /// token, which only a member was given).
    Nothing,
    /// Someone signed in with at least this role.
    Role(Role),
}

/// What `method` on `segments` (the path after `/v1/`) needs under sign-in. Reading needs
/// any role; adding devices and recordings needs a member; deleting and reading the
/// audit log need an admin. An unknown route needs a viewer, so it is never told apart
/// from a known one before sign-in.
fn needs(method: &Method, segments: &[&str]) -> Needs {
    match (method, segments) {
        (&Method::GET, ["sign-in"]) | (&Method::PUT, ["data", "upload", _]) => Needs::Nothing,
        (&Method::POST, ["devices"] | ["data", "upload"]) => Needs::Role(Role::Member),
        (&Method::DELETE, _) | (&Method::GET, ["audit-log"]) => Needs::Role(Role::Admin),
        _ => Needs::Role(Role::Viewer),
    }
}

/// Who is asking, or why they may not.
async fn caller(
    shared: &Shared,
    request: &Request<Incoming>,
    segments: &[&str],
) -> Result<Caller, Failure> {
    let headers = request.headers();
    let Some(gate) = &shared.gate else {
        if !headers
            .get(HOST)
            .and_then(|h| h.to_str().ok())
            .is_none_or(is_loopback_host)
        {
            return Err(Failure::new(
                StatusCode::FORBIDDEN,
                "with no sign-in, the server answers only at localhost, 127.0.0.1 or [::1]",
            ));
        }
        if headers.contains_key(ORIGIN) {
            return Err(Failure::new(
                StatusCode::FORBIDDEN,
                "with no sign-in, the server answers programs on its own computer, not web pages",
            ));
        }
        return Ok(Caller::local());
    };
    // The app reaches the server through its engine, never from a page, and nothing a
    // page could do with a token held in it is wanted.
    if headers.contains_key(ORIGIN) {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            "the server answers programs, not web pages",
        ));
    }
    let wanted = match needs(request.method(), segments) {
        Needs::Nothing => return Ok(Caller::anyone()),
        Needs::Role(role) => role,
    };
    let header = headers.get(AUTHORIZATION).and_then(|h| h.to_str().ok());
    let caller = gate.caller(header).await.map_err(|refusal| {
        let mut failure = Failure::new(refusal.status(), refusal.to_string());
        failure.sign_in = refusal.status() == StatusCode::UNAUTHORIZED;
        failure
    })?;
    if caller.role < wanted {
        return Err(Failure::new(
            StatusCode::FORBIDDEN,
            format!(
                "this needs the role {} or above, and you are a {}",
                wanted.name(),
                caller.role.name()
            ),
        ));
    }
    Ok(caller)
}

async fn route(shared: Arc<Shared>, request: Request<Incoming>) -> Answer {
    let path = request.uri().path().to_owned();
    let segments: Vec<&str> = path
        .strip_prefix("/v1/")
        .map(|rest| rest.split('/').collect())
        .unwrap_or_default();
    let method = request.method().clone();
    let caller = match caller(&shared, &request, &segments).await {
        Ok(caller) => caller,
        Err(failure) => {
            drain(request.into_body()).await;
            return Err(failure);
        }
    };
    match (&method, segments.as_slice()) {
        (&Method::GET, ["sign-in"]) => ok(&sign_in(&shared)),
        (&Method::GET, ["recordings"]) => list_recordings(&shared, &request).await,
        (&Method::GET, ["recordings", id]) => get_recording(&shared, decode(id)?).await,
        (&Method::DELETE, ["recordings", id]) => {
            delete_recording(&shared, decode(id)?, caller).await
        }
        (&Method::GET | &Method::HEAD, ["recordings", id, "bytes", _name]) => {
            let id = decode(id)?;
            bytes(&shared, &request, id).await
        }
        (&Method::GET, ["recordings", id, "indexes"]) => indexes(&shared, decode(id)?).await,
        (&Method::GET, ["devices"]) => list_devices(&shared).await,
        (&Method::POST, ["devices"]) => add_device(&shared, request, caller).await,
        (&Method::GET, ["devices", name]) => get_device(&shared, decode(name)?).await,
        (&Method::GET, ["data", "topics"]) => topics(&shared, &request).await,
        (&Method::POST, ["data", "upload"]) => announce_upload(&shared, request, caller).await,
        (&Method::PUT, ["data", "upload", token]) => {
            let token = decode(token)?;
            receive_upload(&shared, request, token).await
        }
        (&Method::POST, ["data", "stream"]) => stream(&shared, request, caller).await,
        (&Method::GET, ["audit-log"]) => audit_log(&shared, &request).await,
        _ => Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("there is no route {method} {path}"),
        )),
    }
}

/// The most of a refused request's body read before it is answered.
const MOST_DRAINED: usize = 1 << 20;

/// Reads a refused request's body, up to [`MOST_DRAINED`], so that closing the
/// connection after the refusal does not reset it before the client reads why.
async fn drain(mut body: Incoming) {
    let mut read = 0;
    while read < MOST_DRAINED {
        match body.frame().await {
            Some(Ok(frame)) => read += frame.data_ref().map_or(0, Bytes::len),
            _ => return,
        }
    }
}

fn sign_in(shared: &Shared) -> SignIn {
    match &shared.gate {
        Some(gate) => SignIn {
            sign_in: Some(gate.auth.public_url.clone()),
            organization: Some(gate.auth.organization.clone()),
        },
        None => SignIn::default(),
    }
}

/// The audit log, oldest first: up to `limit` entries (at most [`MOST_LISTED`]) after
/// the one numbered `after`.
async fn audit_log(shared: &Arc<Shared>, request: &Request<Incoming>) -> Answer {
    let query = query(request);
    let number = |name: &str, default: u64| -> Result<u64, Failure> {
        param(&query, name, None).map_or(Ok(default), |v| {
            v.parse()
                .map_err(|_| Failure::bad(format!("`{name}` is a whole number, not `{v}`")))
        })
    };
    let after = number("after", 0)?;
    let limit = number("limit", 100)?;
    let limit = u32::try_from(limit)
        .ok()
        .filter(|l| (1..=MOST_LISTED).contains(l))
        .ok_or_else(|| Failure::bad(format!("`limit` is from 1 to {MOST_LISTED}")))?;
    let rows = with_catalogue(shared, move |c| c.audit_log(after, limit)).await?;
    let entries: Vec<AuditEntry> = rows
        .into_iter()
        .map(|row| AuditEntry {
            id: row.id,
            at: time::rfc3339(row.at),
            actor: row.actor,
            action: row.action,
            subject: row.subject,
            detail: row.detail.and_then(|d| serde_json::from_str(&d).ok()),
        })
        .collect();
    ok(&entries)
}

/// A path segment, percent-decoded.
fn decode(segment: &str) -> Result<String, Failure> {
    let raw = segment.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let hex = raw
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match (raw[at], hex) {
            (b'%', Some(byte)) => {
                bytes.push(byte);
                at += 3;
            }
            (byte, _) => {
                bytes.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(bytes).map_err(|_| Failure::bad("a path that is not UTF-8"))
}

/// The request's query, as names and values.
fn query(request: &Request<Incoming>) -> Vec<(String, String)> {
    request
        .uri()
        .query()
        .map(|q| form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default()
}

/// The value of `name` in `query`, or failing it of `alias` (a name Foxglove deprecated).
fn param<'a>(query: &'a [(String, String)], name: &str, alias: Option<&str>) -> Option<&'a str> {
    let find = |name: &str| {
        query
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    find(name).or_else(|| alias.and_then(find))
}

fn time_param(query: &[(String, String)], name: &str) -> Result<Option<u64>, Failure> {
    param(query, name, None)
        .map(|text| {
            time::parse(text).ok_or_else(|| {
                Failure::bad(format!(
                    "`{name}` is not a time: give one such as 2026-11-30T09:15:30Z"
                ))
            })
        })
        .transpose()
}

fn number_param(query: &[(String, String)], name: &str) -> Result<Option<u32>, Failure> {
    param(query, name, None)
        .map(|text| {
            text.trim()
                .parse()
                .map_err(|_| Failure::bad(format!("`{name}` is not a whole number: `{text}`")))
        })
        .transpose()
}

fn device_param(query: &[(String, String)]) -> DeviceFilter {
    if let Some(id) = param(query, "deviceId", Some("device.id")) {
        if id.is_empty() {
            DeviceFilter::Without
        } else {
            DeviceFilter::Id(id.to_owned())
        }
    } else if let Some(name) = param(query, "deviceName", Some("device.name")) {
        DeviceFilter::Name(name.to_owned())
    } else {
        DeviceFilter::Any
    }
}

/// Runs `work` on the catalogue on a thread that may block.
async fn with_catalogue<T: Send + 'static>(
    shared: &Arc<Shared>,
    work: impl FnOnce(&mut Catalogue) -> Result<T, CatalogueError> + Send + 'static,
) -> Result<T, Failure> {
    let shared = Arc::clone(shared);
    tokio::task::spawn_blocking(move || {
        let mut catalogue = shared
            .catalogue
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        work(&mut catalogue)
    })
    .await
    .map_err(|e| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(Failure::from)
}

/// A recording as the API carries it.
fn recording_of(row: RecordingRow) -> Recording {
    Recording {
        id: row.id,
        path: row.path,
        size: row.size,
        created_at: time::rfc3339(row.created_at),
        imported_at: Some(time::rfc3339(row.imported_at)),
        start: time::rfc3339(row.start),
        end: time::rfc3339(row.end),
        import_status: ImportStatus::Complete,
        device: row.device.map(|(id, name)| DeviceSummary { id, name }),
        key: row.key,
    }
}

/// A device as the API carries it.
fn device_of(row: DeviceRow) -> Device {
    Device {
        properties: serde_json::from_str(&row.properties).unwrap_or_default(),
        id: row.id,
        name: row.name,
        created_at: time::rfc3339(row.created_at),
        updated_at: time::rfc3339(row.updated_at),
    }
}

async fn list_recordings(shared: &Arc<Shared>, request: &Request<Incoming>) -> Answer {
    let query = query(request);
    let limit = number_param(&query, "limit")?.unwrap_or(MOST_LISTED);
    if limit > MOST_LISTED {
        return Err(Failure::bad(format!(
            "`limit` is at most {MOST_LISTED}; page through more with `offset`"
        )));
    }
    let sort = match param(&query, "sortBy", None) {
        None => Sort::CreatedAt,
        Some(name) => Sort::from_name(name).ok_or_else(|| {
            Failure::bad(format!(
                "recordings are not sorted by `{name}`: sort by createdAt, start, end, duration, path, deviceName or importedAt"
            ))
        })?,
    };
    let descending = match param(&query, "sortOrder", None) {
        None | Some("asc") => false,
        Some("desc") => true,
        Some(other) => {
            return Err(Failure::bad(format!(
                "`sortOrder` is `asc` or `desc`, not `{other}`"
            )));
        }
    };
    // Every recording kept is imported; asking for any other status finds none.
    let only_complete = match param(&query, "importStatus", None) {
        None => true,
        Some(name) => match ImportStatus::from_name(name) {
            Some(status) => status == ImportStatus::Complete,
            None => {
                return Err(Failure::bad(format!(
                    "`importStatus` is none, pending, importing, failed or complete, not `{name}`"
                )));
            }
        },
    };
    let filter = RecordingFilter {
        device: device_param(&query),
        start: time_param(&query, "start")?,
        end: time_param(&query, "end")?,
        path: param(&query, "path", None).map(str::to_owned),
        topic: param(&query, "topic", None).map(str::to_owned),
        sort,
        descending,
        limit,
        offset: number_param(&query, "offset")?.unwrap_or(0),
    };
    if !only_complete {
        return ok(&Vec::<Recording>::new());
    }
    let rows = with_catalogue(shared, move |c| c.recordings(&filter)).await?;
    ok(&rows.into_iter().map(recording_of).collect::<Vec<_>>())
}

fn not_found(what: &'static str, name: &str) -> Failure {
    Failure::from(CatalogueError::NotFound {
        what,
        name: name.to_owned(),
    })
}

async fn get_recording(shared: &Arc<Shared>, key_or_id: String) -> Answer {
    let asked = key_or_id.clone();
    let row = with_catalogue(shared, move |c| c.recording(&key_or_id)).await?;
    ok(&recording_of(
        row.ok_or_else(|| not_found("recording", &asked))?,
    ))
}

async fn delete_recording(shared: &Arc<Shared>, key_or_id: String, caller: Caller) -> Answer {
    let row = with_catalogue(shared, move |c| {
        c.delete_recording(&key_or_id, &caller.user)
    })
    .await?;
    // Out of the catalogue first, so it is never listed without its file; a file left
    // behind by a failure here is only space.
    for object in std::iter::once(&row.object).chain(&row.indexes) {
        if let Err(error) = shared.bucket.delete(&Path::from(object.as_str())).await {
            tracing::warn!(%object, %error, "a deleted recording's object was left in the bucket");
        }
    }
    ok(&serde_json::json!({}))
}

async fn list_devices(shared: &Arc<Shared>) -> Answer {
    let rows = with_catalogue(shared, |c| c.devices()).await?;
    ok(&rows.into_iter().map(device_of).collect::<Vec<_>>())
}

async fn get_device(shared: &Arc<Shared>, name_or_id: String) -> Answer {
    let asked = name_or_id.clone();
    let row = with_catalogue(shared, move |c| c.device(&name_or_id)).await?;
    ok(&device_of(row.ok_or_else(|| not_found("device", &asked))?))
}

/// The request's body as JSON of `T`: it must say it is JSON, which a web page cannot
/// send without asking first.
async fn json_body<T: DeserializeOwned>(request: Request<Incoming>) -> Result<T, Failure> {
    let is_json = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| h.trim_start().starts_with("application/json"));
    if !is_json {
        // Read what was sent first: answering with the body unread resets the
        // connection, and the client may see the reset before the answer.
        drain(request.into_body()).await;
        return Err(Failure::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "send JSON, with `Content-Type: application/json`",
        ));
    }
    let bytes = Limited::new(request.into_body(), MOST_JSON)
        .collect()
        .await
        .map_err(|e| Failure::bad(format!("the body could not be read: {e}")))?
        .to_bytes();
    serde_json::from_slice(&bytes)
        .map_err(|e| Failure::bad(format!("the body is not what was expected: {e}")))
}

async fn add_device(shared: &Arc<Shared>, request: Request<Incoming>, caller: Caller) -> Answer {
    let device: NewDevice = json_body(request).await?;
    let new = disrupt_platform_catalogue::NewDevice {
        name: device.name,
        properties: serde_json::Value::Object(device.properties).to_string(),
    };
    let row = with_catalogue(shared, move |c| c.add_device(&new, &caller.user)).await?;
    ok(&device_of(row))
}

async fn topics(shared: &Arc<Shared>, request: &Request<Incoming>) -> Answer {
    let query = query(request);
    let with_schemas = matches!(param(&query, "includeSchemas", None), Some("true" | "1"));
    let filter = TopicFilter {
        recording_id: param(&query, "recordingId", None)
            .or_else(|| param(&query, "recordingKey", None))
            .map(str::to_owned),
        device: device_param(&query),
        start: time_param(&query, "start")?,
        end: time_param(&query, "end")?,
    };
    let rows = with_catalogue(shared, move |c| c.topics(&filter, with_schemas)).await?;
    let engine = base64::engine::general_purpose::STANDARD;
    ok(&rows
        .into_iter()
        .map(|row| Topic {
            topic: row.topic,
            encoding: row.encoding,
            schema_name: row.schema_name,
            schema_encoding: row.schema_encoding,
            schema: row.schema.map(|data| engine.encode(data)),
        })
        .collect::<Vec<_>>())
}

async fn announce_upload(
    shared: &Arc<Shared>,
    request: Request<Incoming>,
    caller: Caller,
) -> Answer {
    let host = host_of(shared, &request);
    let asked: UploadRequest = json_body(request).await?;
    if asked.filename.trim().is_empty() {
        return Err(Failure::bad("an upload needs a `filename`"));
    }
    if asked.device_id.is_none() && asked.device_name.is_none() && asked.key.is_none() {
        return Err(Failure::bad(
            "an upload needs one of `deviceId`, `deviceName` or `key`, as in Foxglove's API",
        ));
    }
    let upload = with_catalogue(shared, move |c| {
        let device_id = match (&asked.device_id, &asked.device_name) {
            (Some(id), _) => Some(
                c.device(id)?
                    .ok_or_else(|| CatalogueError::NotFound {
                        what: "device",
                        name: id.clone(),
                    })?
                    .id,
            ),
            (None, Some(name)) => Some(c.device_named(name, &caller.user)?.id),
            (None, None) => None,
        };
        c.add_upload(
            &asked.filename,
            device_id.as_deref(),
            asked.key.as_deref(),
            &caller.user,
        )
    })
    .await?;
    ok(&Link {
        link: format!("http://{host}/v1/data/upload/{}", upload.token),
    })
}

/// Takes a file sent to an upload's link: into the bucket as it arrives, then its
/// summary read and kept in the catalogue. Answered with the recording; a file that is
/// not an MCAP file with a summary is refused, saying why, and nothing of it is kept.
async fn receive_upload(shared: &Arc<Shared>, request: Request<Incoming>, token: String) -> Answer {
    let asked = token.clone();
    let upload = with_catalogue(shared, move |c| c.upload(&asked))
        .await?
        .ok_or_else(|| {
            Failure::new(
                StatusCode::NOT_FOUND,
                "this upload link was used already, or never given out: ask for another with POST /v1/data/upload",
            )
        })?;
    let lifetime = u64::try_from(shared.upload_lifetime.as_nanos()).unwrap_or(u64::MAX);
    if now_ns().saturating_sub(upload.created_at) > lifetime {
        drain(request.into_body()).await;
        return Err(Failure::new(
            StatusCode::GONE,
            format!(
                "this upload link expired: links work for {} after they are given out, so ask for another with POST /v1/data/upload",
                spoken(shared.upload_lifetime)
            ),
        ));
    }
    let id = fresh_id("rec").map_err(Failure::from)?;
    let object = Path::from(format!("recordings/{id}.mcap"));
    let created_at = now_ns();

    let mut writer = BufWriter::new(Arc::clone(&shared.bucket), object.clone());
    let mut body = request.into_body();
    let mut head: Vec<u8> = Vec::with_capacity(MAGIC.len());
    let mut walker = Walker::default();
    let mut size = 0u64;
    let refused = |status: StatusCode, message: String| Failure::new(status, message);
    let mut failure: Option<Failure> = None;
    while let Some(frame) = body.frame().await {
        let data = match frame {
            Ok(frame) => match frame.into_data() {
                Ok(data) => data,
                Err(_) => continue,
            },
            Err(error) => {
                failure = Some(refused(
                    StatusCode::BAD_REQUEST,
                    format!("the file stopped arriving: {error}"),
                ));
                break;
            }
        };
        if head.len() < MAGIC.len() {
            let take = (MAGIC.len() - head.len()).min(data.len());
            head.extend_from_slice(&data[..take]);
            if head.len() == MAGIC.len() && head != MAGIC {
                failure = Some(refused(
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    format!("{} was not taken: {}", upload.filename, IndexError::NotMcap),
                ));
                break;
            }
        }
        size += data.len() as u64;
        walker.feed(&data);
        if let Err(error) = writer.put(data).await {
            failure = Some(refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("the bucket could not take the file: {error}"),
            ));
            break;
        }
    }
    if failure.is_none() && head.len() < MAGIC.len() {
        failure = Some(refused(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            format!("{} was not taken: {}", upload.filename, IndexError::NotMcap),
        ));
    }
    if let Some(failure) = failure {
        let _ = writer.abort().await;
        return Err(failure);
    }
    if let Err(error) = writer.shutdown().await {
        return Err(Failure::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("the bucket could not keep the file: {error}"),
        ));
    }

    let index = match index::read(shared.bucket.as_ref(), &object, size).await {
        Ok(index) => index,
        Err(error) => {
            let _ = shared.bucket.delete(&object).await;
            let status = match error {
                IndexError::Bucket(_) => StatusCode::INTERNAL_SERVER_ERROR,
                IndexError::NotMcap => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            };
            return Err(Failure::new(
                status,
                format!("{} was not taken: {error}", upload.filename),
            ));
        }
    };
    // Its message indexes as one object beside it. A recording without them is read
    // by range as any other, so failing to keep them refuses nothing.
    let mut indexes = None;
    if let Some(extract) = walker.finish(size) {
        let at = Path::from(format!("recordings/{id}.indexes"));
        match shared.bucket.put(&at, extract.into()).await {
            Ok(_) => indexes = Some(at),
            Err(error) => {
                tracing::warn!(%id, %error, "a recording's message indexes were not kept beside it");
            }
        }
    }
    let new = NewRecording {
        id,
        path: upload.filename.clone(),
        object: object.to_string(),
        indexes: indexes.as_ref().map(ToString::to_string),
        size,
        device_id: upload.device_id.clone(),
        key: upload.key.clone(),
        created_at,
        index,
    };
    let kept = with_catalogue(shared, move |c| {
        c.add_recording(&new, Some(&upload.token), &upload.actor)
    })
    .await;
    match kept {
        Ok(row) => ok(&recording_of(row)),
        Err(failure) => {
            let _ = shared.bucket.delete(&object).await;
            if let Some(indexes) = &indexes {
                let _ = shared.bucket.delete(indexes).await;
            }
            Err(failure)
        }
    }
}

async fn stream(shared: &Arc<Shared>, request: Request<Incoming>, caller: Caller) -> Answer {
    let host = host_of(shared, &request);
    let asked: StreamRequest = json_body(request).await?;
    if asked.topics.is_some()
        || asked.start.is_some()
        || asked.end.is_some()
        || asked.device_id.is_some()
        || asked.device_name.is_some()
    {
        return Err(Failure::bad(
            "a stream of part of a recording, or of a device's recordings, is not served yet: ask for one recording by `recordingId` and read it by range",
        ));
    }
    let Some(key_or_id) = asked.recording_id.or(asked.recording_key) else {
        return Err(Failure::bad(
            "ask for a recording by `recordingId` or `recordingKey`",
        ));
    };
    let asked_for = key_or_id.clone();
    // Handing out where a recording is read from is its download, for the audit log;
    // each range read of it after is not written, or one opening would write thousands.
    let row = with_catalogue(shared, move |c| {
        let row = c.recording(&key_or_id)?;
        if let Some(row) = &row {
            c.audit(&caller.user, action::RECORDING_STREAM, Some(&row.id), None)?;
        }
        Ok(row)
    })
    .await?
    .ok_or_else(|| not_found("recording", &asked_for))?;
    // The link is always the server's own and the same each time, so the app knows a
    // recording opened again as the one it opened before. From a store that gives
    // presigned links, each read of it is sent on to the store (`bytes`).
    let link = format!(
        "http://{host}/v1/recordings/{}/bytes/{}",
        row.id,
        encode(file_name(&row.path))
    );
    // Where its message indexes are rides in the fragment, which no client sends and
    // `disrupt-files` reads. Only a store that answers one range a request needs them:
    // the server answers many at once itself.
    let link = match (&row.indexes, shared.links.signer.is_some()) {
        (Some(_), true) => {
            let indexes = format!("http://{host}/v1/recordings/{}/indexes", row.id);
            format!("{link}#{INDEX_FRAGMENT}{}", encode(&indexes))
        }
        _ => link,
    };
    ok(&Link { link })
}

/// Sends a read of `object` on to the store, by a presigned link of its own, if the store
/// gives such links: the bytes go from the store to the reader, never through the server.
async fn sent_on(shared: &Shared, object: &Path) -> Result<Option<Response<Body>>, Failure> {
    let Some(link) = shared.links.link(object).await else {
        return Ok(None);
    };
    let link = link.map_err(|why| {
        Failure::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("a link to the recording could not be signed: {why}"),
        )
    })?;
    let mut response = Response::new(empty());
    *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
    let headers = response.headers_mut();
    headers.insert(
        LOCATION,
        HeaderValue::from_str(&link).map_err(|e| Failure::bad(e.to_string()))?,
    );
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(Some(response))
}

/// A recording's message indexes, as kept beside it (`src/extract.rs`).
async fn indexes(shared: &Arc<Shared>, id: String) -> Answer {
    let asked = id.clone();
    let row = with_catalogue(shared, move |c| c.recording(&id))
        .await?
        .filter(|row| row.id == asked)
        .ok_or_else(|| not_found("recording", &asked))?;
    let Some(indexes) = row.indexes else {
        return Err(Failure::new(
            StatusCode::NOT_FOUND,
            format!("{asked} keeps no message indexes beside it"),
        ));
    };
    let object = Path::from(indexes.as_str());
    if let Some(response) = sent_on(shared, &object).await? {
        return Ok(response);
    }
    let bytes = shared
        .bucket
        .get(&object)
        .await
        .map_err(|e| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .bytes()
        .await
        .map_err(|e| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut response = Response::new(full(bytes));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    Ok(response)
}

/// What a stream link's fragment starts with when it says where the recording's message
/// indexes are kept: `disrupt-files` reads it.
pub(crate) const INDEX_FRAGMENT: &str = "disrupt-index=";

/// The last part of a file's path, or a name for it when it has none.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("recording.mcap")
}

/// A path segment, percent-encoded.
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

/// A recording's file, whole or the range asked for, streamed from the bucket.
async fn bytes(shared: &Arc<Shared>, request: &Request<Incoming>, id: String) -> Answer {
    let asked = id.clone();
    let row = with_catalogue(shared, move |c| c.recording(&id))
        .await?
        .filter(|row| row.id == asked)
        .ok_or_else(|| not_found("recording", &asked))?;
    let len = row.size;
    let range = request.headers().get(RANGE).and_then(|h| h.to_str().ok());
    let object = Path::from(row.object.as_str());
    // A presigned link is signed for one method, so a HEAD is answered here.
    if request.method() == Method::GET
        && let Some(response) = sent_on(shared, &object).await?
    {
        return Ok(response);
    }
    let (status, first, last) = match wanted(range, len) {
        Wanted::Whole => (StatusCode::OK, 0, len.checked_sub(1)),
        Wanted::Part { first, last } => (StatusCode::PARTIAL_CONTENT, first, Some(last)),
        Wanted::Parts(parts) => {
            return several(
                shared,
                object,
                len,
                &parts,
                request.method() == Method::HEAD,
            );
        }
        Wanted::Outside => {
            let mut response = Response::new(empty());
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            response.headers_mut().insert(
                CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes */{len}"))
                    .map_err(|e| Failure::bad(e.to_string()))?,
            );
            return Ok(response);
        }
    };
    let count = last.map_or(0, |last| last - first + 1);
    let body = if request.method() == Method::HEAD || count == 0 {
        empty()
    } else if count <= ONE_READ {
        let bytes = shared
            .bucket
            .get_range(&object, first..first + count)
            .await
            .map_err(|e| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        full(bytes)
    } else {
        let bucket = Arc::clone(&shared.bucket);
        let end = first + count;
        let pieces = futures_util::stream::unfold(first, move |at| {
            let bucket = Arc::clone(&bucket);
            let object = object.clone();
            async move {
                if at >= end {
                    return None;
                }
                let to = (at + PIECE).min(end);
                let piece = bucket
                    .get_range(&object, at..to)
                    .await
                    .map(Frame::data)
                    .map_err(std::io::Error::other);
                Some((piece, to))
            }
        });
        BodyExt::boxed_unsync(StreamBody::new(StreamExt::boxed(pieces)))
    };
    let mut response = Response::new(body);
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(count));
    if let (StatusCode::PARTIAL_CONTENT, Some(last)) = (status, last) {
        headers.insert(
            CONTENT_RANGE,
            HeaderValue::from_str(&format!("bytes {first}-{last}/{len}"))
                .map_err(|e| Failure::bad(e.to_string()))?,
        );
    }
    Ok(response)
}

/// Several ranges of a recording's file, first and last byte each, in order and apart,
/// as one `multipart/byteranges` answer (RFC 9110, §14.6): each part's headers, then its
/// bytes, read from the bucket a few ranges at once and in pieces of at most [`PIECE`],
/// so the answer is streamed, whatever was asked for.
fn several(
    shared: &Arc<Shared>,
    object: Path,
    len: u64,
    parts: &[(u64, u64)],
    head: bool,
) -> Answer {
    let boundary = fresh_id("parts")?;
    let mut pieces: Vec<Piece> = Vec::new();
    for (i, &(first, last)) in parts.iter().enumerate() {
        let lead = if i == 0 { "" } else { "\r\n" };
        pieces.push(Piece::Text(Bytes::from(format!(
            "{lead}--{boundary}\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {first}-{last}/{len}\r\n\r\n"
        ))));
        let mut at = first;
        while at <= last {
            let to = (at + PIECE).min(last + 1);
            pieces.push(Piece::File(at..to));
            at = to;
        }
    }
    pieces.push(Piece::Text(Bytes::from(format!("\r\n--{boundary}--\r\n"))));
    let count: u64 = pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.len() as u64,
            Piece::File(range) => range.end - range.start,
        })
        .sum();
    let body = if head {
        empty()
    } else {
        let bucket = Arc::clone(&shared.bucket);
        let frames = futures_util::stream::iter(pieces)
            .map(move |piece| {
                let (bucket, object) = (Arc::clone(&bucket), object.clone());
                async move {
                    match piece {
                        Piece::Text(text) => Ok(Frame::data(text)),
                        Piece::File(range) => bucket
                            .get_range(&object, range)
                            .await
                            .map(Frame::data)
                            .map_err(std::io::Error::other),
                    }
                }
            })
            .buffered(PARTS_AT_ONCE);
        BodyExt::boxed_unsync(StreamBody::new(StreamExt::boxed(frames)))
    };
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    let headers = response.headers_mut();
    headers.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_str(&format!("multipart/byteranges; boundary={boundary}"))
            .map_err(|e| Failure::bad(e.to_string()))?,
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(count));
    Ok(response)
}

/// A piece of an answer of several ranges: text of its own, or a range of the file.
enum Piece {
    Text(Bytes),
    File(std::ops::Range<u64>),
}

/// A length of time as people say it: whole minutes when it is some, else seconds.
fn spoken(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    match (seconds / 60, seconds % 60) {
        (1, 0) => "a minute".to_owned(),
        (minutes, 0) if minutes > 0 => format!("{minutes} minutes"),
        _ if seconds == 1 => "a second".to_owned(),
        _ => format!("{seconds} seconds"),
    }
}

fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_of_time_should_be_said_as_people_say_it() {
        let said = |seconds| spoken(std::time::Duration::from_secs(seconds));

        assert_eq!(
            [said(900), said(60), said(90), said(1), said(0)],
            [
                "15 minutes",
                "a minute",
                "90 seconds",
                "a second",
                "0 seconds"
            ]
        );
    }

    #[test]
    fn a_loopback_host_should_be_told_from_any_other() {
        for host in [
            "127.0.0.1:4890",
            "localhost:4890",
            "LOCALHOST",
            "[::1]:4890",
            "127.0.0.2",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "evil.example:4890",
            "192.168.1.5:4890",
            "[fe80::1]:4890",
            "localhost.evil.example",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    #[test]
    fn a_file_name_should_be_the_last_part_of_its_path() {
        assert_eq!(file_name("runs/2026-11-30/drive.mcap"), "drive.mcap");
        assert_eq!(file_name("C:\\runs\\drive.mcap"), "drive.mcap");
        assert_eq!(file_name(""), "recording.mcap");
    }

    #[test]
    fn a_path_segment_should_come_back_as_it_was_sent() {
        let sent = "run 1+2%/é.mcap";

        assert_eq!(decode(&encode(sent)).ok().as_deref(), Some(sent));
        assert_eq!(decode("a+b").ok().as_deref(), Some("a+b"));
    }
}
