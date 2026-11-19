//! The draw service over Connect: what a request looks like on the wire, and what goes
//! back.
//!
//! Viam's Go client sends each call as a Connect unary request over HTTP/1.1 (seen on
//! the wire; see `docs/learnings.md`): `POST /draw.v1.DrawService/<Method>`,
//! `Content-Type: application/proto`, `Connect-Protocol-Version: 1`, the request
//! message as plain protobuf, uncompressed. The answer is `200` with the response
//! message, or an HTTP status and `{"code","message"}` in JSON, which Connect clients
//! turn back into the error's code. A request may also be gzipped.
//!
//! Some things are refused before the message is read: a request whose `Host` is not
//! this computer's loopback, so a web page cannot reach it by pointing a name of its
//! own at 127.0.0.1; any request with an `Origin`, which a browser sends and a program
//! does not; and a message larger than [`MOST_REQUEST_BYTES`].

use std::convert::Infallible;
use std::io::Read as _;
use std::sync::Arc;

use std::time::Duration;

use bytes::{Bytes, BytesMut};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{CONNECTION, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use hyper::{Method, Request, Response, StatusCode};
use prost::Message;
use tokio::sync::Semaphore;

use crate::proto::draw::v1 as draw;
use crate::store::{self, Drawings};
use crate::{Code, MOST_REQUEST_BYTES, Refusal};

/// Where the service's methods live.
const SERVICE: &str = "/draw.v1.DrawService/";

/// Requests read at once. Each may hold [`MOST_REQUEST_BYTES`] while it is read and
/// decoded, so this bounds the memory a burst of them can take.
pub(crate) const READ_AT_ONCE: usize = 4;

/// What every connection shares.
#[derive(Debug, Clone)]
pub(crate) struct Service {
    pub drawings: Arc<Drawings>,
    pub reading: Arc<Semaphore>,
}

/// Answers one HTTP request. Never fails: problems are Connect errors.
pub(crate) async fn respond(
    service: Service,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    Ok(match answer(service, request).await {
        Ok(message) => Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, "application/proto")
            .body(Full::new(message))
            .unwrap_or_default(),
        Err(Failure::Unary(refusal)) => unary_error(&refusal),
        Err(Failure::Stream(refusal)) => stream_error(&refusal),
    })
}

/// Why a request was not answered, and how the client expects to hear it.
enum Failure {
    /// As a unary call's error: an HTTP status and JSON.
    Unary(Refusal),
    /// As the end of a stream, which a streaming call reads its error from.
    Stream(Refusal),
}

impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        Self::Unary(refusal)
    }
}

async fn answer(service: Service, request: Request<Incoming>) -> Result<Bytes, Failure> {
    let headers = request.headers();
    if !headers
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(is_loopback_host)
    {
        return Err(Refusal::new(
            Code::PermissionDenied,
            "draw calls are taken only at localhost, 127.0.0.1 or [::1]",
        )
        .into());
    }
    if headers.contains_key(ORIGIN) {
        return Err(Refusal::new(
            Code::PermissionDenied,
            "draw calls are taken from programs on this computer, not from web pages",
        )
        .into());
    }
    let Some(method) = request
        .uri()
        .path()
        .strip_prefix(SERVICE)
        .map(str::to_owned)
    else {
        return Err(Refusal::unimplemented(format!(
            "{} is not a method of draw.v1.DrawService",
            request.uri().path()
        ))
        .into());
    };
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if content_type.starts_with("application/connect+") {
        return Err(Failure::Stream(Refusal::unimplemented(format!(
            "{method} streams; this Scene takes unary draw calls only"
        ))));
    }
    if request.method() != Method::POST {
        return Err(Refusal::unimplemented(format!(
            "{method} is taken as a POST; this Scene does not serve GET"
        ))
        .into());
    }
    if content_type != "application/proto" {
        return Err(Refusal::new(
            Code::Unsupported,
            format!("this Scene reads draw calls as application/proto, not {content_type:?}"),
        )
        .into());
    }
    let gzipped = match headers.get(CONTENT_ENCODING).and_then(|h| h.to_str().ok()) {
        None | Some("identity") => false,
        Some("gzip") => true,
        Some(other) => {
            return Err(Refusal::unimplemented(format!(
                "a request compressed as {other}; this Scene reads gzip or none"
            ))
            .into());
        }
    };
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.parse::<usize>().ok());
    if declared.is_some_and(|bytes| bytes > MOST_REQUEST_BYTES) {
        drain(request.into_body()).await;
        return Err(too_large().into());
    }

    let _reading = service
        .reading
        .acquire()
        .await
        .map_err(|_| Refusal::new(Code::Unavailable, "the Scene is closing"))?;
    let body = read_body(request.into_body()).await?;
    let drawings = Arc::clone(&service.drawings);
    // Decoding and ordering a cloud of a million points takes milliseconds.
    tokio::task::spawn_blocking(move || {
        let body = if gzipped { gunzip(&body)? } else { body };
        call(&drawings, &method, &body)
    })
    .await
    .map_err(|_| Refusal::new(Code::Internal, "the draw call failed"))?
    .map_err(Failure::Unary)
}

