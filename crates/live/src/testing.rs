//! Recordings written for tests: MCAP files of `pkg/V` messages (`float64 x`, `float64
//! y`), in ROS 1's encoding, with `x` as given and `y` zero.

use std::path::Path;

/// The definition of `pkg/V`.
pub(crate) const V: &str = "float64 x\nfloat64 y\n";

/// A `pkg/V` message with `x` as given, in ROS 1's encoding.
pub(crate) fn v(x: f64) -> Vec<u8> {
    let mut data = x.to_le_bytes().to_vec();
    data.extend_from_slice(&0f64.to_le_bytes());
    data
}

/// Writes an MCAP file of one topic of `pkg/V`, at the log times and values given.
pub(crate) fn write_mcap(file: &Path, topic: &str, samples: impl IntoIterator<Item = (u64, f64)>) {
    write_mcap_topics(file, &[(topic, samples.into_iter().collect())]);
}

/// Writes an MCAP file of several topics of `pkg/V`, each at the log times and values
/// given, merged in log-time order.
pub(crate) fn write_mcap_topics(file: &Path, topics: &[(&str, Vec<(u64, f64)>)]) {
    let out = std::io::BufWriter::new(std::fs::File::create(file).expect("a file"));
    let mut writer = mcap::Writer::new(out).expect("a writer");
    let schema = writer
        .add_schema("pkg/V", "ros1msg", V.as_bytes())
        .expect("a schema");
    let channels: Vec<u16> = topics
        .iter()
        .map(|(topic, _)| {
            writer
                .add_channel(schema, topic, "ros1", &std::collections::BTreeMap::new())
                .expect("a channel")
        })
        .collect();
    let mut all: Vec<(u64, usize, f64)> = topics
        .iter()
        .enumerate()
        .flat_map(|(i, (_, samples))| samples.iter().map(move |&(t, x)| (t, i, x)))
        .collect();
    all.sort_by_key(|&(t, i, _)| (t, i));
    for (sequence, (t, i, x)) in all.into_iter().enumerate() {
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channels[i],
                    sequence: u32::try_from(sequence).expect("fits"),
                    log_time: t,
                    publish_time: t,
                },
                &v(x),
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}

/// One topic of messages written for a test: its name, its type's name and definition,
/// and its messages, each at its log time.
pub(crate) type Ros1Topic<'a> = (&'a str, &'a str, &'a str, Vec<(u64, Vec<u8>)>);

