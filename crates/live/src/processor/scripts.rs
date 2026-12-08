//! User scripts: what the page's scripts read, handed to it decoded, as fast as it asks
//! and no faster; and the types their TypeScript is checked against (`crate::scripts`).
//!
//! The page's script runtime is one panel. It wants its scripts' input topics
//! (`Viewer::want`) while some panel wants a script's output, and asks:
//!
//! - `{"take":true}`: every message of the topics it wants that arrived since it last
//!   asked, in log-time order, at most [`MOST_TAKEN`] messages or [`MOST_TAKEN_BYTES`] at
//!   a time, waiting up to [`WAIT_MS`] for one when none waits. Answered in bytes,
//!   laid out as below, so that pictures and clouds reach a script as `Uint8Array`s
//!   rather than as arrays of numbers in JSON. `epoch` is the processors' epoch the
//!   messages belong to, which the page sends back with what its scripts return;
//!   `restarts` counts the times the processors started over (a seek, another source),
//!   when the page starts its scripts over as Foxglove does; `wanted` names the scripts'
//!   output topics some panel wants now; `dropped` counts the messages left out because
//!   the page did not keep up.
//! - `{"types":true}`: each topic's schema name and every type the source's schemas
//!   define, with their fields as Foxglove's `RosDatatypes` describes them, from which the
//!   page makes the types `Input<"/topic">` and `Message<"pkg/Type">` stand for.
//!
//! A take, little endian:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | magic, `DUS1` |
//! | 4 | 4 | the header's length in bytes, `n` |
//! | 8 | `n` | the header, JSON: `{"epoch","restarts","wanted":[…],"dropped","events":[{"topic","receiveTime":{"sec","nsec"},"datatype","message"}]}` |
//! | 8 + `n` | the rest | every byte array of the messages, one after another |
//!
//! In a message, a byte array is written `{"$bytes":[offset,length]}`, its place in the
//! bytes after the header. Decoded by `apps/desktop/src/lib/user-scripts/take.ts`; change
//! both together, and the magic number when the layout changes.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use disrupt_decode::{Definitions, FieldType, Primitive, Repeat, Value};
use serde_json::{Map, Value as Json, json};

use crate::problems::{Kind, Level, Problem};
use crate::source::SourceView;

use super::{Answer, Asked, Context, Message, Panel, Processor, Restart};

/// The first four bytes of a take: `DUS1`.
pub const TAKE_MAGIC: u32 = u32::from_le_bytes(*b"DUS1");
/// The most messages one take hands over.
pub const MOST_TAKEN: usize = 1_000;
/// The most bytes of messages one take hands over, past its first message.
pub const MOST_TAKEN_BYTES: usize = 8 * 1024 * 1024;
/// The most messages kept waiting for the page; past this, the oldest are left out.
pub const MOST_WAITING: usize = 10_000;
/// The most bytes of messages kept waiting for the page; past this, the oldest go.
pub const MOST_WAITING_BYTES: usize = 64 * 1024 * 1024;
/// How long a take waits for a message when none waits.
pub const WAIT_MS: u64 = 100;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One message waiting for the page, decoded.
#[derive(Debug)]
struct Event {
    topic: Arc<str>,
    log_time: u64,
    datatype: String,
    message: Arc<Value>,
    bytes: usize,
}

/// What waits for one script runtime.
#[derive(Debug, Default)]
struct Waiting {
    wants: BTreeSet<String>,
    events: VecDeque<Event>,
    bytes: usize,
    /// Messages left out, by topic, since the runtime first asked.
    dropped: BTreeMap<Arc<str>, u64>,
}

impl Waiting {
    fn push(&mut self, event: Event) {
        self.bytes += event.bytes;
        self.events.push_back(event);
        while self.events.len() > MOST_WAITING
            || (self.events.len() > 1 && self.bytes > MOST_WAITING_BYTES)
        {
            let Some(old) = self.events.pop_front() else {
                break;
            };
            self.bytes -= old.bytes;
            *self.dropped.entry(old.topic).or_default() += 1;
        }
    }