/// The most of a refused body read and dropped, so its sender hears why.
const MOST_DRAINED: usize = 256 * 1024 * 1024;

/// How long to wait for more of a refused body before answering anyway.
const DRAIN_IDLE: Duration = Duration::from_secs(1);

/// A request's body, or `resource_exhausted` once it outgrows what a call may carry.
async fn read_body(mut body: Incoming) -> Result<Bytes, Refusal> {
    let mut kept = BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame =
            frame.map_err(|e| Refusal::invalid(format!("the request could not be read: {e}")))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        if kept.len() + data.len() > MOST_REQUEST_BYTES {
            drain(body).await;
            return Err(too_large());
        }
        kept.extend_from_slice(&data);
    }
    Ok(kept.freeze())
}

/// Reads and drops the rest of a body too large to take. Answering before the sender
/// has finished, and closing, resets the connection under it: Viam's client then
/// fails with "broken pipe" rather than the refusal. So the rest is read first, up to
/// [`MOST_DRAINED`], and for as long as it keeps coming.
async fn drain(mut body: Incoming) {
    let mut drained = 0;
    while let Ok(Some(Ok(frame))) = tokio::time::timeout(DRAIN_IDLE, body.frame()).await {
        drained += frame.data_ref().map_or(0, Bytes::len);
        if drained > MOST_DRAINED {
            return;
        }
    }
}

fn too_large() -> Refusal {
    Refusal::exhausted(format!(
        "a draw call may be at most {} MiB; send a large cloud in chunks (ChunkSize in Viam's client)",
        MOST_REQUEST_BYTES / (1024 * 1024)
    ))
}

/// Whether a `Host` header names this computer's loopback, with or without a port.
pub(crate) fn is_loopback_host(host: &str) -> bool {
    let name = if host.starts_with('[') {
        host.split_once(']')
            .map_or(host, |(name, _)| name)
            .trim_start_matches('[')
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    matches!(name, "localhost" | "127.0.0.1" | "::1")
}

fn gunzip(body: &[u8]) -> Result<Bytes, Refusal> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(body)
        .take(MOST_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| Refusal::invalid(format!("the request is not gzip: {e}")))?;
    if out.len() > MOST_REQUEST_BYTES {
        return Err(too_large());
    }
    Ok(out.into())
}

fn decode<M: Message + Default>(body: &[u8]) -> Result<M, Refusal> {
    // Read from a slice, so each bytes field is its own copy rather than a view that
    // would keep the whole request alive for as long as the entity is drawn.
    M::decode(body).map_err(|e| Refusal::invalid(format!("the request is not a draw call: {e}")))
}

fn encode(message: &impl Message) -> Bytes {
    message.encode_to_vec().into()
}

