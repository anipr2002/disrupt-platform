//! Request parsing and reply building, kept free of sockets so it can be tested directly.

use std::sync::Arc;

use disrupt_engine::{CallNode, Engine, Query, Reading, Sample, SignalId, Window, wire};
use disrupt_machine::{ApiKey, Connector, KeyProblem, State, Status};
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
    Read {
        id: u32,
        signals: Vec<u32>,
        /// Both ends as decimal strings, like every absolute time on this link.
        t0_ns: String,
        t1_ns: String,
    },
    Profile {
        id: u32,
        t0_ns: String,
        t1_ns: String,
    },
    Connect {
        id: u32,
        address: String,
        /// An API key's id and secret, given together or not at all.
        #[serde(default)]
        key_id: Option<String>,
        #[serde(default)]
        key: Option<String>,
    },
    Disconnect {
        id: u32,
    },
    Machine {
        id: u32,
    },
    Stop {
        id: u32,
    },
}

/// One call of a profile's call tree. `self` is the samples taken in the call itself.
#[derive(Serialize)]
struct WireCall {
    name: String,
    #[serde(rename = "self")]
    self_samples: u64,
    children: Vec<WireCall>,
}

impl From<CallNode> for WireCall {
    fn from(node: CallNode) -> Self {
        Self {
            name: node.name,
            self_samples: node.self_samples,
            children: node.children.into_iter().map(WireCall::from).collect(),
        }
    }
}