    fn dropped(&self) -> u64 {
        self.dropped.values().sum()
    }
}

#[derive(Debug, Default)]
struct State {
    runtimes: HashMap<Panel, Waiting>,
    /// The epoch of the last restart taken, which the messages waiting belong to.
    epoch: u64,
    restarts: u64,
    /// Messages that would not decode, by topic, with the last reason.
    failures: BTreeMap<Arc<str>, (u64, String)>,
}

struct UserScripts {
    source: SourceView,
    state: Mutex<State>,
    arrived: Condvar,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(UserScripts {
        source: context.source.clone(),
        state: Mutex::new(State::default()),
        arrived: Condvar::new(),
    })
}

/// A ROS primitive's name, as Foxglove's datatypes write it.
fn primitive_name(primitive: Primitive) -> &'static str {
    match primitive {
        Primitive::Bool => "bool",
        Primitive::Int8 => "int8",
        Primitive::UInt8 => "uint8",
        Primitive::Int16 => "int16",
        Primitive::UInt16 => "uint16",
        Primitive::Int32 => "int32",
        Primitive::UInt32 => "uint32",
        Primitive::Int64 => "int64",
        Primitive::UInt64 => "uint64",
        Primitive::Float32 => "float32",
        Primitive::Float64 => "float64",
        Primitive::String => "string",
        Primitive::WString => "wstring",
        Primitive::Time => "time",
        Primitive::Duration => "duration",
    }
}

/// Every type of `definitions` into `datatypes`, by name, as Foxglove's `RosDatatypes`:
/// `[{"name","type","isArray","isComplex","arrayLength"?}]`.
fn add_datatypes(definitions: &Definitions, datatypes: &mut Map<String, Json>) {
    for ty in &definitions.types {
        if datatypes.contains_key(&ty.name) {
            continue;
        }
        let fields: Vec<Json> = ty
            .fields
            .iter()
            .map(|field| {
                let (name, complex) = match field.ty {
                    FieldType::Primitive(p) => (primitive_name(p).to_owned(), false),
                    FieldType::Message(at) => (
                        definitions
                            .types
                            .get(at)
                            .map_or_else(String::new, |t| t.name.clone()),
                        true,
                    ),
                };
                let mut out = json!({
                    "name": &*field.name,
                    "type": name,
                    "isArray": field.repeat != Repeat::Once,
                    "isComplex": complex,
                });
                if let Repeat::Fixed(n) = field.repeat {
                    out["arrayLength"] = json!(n);
                }
                out
            })
            .collect();
        datatypes.insert(ty.name.clone(), json!({ "definitions": fields }));
    }
}

/// `value` as JSON, with each byte array written `{"$bytes":[offset,length]}` and its
/// bytes put in `blob`.
fn to_wire(value: &Value, blob: &mut Vec<u8>) -> Json {
    match value {
        Value::Bytes(bytes) => {
            let at = blob.len();
            blob.extend_from_slice(bytes);
            json!({ "$bytes": [at, bytes.len()] })
        }
        Value::Array(items) => Json::Array(items.iter().map(|v| to_wire(v, blob)).collect()),
        Value::Message(fields) => Json::Object(
            fields
                .iter()
                .map(|(name, v)| (name.to_string(), to_wire(v, blob)))
                .collect(),
        ),
        other => other.to_json(),
    }
}

/// A time in nanoseconds as Foxglove's `{sec, nsec}`.
fn time(ns: u64) -> Json {
    json!({ "sec": ns / 1_000_000_000, "nsec": ns % 1_000_000_000 })
}

