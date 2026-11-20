//! Writes one recording file. Channels and schemas are added the first time something
//! is written to them, so a file holds only what happened.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use disrupt_agent::Call;
use disrupt_engine::Sample;
use disrupt_engine::cloud::Cloud;
use disrupt_machine::{Image, LogEntry, Seen, Segments};
use mcap::records::{MessageHeader, Metadata};
use mcap::{Compression, WriteOptions, Writer};
use serde::Serialize;

use crate::RecordError;
use crate::cloud::{CLOUDS, CloudMessage, POINT_CLOUD};
use crate::format::{
    ABOUT, CALL, CALLS, CAMERAS, COMMAND, COMMANDS, CallMessage, CommandMessage, FRAME_SYSTEM,
    FRAMES, Kind, LOG, LOG_ENTRY, LogMessage, PICTURE, PROFILE, PictureMessage, SAMPLE, SEEN,
    SIGNALS, STOP, STOPS, SampleMessage, SeenMessage, StopMessage, VISION, log_time,
    signal_metadata,
};
use crate::segments::{
    SCENE_UPDATE, SEGMENT_POINTS, SEGMENTS, SceneMessage, no_metadata, points_message,
};

/// What a recording is of, written into the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct About {
    /// The machine's address.
    pub(crate) machine: String,
    /// The name the operator gave it, or empty for one recorded on its own.
    pub(crate) name: String,
    /// Whether the operator started it.
    pub(crate) by_hand: bool,
    /// When it started.
    pub(crate) started_ns: i64,
}

/// One recording being written.
pub(crate) struct FileWriter {
    path: PathBuf,
    writer: Writer<BufWriter<File>>,
    schemas: HashMap<&'static str, u16>,
    channels: HashMap<String, (u16, u32)>,
}

impl FileWriter {
    /// Creates the file at `path`, which must not exist yet.
    pub(crate) fn create(path: &Path, about: &About) -> Result<Self, RecordError> {
        let file = File::create_new(path).map_err(|e| RecordError::io(path, e))?;
        let mut writer = WriteOptions::new()
            .compression(Some(Compression::Zstd))
            .profile(PROFILE)
            .create(BufWriter::new(file))
            .map_err(|e| RecordError::mcap(path, e))?;
        writer
            .write_metadata(&Metadata {
                name: ABOUT.to_owned(),
                metadata: BTreeMap::from([
                    ("machine".to_owned(), about.machine.clone()),
                    ("name".to_owned(), about.name.clone()),
                    ("by_hand".to_owned(), about.by_hand.to_string()),
                    ("started_ns".to_owned(), about.started_ns.to_string()),
                ]),
            })
            .map_err(|e| RecordError::mcap(path, e))?;
        Ok(Self {
            path: path.to_owned(),
            writer,
            schemas: HashMap::new(),
            channels: HashMap::new(),
        })
    }

    fn channel(
        &mut self,
        topic: &str,
        kind: Kind,
        metadata: impl FnOnce() -> BTreeMap<String, String>,
    ) -> Result<(u16, u32), RecordError> {
        if let Some(channel) = self.channels.get_mut(topic) {
            channel.1 = channel.1.wrapping_add(1);
            return Ok(*channel);
        }
        let schema = match self.schemas.get(kind.name) {
            Some(&id) => id,
            None => {
                let id = self
                    .writer
                    .add_schema(kind.name, "jsonschema", kind.schema.as_bytes())
                    .map_err(|e| RecordError::mcap(&self.path, e))?;
                self.schemas.insert(kind.name, id);
                id
            }
        };
        let id = self
            .writer
            .add_channel(schema, topic, "json", &metadata())
            .map_err(|e| RecordError::mcap(&self.path, e))?;
        self.channels.insert(topic.to_owned(), (id, 0));
        Ok((id, 0))
    }

    /// Writes `message` under `topic` at `t_ns`, adding its channel and schema the
    /// first time.
    pub(crate) fn write(
        &mut self,
        topic: &str,
        kind: Kind,
        metadata: impl FnOnce() -> BTreeMap<String, String>,
        t_ns: i64,
        message: &impl Serialize,
    ) -> Result<(), RecordError> {
        let (channel_id, sequence) = self.channel(topic, kind, metadata)?;
        // The messages are plain structs of strings and numbers, which always serialise.
        let data = serde_json::to_vec(message).unwrap_or_default();
        let t = log_time(t_ns);
        self.writer
            .write_to_known_channel(
                &MessageHeader {
                    channel_id,
                    sequence,
                    log_time: t,
                    publish_time: t,
                },
                &data,
            )
            .map_err(|e| RecordError::mcap(&self.path, e))
    }

