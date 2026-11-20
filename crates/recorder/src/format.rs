//! What a recording holds, and how each kind of message is written and read back.
//!
//! Every message is JSON with a JSON Schema, which tools such as Foxglove read without
//! help from us, and its log time is when it happened, in nanoseconds since 1970.
//!
//! | Topic | Schema | One message is |
//! |---|---|---|
//! | `/signals/<name>` | `disrupt.Sample` | one sample, `{"value"}`; `null` is a gap. The channel's metadata holds the signal's `name`, `unit` and `source` |
//! | `/agent/calls` | `disrupt.AgentCall` | one call an agent made, as it ended, or the operator holding agents' moves with Stop or allowing them again (`kind`) |
//! | `/machine/log` | `disrupt.LogEntry` | one entry of viam-server's log |
//! | `/machine/commands` | `disrupt.Command` | one command the operator sent a component |
//! | `/machine/stops` | `disrupt.Stop` | the operator pressing Stop |
//! | `/cameras/<camera>` | `foxglove.CompressedImage` | one picture; `frame_id` is the camera's sensor |
//! | `/clouds/<camera>` | `foxglove.PointCloud` | one point cloud, as kept to look back at; written by the `cloud` module |
//! | `/segments/<camera>`, `/segment_points/<camera>` | `foxglove.SceneUpdate`, `foxglove.PointCloud` | what a vision service found in 3D in the camera's view, as kept to look back at, and the objects' points, each numbered by its object, at the same log time; written by the `segments` module |
//! | `/vision/<camera>` | `disrupt.VisionResults` | what a vision service found in the picture of `/cameras/<camera>` with the same log time and sensor |
//! | `/machine/frames` | `disrupt.FrameSystem` | the machine's frame system, as `disrupt_machine::FrameSystem` writes it, when a file starts and whenever it changes |
//! | `/motion/plans`, `/motion/runs` | `disrupt.Plan`, `disrupt.PlanRun` | a plan of an arm's move, and what became of a run of it; written by the `moves` module |
//! | `/drawings/changes`, `/drawings/points/<id>` | `disrupt.DrawingChange`, `foxglove.PointCloud` | a change to what programs drew with Viam's visualizer client, and a drawn thing's points; written by the `drawn` module |
//! | `/world_state/<store>`, `/world_state/stores` | `foxglove.SceneUpdate`, `disrupt.WorldStateStore` | things a world state store added, changed or took away, and how each store was followed; written by the `world_state` module |
//!
//! A metadata record named `disrupt` says which machine was recorded, under what name,
//! and whether the recording was started by hand.

use std::collections::BTreeMap;

use base64::Engine as _;
use disrupt_agent::{Call, CallKind, CallState, Decider, Group};
use disrupt_machine::{Classification, Detection, Image, Level, LogEntry, Seen};
use serde::{Deserialize, Serialize};

/// The profile written in each file's header.
pub(crate) const PROFILE: &str = "disrupt";
/// The name of the metadata record that describes a recording.
pub(crate) const ABOUT: &str = "disrupt";

pub(crate) const SIGNALS: &str = "/signals/";
pub(crate) const CALLS: &str = "/agent/calls";
pub(crate) const LOG: &str = "/machine/log";
pub(crate) const COMMANDS: &str = "/machine/commands";
pub(crate) const STOPS: &str = "/machine/stops";
pub(crate) const CAMERAS: &str = "/cameras/";
pub(crate) const VISION: &str = "/vision/";
pub(crate) const FRAMES: &str = "/machine/frames";

/// A kind of message: its schema's name and the schema itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Kind {
    pub(crate) name: &'static str,
    pub(crate) schema: &'static str,
}

pub(crate) const SAMPLE: Kind = Kind {
    name: "disrupt.Sample",
    schema: r#"{"type":"object","properties":{"value":{"type":["number","null"],"description":"The value; null where nothing was measured"}},"required":["value"]}"#,
};

pub(crate) const CALL: Kind = Kind {
    name: "disrupt.AgentCall",
    schema: r#"{"type":"object","properties":{"id":{"type":"integer"},"agent":{"type":"string"},"tool":{"type":"string"},"words":{"type":"string"},"arguments":{},"group":{"type":["string","null"],"enum":["read","move",null]},"t_start_ns":{"type":"integer"},"t_end_ns":{"type":["integer","null"]},"state":{"type":"string"},"decided_by":{"type":"string"},"outcome":{"type":"string"},"kind":{"type":"string","enum":["agent","hold","allow"],"description":"agent: a call an agent made; hold: the operator pressed Stop, holding agents' moves; allow: the operator let agents move again"}}}"#,
};