/// Carries out one method of the draw service on `drawings`.
pub(crate) fn call(drawings: &Drawings, method: &str, body: &[u8]) -> Result<Bytes, Refusal> {
    match method {
        "AddEntity" => {
            let request: draw::AddEntityRequest = decode(body)?;
            let ready = store::ready(request.entity)?;
            let ids = drawings.add(vec![ready])?;
            Ok(encode(&draw::AddEntityResponse {
                uuid: ids
                    .first()
                    .map(|id| Bytes::copy_from_slice(id))
                    .unwrap_or_default(),
            }))
        }
        "AddEntities" => {
            let request: draw::AddEntitiesRequest = decode(body)?;
            if request.entities.is_empty() {
                return Err(Refusal::invalid("entities is required"));
            }
            let ready = request
                .entities
                .into_iter()
                .enumerate()
                .map(|(i, e)| {
                    store::ready(e.entity).map_err(|r| Refusal {
                        message: format!("entity {i}: {}", r.message),
                        ..r
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let ids = drawings.add(ready)?;
            Ok(encode(&draw::AddEntitiesResponse {
                uuids: ids.iter().map(|id| Bytes::copy_from_slice(id)).collect(),
            }))
        }
        "UpdateEntity" => {
            drawings.update(decode(body)?)?;
            Ok(encode(&draw::UpdateEntityResponse {}))
        }
        "RemoveEntity" => {
            let request: draw::RemoveEntityRequest = decode(body)?;
            drawings.remove(&request.uuid)?;
            Ok(encode(&draw::RemoveEntityResponse {}))
        }
        "RemoveAll" => {
            let _: draw::RemoveAllRequest = decode(body)?;
            let drawing_count = drawings.remove_where(crate::entity::Source::is_drawing);
            let transform_count = drawings.remove_where(|_| true);
            Ok(encode(&draw::RemoveAllResponse {
                transform_count: count(transform_count),
                drawing_count: count(drawing_count),
            }))
        }
        "RemoveAllTransforms" => {
            let _: draw::RemoveAllTransformsRequest = decode(body)?;
            let removed = drawings.remove_where(|s| !s.is_drawing());
            Ok(encode(&draw::RemoveAllTransformsResponse {
                count: count(removed),
            }))
        }
        "RemoveAllDrawings" => {
            let _: draw::RemoveAllDrawingsRequest = decode(body)?;
            let removed = drawings.remove_where(crate::entity::Source::is_drawing);
            Ok(encode(&draw::RemoveAllDrawingsResponse {
                count: count(removed),
            }))
        }
        // Where the caller would put the camera: the Scene's view is the operator's, so
        // it is taken and not followed.
        "SetScene" => {
            let _: draw::SetSceneRequest = decode(body)?;
            Ok(encode(&draw::SetSceneResponse {}))
        }
        // Links between entities are for the visualizer's own hover; the Scene draws
        // none, so it only checks that both ends are drawn, as Viam's service does.
        "CreateRelationship" => {
            let request: draw::CreateRelationshipRequest = decode(body)?;
            let target = request
                .relationship
                .map(|r| r.target_uuid)
                .ok_or_else(|| Refusal::invalid("relationship is required"))?;
            both_drawn(drawings, &request.source_uuid, &target)?;
            Ok(encode(&draw::CreateRelationshipResponse {}))
        }
        "DeleteRelationship" => {
            let request: draw::DeleteRelationshipRequest = decode(body)?;
            both_drawn(drawings, &request.source_uuid, &request.target_uuid)?;
            Ok(encode(&draw::DeleteRelationshipResponse {}))
        }
        "GetEntityChunk" | "StreamEntityChanges" | "StreamSceneChanges" => {
            Err(Refusal::unimplemented(format!(
                "{method} is how Viam's own page reads what was drawn; this Scene draws it itself"
            )))
        }
        other => Err(Refusal::unimplemented(format!(
            "draw.v1.DrawService has no method {other} that this Scene serves"
        ))),
    }
}

fn count(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn both_drawn(drawings: &Drawings, source: &[u8], target: &[u8]) -> Result<(), Refusal> {
    if source.is_empty() {
        return Err(Refusal::invalid("source_uuid is required"));
    }
    if target.is_empty() {
        return Err(Refusal::invalid("target_uuid is required"));
    }
    for (end, uuid) in [("source", source), ("target", target)] {
        if !drawings.has(uuid)? {
            return Err(Refusal::not_found(format!("{end} entity not found")));
        }
    }
    Ok(())
}

/// A unary call's error, as Connect writes it.
fn unary_error(refusal: &Refusal) -> Response<Full<Bytes>> {
    let body = serde_json::json!({ "code": refusal.code.name(), "message": refusal.message });
    let mut response = Response::builder()
        .status(refusal.code.status())
        .header(CONTENT_TYPE, "application/json");
    if refusal.code == Code::ResourceExhausted {
        // The rest of a message too large to read is not read, so the connection
        // cannot carry another request.
        response = response.header(CONNECTION, "close");
    }
    response
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap_or_default()
}

/// A streaming call's error: the stream's end message, flagged 2, with the error in it.
fn stream_error(refusal: &Refusal) -> Response<Full<Bytes>> {
    let end = serde_json::json!({
        "error": { "code": refusal.code.name(), "message": refusal.message }
    })
    .to_string();
    let mut body = Vec::with_capacity(5 + end.len());
    body.push(2);
    body.extend_from_slice(&u32::try_from(end.len()).unwrap_or(u32::MAX).to_be_bytes());
    body.extend_from_slice(end.as_bytes());
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "application/connect+proto")
        .body(Full::new(Bytes::from(body)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_loopback_host_should_take_this_computers_names_with_or_without_a_port() {
        for host in [
            "localhost:3030",
            "127.0.0.1:3030",
            "[::1]:3030",
            "localhost",
            "[::1]",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
    }

    #[test]
    fn is_loopback_host_should_refuse_any_other_name() {
        for host in [
            "example.com:3030",
            "localhost.example.com",
            "10.0.0.2:3030",
            "[::2]:3030",
            "",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    #[test]
    fn call_should_say_streams_are_not_served() {
        let refusal = call(&Drawings::default(), "StreamEntityChanges", &[]).expect_err("streams");

        assert_eq!(refusal.code, Code::Unimplemented);
    }

    #[test]
    fn call_should_take_a_camera_and_not_follow_it() {
        let reply = call(&Drawings::default(), "SetScene", &[]).expect("taken");

        assert!(reply.is_empty());
    }

    #[test]
    fn call_should_refuse_bytes_that_are_not_a_message() {
        let refusal = call(&Drawings::default(), "AddEntity", &[0xff, 0xff]).expect_err("garbage");

        assert_eq!(refusal.code, Code::InvalidArgument);
    }

    #[test]
    fn call_should_count_what_remove_all_took_by_kind() {
        let drawings = Drawings::default();
        let ball = draw::AddEntityRequest {
            entity: Some(draw::add_entity_request::Entity::Transform(
                crate::proto::viam::common::v1::Transform {
                    reference_frame: "ball".to_owned(),
                    ..Default::default()
                },
            )),
        };
        let dots = draw::AddEntityRequest {
            entity: Some(draw::add_entity_request::Entity::Drawing(draw::Drawing {
                reference_frame: "dots".to_owned(),
                ..Default::default()
            })),
        };
        for request in [&ball, &dots] {
            call(&drawings, "AddEntity", &request.encode_to_vec()).expect("added");
        }

        let reply = call(&drawings, "RemoveAll", &[]).expect("removed");

        assert_eq!(
            draw::RemoveAllResponse::decode(reply).expect("a reply"),
            draw::RemoveAllResponse {
                transform_count: 1,
                drawing_count: 1
            }
        );
    }

    #[test]
    fn gunzip_should_refuse_more_than_a_request_may_hold() {
        use std::io::Write as _;
        let mut zipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        zipped
            .write_all(&vec![0u8; MOST_REQUEST_BYTES + 1])
            .expect("writes");
        let zipped = zipped.finish().expect("finishes");

        let refusal = gunzip(&zipped).expect_err("too large");

        assert_eq!(refusal.code, Code::ResourceExhausted);
    }
}
