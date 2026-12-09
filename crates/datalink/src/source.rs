//! The source on the data link (see `disrupt_live`): opening a Foxglove WebSocket server,
//! rosbridge or recordings, how it stands, its topics and problems, playback of files,
//! what each panel wants of it, every panel's questions to its processor, and acting on
//! a live source.
//!
//! The source belongs to the data link, not to a renderer: it outlives a page reloaded,
//! as a machine connection does. What each panel wants of it is that panel's own, said
//! with `source_want` and taken back when its renderer's connection closes.
//!
//! These requests are told apart from the rest by their `type`, which starts with
//! `source` or is `playback`, and are answered out of order, each on a task of its own: a
//! question to a processor may wait a second for a message, and must hold up nothing.
//!
//! A processor's binary answer is sent as bytes laid out so, little endian; decoded by
//! `apps/desktop/src/lib/datalink/answer.ts`, so change both together, and the magic
//! number when the layout changes:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DPA1` |
//! | 4 | 4 | the request's id |
//! | 8 | 8 | the source's epoch when it was asked |
//! | 16 | the rest | the processor's bytes, laid out as it and its panel agree |

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use disrupt_live::event_types::EventType;
use disrupt_live::launch::LaunchStatus;
use disrupt_live::processor::Answer;
use disrupt_live::{
    Compare, Event, EventFrom, Export, ExportState, Kind, Parameter, Playback, PlaybackChange,
    Problem, ProblemAction, Protocol, RecordingEvents, ScriptMessage, ScriptOutput, Sources,
    Status, Stopped, TopicInfo, Viewer,
};
use disrupt_recorder::Recordings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::protocol::Reply;

/// The first four bytes of a processor's binary answer: `DPA1`.
pub(crate) const ANSWER_MAGIC: u32 = u32::from_le_bytes(*b"DPA1");

/// Every request of this module, by `type`.
const TYPES: [&str; 31] = [
    "source_open",
    "source_close",
    "source",
    "source_topics",
    "source_problems",
    "source_want",
    "source_ask",
    "playback",
    "source_advertise",
    "source_publish",
    "source_unadvertise",
    "source_services",
    "source_call",
    "source_parameters",
    "source_set_parameters",
    "source_stop",
    "source_check_bridge",
    "source_launch",
    "source_launch_start",
    "source_launch_stop",
    "source_scripts",
    "source_script_messages",
    "source_events",
    "source_event_save",
    "source_event_delete",
    "event_types",
    "event_type_save",
    "event_type_delete",
    "source_export",
    "source_export_state",
    "source_export_cancel",
];

/// A parameter, as it travels.
#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct WireParameter {
    name: String,
    #[serde(default)]
    value: Option<Value>,
}

/// One request about the source.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
    SourceOpen {
        id: u32,
        kind: String,
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        paths: Vec<String>,
        /// Recordings to compare with `paths`, each in a slot of its own.
        #[serde(default)]
        compare: Vec<WireCompare>,
    },
    SourceClose {
        id: u32,
    },
    Source {
        id: u32,
    },
    SourceTopics {
        id: u32,
    },
    SourceProblems {
        id: u32,
    },
    SourceWant {
        id: u32,
        panel: String,
        #[serde(default)]
        topics: Vec<String>,
    },
    SourceAsk {
        id: u32,
        panel: String,
        processor: String,
        #[serde(default)]
        body: Value,
    },
    Playback {
        id: u32,
        #[serde(default)]
        playing: Option<bool>,
        /// A log time in nanoseconds, as a decimal string.
        #[serde(default)]
        seek_ns: Option<String>,
        #[serde(default)]
        speed: Option<f64>,
        #[serde(default)]
        looping: Option<bool>,
        /// The stretch playback is held to, as two decimal strings; `null` lets it go,
        /// and leaving it out keeps it.
        #[serde(default, deserialize_with = "present")]
        range_ns: Option<Value>,
    },
    SourceAdvertise {
        id: u32,
        topic: String,
        schema: String,
    },
    SourcePublish {
        id: u32,
        topic: String,
        #[serde(default)]
        schema: Option<String>,
        message: Value,
    },
    SourceUnadvertise {
        id: u32,
        topic: String,
    },
    SourceServices {
        id: u32,
    },
    SourceCall {
        id: u32,
        service: String,
        #[serde(default)]
        request: Value,
    },
    SourceParameters {
        id: u32,
        #[serde(default)]
        names: Vec<String>,
    },
    SourceSetParameters {
        id: u32,
        parameters: Vec<WireParameter>,
    },
    SourceStop {
        id: u32,
    },
    SourceCheckBridge {
        id: u32,
    },
    SourceLaunch {
        id: u32,
        #[serde(default)]
        look: bool,
    },
    SourceLaunchStart {
        id: u32,
        kind: String,
        #[serde(default)]
        way: Option<String>,
        #[serde(default)]
        distro: Option<String>,
    },
    SourceLaunchStop {
        id: u32,
    },
    SourceScripts {
        id: u32,
        #[serde(default)]
        outputs: Vec<ScriptOutput>,
    },
    SourceScriptMessages {
        id: u32,
        epoch: u64,
        #[serde(default)]
        messages: Vec<WireScriptMessage>,
    },
    SourceEvents {
        id: u32,
    },
    SourceEventSave {
        id: u32,
        /// The event made here to change; left out, a new one is made.
        #[serde(default)]
        event: Option<String>,
        start_ns: String,
        end_ns: String,
        #[serde(default)]
        metadata: BTreeMap<String, String>,
    },
    SourceEventDelete {
        id: u32,
        event: String,
    },
    EventTypes {
        id: u32,
    },
    EventTypeSave {
        id: u32,
        /// The type to change, by name; left out, a new one is made.
        #[serde(default)]
        was: Option<String>,
        event_type: EventType,
    },
    EventTypeDelete {
        id: u32,
        name: String,
    },
    SourceExport {
        id: u32,
        /// The file to write, a whole path.
        path: String,
        /// The stretch to copy, as two decimal strings.
        range_ns: Value,
        /// The topics to copy; left out or `null`, every topic.
        #[serde(default)]
        topics: Option<Vec<String>>,
        /// Whether a file already there may be replaced.
        #[serde(default)]
        replace: bool,
    },
    SourceExportState {
        id: u32,
    },
    SourceExportCancel {
        id: u32,
    },
}

