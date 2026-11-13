//! Request parsing and reply building, kept free of sockets so it can be tested directly.

use std::sync::Arc;

use disrupt_engine::{Engine, Query, SignalId, Window, wire};
use serde::{Deserialize, Serialize};

/// What to send back for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reply {
    /// A JSON text message.
    Text(String),
    /// An encoded frame.
    Binary(Vec<u8>),
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Catalog,
    Frame {
        id: u32,
        signals: Vec<u32>,
        /// End of the window as a decimal string; absent means "follow the newest data".
        #[serde(default)]
        t1_ns: Option<String>,
        span_ns: i64,
        buckets: u32,
    },
}

#[derive(Serialize)]
struct CatalogSignal {
    id: u32,
    name: String,
    unit: String,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TextReply {
    Catalog {
        signals: Vec<CatalogSignal>,
        /// Newest timestamp in the engine as a decimal string, or null with no data.
        latest_ns: Option<String>,
    },
    Error {
        /// The request id, when the request got far enough to have one.
        id: Option<u32>,
        message: String,
    },
}

fn text(reply: &TextReply) -> Reply {
    // These types contain only strings and integers, which always serialise.
    Reply::Text(serde_json::to_string(reply).unwrap_or_else(|_| {
        r#"{"type":"error","id":null,"message":"reply serialisation failed"}"#.to_owned()
    }))
}

fn error(id: Option<u32>, message: impl Into<String>) -> Reply {
    text(&TextReply::Error {
        id,
        message: message.into(),
    })
}

/// Answers one request. Never fails: problems come back as an error reply.
pub(crate) async fn handle(engine: &Arc<Engine>, request_json: &str) -> Reply {
    let request = match serde_json::from_str::<Request>(request_json) {
        Ok(request) => request,
        Err(e) => return error(None, format!("malformed request: {e}")),
    };

    match request {
        Request::Catalog => text(&TextReply::Catalog {
            signals: engine
                .catalog()
                .into_iter()
                .map(|meta| CatalogSignal {
                    id: meta.id.0,
                    name: meta.name,
                    unit: meta.unit,
                })
                .collect(),
            latest_ns: engine.latest_ns().map(|ns| ns.to_string()),
        }),

        Request::Frame {
            id,
            signals,
            t1_ns,
            span_ns,
            buckets,
        } => {
            let window = match t1_ns {
                None => Window::Latest { span_ns },
                Some(raw) => match raw.parse::<i64>() {
                    Ok(t1_ns) => Window::Range {
                        t0_ns: t1_ns.saturating_sub(span_ns),
                        t1_ns,
                    },
                    Err(_) => return error(Some(id), "t1_ns must be an integer in a string"),
                },
            };
            let query = Query {
                signals: signals.into_iter().map(SignalId).collect(),
                window,
                buckets,
            };

            // A query scans samples and can take milliseconds; keep it off the async
            // threads so one wide window cannot delay other connections.
            let engine = Arc::clone(engine);
            let outcome = tokio::task::spawn_blocking(move || engine.query(&query)).await;
            match outcome {
                Ok(Ok(frame)) => Reply::Binary(wire::encode_frame(id, &frame)),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(_) => error(Some(id), "query task failed"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Arc<Engine> {
        let engine = Engine::new(100);
        let id = engine.register("motor/current", "A");
        engine
            .append(id, &[0, 10, 20, 30], &[1.0, 5.0, -2.0, 3.0])
            .expect("samples are ordered");
        Arc::new(engine)
    }

    #[tokio::test]
    async fn catalog_should_list_signals_and_report_latest_as_a_string() {
        let reply = handle(&engine(), r#"{"type":"catalog"}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"catalog","signals":[{"id":0,"name":"motor/current","unit":"A"}],"latest_ns":"30"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn frame_should_return_binary_starting_with_the_magic() {
        let request = r#"{"type":"frame","id":3,"signals":[0],"span_ns":40,"buckets":2}"#;

        let reply = handle(&engine(), request).await;

        assert!(matches!(reply, Reply::Binary(bytes) if bytes.starts_with(b"DFR1")));
    }

    #[tokio::test]
    async fn frame_should_report_an_unknown_signal_with_the_request_id() {
        let request = r#"{"type":"frame","id":8,"signals":[99],"span_ns":40,"buckets":2}"#;

        let reply = handle(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":8,"message":"unknown signal SignalId(99)"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn frame_should_reject_a_numeric_t1_ns() {
        let request =
            r#"{"type":"frame","id":1,"signals":[0],"t1_ns":30,"span_ns":40,"buckets":2}"#;

        let reply = handle(&engine(), request).await;

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""type":"error""#)));
    }

    #[tokio::test]
    async fn handle_should_reply_with_an_error_when_the_request_is_not_json() {
        let reply = handle(&engine(), "not json").await;

        assert!(matches!(reply, Reply::Text(json) if json.contains("malformed request")));
    }
}