pub(crate) const LOG_ENTRY: Kind = Kind {
    name: "disrupt.LogEntry",
    schema: r#"{"type":"object","properties":{"t_ns":{"type":"integer"},"level":{"type":"string","enum":["debug","info","warn","error"]},"logger":{"type":"string"},"caller":{"type":"string"},"message":{"type":"string"},"fields":{"type":["string","null"]}}}"#,
};

pub(crate) const COMMAND: Kind = Kind {
    name: "disrupt.Command",
    schema: r#"{"type":"object","properties":{"component":{"type":"string"},"method":{"type":"string"},"detail":{"type":"string"}}}"#,
};

pub(crate) const STOP: Kind = Kind {
    name: "disrupt.Stop",
    schema: r#"{"type":"object","properties":{}}"#,
};

pub(crate) const FRAME_SYSTEM: Kind = Kind {
    name: "disrupt.FrameSystem",
    schema: r#"{"type":"object","properties":{"frames":{"type":"array","description":"Each part with a frame: its name, parent, offset from it in millimetres with a quaternion, its geometry, its kinematic model, and the signals that hold its joints' positions"}},"required":["frames"]}"#,
};

/// Foxglove's own picture message, so a recording's pictures show in Foxglove.
pub(crate) const PICTURE: Kind = Kind {
    name: "foxglove.CompressedImage",
    schema: r#"{"type":"object","properties":{"timestamp":{"type":"object","properties":{"sec":{"type":"integer","minimum":0},"nsec":{"type":"integer","minimum":0,"maximum":999999999}}},"frame_id":{"type":"string"},"data":{"type":"string","contentEncoding":"base64"},"format":{"type":"string"}}}"#,
};

pub(crate) const SEEN: Kind = Kind {
    name: "disrupt.VisionResults",
    schema: r#"{"type":"object","properties":{"source":{"type":"string","description":"The camera's sensor that took the picture"},"service":{"type":"string","description":"The vision service"},"detections":{"type":"array","items":{"type":"object","properties":{"label":{"type":"string"},"confidence":{"type":"number"},"pixels":{"type":["array","null"],"items":{"type":"integer"},"description":"Left, top, right and bottom edges in pixels"},"fractions":{"type":["array","null"],"items":{"type":"number"},"description":"The same, as fractions of the picture's width and height"}}}},"classifications":{"type":"array","items":{"type":"object","properties":{"label":{"type":"string"},"confidence":{"type":"number"}}}},"problem":{"type":["string","null"],"description":"Why the service found nothing, when it failed"}}}"#,
};

/// A time in nanoseconds since 1970 as MCAP keeps it. Times before 1970 do not occur
/// on a machine's clock and are kept as 1970.
pub(crate) fn log_time(t_ns: i64) -> u64 {
    u64::try_from(t_ns).unwrap_or(0)
}

/// A log time read back.
pub(crate) fn from_log_time(t: u64) -> i64 {
    i64::try_from(t).unwrap_or(i64::MAX)
}

/// One sample. A gap travels as `null`.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SampleMessage {
    pub(crate) value: Option<f64>,
}

impl SampleMessage {
    pub(crate) fn new(value: f64) -> Self {
        Self {
            value: value.is_finite().then_some(value),
        }
    }

    pub(crate) fn value(&self) -> f64 {
        self.value.unwrap_or(f64::NAN)
    }
}

/// The metadata of a signal's channel.
pub(crate) fn signal_metadata(name: &str, unit: &str, source: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("name".to_owned(), name.to_owned()),
        ("unit".to_owned(), unit.to_owned()),
        ("source".to_owned(), source.to_owned()),
    ])
}

/// An agent's call, as recorded.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CallMessage {
    id: u64,
    agent: String,
    tool: String,
    words: String,
    arguments: serde_json::Value,
    group: Option<Group>,
    t_start_ns: i64,
    t_end_ns: Option<i64>,
    state: CallState,
    decided_by: Decider,
    outcome: String,
    /// Absent from recordings made before the operator could hold agents.
    #[serde(default)]
    kind: CallKind,
    /// The plan it showed or ran, by number. Recordings made before plans have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plan: Option<u64>,
}

impl From<&Call> for CallMessage {
    fn from(call: &Call) -> Self {
        Self {
            id: call.id,
            agent: call.agent.clone(),
            tool: call.tool.clone(),
            words: call.words.clone(),
            arguments: call.arguments.clone(),
            group: call.group,
            t_start_ns: call.t_start_ns,
            t_end_ns: call.t_end_ns,
            state: call.state,
            decided_by: call.decided_by,
            outcome: call.outcome.clone(),
            kind: call.kind,
            plan: call.plan,
        }
    }
}