/// A recording to compare, as it travels: its files, and how far it is slid from
/// starting with the first, in nanoseconds as a decimal string, which may be negative.
#[derive(Debug, Deserialize)]
pub(crate) struct WireCompare {
    paths: Vec<String>,
    #[serde(default)]
    offset_ns: Option<String>,
}

/// What a user script returned, as it travels: the log time as a decimal string, since
/// JavaScript's numbers cannot hold every nanosecond.
#[derive(Debug, Deserialize)]
pub(crate) struct WireScriptMessage {
    topic: String,
    log_time_ns: String,
    message: Value,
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
    Some(serde_json::from_str(text).map_err(|e| error(tag.id, format!("malformed request: {e}"))))
}

fn error(id: Option<u32>, message: impl Into<String>) -> Reply {
    text(&json!({"type": "error", "id": id, "message": message.into()}))
}

fn text(value: &impl Serialize) -> Reply {
    match serde_json::to_string(value) {
        Ok(json) => Reply::Text(json),
        Err(e) => Reply::Text(format!(
            r#"{{"type":"error","id":null,"message":"could not write the reply: {e}"}}"#
        )),
    }
}

/// A processor's binary answer, laid out as the module says.
pub(crate) fn encode_answer(id: u32, epoch: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + bytes.len());
    out.extend_from_slice(&ANSWER_MAGIC.to_le_bytes());
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&epoch.to_le_bytes());
    out.extend_from_slice(bytes);
    out
}

/// A field that was written, even as `null`, which serde would otherwise take for one
/// left out.
fn present<'de, D: serde::Deserializer<'de>>(fields: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(fields).map(Some)
}

/// A playback range as it travels: `null` for none, or its two ends as decimal strings.
fn range_of(value: &Value) -> Result<Option<(u64, u64)>, &'static str> {
    const WRONG: &str = "range_ns must be null or two whole numbers in strings";
    if value.is_null() {
        return Ok(None);
    }
    let ends: Vec<u64> = value
        .as_array()
        .filter(|ends| ends.len() == 2)
        .ok_or(WRONG)?
        .iter()
        .map(|end| end.as_str().and_then(|text| text.parse().ok()))
        .collect::<Option<_>>()
        .ok_or(WRONG)?;
    Ok(Some((ends[0], ends[1])))
}

pub(crate) fn playback_json(playback: &Playback) -> Value {
    json!({
        "start_ns": playback.start_ns.to_string(),
        "end_ns": playback.end_ns.to_string(),
        "at_ns": playback.at_ns.to_string(),
        "playing": playback.playing,
        "speed": playback.speed,
        "looping": playback.looping,
        "range_ns": playback
            .range_ns
            .map(|(from, to)| [from.to_string(), to.to_string()]),
    })
}