#[derive(Serialize)]
struct CatalogSignal {
    id: u32,
    name: String,
    unit: String,
    source: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum WireState {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum WireKeyProblem {
    Needed,
    Refused,
}

#[derive(Serialize)]
struct WireResource {
    api: String,
    name: String,
    plotted: bool,
    problem: Option<String>,
}

fn machine(id: u32, status: Status) -> TextReply {
    TextReply::Machine {
        id,
        state: match status.state {
            State::Idle => WireState::Idle,
            State::Connecting => WireState::Connecting,
            State::Connected => WireState::Connected,
            State::Reconnecting => WireState::Reconnecting,
        },
        address: status.address,
        problem: status.problem,
        session: status.session,
        key_id: status.key_id,
        key_problem: status.key_problem.map(|problem| match problem {
            KeyProblem::Needed => WireKeyProblem::Needed,
            KeyProblem::Refused => WireKeyProblem::Refused,
        }),
        resources: status
            .resources
            .into_iter()
            .map(|r| WireResource {
                api: r.api,
                name: r.name,
                plotted: r.plotted,
                problem: r.problem,
            })
            .collect(),
    }
}

/// One sample, with its time as a decimal string. A gap's value is sent as `null`,
/// which is how JSON writes a `NaN`.
#[derive(Serialize)]
struct WireSample {
    t_ns: String,
    value: f64,
}

impl From<Sample> for WireSample {
    fn from(sample: Sample) -> Self {
        Self {
            t_ns: sample.t_ns.to_string(),
            value: sample.value,
        }
    }
}

#[derive(Serialize)]
struct WireSummary {
    count: u64,
    min: f64,
    max: f64,
    mean: f64,
}

#[derive(Serialize)]
struct WireReading {
    signal: u32,
    at_start: Option<WireSample>,
    at_end: Option<WireSample>,
    summary: Option<WireSummary>,
}

impl From<Reading> for WireReading {
    fn from(reading: Reading) -> Self {
        Self {
            signal: reading.id.0,
            at_start: reading.at_start.map(WireSample::from),
            at_end: reading.at_end.map(WireSample::from),
            summary: reading.summary.map(|s| WireSummary {
                count: s.count,
                min: s.min,
                max: s.max,
                mean: s.mean,
            }),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TextReply {
    Catalog {
        signals: Vec<CatalogSignal>,
        /// Newest timestamp in the engine as a decimal string, or null with no data.
        latest_ns: Option<String>,
    },
    Reading {
        id: u32,
        readings: Vec<WireReading>,
    },
    Profile {
        id: u32,
        root: WireCall,
    },
    Machine {
        id: u32,
        state: WireState,
        address: Option<String>,
        problem: Option<String>,
        session: bool,
        key_id: Option<String>,
        key_problem: Option<WireKeyProblem>,
        resources: Vec<WireResource>,
    },
    Stopped {
        id: u32,
    },
    Error {
        /// The request id, when the request got far enough to have one.
        id: Option<u32>,
        message: String,
    },
}

fn text(reply: &TextReply) -> Reply {
    // These types hold only strings, integers and floats; serde_json writes a float
    // that is not finite as null rather than failing, so this cannot fail.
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
pub(crate) async fn handle(
    engine: &Arc<Engine>,
    connector: &Connector,
    request_json: &str,
) -> Reply {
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
                    source: meta.source,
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

        Request::Read {
            id,
            signals,
            t0_ns,
            t1_ns,
        } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            let signals: Vec<SignalId> = signals.into_iter().map(SignalId).collect();

            // A reading across a long stretch scans every sample in it; keep it off the
            // async threads for the same reason as a query.
            let engine = Arc::clone(engine);
            let outcome =
                tokio::task::spawn_blocking(move || engine.read(&signals, t0_ns, t1_ns)).await;
            match outcome {
                Ok(Ok(readings)) => text(&TextReply::Reading {
                    id,
                    readings: readings.into_iter().map(WireReading::from).collect(),
                }),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(_) => error(Some(id), "read task failed"),
            }
        }

        Request::Profile { id, t0_ns, t1_ns } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            // Summing minutes of samples takes a moment; keep it off the async threads.
            let engine = Arc::clone(engine);
            match tokio::task::spawn_blocking(move || engine.profile(t0_ns, t1_ns)).await {
                Ok(root) => text(&TextReply::Profile {
                    id,
                    root: root.into(),
                }),
                Err(_) => error(Some(id), "profile task failed"),
            }
        }

        Request::Connect {
            id,
            address,
            key_id,
            key,
        } => {
            if address.trim().is_empty() {
                return error(Some(id), "an address is needed, like 192.168.1.42:8080");
            }
            let key = match (key_id, key) {
                (Some(id), Some(key)) if !id.trim().is_empty() && !key.is_empty() => Some(ApiKey {
                    id: id.trim().to_owned(),
                    key,
                }),
                (None, None) => None,
                _ => return error(Some(id), "an API key needs both its id and the key"),
            };
            connector.connect(&address, key);
            text(&machine(id, connector.status()))
        }

        Request::Disconnect { id } => {
            connector.disconnect();
            text(&machine(id, connector.status()))
        }

        Request::Machine { id } => text(&machine(id, connector.status())),

        Request::Stop { id } => match connector.stop_all().await {
            Ok(()) => text(&TextReply::Stopped { id }),
            Err(e) => error(Some(id), e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers `request` with no machine connected.
    async fn ask(engine: &Arc<Engine>, request: &str) -> Reply {
        let connector = Connector::new(Arc::clone(engine), std::time::Duration::from_secs(1));
        handle(engine, &connector, request).await
    }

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
        let reply = ask(&engine(), r#"{"type":"catalog"}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"catalog","signals":[{"id":0,"name":"motor/current","unit":"A","source":""}],"latest_ns":"30"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn frame_should_return_binary_starting_with_the_magic() {
        let request = r#"{"type":"frame","id":3,"signals":[0],"span_ns":40,"buckets":2}"#;

        let reply = ask(&engine(), request).await;

        assert!(matches!(reply, Reply::Binary(bytes) if bytes.starts_with(b"DFR3")));
    }

    #[tokio::test]
    async fn frame_should_report_an_unknown_signal_with_the_request_id() {
        let request = r#"{"type":"frame","id":8,"signals":[99],"span_ns":40,"buckets":2}"#;

        let reply = ask(&engine(), request).await;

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

        let reply = ask(&engine(), request).await;

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""type":"error""#)));
    }

    #[tokio::test]
    async fn frame_should_reject_a_t1_ns_string_that_is_not_an_integer() {
        let request =
            r#"{"type":"frame","id":9,"signals":[0],"t1_ns":"soon","span_ns":40,"buckets":2}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":9,"message":"t1_ns must be an integer in a string"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn frame_should_end_the_window_at_t1_ns_when_it_is_given() {
        let request =
            r#"{"type":"frame","id":1,"signals":[0],"t1_ns":"30","span_ns":20,"buckets":2}"#;

        let Reply::Binary(bytes) = ask(&engine(), request).await else {
            panic!("expected a binary frame");
        };

        let i64_at = |at: usize| i64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
        assert_eq!((i64_at(8), i64_at(16)), (10, 30));
    }

    #[tokio::test]
    async fn frame_should_follow_the_newest_sample_when_t1_ns_is_absent() {
        let request = r#"{"type":"frame","id":1,"signals":[0],"span_ns":20,"buckets":2}"#;

        let Reply::Binary(bytes) = ask(&engine(), request).await else {
            panic!("expected a binary frame");
        };

        // The newest sample is at 30 ns, and the window ends just past it.
        let i64_at = |at: usize| i64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"));
        assert_eq!((i64_at(8), i64_at(16)), (11, 31));
    }

    #[tokio::test]
    async fn frame_should_echo_the_request_id() {
        let request = r#"{"type":"frame","id":77,"signals":[0],"span_ns":40,"buckets":2}"#;

        let Reply::Binary(bytes) = ask(&engine(), request).await else {
            panic!("expected a binary frame");
        };

        assert_eq!(bytes[4..8], 77u32.to_le_bytes());
    }

    #[tokio::test]
    async fn frame_should_report_an_invalid_bucket_count_with_the_request_id() {
        let request = r#"{"type":"frame","id":4,"signals":[0],"span_ns":40,"buckets":0}"#;

        let reply = ask(&engine(), request).await;

        assert!(
            matches!(reply, Reply::Text(json) if json.starts_with(r#"{"type":"error","id":4,"#))
        );
    }

    #[tokio::test]
    async fn read_should_reply_with_both_ends_and_a_summary_in_full_precision() {
        let request = r#"{"type":"read","id":5,"signals":[0],"t0_ns":"10","t1_ns":"20"}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                concat!(
                    r#"{"type":"reading","id":5,"readings":[{"signal":0,"#,
                    r#""at_start":{"t_ns":"10","value":5.0},"#,
                    r#""at_end":{"t_ns":"20","value":-2.0},"#,
                    r#""summary":{"count":2,"min":-2.0,"max":5.0,"mean":1.5}}]}"#
                )
                .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn read_should_send_nothing_for_values_that_do_not_exist() {
        let request = r#"{"type":"read","id":1,"signals":[0],"t0_ns":"-9","t1_ns":"-5"}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"reading","id":1,"readings":[{"signal":0,"at_start":null,"at_end":null,"summary":null}]}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn read_should_send_a_gap_as_a_null_value() {
        let engine = Engine::new(8);
        let id = engine.register("motor/current", "A");
        engine.append(id, &[0], &[f64::NAN]).expect("one sample");

        let reply = ask(
            &Arc::new(engine),
            r#"{"type":"read","id":1,"signals":[0],"t0_ns":"0","t1_ns":"0"}"#,
        )
        .await;

        assert!(
            matches!(reply, Reply::Text(json) if json.contains(r#""at_end":{"t_ns":"0","value":null}"#))
        );
    }

    #[tokio::test]
    async fn read_should_reject_an_end_before_its_start_with_the_request_id() {
        let request = r#"{"type":"read","id":6,"signals":[0],"t0_ns":"20","t1_ns":"10"}"#;

        let reply = ask(&engine(), request).await;

        assert!(
            matches!(reply, Reply::Text(json) if json.starts_with(r#"{"type":"error","id":6,"#))
        );
    }

    #[tokio::test]
    async fn read_should_reject_a_time_that_is_not_an_integer_in_a_string() {
        let request = r#"{"type":"read","id":2,"signals":[0],"t0_ns":"now","t1_ns":"10"}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":2,"message":"t0_ns and t1_ns must be integers in strings"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn read_should_report_an_unknown_signal_with_the_request_id() {
        let request = r#"{"type":"read","id":3,"signals":[42],"t0_ns":"0","t1_ns":"10"}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":3,"message":"unknown signal SignalId(42)"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn profile_should_reply_with_the_call_tree_of_the_window() {
        let engine = Engine::new(8);
        for (t, stack) in [
            (0, &["server", "plan"][..]),
            (1, &["server", "plan"][..]),
            (2, &["server"][..]),
            (9, &["camera"][..]),
        ] {
            engine.append_stack(t, stack).expect("in order");
        }

        let reply = ask(
            &Arc::new(engine),
            r#"{"type":"profile","id":4,"t0_ns":"0","t1_ns":"5"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                concat!(
                    r#"{"type":"profile","id":4,"root":{"name":"all","self":0,"children":["#,
                    r#"{"name":"server","self":1,"children":["#,
                    r#"{"name":"plan","self":2,"children":[]}]}]}}"#
                )
                .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn profile_should_reject_a_time_that_is_not_an_integer_in_a_string() {
        let request = r#"{"type":"profile","id":5,"t0_ns":"0","t1_ns":"later"}"#;

        let reply = ask(&engine(), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":5,"message":"t0_ns and t1_ns must be integers in strings"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn handle_should_reply_with_an_error_when_the_request_type_is_unknown() {
        let reply = ask(&engine(), r#"{"type":"shutdown"}"#).await;

        assert!(
            matches!(reply, Reply::Text(json) if json.starts_with(r#"{"type":"error","id":null,"#))
        );
    }

    #[tokio::test]
    async fn catalog_should_report_no_latest_time_when_the_engine_is_empty() {
        let empty = Arc::new(Engine::new(8));

        let reply = ask(&empty, r#"{"type":"catalog"}"#).await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"catalog","signals":[],"latest_ns":null}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn handle_should_reply_with_an_error_when_the_request_is_not_json() {
        let reply = ask(&engine(), "not json").await;

        assert!(matches!(reply, Reply::Text(json) if json.contains("malformed request")));
    }

    #[tokio::test]
    async fn catalog_should_say_which_machine_a_signal_came_from() {
        let engine = Arc::new(Engine::new(4));
        engine.signal("bench:8080", "motor1/power", "", 4);

        let reply = ask(&engine, r#"{"type":"catalog"}"#).await;

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""source":"bench:8080""#)));
    }

    #[tokio::test]
    async fn machine_should_say_idle_before_anything_is_connected() {
        let reply = ask(&engine(), r#"{"type":"machine","id":4}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"machine","id":4,"state":"idle","address":null,"problem":null,"session":false,"key_id":null,"key_problem":null,"resources":[]}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn machine_should_say_when_the_key_was_refused() {
        let status = Status {
            state: State::Connecting,
            address: Some("bench:8080".to_owned()),
            resources: Vec::new(),
            problem: Some("bench:8080 refused the API key".to_owned()),
            session: false,
            key_id: Some("key-1".to_owned()),
            key_problem: Some(KeyProblem::Refused),
        };

        let reply = text(&machine(7, status));

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""key_problem":"refused""#)));
    }

    #[tokio::test]
    async fn connect_should_reply_at_once_with_the_machine_connecting() {
        let engine = engine();
        let connector = Connector::new(Arc::clone(&engine), std::time::Duration::from_secs(1));

        let reply = handle(
            &engine,
            &connector,
            r#"{"type":"connect","id":2,"address":"localhost:1"}"#,
        )
        .await;

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(r#""state":"connecting","address":"localhost:1""#)),
            "{reply:?}"
        );
    }

    #[tokio::test]
    async fn connect_should_refuse_an_empty_address() {
        let reply = ask(&engine(), r#"{"type":"connect","id":2,"address":"  "}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":2,"message":"an address is needed, like 192.168.1.42:8080"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn disconnect_should_leave_the_machine_idle() {
        let engine = engine();
        let connector = Connector::new(Arc::clone(&engine), std::time::Duration::from_secs(1));
        connector.connect("localhost:1", None);

        let reply = handle(&engine, &connector, r#"{"type":"disconnect","id":3}"#).await;

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""state":"idle""#)));
    }

    #[tokio::test]
    async fn stop_should_report_that_nothing_is_connected() {
        let reply = ask(&engine(), r#"{"type":"stop","id":6}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":6,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn connect_should_say_which_key_it_presents_and_never_the_key() {
        let engine = engine();
        let connector = Connector::new(Arc::clone(&engine), std::time::Duration::from_secs(1));

        let reply = handle(
            &engine,
            &connector,
            r#"{"type":"connect","id":2,"address":"localhost:1","key_id":"key-1","key":"s3cret"}"#,
        )
        .await;

        let Reply::Text(json) = reply else {
            panic!("expected text, got {reply:?}");
        };
        assert!(
            json.contains(r#""key_id":"key-1""#) && !json.contains("s3cret"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn connect_should_refuse_half_an_api_key() {
        let reply = ask(
            &engine(),
            r#"{"type":"connect","id":2,"address":"localhost:1","key_id":"key-1"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":2,"message":"an API key needs both its id and the key"}"#
                    .to_owned()
            )
        );
    }
}