    /// One sample of the signal `name`.
    pub(crate) fn sample(
        &mut self,
        name: &str,
        unit: &str,
        source: &str,
        sample: Sample,
    ) -> Result<(), RecordError> {
        self.write(
            &format!("{SIGNALS}{name}"),
            SAMPLE,
            || signal_metadata(name, unit, source),
            sample.t_ns,
            &SampleMessage::new(sample.value),
        )
    }

    /// An agent's call, as it stands.
    pub(crate) fn call(&mut self, call: &Call) -> Result<(), RecordError> {
        self.write(
            CALLS,
            CALL,
            BTreeMap::new,
            call.t_start_ns,
            &CallMessage::from(call),
        )
    }

    /// An entry of the machine's log.
    pub(crate) fn log(&mut self, entry: &LogEntry) -> Result<(), RecordError> {
        self.write(
            LOG,
            LOG_ENTRY,
            BTreeMap::new,
            entry.t_ns,
            &LogMessage::from(entry),
        )
    }

    /// A command the operator sent.
    pub(crate) fn command(
        &mut self,
        t_ns: i64,
        command: &CommandMessage,
    ) -> Result<(), RecordError> {
        self.write(COMMANDS, COMMAND, BTreeMap::new, t_ns, command)
    }

    /// The operator pressing Stop.
    pub(crate) fn stop(&mut self, t_ns: i64) -> Result<(), RecordError> {
        self.write(STOPS, STOP, BTreeMap::new, t_ns, &StopMessage {})
    }

    /// The machine's frame system, as it is from `t_ns`.
    pub(crate) fn frames(
        &mut self,
        t_ns: i64,
        system: &disrupt_machine::FrameSystem,
    ) -> Result<(), RecordError> {
        self.write(FRAMES, FRAME_SYSTEM, BTreeMap::new, t_ns, system)
    }

    /// A picture from `camera`.
    pub(crate) fn picture(
        &mut self,
        camera: &str,
        t_ns: i64,
        image: &Image,
    ) -> Result<(), RecordError> {
        self.write(
            &format!("{CAMERAS}{camera}"),
            PICTURE,
            BTreeMap::new,
            t_ns,
            &PictureMessage::new(t_ns, image),
        )
    }

    /// A point cloud from `camera`.
    pub(crate) fn cloud(
        &mut self,
        camera: &str,
        t_ns: i64,
        cloud: &Cloud,
    ) -> Result<(), RecordError> {
        self.write(
            &format!("{CLOUDS}{camera}"),
            POINT_CLOUD,
            BTreeMap::new,
            t_ns,
            &CloudMessage::new(t_ns, camera, cloud.points()),
        )
    }

    /// What a vision service found in 3D in `camera`'s view at `t_ns`: the objects,
    /// then their points at the same time, so they are found together.
    pub(crate) fn segments(
        &mut self,
        camera: &str,
        t_ns: i64,
        segments: &Segments,
    ) -> Result<(), RecordError> {
        self.write(
            &format!("{SEGMENTS}{camera}"),
            SCENE_UPDATE,
            no_metadata,
            t_ns,
            &SceneMessage::new(t_ns, segments),
        )?;
        self.write(
            &format!("{SEGMENT_POINTS}{camera}"),
            POINT_CLOUD,
            no_metadata,
            t_ns,
            &points_message(t_ns, camera, segments),
        )
    }

    /// What a vision service found in the picture `camera` took at `t_ns`, written at
    /// the picture's time so it is found with it.
    pub(crate) fn seen(
        &mut self,
        camera: &str,
        t_ns: i64,
        image: &Image,
        seen: &Seen,
    ) -> Result<(), RecordError> {
        self.write(
            &format!("{VISION}{camera}"),
            SEEN,
            BTreeMap::new,
            t_ns,
            &SeenMessage::new(&image.source, seen),
        )
    }

    /// Closes the chunk being written and puts it on disk, so that if the app is
    /// killed, everything up to here can be mended (see the `repair` module).
    pub(crate) fn flush(&mut self) -> Result<(), RecordError> {
        self.writer
            .flush()
            .map_err(|e| RecordError::mcap(&self.path, e))
    }

    /// Writes the index at the end of the file and closes it.
    pub(crate) fn finish(mut self) -> Result<PathBuf, RecordError> {
        self.writer
            .finish()
            .map_err(|e| RecordError::mcap(&self.path, e))?;
        Ok(self.path)
    }

    /// Where it is being written.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}