impl From<CallMessage> for Call {
    fn from(message: CallMessage) -> Self {
        Self {
            id: message.id,
            agent: message.agent,
            tool: message.tool,
            words: message.words,
            arguments: message.arguments,
            group: message.group,
            t_start_ns: message.t_start_ns,
            t_end_ns: message.t_end_ns,
            state: message.state,
            decided_by: message.decided_by,
            outcome: message.outcome,
            kind: message.kind,
            plan: message.plan,
        }
    }
}

/// A log entry, as recorded.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct LogMessage {
    t_ns: i64,
    level: String,
    logger: String,
    caller: String,
    message: String,
    fields: Option<String>,
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Debug => "debug",
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

fn level_of(name: &str) -> Level {
    match name {
        "debug" => Level::Debug,
        "warn" => Level::Warn,
        "error" => Level::Error,
        _ => Level::Info,
    }
}

impl From<&LogEntry> for LogMessage {
    fn from(entry: &LogEntry) -> Self {
        Self {
            t_ns: entry.t_ns,
            level: level_name(entry.level).to_owned(),
            logger: entry.logger.clone(),
            caller: entry.caller.clone(),
            message: entry.message.clone(),
            fields: entry.fields.clone(),
        }
    }
}

impl From<LogMessage> for LogEntry {
    fn from(message: LogMessage) -> Self {
        Self {
            t_ns: message.t_ns,
            level: level_of(&message.level),
            logger: message.logger,
            caller: message.caller,
            message: message.message,
            fields: message.fields,
        }
    }
}

/// A command the operator sent.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct CommandMessage {
    pub(crate) component: String,
    /// viam-server's name for it, such as `SetPower`.
    pub(crate) method: String,
    /// Everything it carried.
    pub(crate) detail: String,
}

/// The operator pressing Stop.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct StopMessage {}

#[derive(Debug, Serialize, Deserialize)]
struct Timestamp {
    sec: u64,
    nsec: u32,
}

/// One picture, in Foxglove's form.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct PictureMessage {
    timestamp: Timestamp,
    /// The camera's sensor.
    frame_id: String,
    /// The picture, base64.
    data: String,
    /// `jpeg`, `png` or `webp` as Foxglove names them, or the picture's MIME type when
    /// Foxglove has no name for it.
    format: String,
}

impl PictureMessage {
    pub(crate) fn new(t_ns: i64, image: &Image) -> Self {
        let t = log_time(t_ns);
        let format = match image.mime.as_str() {
            "image/jpeg" => "jpeg",
            "image/png" => "png",
            "image/webp" => "webp",
            other => other,
        };
        Self {
            timestamp: Timestamp {
                sec: t / 1_000_000_000,
                // Below a billion, so it fits.
                nsec: u32::try_from(t % 1_000_000_000).unwrap_or(0),
            },
            frame_id: image.source.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&image.bytes),
            format: format.to_owned(),
        }
    }

    /// The camera's sensor that took it.
    pub(crate) fn source(&self) -> &str {
        &self.frame_id
    }

    /// The picture, or `None` when its data is not base64.
    pub(crate) fn image(self) -> Option<Image> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(self.data.as_bytes())
            .ok()?;
        let mime = match self.format.as_str() {
            "jpeg" => "image/jpeg".to_owned(),
            "png" => "image/png".to_owned(),
            "webp" => "image/webp".to_owned(),
            other => other.to_owned(),
        };
        Some(Image {
            source: self.frame_id,
            mime,
            bytes,
        })
    }
}