impl UserScripts {
    fn take_answer(&self, asked: &Asked<'_>) -> Answer {
        let mut state = lock(&self.state);
        let runtime = state.runtimes.entry(asked.panel.clone()).or_default();
        runtime.wants = asked.wants.clone();
        let empty = runtime.events.is_empty();
        if empty && !asked.wants.is_empty() {
            let until = Instant::now() + Duration::from_millis(WAIT_MS);
            loop {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                state = self
                    .arrived
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                if state
                    .runtimes
                    .get(asked.panel)
                    .is_none_or(|r| !r.events.is_empty())
                {
                    break;
                }
            }
        }
        let (epoch, restarts) = (state.epoch, state.restarts);
        let mut taken = Vec::new();
        let mut dropped = 0;
        if let Some(runtime) = state.runtimes.get_mut(asked.panel) {
            let mut bytes = 0;
            while let Some(event) = runtime.events.front() {
                if taken.len() >= MOST_TAKEN
                    || (!taken.is_empty() && bytes + event.bytes > MOST_TAKEN_BYTES)
                {
                    break;
                }
                bytes += event.bytes;
                runtime.bytes -= event.bytes;
                if let Some(event) = runtime.events.pop_front() {
                    taken.push(event);
                }
            }
            dropped = runtime.dropped();
        }
        drop(state);
        let mut blob = Vec::new();
        let events: Vec<Json> = taken
            .iter()
            .map(|event| {
                json!({
                    "topic": &*event.topic,
                    "receiveTime": time(event.log_time),
                    "datatype": event.datatype,
                    "message": to_wire(&event.message, &mut blob),
                })
            })
            .collect();
        let header = json!({
            "epoch": epoch,
            "restarts": restarts,
            "wanted": self.source.scripted_wanted(),
            "dropped": dropped,
            "events": events,
        });
        let header = serde_json::to_vec(&header).unwrap_or_default();
        let mut out = Vec::with_capacity(8 + header.len() + blob.len());
        out.extend_from_slice(&TAKE_MAGIC.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(header.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(&header);
        out.extend_from_slice(&blob);
        Answer::Binary(out)
    }

    fn types_answer(&self) -> Answer {
        let mut datatypes = Map::new();
        let mut topics = Vec::new();
        for topic in self.source.topics() {
            topics.push(json!({ "name": &*topic.name, "schemaName": topic.schema }));
            if let Ok(decoder) = &topic.decoder {
                let definitions = decoder.definitions();
                add_datatypes(definitions, &mut datatypes);
                // The decoder names a ROS 2 type without its `/msg/`, as Foxglove's
                // message paths do; the topic keeps the name its schema gave, which
                // scripts write in `Message<…>` too.
                if let Some(root) = definitions.types.first()
                    && root.name != topic.schema
                    && !datatypes.contains_key(&topic.schema)
                    && let Some(same) = datatypes.get(&root.name).cloned()
                {
                    datatypes.insert(topic.schema.clone(), same);
                }
            }
        }
        Answer::Json(json!({ "topics": topics, "datatypes": datatypes }))
    }
}

impl Processor for UserScripts {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        if state.runtimes.is_empty() {
            return;
        }
        let mut arrived = false;
        for message in messages {
            let name = &message.topic.name;
            if !state.runtimes.values().any(|r| r.wants.contains(&**name)) {
                continue;
            }
            let decoded = match &message.topic.decoder {
                Ok(decoder) => decoder.decode(&message.data).map_err(|e| e.to_string()),
                Err(why) => Err(why.clone()),
            };
            let value = match decoded {
                Ok(value) => Arc::new(value),
                Err(why) => {
                    let failed = state
                        .failures
                        .entry(Arc::clone(name))
                        .or_insert((0, String::new()));
                    failed.0 += 1;
                    failed.1 = why;
                    continue;
                }
            };
            for runtime in state.runtimes.values_mut() {
                if runtime.wants.contains(&**name) {
                    runtime.push(Event {
                        topic: Arc::clone(name),
                        log_time: message.log_time,
                        datatype: message.topic.schema.clone(),
                        message: Arc::clone(&value),
                        bytes: message.data.len().max(1),
                    });
                    arrived = true;
                }
            }
        }
        drop(state);
        if arrived {
            self.arrived.notify_all();
        }
    }

    fn restart(&self, restart: &Restart) {
        let mut state = lock(&self.state);
        state.epoch = restart.epoch;
        state.restarts += 1;
        for runtime in state.runtimes.values_mut() {
            runtime.events.clear();
            runtime.bytes = 0;
        }
        drop(state);
        self.arrived.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let flag = |key: &str| asked.body.get(key).and_then(Json::as_bool) == Some(true);
        if flag("take") {
            Ok(self.take_answer(asked))
        } else if flag("types") {
            Ok(self.types_answer())
        } else {
            Err("ask user scripts for {\"take\":true} or {\"types\":true}".to_owned())
        }
    }

    fn forget(&self, panel: &Panel) {
        lock(&self.state).runtimes.remove(panel);
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut dropped: BTreeMap<&Arc<str>, u64> = BTreeMap::new();
        for runtime in state.runtimes.values() {
            for (topic, count) in &runtime.dropped {
                *dropped.entry(topic).or_default() += count;
            }
        }
        let behind = dropped.into_iter().map(|(topic, count)| Problem {
            level: Level::Warning,
            kind: Kind::FellBehind,
            topic: Some(topic.to_string()),
            message: format!(
                "User scripts could not keep up with `{topic}`: {count} {} left out",
                if count == 1 {
                    "message was"
                } else {
                    "messages were"
                }
            ),
            count: Some(count),
            from_ns: None,
            until_ns: None,
            action: None,
        });
        let failed = state.failures.iter().map(|(topic, (count, why))| Problem {
            level: Level::Error,
            kind: Kind::Decoding,
            topic: Some(topic.to_string()),
            message: format!(
                "{count} {} on `{topic}` could not be decoded for user scripts: {why}",
                if *count == 1 { "message" } else { "messages" }
            ),
            count: Some(*count),
            from_ns: None,
            until_ns: None,
            action: None,
        });
        behind.chain(failed).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::processor::Why;
    use crate::testing::{context, feed, message, ros1_topic, v};

    fn runtime() -> Panel {
        Panel {
            viewer: 1,
            id: Arc::from("user-scripts"),
        }
    }

    fn ask(processor: &dyn Processor, body: Json, wants: &[&str]) -> Result<Answer, String> {
        let wants: BTreeSet<String> = wants.iter().map(|t| (*t).to_owned()).collect();
        processor.ask(&Asked {
            panel: &runtime(),
            body: &body,
            wants: &wants,
        })
    }

    /// A take, read back: its header and the bytes after it.
    fn take(processor: &dyn Processor, wants: &[&str]) -> (Json, Vec<u8>) {
        let Ok(Answer::Binary(bytes)) = ask(processor, json!({"take": true}), wants) else {
            panic!("a take is answered in bytes");
        };
        assert_eq!(bytes[..4], TAKE_MAGIC.to_le_bytes());
        let length = u32::from_le_bytes(bytes[4..8].try_into().expect("four bytes")) as usize;
        let header = serde_json::from_slice(&bytes[8..8 + length]).expect("JSON");
        (header, bytes[8 + length..].to_vec())
    }

    fn vector() -> Arc<crate::topic::Topic> {
        ros1_topic("/v", "pkg/V", crate::testing::V)
    }

    fn pixels() -> Arc<crate::topic::Topic> {
        ros1_topic("/img", "pkg/Blob", "uint8[] data\n")
    }

    #[test]
    fn take_should_hand_over_the_wanted_messages_decoded_in_order() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let topic = vector();
        take(&*scripts, &["/v"]);

        scripts.take(&[
            message(&topic, 1_500_000_000, v(2.0)),
            message(&topic, 2_000_000_001, v(3.0)),
        ]);
        let (header, _) = take(&*scripts, &["/v"]);

        assert_eq!(
            header["events"],
            json!([
                {"topic": "/v", "receiveTime": {"sec": 1, "nsec": 500_000_000},
                 "datatype": "pkg/V", "message": {"x": 2.0, "y": 0.0}},
                {"topic": "/v", "receiveTime": {"sec": 2, "nsec": 1},
                 "datatype": "pkg/V", "message": {"x": 3.0, "y": 0.0}},
            ])
        );
        assert_eq!(header["dropped"], 0);
    }

    #[test]
    fn take_should_leave_out_topics_the_runtime_does_not_want() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let topic = vector();
        take(&*scripts, &["/other"]);

        scripts.take(&[message(&topic, 1, v(2.0))]);
        let (header, _) = take(&*scripts, &["/other"]);

        assert_eq!(header["events"], json!([]));
    }