/// Writes an MCAP file of messages already in ROS 1's encoding, merged in log-time order.
pub(crate) fn write_mcap_ros1(file: &Path, topics: &[Ros1Topic<'_>]) {
    let out = std::io::BufWriter::new(std::fs::File::create(file).expect("a file"));
    let mut writer = mcap::Writer::new(out).expect("a writer");
    let channels: Vec<u16> = topics
        .iter()
        .map(|(topic, schema, definition, _)| {
            let schema = writer
                .add_schema(schema, "ros1msg", definition.as_bytes())
                .expect("a schema");
            writer
                .add_channel(schema, topic, "ros1", &std::collections::BTreeMap::new())
                .expect("a channel")
        })
        .collect();
    let mut all: Vec<(u64, usize, &[u8])> = topics
        .iter()
        .enumerate()
        .flat_map(|(i, (_, _, _, messages))| {
            messages
                .iter()
                .map(move |(t, data)| (*t, i, data.as_slice()))
        })
        .collect();
    all.sort_by_key(|&(t, i, _)| (t, i));
    for (sequence, (t, i, data)) in all.into_iter().enumerate() {
        writer
            .write_to_known_channel(
                &mcap::records::MessageHeader {
                    channel_id: channels[i],
                    sequence: u32::try_from(sequence).expect("fits"),
                    log_time: t,
                    publish_time: t,
                },
                data,
            )
            .expect("written");
    }
    writer.finish().expect("finished");
}

/// A message in ROS 1's encoding, written field by field.
#[derive(Default)]
pub(crate) struct Ros1(pub Vec<u8>);

impl Ros1 {
    pub(crate) fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }

    pub(crate) fn i8(self, value: i8) -> Self {
        self.u8(value.to_le_bytes()[0])
    }

    pub(crate) fn u16(mut self, value: u16) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(crate) fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(crate) fn f32(mut self, value: f32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub(crate) fn f64(mut self, value: f64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    /// A `time`, from nanoseconds.
    pub(crate) fn time(self, ns: u64) -> Self {
        let sec = u32::try_from(ns / 1_000_000_000).expect("fits");
        let nsec = u32::try_from(ns % 1_000_000_000).expect("fits");
        self.u32(sec).u32(nsec)
    }

    pub(crate) fn string(self, text: &str) -> Self {
        self.bytes(text.as_bytes())
    }

    /// A `uint8[]`, or any array once its items are written: its length, then them.
    pub(crate) fn bytes(mut self, data: &[u8]) -> Self {
        self.0
            .extend_from_slice(&u32::try_from(data.len()).expect("fits").to_le_bytes());
        self.0.extend_from_slice(data);
        self
    }

    /// The length of an array whose items follow.
    pub(crate) fn len(self, n: usize) -> Self {
        self.u32(u32::try_from(n).expect("fits"))
    }

    pub(crate) fn done(self) -> Vec<u8> {
        self.0
    }
}

/// A topic of ROS 1 messages of the type `schema`, defined by `definition`.
pub(crate) fn ros1_topic(
    name: &str,
    schema: &str,
    definition: &str,
) -> std::sync::Arc<crate::topic::Topic> {
    std::sync::Arc::new(crate::topic::Topic::new(
        name,
        "ros1",
        Some(crate::topic::SchemaRef {
            name: schema,
            encoding: "ros1msg",
            data: definition.as_bytes(),
        }),
    ))
}

/// A topic of JSON messages of the type `schema`, as Foxglove's SDK sends them.
pub(crate) fn json_topic(name: &str, schema: &str) -> std::sync::Arc<crate::topic::Topic> {
    std::sync::Arc::new(crate::topic::Topic::new(
        name,
        "json",
        Some(crate::topic::SchemaRef {
            name: schema,
            encoding: "jsonschema",
            data: br#"{"type":"object"}"#,
        }),
    ))
}

/// A message of `topic`, logged and received at `log_time`.
pub(crate) fn message(
    topic: &std::sync::Arc<crate::topic::Topic>,
    log_time: u64,
    data: Vec<u8>,
) -> crate::processor::Message {
    crate::processor::Message {
        topic: std::sync::Arc::clone(topic),
        log_time,
        received_ns: i64::try_from(log_time).expect("fits"),
        data: bytes::Bytes::from(data),
    }
}

/// A source no processor listens to, for a processor made by hand to see.
pub(crate) fn feed() -> crate::source::Feed {
    crate::source::Feed {
        board: std::sync::Arc::new(crate::source::Board::default()),
        dispatch: std::sync::Arc::new(
            crate::processor::dispatch::Dispatch::start(Vec::new()).expect("starts"),
        ),
    }
}

/// What processors are made with, seeing `feed`'s source.
pub(crate) fn context(feed: &crate::source::Feed) -> crate::processor::Context {
    crate::processor::Context {
        engine: std::sync::Arc::new(disrupt_engine::Engine::new(100)),
        source: crate::source::SourceView::new(std::sync::Arc::clone(&feed.board)),
    }
}

/// Asks `processor` as panel `p` of viewer 1, wanting nothing.
pub(crate) fn ask(
    processor: &dyn crate::processor::Processor,
    body: serde_json::Value,
) -> Result<crate::processor::Answer, String> {
    let panel = crate::processor::Panel {
        viewer: 1,
        id: std::sync::Arc::from("p"),
    };
    let wants = std::collections::BTreeSet::new();
    processor.ask(&crate::processor::Asked {
        panel: &panel,
        body: &body,
        wants: &wants,
    })
}

/// Asks `processor`, and gives its answer in JSON.
pub(crate) fn ask_json(
    processor: &dyn crate::processor::Processor,
    body: serde_json::Value,
) -> serde_json::Value {
    match ask(processor, body) {
        Ok(crate::processor::Answer::Json(json)) => json,
        other => panic!("not JSON: {other:?}"),
    }
}

/// Asks `processor`, and gives its answer in bytes.
pub(crate) fn ask_binary(
    processor: &dyn crate::processor::Processor,
    body: serde_json::Value,
) -> Vec<u8> {
    match ask(processor, body) {
        Ok(crate::processor::Answer::Binary(bytes)) => bytes,
        other => panic!("not bytes: {other:?}"),
    }
}

/// Holds `bytes` to the file `name` in the crate's `fixtures/`, which the desktop app's
/// readers are tested against: equal, or written anew when `UPDATE_FIXTURES` is set.
pub(crate) fn fixture(name: &str, bytes: &[u8]) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).expect("the folder can be made");
        }
        std::fs::write(&path, bytes).expect("the fixture can be written");
    }

    let stored = std::fs::read(&path).expect("the fixture exists");

    assert!(
        stored == bytes,
        "{} differs from what the encoder writes now",
        path.display()
    );
}

/// `rosgraph_msgs/Log` as ROS 1 defines it.
pub(crate) const ROS1_LOG: &str = "byte DEBUG=1\nbyte INFO=2\nbyte WARN=4\nbyte ERROR=8\nbyte FATAL=16\n\
    Header header\nbyte level\nstring name\nstring msg\nstring file\nstring function\n\
    uint32 line\nstring[] topics\n\
    ================================================================================\n\
    MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";

/// A ROS 1 log message stamped `stamp_ns`, at ROS 1's `level` (1, 2, 4, 8, 16).
pub(crate) fn ros1_log(stamp_ns: u64, level: i8, name: &str, msg: &str) -> Vec<u8> {
    Ros1::default()
        .u32(0)
        .time(stamp_ns)
        .string("")
        .i8(level)
        .string(name)
        .string(msg)
        .string("arm.py")
        .string("move")
        .u32(42)
        .len(0)
        .done()
}