/// What a vision service found in one picture, as recorded beside it.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct SeenMessage {
    /// The sensor of the picture it belongs to, as its `frame_id` says.
    source: String,
    service: String,
    detections: Vec<DetectionMessage>,
    classifications: Vec<ClassificationMessage>,
    problem: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DetectionMessage {
    label: String,
    confidence: f64,
    pixels: Option<[i64; 4]>,
    fractions: Option<[f64; 4]>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ClassificationMessage {
    label: String,
    confidence: f64,
}

impl SeenMessage {
    pub(crate) fn new(source: &str, seen: &Seen) -> Self {
        Self {
            source: source.to_owned(),
            service: seen.service.clone(),
            detections: seen
                .detections
                .iter()
                .map(|d| DetectionMessage {
                    label: d.label.clone(),
                    confidence: d.confidence,
                    pixels: d.pixels,
                    fractions: d.fractions,
                })
                .collect(),
            classifications: seen
                .classifications
                .iter()
                .map(|c| ClassificationMessage {
                    label: c.label.clone(),
                    confidence: c.confidence,
                })
                .collect(),
            problem: seen.problem.clone(),
        }
    }

    /// The sensor of the picture it belongs to.
    pub(crate) fn source(&self) -> &str {
        &self.source
    }

    pub(crate) fn seen(self) -> Seen {
        Seen {
            service: self.service,
            detections: self
                .detections
                .into_iter()
                .map(|d| Detection {
                    label: d.label,
                    confidence: d.confidence,
                    pixels: d.pixels,
                    fractions: d.fractions,
                })
                .collect(),
            classifications: self
                .classifications
                .into_iter()
                .map(|c| Classification {
                    label: c.label,
                    confidence: c.confidence,
                })
                .collect(),
            problem: self.problem,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_call(plan: Option<u64>) -> Call {
        Call {
            id: 3,
            agent: "Claude Code".to_owned(),
            tool: "control".to_owned(),
            words: "Move arm1's end".to_owned(),
            arguments: serde_json::json!({}),
            group: Some(Group::Move),
            t_start_ns: 1,
            t_end_ns: Some(2),
            state: CallState::Done,
            decided_by: Decider::Operator,
            outcome: "Done".to_owned(),
            kind: CallKind::Agent,
            plan,
        }
    }

    #[test]
    fn call_message_should_keep_the_plan_a_call_ran() {
        let json = serde_json::to_vec(&CallMessage::from(&a_call(Some(7)))).expect("serialises");

        let back: CallMessage = serde_json::from_slice(&json).expect("parses");

        assert_eq!(Call::from(back).plan, Some(7));
    }

    #[test]
    fn call_message_recorded_before_plans_should_read_back_with_none() {
        let mut json =
            serde_json::to_value(CallMessage::from(&a_call(Some(7)))).expect("serialises");
        json.as_object_mut().expect("an object").remove("plan");

        let back: CallMessage = serde_json::from_value(json).expect("parses");

        assert_eq!(Call::from(back).plan, None);
    }

    #[test]
    fn seen_message_should_give_back_what_it_was_made_from() {
        let seen = Seen {
            service: "finder".to_owned(),
            detections: vec![Detection {
                label: "cup".to_owned(),
                confidence: 0.92,
                pixels: Some([80, 120, 239, 279]),
                fractions: None,
            }],
            classifications: vec![Classification {
                label: "kitchen".to_owned(),
                confidence: 0.85,
            }],
            problem: None,
        };
        let json = serde_json::to_vec(&SeenMessage::new("color", &seen)).expect("serialises");

        let back: SeenMessage = serde_json::from_slice(&json).expect("parses");

        assert_eq!(back.source(), "color");
        assert_eq!(back.seen(), seen);
    }

    #[test]
    fn a_call_recorded_before_calls_had_a_kind_should_read_as_an_agents() {
        let recorded = r#"{"id":3,"agent":"Codex","tool":"read","words":"Read","arguments":{},"group":"read","t_start_ns":1,"t_end_ns":2,"state":"done","decided_by":"rule","outcome":""}"#;

        let call = Call::from(serde_json::from_str::<CallMessage>(recorded).expect("parses"));

        assert_eq!(call.kind, CallKind::Agent);
    }

    #[test]
    fn sample_message_should_write_a_gap_as_null() {
        let json = serde_json::to_string(&SampleMessage::new(f64::NAN)).expect("serialises");

        assert_eq!(json, r#"{"value":null}"#);
    }

    #[test]
    fn sample_message_should_read_null_back_as_a_gap() {
        let message: SampleMessage = serde_json::from_str(r#"{"value":null}"#).expect("parses");

        assert!(message.value().is_nan());
    }

    #[test]
    fn picture_message_should_give_back_the_picture_it_was_made_from() {
        let image = Image {
            source: "color".to_owned(),
            mime: "image/jpeg".to_owned(),
            bytes: vec![0xff, 0xd8, 0xff, 7],
        };

        let back = PictureMessage::new(1_500_000_000, &image).image();

        assert_eq!(back, Some(image));
    }

    #[test]
    fn picture_message_should_name_a_jpeg_as_foxglove_does() {
        let image = Image {
            source: String::new(),
            mime: "image/jpeg".to_owned(),
            bytes: vec![1],
        };

        let json =
            serde_json::to_value(PictureMessage::new(1_500_000_000, &image)).expect("serialises");

        assert_eq!(
            (json["format"].clone(), json["timestamp"].clone()),
            (
                serde_json::json!("jpeg"),
                serde_json::json!({"sec": 1, "nsec": 500_000_000})
            )
        );
    }

    #[test]
    fn log_message_should_keep_the_level() {
        let entry = LogEntry {
            t_ns: 5,
            level: Level::Warn,
            logger: "rdk".to_owned(),
            caller: "a.go:1".to_owned(),
            message: "careful".to_owned(),
            fields: None,
        };

        let back = LogEntry::from(LogMessage::from(&entry));

        assert_eq!(back, entry);
    }

    #[test]
    fn log_time_should_keep_times_before_1970_as_1970() {
        assert_eq!(log_time(-5), 0);
    }
}