    #[test]
    fn take_should_carry_byte_arrays_after_the_header() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let topic = pixels();
        take(&*scripts, &["/img"]);
        let data = crate::testing::Ros1::default().bytes(&[7, 8, 9]).done();

        scripts.take(&[message(&topic, 1, data)]);
        let (header, blob) = take(&*scripts, &["/img"]);

        assert_eq!(
            header["events"][0]["message"],
            json!({"data": {"$bytes": [0, 3]}})
        );
        assert_eq!(blob, [7, 8, 9]);
    }

    #[test]
    fn restart_should_drop_what_waits_and_say_so_with_its_epoch() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let topic = vector();
        take(&*scripts, &["/v"]);
        scripts.take(&[message(&topic, 1, v(2.0))]);

        scripts.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(0),
            epoch: 9,
        });
        let (header, _) = take(&*scripts, &["/v"]);

        assert_eq!(header["events"], json!([]));
        assert_eq!(
            (header["epoch"].clone(), header["restarts"].clone()),
            (json!(9), json!(1))
        );
    }

    #[test]
    fn runtime_that_does_not_keep_up_should_lose_the_oldest_and_say_so() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let topic = vector();
        take(&*scripts, &["/v"]);
        let flood: Vec<Message> = (0..MOST_WAITING as u64 + 5)
            .map(|i| message(&topic, i, v(1.0)))
            .collect();

        scripts.take(&flood);
        let (header, _) = take(&*scripts, &["/v"]);

        assert_eq!(header["dropped"], 5);
        assert_eq!(header["events"].as_array().map(Vec::len), Some(MOST_TAKEN));
        assert_eq!(header["events"][0]["receiveTime"]["nsec"], 5);
        let problems = scripts.problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].kind, Kind::FellBehind);
        assert!(
            problems[0].message.contains("5 messages were left out"),
            "{problems:?}"
        );
    }

    #[test]
    fn take_should_name_the_scripted_topics_some_panel_wants() {
        let feed = feed();
        let scripts = make(&context(&feed));
        feed.with_scripts(|all, _| {
            for name in ["/wanted", "/idle"] {
                let output = crate::scripts::ScriptOutput {
                    topic: name.into(),
                    schema_name: "x".into(),
                    schema: None,
                };
                all.insert(Arc::from(name), crate::scripts::Scripted::new(1, &output));
            }
        });
        feed.set_wanted(["/wanted".to_owned()].into());

        let (header, _) = take(&*scripts, &[]);

        assert_eq!(header["wanted"], json!(["/wanted"]));
    }

    #[test]
    fn take_with_nothing_waiting_should_wait_briefly_then_answer_empty() {
        let feed = feed();
        let scripts = make(&context(&feed));
        let started = Instant::now();

        let (header, _) = take(&*scripts, &["/v"]);

        assert!(started.elapsed() >= Duration::from_millis(WAIT_MS));
        assert_eq!(header["events"], json!([]));
    }

    #[test]
    fn types_should_give_each_topics_schema_and_its_fields_as_foxglove_describes_them() {
        let feed = feed();
        feed.set_topics([
            vector(),
            ros1_topic("/fixed", "pkg/Fixed", "geometry_msgs/Vector3[2] pair\n================\nMSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n"),
        ]);
        let scripts = make(&context(&feed));

        let Ok(Answer::Json(types)) = ask(&*scripts, json!({"types": true}), &[]) else {
            panic!("types are JSON");
        };

        assert_eq!(
            types["topics"],
            json!([{"name": "/fixed", "schemaName": "pkg/Fixed"},
                   {"name": "/v", "schemaName": "pkg/V"}])
        );
        assert_eq!(
            types["datatypes"]["pkg/Fixed"]["definitions"],
            json!([{"name": "pair", "type": "geometry_msgs/Vector3", "isArray": true,
                    "isComplex": true, "arrayLength": 2}])
        );
        assert_eq!(
            types["datatypes"]["pkg/V"]["definitions"][0],
            json!({"name": "x", "type": "float64", "isArray": false, "isComplex": false})
        );
    }

    #[test]
    fn types_should_name_a_ros_2_type_as_its_topic_does_too() {
        let feed = feed();
        feed.set_topics([Arc::new(crate::topic::Topic::new(
            "/sine",
            "cdr",
            Some(crate::topic::SchemaRef {
                name: "std_msgs/msg/Float64",
                encoding: "ros2msg",
                data: b"float64 data\n",
            }),
        ))]);
        let scripts = make(&context(&feed));

        let Ok(Answer::Json(types)) = ask(&*scripts, json!({"types": true}), &[]) else {
            panic!("types are JSON");
        };

        let field =
            json!([{"name": "data", "type": "float64", "isArray": false, "isComplex": false}]);
        assert_eq!(
            types["datatypes"]["std_msgs/msg/Float64"]["definitions"],
            field
        );
        assert_eq!(types["datatypes"]["std_msgs/Float64"]["definitions"], field);
    }

    #[test]
    fn ask_should_say_what_to_ask() {
        let feed = feed();
        let scripts = make(&context(&feed));

        let refused = ask(&*scripts, json!({"what": 1}), &[]);

        assert!(refused.is_err_and(|why| why.contains("take")));
    }

    #[test]
    fn take_fixture_should_be_what_the_encoder_writes() {
        let feed = feed();
        let scripts = make(&context(&feed));
        scripts.restart(&Restart {
            why: Why::Seek,
            at_ns: Some(0),
            epoch: 3,
        });
        take(&*scripts, &["/img", "/v"]);
        let data = crate::testing::Ros1::default().bytes(&[1, 2, 3, 4]).done();

        scripts.take(&[
            message(&pixels(), 1_000_000_007, data),
            message(&vector(), 2_000_000_000, v(0.5)),
        ]);
        let Ok(Answer::Binary(bytes)) = ask(&*scripts, json!({"take": true}), &["/img", "/v"])
        else {
            panic!("bytes");
        };

        crate::testing::fixture("answers/user_scripts.bin", &bytes);
    }

    /// Foxglove's schemas, as the SDK describes them, in the TypeScript a user script is
    /// checked against when it imports `@foxglove/schemas`: one type a message, each enum
    /// a `const enum` under the name Foxglove's TypeScript gives it, so its values are
    /// written into the script and nothing is required at run time. Written to
    /// `apps/desktop/src/lib/user-scripts/foxglove-schemas.generated.ts`; after the SDK
    /// changes, `UPDATE_FIXTURES=1 cargo test -p disrupt-live foxglove_schemas`.
    #[test]
    fn foxglove_schemas_should_be_the_declarations_scripts_are_checked_against() {
        use disrupt_decode::{FieldType, Primitive, Repeat};
        use foxglove::Encode;
        use foxglove::messages as fg;

        macro_rules! schemas {
            ($($t:ident),* $(,)?) => {
                vec![$(<fg::$t as Encode>::get_schema().expect("a schema")),*]
            };
        }
        let all = schemas![
            ArrowPrimitive,
            CameraCalibration,
            CircleAnnotation,
            Color,
            CompressedAudio,
            CompressedImage,
            CompressedPointCloud,
            CompressedVideo,
            CubePrimitive,
            CylinderPrimitive,
            Event,
            FrameTransform,
            FrameTransforms,
            GeoJson,
            Grid,
            ImageAnnotations,
            JointState,
            JointStates,
            KeyValuePair,
            LaserScan,
            LinePrimitive,
            LocationFix,
            LocationFixes,
            Log,
            ModelPrimitive,
            Odometry,
            PackedElementField,
            Point2,
            Point3,
            Point3InFrame,
            PointCloud,
            PointsAnnotation,
            Pose,
            PoseInFrame,
            PosesInFrame,
            Quaternion,
            RawAudio,
            RawImage,
            SceneEntity,
            SceneEntityDeletion,
            SceneUpdate,
            SpherePrimitive,
            TextAnnotation,
            TextPrimitive,
            TriangleListPrimitive,
            Vector2,
            Vector3,
            VoxelGrid,
        ];
        // Each enum's message and field, and the name Foxglove's TypeScript gives it.
        let enums: [(&str, &str, &str); 6] = [
            ("foxglove.LinePrimitive", "type", "LineType"),
            ("foxglove.Log", "level", "LogLevel"),
            ("foxglove.PackedElementField", "type", "NumericType"),
            ("foxglove.PointsAnnotation", "type", "PointsAnnotationType"),
            (
                "foxglove.SceneEntityDeletion",
                "type",
                "SceneEntityDeletionType",
            ),
            (
                "foxglove.LocationFix",
                "position_covariance_type",
                "PositionCovarianceType",
            ),
        ];
        let short = |name: &str| name.trim_start_matches("foxglove.").to_string();

        let mut types: std::collections::BTreeMap<String, String> = Default::default();
        for schema in &all {
            let decoder =
                disrupt_decode::Decoder::new("protobuf", &schema.name, "protobuf", &schema.data)
                    .expect("Foxglove's own schema reads");
            let definitions = decoder.definitions();
            for ty in &definitions.types {
                let name = short(&ty.name);
                if types.contains_key(&name) {
                    continue;
                }
                let enum_of = |field: &str| {
                    enums
                        .iter()
                        .find(|(m, f, _)| *m == ty.name && *f == field)
                        .map(|(_, _, e)| *e)
                };
                let mut text = String::new();
                if !ty.constants.is_empty() {
                    let named = enums
                        .iter()
                        .find(|(m, _, _)| *m == ty.name)
                        .map(|(_, _, e)| *e)
                        .unwrap_or_else(|| panic!("{} has an enum not named here", ty.name));
                    text.push_str(&format!("export const enum {named} {{\n"));
                    for constant in &ty.constants {
                        text.push_str(&format!("  {} = {},\n", constant.name, constant.value));
                    }
                    text.push_str("}\n\n");
                }
                text.push_str(&format!("export type {name} = {{\n"));
                for field in &ty.fields {
                    let bytes = matches!(field.ty, FieldType::Primitive(Primitive::UInt8))
                        && field.repeat != Repeat::Once;
                    let one = match field.ty {
                        FieldType::Message(i) => short(&definitions.types[i].name),
                        FieldType::Primitive(p) => match p {
                            Primitive::Bool => "boolean".into(),
                            Primitive::String | Primitive::WString => "string".into(),
                            Primitive::Time => "Time".into(),
                            Primitive::Duration => "Duration".into(),
                            _ => enum_of(&field.name).unwrap_or("number").into(),
                        },
                    };
                    let written = if bytes {
                        "Uint8Array".to_string()
                    } else if field.repeat == Repeat::Once {
                        one
                    } else {
                        format!("{one}[]")
                    };
                    text.push_str(&format!("  {}: {written};\n", field.name));
                }
                text.push_str("};\n");
                types.insert(name, text);
            }
        }
        let mut module = String::from(
            "export type Time = { sec: number; nsec: number };\nexport type Duration = Time;\n",
        );
        for text in types.values() {
            module.push('\n');
            module.push_str(text);
        }
        let file = format!(
            "// Made by `foxglove_schemas_should_be_the_declarations_scripts_are_checked_against` \
             in crates/live/src/processor/scripts.rs from the Foxglove SDK 0.31; do not \
             edit.\nexport const FOXGLOVE_SCHEMAS_MODULE = {};\n",
            serde_json::to_string(&module).expect("text"),
        );
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop/src/lib/user-scripts/foxglove-schemas.generated.ts"
        );
        if std::env::var_os("UPDATE_FIXTURES").is_some() {
            std::fs::write(path, &file).expect("written");
        }
        let kept = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            kept == file,
            "foxglove-schemas.generated.ts is out of date: UPDATE_FIXTURES=1 cargo test -p \
             disrupt-live foxglove_schemas"
        );
        // Every enum named here was found.
        for (_, _, name) in enums {
            assert!(
                module.contains(&format!("export const enum {name} ")),
                "{name}"
            );
        }
    }
}