fn launch_reply(id: u32, status: &LaunchStatus) -> Reply {
    text(&json!({
        "type": "source_launch",
        "id": id,
        "state": status.state.name(),
        "kind": status.kind.map(protocol_name),
        "way": status.way,
        "way_id": status.way_id,
        "url": status.url,
        "problem": status.problem,
        "log": status.log,
        "looking": status.looking,
        "offers": status.offers.iter().map(|offer| json!({
            "kind": protocol_name(offer.kind),
            "way": offer.way.as_ref().ok(),
            "cannot": offer.way.as_ref().err(),
            "groups": offer.groups.iter().map(|group| json!({
                "id": group.id,
                "title": group.title,
                "detail": group.detail,
                "problem": group.problem,
                "ways": group.ways.iter().map(|way| json!({
                    "id": way.id,
                    "title": way.title,
                    "detail": way.detail,
                    "cannot": way.cannot,
                    "install": way.install,
                    "caveat": way.caveat,
                    "distros": way.distros,
                    "built": way.built,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    }))
}

fn protocol_name(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Foxglove => Kind::Foxglove.name(),
        Protocol::Rosbridge => Kind::Rosbridge.name(),
    }
}

fn status_reply(id: u32, status: &Status) -> Reply {
    text(&json!({
        "type": "source",
        "id": id,
        "kind": status.kind.map(Kind::name),
        "state": status.state.name(),
        "name": status.name,
        "url": status.url,
        "paths": status.paths,
        "problem": status.problem,
        "server": status.server.as_ref().map(|server| json!({
            "name": server.name,
            "protocol": server.protocol,
            "ros_distro": server.ros_distro,
            "ros": server.ros,
            "capabilities": server.capabilities,
        })),
        "since_ns": status.since_ns.map(|ns| ns.to_string()),
        "topics": status.topics,
        "problems": status.problems,
        "epoch": status.epoch,
        "playback": status.playback.as_ref().map(playback_json),
        "compared": status.compared.iter().map(|c| json!({
            "slot": c.slot,
            "prefix": c.prefix,
            "paths": c.paths,
            "offset_ns": c.offset_ns.to_string(),
            "shift_ns": c.shift_ns.to_string(),
            "start_ns": c.start_ns.to_string(),
            "end_ns": c.end_ns.to_string(),
        })).collect::<Vec<_>>(),
        "attempts": status.attempts,
        "retry_ns": status.retry_ns.map(|ns| ns.to_string()),
    }))
}

#[derive(Serialize)]
struct WireTopic<'a> {
    topic: &'a str,
    schema: &'a str,
    encoding: &'a str,
    schema_encoding: &'a str,
    problem: Option<&'a str>,
    subscribed: bool,
    rate_hz: Option<f64>,
    messages: u64,
}

fn topics_reply(id: u32, topics: &[TopicInfo]) -> Reply {
    let topics: Vec<WireTopic<'_>> = topics
        .iter()
        .map(|topic| WireTopic {
            topic: &topic.topic,
            schema: &topic.schema,
            encoding: &topic.encoding,
            schema_encoding: &topic.schema_encoding,
            problem: topic.problem.as_deref(),
            subscribed: topic.subscribed,
            rate_hz: topic.rate_hz,
            messages: topic.messages,
        })
        .collect();
    text(&json!({"type": "source_topics", "id": id, "topics": topics}))
}

#[derive(Serialize)]
struct WireProblem<'a> {
    level: &'a str,
    kind: &'a str,
    topic: Option<&'a str>,
    message: &'a str,
    count: Option<u64>,
    from_ns: Option<String>,
    until_ns: Option<String>,
    action: Option<&'static str>,
    checked_ns: Option<String>,
}

fn problems_reply(id: u32, problems: &[Problem]) -> Reply {
    let problems: Vec<WireProblem<'_>> = problems
        .iter()
        .map(|problem| WireProblem {
            level: problem.level.name(),
            kind: problem.kind.name(),
            topic: problem.topic.as_deref(),
            message: &problem.message,
            count: problem.count,
            from_ns: problem.from_ns.map(|ns| ns.to_string()),
            until_ns: problem.until_ns.map(|ns| ns.to_string()),
            action: problem.action.map(ProblemAction::name),
            checked_ns: problem.action.and_then(|action| match action {
                ProblemAction::CheckBridge { checked_ns } => checked_ns.map(|ns| ns.to_string()),
            }),
        })
        .collect();
    text(&json!({"type": "source_problems", "id": id, "problems": problems}))
}

fn stopped_reply(id: u32, stopped: &Stopped) -> Reply {
    text(&json!({
        "type": "source_stopped",
        "id": id,
        "zeroed": stopped.zeroed,
        "unadvertised": stopped.unadvertised,
        "failed": stopped.failed.iter().map(|(topic, why)| json!({"topic": topic, "why": why})).collect::<Vec<_>>(),
        "cannot": "This app can stop only what it publishes itself, not another program publishing to the robot",
    }))
}

fn parameters_reply(id: u32, parameters: &[Parameter]) -> Reply {
    text(&json!({
        "type": "source_parameters",
        "id": id,
        "parameters": parameters.iter().map(|p| json!({"name": p.name, "value": p.value})).collect::<Vec<_>>(),
    }))
}

/// Answers one request about the source, for `viewer`'s renderer.
///
/// A panel's wants are taken in here, as the request is read, and not on the task its
/// reply is sent from: the tasks run in no particular order, and a panel that wants a
/// topic, then nothing, then the topic again (as React's development double mount says
/// it) would otherwise be left wanting whichever came last to run.
pub(crate) fn answer(
    sources: Arc<Sources>,
    viewer: Arc<Viewer>,
    recordings: Arc<Recordings>,
    request: Request,
) -> impl Future<Output = Reply> + Send + 'static {
    let taken = match request {
        Request::SourceWant { id, panel, topics } => {
            viewer.want(&panel, topics);
            Ok(text(&json!({"type": "source_wanted", "id": id})))
        }
        request => Err(request),
    };
    async move {
        match taken {
            Ok(reply) => reply,
            Err(request) => answer_later(sources, viewer, recordings, request).await,
        }
    }
}

async fn answer_later(
    sources: Arc<Sources>,
    viewer: Arc<Viewer>,
    recordings: Arc<Recordings>,
    request: Request,
) -> Reply {
    match request {
        Request::SourceOpen {
            id,
            kind,
            url,
            paths,
            compare,
        } => {
            let mut others = Vec::with_capacity(compare.len());
            for other in compare {
                let Ok(offset_ns) = other.offset_ns.as_deref().unwrap_or("0").parse::<i64>() else {
                    return error(Some(id), "offset_ns must be a whole number in a string");
                };
                others.push(Compare {
                    paths: other.paths,
                    offset_ns,
                });
            }
            let opened = match Kind::from_name(&kind) {
                Some(Kind::Foxglove) => {
                    sources.connect(Protocol::Foxglove, url.as_deref().unwrap_or(""))
                }
                Some(Kind::Rosbridge) => {
                    sources.connect(Protocol::Rosbridge, url.as_deref().unwrap_or(""))
                }
                Some(Kind::Files) => sources.compare_files(paths, others).await,
                None => {
                    return error(
                        Some(id),
                        format!(
                            "`{kind}` is not a kind of source; open `foxglove`, `rosbridge` or `files`"
                        ),
                    );
                }
            };
            match opened {
                Ok(status) => status_reply(id, &status),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceClose { id } => {
            sources.close();
            status_reply(id, &sources.status())
        }
        Request::Source { id } => status_reply(id, &sources.status()),
        Request::SourceTopics { id } => topics_reply(id, &sources.topics()),
        Request::SourceProblems { id } => problems_reply(id, &sources.problems()),
        Request::SourceWant { id, .. } => {
            error(Some(id), "a panel's wants are taken in as they are read")
        }
        Request::SourceAsk {
            id,
            panel,
            processor,
            body,
        } => match viewer.ask(&panel, &processor, body).await {
            Ok((epoch, Answer::Json(body))) => text(&json!({
                "type": "source_answer",
                "id": id,
                "epoch": epoch,
                "body": body,
            })),
            Ok((epoch, Answer::Binary(bytes))) => Reply::Binary(encode_answer(id, epoch, &bytes)),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::Playback {
            id,
            playing,
            seek_ns,
            speed,
            looping,
            range_ns,
        } => {
            let seek_ns = match seek_ns.as_deref().map(str::parse::<u64>).transpose() {
                Ok(seek) => seek,
                Err(_) => return error(Some(id), "seek_ns must be a whole number in a string"),
            };
            let range_ns = match range_ns.as_ref().map(range_of).transpose() {
                Ok(range) => range,
                Err(why) => return error(Some(id), why),
            };
            match sources.playback(PlaybackChange {
                playing,
                seek_ns,
                speed,
                looping,
                range_ns,
            }) {
                Ok(playback) => text(&json!({
                    "type": "playback",
                    "id": id,
                    "playback": playback_json(&playback),
                    "epoch": sources.status().epoch,
                })),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceAdvertise { id, topic, schema } => {
            match sources.advertise(&topic, &schema).await {
                Ok(published) => text(&json!({
                    "type": "source_published",
                    "id": id,
                    "topic": published.topic,
                    "schema": published.schema,
                    "encoding": published.encoding,
                })),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourcePublish {
            id,
            topic,
            schema,
            message,
        } => match sources.publish(&topic, schema.as_deref(), &message).await {
            Ok(published) => text(&json!({
                "type": "source_published",
                "id": id,
                "topic": published.topic,
                "schema": published.schema,
                "encoding": published.encoding,
            })),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceUnadvertise { id, topic } => match sources.unadvertise(&topic).await {
            Ok(()) => text(&json!({"type": "source_unadvertised", "id": id})),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceServices { id } => match sources.services().await {
            Ok(services) => text(&json!({
                "type": "source_services",
                "id": id,
                "services": services.iter().map(|(name, ty)| json!({"name": name, "type": ty})).collect::<Vec<_>>(),
            })),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceCall {
            id,
            service,
            request,
        } => match sources.call(&service, &request).await {
            Ok(called) => {
                text(&json!({"type": "source_called", "id": id, "response": called.response}))
            }
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceParameters { id, names } => match sources.parameters(&names).await {
            Ok(parameters) => parameters_reply(id, &parameters),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceSetParameters { id, parameters } => {
            let parameters: Vec<Parameter> = parameters
                .into_iter()
                .map(|p| Parameter {
                    name: p.name,
                    value: p.value,
                })
                .collect();
            match sources.set_parameters(&parameters).await {
                Ok(parameters) => parameters_reply(id, &parameters),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceStop { id } => stopped_reply(id, &sources.stop().await),
        Request::SourceCheckBridge { id } => match sources.check_bridge().await {
            Ok(()) => problems_reply(id, &sources.problems()),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::SourceLaunch { id, look } => {
            let launcher = sources.launcher();
            let status = if look {
                launcher.look_again().await
            } else {
                launcher.status()
            };
            launch_reply(id, &status)
        }
        Request::SourceLaunchStart {
            id,
            kind,
            way,
            distro,
        } => {
            let protocol = match Kind::from_name(&kind) {
                Some(Kind::Foxglove) => Protocol::Foxglove,
                Some(Kind::Rosbridge) => Protocol::Rosbridge,
                _ => {
                    return error(
                        Some(id),
                        format!("`{kind}` is not a bridge; start `foxglove` or `rosbridge`"),
                    );
                }
            };
            let connecting = Arc::clone(&sources);
            match sources.launcher().start(
                protocol,
                way.as_deref(),
                distro.as_deref(),
                move |url| {
                    // Said in the source's own status, as any connection that fails is.
                    let _ = connecting.connect(protocol, &url);
                },
            ) {
                Ok(status) => launch_reply(id, &status),
                Err(problem) => error(Some(id), problem),
            }
        }
        Request::SourceLaunchStop { id } => launch_reply(id, &sources.launcher().stop()),
        Request::SourceScripts { id, outputs } => {
            let taken: Vec<Option<String>> = viewer
                .set_scripts(&outputs)
                .into_iter()
                .map(Result::err)
                .collect();
            text(&json!({"type": "source_scripts", "id": id, "taken": taken}))
        }
        Request::SourceScriptMessages {
            id,
            epoch,
            messages,
        } => {
            let mut read = Vec::with_capacity(messages.len());
            for message in messages {
                let Ok(log_time) = message.log_time_ns.parse::<u64>() else {
                    return error(Some(id), "log_time_ns must be a whole number in a string");
                };
                read.push(ScriptMessage {
                    topic: message.topic,
                    log_time,
                    message: message.message,
                });
            }
            // Handing on is quick but takes locks the processors share, so it is done
            // off the async threads.
            let viewer = Arc::clone(&viewer);
            let handed =
                tokio::task::spawn_blocking(move || viewer.script_messages(epoch, read)).await;
            match handed {
                Ok(handed) => text(&json!({
                    "type": "source_script_messages",
                    "id": id,
                    "handed": handed,
                })),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        // Events read files and write one, so off the async threads.
        Request::SourceEvents { id } => {
            let listed = tokio::task::spawn_blocking(move || {
                let mut found = sources.events()?;
                found.events.extend(episodes_of(&recordings, &found));
                found.events.sort_by_key(|e| (e.start_ns, e.end_ns));
                Ok::<_, disrupt_live::LiveError>(found)
            })
            .await;
            match listed {
                Ok(Ok(found)) => text(&json!({
                    "type": "source_events",
                    "id": id,
                    "kept": found.kept,
                    "events": found.events.iter().map(event_json).collect::<Vec<_>>(),
                })),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceEventSave {
            id,
            event,
            start_ns,
            end_ns,
            metadata,
        } => {
            let (Ok(start), Ok(end)) = (start_ns.parse::<u64>(), end_ns.parse::<u64>()) else {
                return error(
                    Some(id),
                    "start_ns and end_ns must be whole numbers in strings",
                );
            };
            let saved = tokio::task::spawn_blocking(move || {
                sources.save_event(event.as_deref(), start, end, metadata)
            })
            .await;
            match saved {
                Ok(Ok(event)) => text(&json!({
                    "type": "source_event",
                    "id": id,
                    "event": event_json(&event),
                })),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceExport {
            id,
            path,
            range_ns,
            topics,
            replace,
        } => {
            let range = match range_of(&range_ns) {
                Ok(Some((from, to))) => from..=to,
                Ok(None) => {
                    return error(Some(id), "range_ns must be two whole numbers in strings");
                }
                Err(why) => return error(Some(id), why),
            };
            match sources.export(Export {
                path: path.into(),
                range,
                topics: topics.map(|topics| topics.into_iter().collect()),
                replace,
            }) {
                Ok(state) => export_reply(id, &state),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceExportState { id } => export_reply(id, &sources.export_state()),
        // Waits for the writing thread to stop and take its partial file away.
        Request::SourceExportCancel { id } => {
            match tokio::task::spawn_blocking(move || sources.cancel_export()).await {
                Ok(state) => export_reply(id, &state),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::SourceEventDelete { id, event } => {
            let deleted = tokio::task::spawn_blocking(move || sources.delete_event(&event)).await;
            match deleted {
                Ok(Ok(())) => text(&json!({"type": "source_event_deleted", "id": id})),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(e) => error(Some(id), e.to_string()),
            }
        }
        Request::EventTypes { id } => types_reply(
            id,
            tokio::task::spawn_blocking(move || sources.event_types()).await,
        ),
        Request::EventTypeSave {
            id,
            was,
            event_type,
        } => types_reply(
            id,
            tokio::task::spawn_blocking(move || {
                sources.save_event_type(was.as_deref(), event_type)
            })
            .await,
        ),
        Request::EventTypeDelete { id, name } => types_reply(
            id,
            tokio::task::spawn_blocking(move || sources.delete_event_type(&name)).await,
        ),
    }
}

/// Every event type, as it travels, once a question about them is answered.
fn types_reply(
    id: u32,
    answer: Result<Result<Vec<EventType>, disrupt_live::LiveError>, tokio::task::JoinError>,
) -> Reply {
    match answer {
        Ok(Ok(types)) => text(&json!({"type": "event_types", "id": id, "types": types})),
        Ok(Err(e)) => error(Some(id), e.to_string()),
        Err(e) => error(Some(id), e.to_string()),
    }
}

/// How the export under way, or the last one, stands, as it travels.
fn export_reply(id: u32, state: &ExportState) -> Reply {
    let path = |path: &std::path::Path| path.display().to_string();
    let export = match state {
        ExportState::Idle => json!({"state": "idle"}),
        ExportState::Writing {
            path: to,
            done,
            messages,
            bytes,
        } => json!({
            "state": "writing",
            "path": path(to),
            "done": done,
            "messages": messages,
            "bytes": bytes,
        }),
        ExportState::Done(done) => json!({
            "state": "done",
            "path": path(&done.path),
            "done": 1.0,
            "messages": done.messages,
            "bytes": done.bytes,
            "file_bytes": done.file_bytes,
            "topics": done.topics,
            "latched": done.latched,
            "events": done.events,
            "took_ms": done.took.as_secs_f64() * 1e3,
        }),
        ExportState::Failed { path: to, problem } => {
            json!({"state": "failed", "path": path(to), "problem": problem})
        }
        ExportState::Cancelled { path: to } => json!({"state": "cancelled", "path": path(to)}),
    };
    text(&json!({"type": "source_export", "id": id, "export": export}))
}

/// The episodes marked on the machines the app's own recordings among those open were
/// of, with any part in their time, as events: named, with their note and who marked
/// them as properties.
fn episodes_of(recordings: &Recordings, found: &RecordingEvents) -> Vec<Event> {
    let start = i64::try_from(found.start_ns).unwrap_or(i64::MAX);
    let end = i64::try_from(found.end_ns).unwrap_or(i64::MAX);
    found
        .machines
        .iter()
        .flat_map(|machine| recordings.episodes(machine, start, end))
        .map(|episode| {
            let mut metadata = BTreeMap::from([
                ("name".to_owned(), episode.name),
                ("by".to_owned(), episode.by),
                ("machine".to_owned(), episode.machine),
            ]);
            if !episode.note.is_empty() {
                metadata.insert("note".to_owned(), episode.note);
            }
            Event {
                id: format!("episode:{}", episode.id),
                start_ns: u64::try_from(episode.t0_ns).unwrap_or(0),
                end_ns: u64::try_from(episode.t1_ns).unwrap_or(0),
                metadata,
                from: EventFrom::Episode,
                slot: None,
            }
        })
        .collect()
}

/// An event as it travels: times as decimal strings, since a JavaScript number cannot
/// hold every nanosecond.
fn event_json(event: &Event) -> Value {
    json!({
        "id": event.id,
        "start_ns": event.start_ns.to_string(),
        "end_ns": event.end_ns.to_string(),
        "metadata": event.metadata,
        "from": event.from.name(),
        "slot": event.slot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playback_range_should_be_kept_let_go_or_refused_as_written() {
        let parsed = |text: &str| match parse(text) {
            Some(Ok(Request::Playback { range_ns, .. })) => range_ns,
            other => panic!("{other:?}"),
        };

        assert_eq!(parsed(r#"{"type":"playback","id":1}"#), None);
        let null = parsed(r#"{"type":"playback","id":1,"range_ns":null}"#);
        assert_eq!(null.as_ref().map(range_of), Some(Ok(None)));
        let both = parsed(r#"{"type":"playback","id":1,"range_ns":["5","9"]}"#);
        assert_eq!(both.as_ref().map(range_of), Some(Ok(Some((5, 9)))));
        let wrong = parsed(r#"{"type":"playback","id":1,"range_ns":[5,9]}"#);
        assert!(wrong.as_ref().map(range_of).is_some_and(|r| r.is_err()));
    }

    #[test]
    fn playback_should_travel_with_its_range_in_strings() {
        let playback = Playback {
            start_ns: 1,
            end_ns: 10,
            at_ns: 2,
            playing: false,
            speed: 1.0,
            looping: true,
            range_ns: Some((3, 1_763_400_000_000_000_001)),
        };

        assert_eq!(
            playback_json(&playback)["range_ns"],
            json!(["3", "1763400000000000001"])
        );
        let none = Playback {
            range_ns: None,
            ..playback
        };
        assert_eq!(playback_json(&none)["range_ns"], Value::Null);
    }

    #[test]
    fn parse_should_leave_other_requests_alone() {
        assert!(parse(r#"{"type":"frame","id":1,"signals":[],"span_ns":1,"buckets":1}"#).is_none());
        assert!(parse(r#"{"type":"catalog"}"#).is_none());
        assert!(parse(r#"{"type":"stop","id":3}"#).is_none());
        assert!(parse("not json").is_none());
    }

    #[test]
    fn an_event_type_should_be_read_with_its_properties_and_the_name_it_had() {
        let parsed = parse(
            r#"{"type":"event_type_save","id":4,"was":"slip","event_type":{"name":"skid","color":3,"properties":[{"key":"surface","kind":"select","required":true,"options":["tile"]},{"key":"note","kind":"multiline_text"}]}}"#,
        );

        let Some(Ok(Request::EventTypeSave {
            id,
            was,
            event_type,
        })) = parsed
        else {
            panic!("{parsed:?}");
        };
        assert_eq!((id, was.as_deref()), (4, Some("slip")));
        assert_eq!(event_type.name, "skid");
        assert_eq!(event_type.properties.len(), 2);
        assert!(event_type.properties[0].required);
        assert!(!event_type.properties[1].required);
        assert!(matches!(
            parse(r#"{"type":"event_type_delete","id":5,"name":"skid"}"#),
            Some(Ok(Request::EventTypeDelete { id: 5, .. }))
        ));
        assert!(matches!(
            parse(r#"{"type":"event_types","id":6}"#),
            Some(Ok(Request::EventTypes { id: 6 }))
        ));
    }

    #[test]
    fn parse_should_take_its_own_requests() {
        let parsed = parse(
            r#"{"type":"source_ask","id":3,"panel":"p1","processor":"raw_messages","body":{"topic":"/a"}}"#,
        );

        assert!(matches!(
            parsed,
            Some(Ok(Request::SourceAsk { id: 3, ref panel, ref processor, ref body }))
                if panel == "p1" && processor == "raw_messages" && body["topic"] == "/a"
        ));
    }

    #[test]
    fn parse_should_say_what_is_wrong_with_a_malformed_request_of_its_own_naming_its_id() {
        let parsed = parse(r#"{"type":"source_ask","id":3}"#);

        let Some(Err(Reply::Text(reply))) = parsed else {
            panic!("{parsed:?}");
        };
        let reply: Value = serde_json::from_str(&reply).expect("JSON");
        assert_eq!(reply["id"], 3);
        assert!(
            reply["message"]
                .as_str()
                .is_some_and(|m| m.contains("malformed request")),
            "{reply}"
        );
    }

    #[test]
    fn problem_the_person_can_check_again_should_say_so_and_when_it_was_checked() {
        let problem = |action| Problem {
            level: disrupt_live::Level::Warning,
            kind: disrupt_live::ProblemKind::KeepsOne,
            topic: None,
            message: "keeps one".into(),
            count: None,
            from_ns: None,
            until_ns: None,
            action,
        };
        let problems = [
            problem(Some(ProblemAction::CheckBridge {
                checked_ns: Some(1_764_000_000_000_000_001),
            })),
            problem(Some(ProblemAction::CheckBridge { checked_ns: None })),
            problem(None),
        ];

        let Reply::Text(reply) = problems_reply(9, &problems) else {
            panic!("text");
        };
        let reply: Value = serde_json::from_str(&reply).expect("JSON");

        assert_eq!(reply["problems"][0]["action"], "check_bridge");
        // As a string: JavaScript's numbers cannot hold every nanosecond.
        assert_eq!(reply["problems"][0]["checked_ns"], "1764000000000000001");
        assert_eq!(reply["problems"][1]["action"], "check_bridge");
        assert_eq!(reply["problems"][1]["checked_ns"], Value::Null);
        assert_eq!(reply["problems"][2]["action"], Value::Null);
    }

    #[test]
    fn parse_should_take_a_scripts_outputs_and_what_it_returned() {
        let outputs = parse(
            r#"{"type":"source_scripts","id":5,"outputs":[{"topic":"/d","schema_name":"d","schema":"{}"}]}"#,
        );
        let returned = parse(
            r#"{"type":"source_script_messages","id":6,"epoch":2,"messages":[{"topic":"/d","log_time_ns":"1764000000000000001","message":{"data":2}}]}"#,
        );

        assert!(matches!(
            outputs,
            Some(Ok(Request::SourceScripts { id: 5, ref outputs }))
                if outputs[0].topic == "/d" && outputs[0].schema.as_deref() == Some("{}")
        ));
        assert!(matches!(
            returned,
            Some(Ok(Request::SourceScriptMessages { id: 6, epoch: 2, ref messages }))
                if messages[0].log_time_ns == "1764000000000000001"
        ));
    }

    #[tokio::test]
    async fn script_output_should_be_taken_and_its_messages_handed_on() {
        let sources =
            Arc::new(Sources::new(Arc::new(disrupt_engine::Engine::new(10))).expect("starts"));
        let viewer = Arc::new(sources.viewer());
        viewer.want("plot", vec!["/d".into()]);
        let ask = |request: &str| {
            let Some(Ok(request)) = parse(request) else {
                panic!("parses");
            };
            answer(
                Arc::clone(&sources),
                Arc::clone(&viewer),
                Arc::new(Recordings::off()),
                request,
            )
        };

        let Reply::Text(taken) = ask(
            r#"{"type":"source_scripts","id":1,"outputs":[{"topic":"/d","schema_name":"d"},{"topic":"/d","schema_name":"d"}]}"#,
        )
        .await
        else {
            panic!("text");
        };
        let Reply::Text(handed) = ask(&format!(
            r#"{{"type":"source_script_messages","id":2,"epoch":{},"messages":[{{"topic":"/d","log_time_ns":"5","message":{{"data":2}}}}]}}"#,
            sources.status().epoch
        ))
        .await
        else {
            panic!("text");
        };

        let taken: Value = serde_json::from_str(&taken).expect("JSON");
        let handed: Value = serde_json::from_str(&handed).expect("JSON");
        assert_eq!(
            taken["taken"],
            json!([null, "Output \"/d\" must be unique"])
        );
        assert_eq!(handed["handed"], 1);
    }

    #[test]
    fn parse_should_take_a_check_of_the_bridge() {
        assert!(matches!(
            parse(r#"{"type":"source_check_bridge","id":4}"#),
            Some(Ok(Request::SourceCheckBridge { id: 4 }))
        ));
    }

    /// The bytes in `fixtures/answer.bin` are what the renderer's decoder is tested
    /// against (`apps/desktop/src/lib/datalink/answer.test.ts`). After a deliberate
    /// change to the layout, regenerate them with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-datalink fixture`, and update the
    /// decoder and its magic number.
    #[test]
    fn encode_answer_should_match_the_fixture_shared_with_the_decoder() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/answer.bin");
        let bytes = encode_answer(0x0102_0304, 7, &[0xde, 0xad, 0xbe, 0xef, 0x00, 0x01]);
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &bytes).expect("the fixture can be written");
        }

        let stored = std::fs::read(path).expect("the fixture exists");

        assert_eq!(bytes, stored);
        assert_eq!(&bytes[..4], b"DPA1");
        assert_eq!(&bytes[4..8], &0x0102_0304u32.to_le_bytes());
        assert_eq!(&bytes[8..16], &7u64.to_le_bytes());
        assert_eq!(&bytes[16..], &[0xde, 0xad, 0xbe, 0xef, 0x00, 0x01]);
    }
}
