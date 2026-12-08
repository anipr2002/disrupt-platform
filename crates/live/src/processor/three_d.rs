//! The 3D panel: a transform buffer, a robot from its URDF, and what each drawn topic
//! holds, answered as one drawing placed in the display frame's fixed frame.
//!
//! **Kept from messages.** Transforms from `/tf`, `/tf_static`, `TransformStamped` and
//! `foxglove.FrameTransform(s)` go into one [`disrupt_transforms::Buffer`], static by
//! Foxglove's rule of the topic's name. A URDF comes from a topic carrying a
//! `std_msgs/String` (`/robot_description`, latched), or from a URL or a file as the
//! panel's settings say. Its fixed joints, and every moving joint at zero until joint
//! states arrive, are put into the buffer as robot_state_publisher would, and each
//! `sensor_msgs/JointState` moves its links, but only for links no transform topic
//! places itself: robot_state_publisher's own transforms win. Each drawn topic is kept
//! through `disrupt_scene_data`: markers and entities by id, as they arrive; scans and
//! clouds as the bytes that arrived, the latest one, or every one within the topic's
//! decay time, and drawn only when asked, thinned to the panel's budget of points and
//! coloured as its settings say. A restart forgets every message and transform; the
//! robot is kept across a seek and put back into the buffer at rest.
//!
//! **Asked for a drawing** with the panel's settings,
//!
//! ```json
//! {"after":"41","displayFrame":"base_link","followMode":"follow-pose","budget":200000,
//!  "topics":{"/scan":{"visible":true,"colorMode":"colormap","colorField":"intensity",
//!  "decayTime":0}},
//!  "urdf":{"visible":true,"sourceType":"topic","topic":"/robot_description",
//!  "displayMode":"auto"},
//!  "known":{"/scan":"41:1:…","urdf":"7:auto"},"framesKnown":"12-…"}
//! ```
//!
//! it waits up to [`CHANGE_WAIT`] for anything newer than `after`, then answers. The
//! drawing is in sections: each asked-for topic in order, then the robot's links as
//! `urdf`. Each section has a version that changes with its geometry (a new message, other
//! colour settings, decay or budget, markers expiring, another robot), and the panel says
//! which version of each it holds (`known`): a section's geometry is sent only when its
//! version differs, and every group's place in the fixed frame always, so a transform or
//! a joint that moved costs a few bytes for each group, never the clouds again. Frame
//! names are sent only when the tree changed (`framesKnown`, `framesKey`). The bytes are
//! laid out so, little endian, every part starting on a four-byte boundary:
//!
//! ```text
//!      0  4  magic        "D3D2"
//!      4  4  JSON length  n
//!      8  n  JSON         UTF-8, zeros to four
//!         4  frames       m, in the order of the frame list
//!            poses        f32 × 7m: each frame's place in the fixed frame, x y z,
//!                         qx qy qz qw; x is NaN for a frame with no place
//!         4  groups       g, every section's groups in order
//!            poses        f32 × 7g: each group's place, x NaN where it has none
//!            drawing      the rest: `disrupt_scene_data`'s "DSCN" layout, holding the
//!                         groups of the sections sent, in order
//! ```
//!
//! The JSON says `seq` (later answers larger), `fixedFrame`, `displayFrame`,
//! `noTransforms` (true when no transform names any frame and nothing was chosen, so the
//! drawing is in the frame of the first message drawn, as Foxglove falls back), `view` (the
//! follow mode's frame in the fixed frame, `[x,y,z,qx,qy,qz,qw]`, or null when the view
//! does not move), `frames` (`{name, parent, depth}`, as Foxglove lists them; null when
//! the panel's are current) and `framesKey`, `sections` (`{topic, version, sent, groups}`),
//! `topics` (each asked for: its kind, messages taken, points drawn of how many, its
//! cloud's fields and its problems), `missing` (`{topic, frame, why}`: what has no place in
//! the fixed frame), `robot` (its name, source, links and problem) and `transforms`
//! (problems with them).
//!
//! **Recordings compared.** A recording compared with the first has its topics behind its
//! slot's prefix (`//B/tf`, `//B/scan`; `disrupt_files::Placing`), already on the first's
//! clock. Its transforms go into a buffer of their own, so they never move the first's
//! frames, and each of its drawn topics is placed through that buffer in the same fixed
//! frame, so both recordings are drawn in one world under one playhead, as Foxglove's
//! comparison mode draws them. Its joint states move no robot: the robot drawn is the
//! first's.
//!
//! **Asked for a file** a URDF names, `{"asset":"package://robot/meshes/base.stl"}`, it
//! answers with the file's bytes, fetched as `disrupt_urdf::resolve` says: through the
//! server's `fetchAsset` when it offers `assets`, from a package under
//! `ROS_PACKAGE_PATH`, from disk, or over HTTP. The window's security policy lets the UI
//! reach none of those itself.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use disrupt_decode::Value;
use disrupt_scene_data::{
    self as scene, Calibration, CameraModel, ColourBy, Drawing, Group, Instance, Kind as SceneKind,
    Model, PointOptions, Pose, Projection, Rgba, Time,
};
use disrupt_transforms::{
    Buffer, Follow, Kind as TfKind, Placement, Transform, TransformStamped, carries_transforms,
    is_static_topic, transforms_from,
};
use disrupt_urdf::{Fetch, Geometry, PackageFiles, Robot};
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::problems::{Kind, Level, Problem};
use crate::source::SourceView;
use crate::topic::Topic;

use super::{Answer, Asked, Context, Message, Processor, Restart, Why};

/// The longest a request waits for something newer than what the panel shows.
pub const CHANGE_WAIT: Duration = Duration::from_secs(1);
/// The points a panel is given when it does not say: about a full-screen view's pixels.
const DEFAULT_BUDGET: usize = 300_000;
/// The most scans or clouds of one topic kept for its decay time.
const MOST_DECAYING: usize = 100;
/// The longest a file a URDF names is waited for.
const ASSET_WAIT: Duration = Duration::from_secs(15);
/// The largest file a URDF may name, as a mesh is fetched whole.
const MOST_ASSET_BYTES: u64 = 256 << 20;
/// The most frames whose places an answer carries, Foxglove's limit of transforms.
const MOST_FRAMES: usize = 10_000;
/// The first four bytes of an answer.
const MAGIC: &[u8; 4] = b"D3D2";
/// A URDF part without a colour of its own: zinc-300, as the Scene draws shapes.
const UNCOLOURED: Rgba = Rgba([212, 212, 216, 255]);
/// The widest a camera's picture is sent to be drawn in 3D, as Foxglove's panel scales
/// one: its pixels lie metres away, rarely larger than this on screen.
const PICTURE_WIDTH: u32 = 512;
/// A calibration's frustum, as Foxglove colours one: `rgba(124, 107, 255, 1)`.
const FRUSTUM: Rgba = Rgba([124, 107, 255, 255]);
/// A frustum's lines, in metres, as Foxglove draws them.
const FRUSTUM_WIDTH: f32 = 0.01;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A frame's name as the buffer keeps it, without the one leading `/` ROS 1 writes.
fn bare(frame: &str) -> &str {
    frame.strip_prefix('/').unwrap_or(frame)
}

/// The compared recording a topic is of, by its prefix (`//B`), and its own name there;
/// none for the first's. No ROS name starts with `//`.
fn slot_of(name: &str) -> (Option<&str>, &str) {
    if let Some(rest) = name.strip_prefix("//")
        && let Some(at) = rest.find('/')
    {
        return (Some(&name[..at + 2]), &name[at + 2..]);
    }
    (None, name)
}

fn is_joint_state(schema: &str) -> bool {
    matches!(
        schema,
        "sensor_msgs/JointState" | "sensor_msgs/msg/JointState"
    )
}

fn is_string(schema: &str) -> bool {
    matches!(schema, "std_msgs/String" | "std_msgs/msg/String")
}

/// What a scan or cloud draws, or why it cannot be drawn.
type Made = Arc<Result<Drawing, String>>;

/// A scan or cloud as it arrived, and what it last drew, for the options it was drawn with.
struct Kept {
    received_ns: i64,
    topic: Arc<Topic>,
    data: Bytes,
    drawn: Mutex<Option<(PointOptions, Made)>>,
}

impl Kept {
    /// What it draws with `options`, made once for each change of them.
    fn drawing(&self, options: &PointOptions) -> Made {
        let mut drawn = lock(&self.drawn);
        if let Some((made_with, drawing)) = drawn.as_ref()
            && made_with == options
        {
            return Arc::clone(drawing);
        }
        let made = Arc::new(self.draw(options));
        *drawn = Some((options.clone(), Arc::clone(&made)));
        made
    }

    fn draw(&self, options: &PointOptions) -> Result<Drawing, String> {
        let decoder = self.topic.decoder.as_ref().map_err(Clone::clone)?;
        let value = decoder.decode(&self.data).map_err(|e| e.to_string())?;
        let kind = SceneKind::of(&self.topic.schema)
            .ok_or_else(|| format!("`{}` is not drawn", self.topic.schema))?;
        let drawn = match kind {
            SceneKind::LaserScan => scene::laser_scan(&value, options),
            SceneKind::FoxgloveLaserScan => scene::foxglove_laser_scan(&value, options),
            SceneKind::PointCloud2 => scene::point_cloud2(&value, options),
            SceneKind::FoxglovePointCloud => scene::foxglove_point_cloud(&value, options),
            SceneKind::CompressedPointCloud => scene::compressed_point_cloud(&value, options),
            SceneKind::OccupancyGrid => scene::occupancy_grid(&value),
            SceneKind::FoxgloveGrid => scene::foxglove_grid(&value, scene::grid_field(options)),
            SceneKind::Path => scene::path(&value),
            SceneKind::PoseStamped => scene::pose_stamped(&value),
            SceneKind::PoseArray => scene::pose_array(&value),
            SceneKind::FoxglovePose => scene::foxglove_pose(&value),
            SceneKind::FoxglovePoses => scene::foxglove_poses(&value),
            _ => return Err("markers are drawn as they arrive".into()),
        };
        drawn.map_err(|e| e.to_string())
    }
}

/// A camera's picture, as it was shown for drawing in 3D: its pixels at
/// [`PICTURE_WIDTH`], and the frame and stamp it was taken in.
struct Shown {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    frame_id: String,
    stamp: Time,
}

/// A camera's latest picture as it arrived, and how it was shown, made once when first
/// drawn.
struct KeptPicture {
    topic: Arc<Topic>,
    data: Bytes,
    shown: Mutex<Option<Arc<Result<Shown, String>>>>,
    /// What it last drew, and the key of what it was drawn with.
    drawn: Mutex<Option<(String, PictureDrawing)>>,
}

/// A picture topic to draw: its latest picture and version, and the calibration its
/// settings name with that calibration's version, or why there is none.
type PictureAsked = (
    String,
    Arc<KeptPicture>,
    u64,
    Result<(Arc<Calibration>, u64), String>,
);

/// A picture placed by a calibration, or why it cannot be.
type PictureDrawing = Arc<Result<Group, String>>;

impl KeptPicture {
    /// The picture on the surface `calibration` places it on, made once for each change
    /// of calibration or settings.
    fn drawing(
        &self,
        calibration: &Calibration,
        key: &str,
        projection: &Projection,
        tint: Rgba,
    ) -> PictureDrawing {
        let mut drawn = lock(&self.drawn);
        if let Some((was, made)) = drawn.as_ref()
            && was == key
        {
            return Arc::clone(made);
        }
        let made = Arc::new(self.draw(calibration, projection, tint));
        *drawn = Some((key.to_string(), Arc::clone(&made)));
        made
    }

    fn draw(
        &self,
        calibration: &Calibration,
        projection: &Projection,
        tint: Rgba,
    ) -> Result<Group, String> {
        let model = CameraModel::new(calibration).map_err(|e| e.to_string())?;
        let shown = self.shown();
        let shown = shown.as_ref().as_ref().map_err(Clone::clone)?;
        let mut group = scene::picture(
            calibration,
            &model,
            projection,
            (shown.width, shown.height, shown.pixels.clone()),
            tint,
            shown.stamp,
        );
        // Placed in the picture's own frame, as Foxglove places it.
        if !shown.frame_id.is_empty() {
            group.frame_id.clone_from(&shown.frame_id);
        }
        Ok(group)
    }

    fn shown(&self) -> Arc<Result<Shown, String>> {
        let mut shown = lock(&self.shown);
        if let Some(made) = shown.as_ref() {
            return Arc::clone(made);
        }
        let made = Arc::new(self.show());
        *shown = Some(Arc::clone(&made));
        made
    }

    fn show(&self) -> Result<Shown, String> {
        let decoder = self.topic.decoder.as_ref().map_err(Clone::clone)?;
        let value = decoder.decode(&self.data).map_err(|e| e.to_string())?;
        let picture = disrupt_images::Picture::from_message(&value).map_err(|e| e.to_string())?;
        let shown = disrupt_images::render(
            &picture,
            &disrupt_images::Request::fit(PICTURE_WIDTH, u32::MAX),
        )
        .map_err(|e| e.to_string())?;
        // A ROS picture's header, or a Foxglove one's own fields.
        let (frame_id, stamp) = match value.get("header") {
            Some(header) => (header.get("frame_id"), header.get("stamp")),
            None => (value.get("frame_id"), value.get("timestamp")),
        };
        let frame_id = match frame_id {
            Some(Value::String(f)) => f.clone(),
            _ => String::new(),
        };
        let stamp = stamp
            .map(|t| Time {
                sec: t.get("sec").and_then(Value::as_f64).unwrap_or(0.0) as i64,
                nsec: t.get("nsec").and_then(Value::as_f64).unwrap_or(0.0) as i64,
            })
            .unwrap_or_default();
        Ok(Shown {
            width: shown.width,
            height: shown.height,
            pixels: shown.pixels,
            frame_id,
            stamp,
        })
    }
}

/// A camera topic: its calibrations, or its pictures.
enum Camera {
    Calibration(Result<Arc<Calibration>, String>),
    Picture(Arc<KeptPicture>),
}

/// The latest message of a camera topic, and how many came.
struct CameraTopic {
    latest: Camera,
    /// Changes with every message.
    version: u64,
    messages: u64,
}

/// One topic the panel draws.
struct Drawn {
    kind: SceneKind,
    /// Markers and entities, held by id.
    held: scene::Topic,
    /// Scans and clouds, newest last.
    kept: VecDeque<Arc<Kept>>,
    /// Changes with every message that changes what the topic draws.
    version: u64,
    messages: u64,
    /// Messages that would not decode or draw, and the last reason.
    failures: u64,
    last_failure: Option<String>,
}

impl Drawn {
    fn new(kind: SceneKind) -> Self {
        Self {
            kind,
            held: scene::Topic::new(kind),
            kept: VecDeque::new(),
            version: 0,
            messages: 0,
            failures: 0,
            last_failure: None,
        }
    }

    fn holds_markers(&self) -> bool {
        matches!(
            self.kind,
            SceneKind::Marker | SceneKind::MarkerArray | SceneKind::SceneUpdate
        )
    }

    fn failed(&mut self, why: String) {
        self.failures += 1;
        self.last_failure = Some(why);
    }
}

/// The robot drawn, and where it came from.
struct Active {
    /// What the settings named: `topic:/robot_description`, `url:…`, `file:…`.
    key: String,
    /// The URDF's own URL, for meshes named relative to it.
    url: Option<String>,
    robot: Result<Robot, String>,
}

/// Transforms that were refused, by topic.
#[derive(Default)]
struct Refusals {
    count: u64,
    last: String,
}

#[derive(Default)]
struct State {
    seq: u64,
    restarts: u64,
    buffer: Buffer,
    /// Each compared recording's transforms, by its prefix (`//B`).
    compared: HashMap<String, Buffer>,
    /// Frames some transform topic places, which the URDF leaves alone.
    published: HashSet<String>,
    /// The latest URDF text each `std_msgs/String` topic carried.
    descriptions: HashMap<Arc<str>, Arc<str>>,
    robot: Option<Active>,
    /// Changes whenever another robot is drawn.
    robot_version: u64,
    /// The latest joint positions and their stamp.
    joints: Option<(Vec<(String, f64)>, i64)>,
    topics: HashMap<Arc<str>, Drawn>,
    /// Calibrations and pictures of cameras, by topic: a picture is drawn by another
    /// topic's calibration, so neither is drawn until asked.
    cameras: HashMap<Arc<str>, CameraTopic>,
    refused: BTreeMap<String, Refusals>,
    /// The longest decay any panel asked for, by topic, so enough is kept.
    decay_ns: HashMap<Arc<str>, i64>,
    placement: Placement,
    /// The frame of the first message drawn while no transform named any frame: what the
    /// drawing is in until one does, kept so the view does not jump between topics.
    fallback_frame: Option<String>,
}

impl State {
    fn changed(&mut self) {
        self.seq += 1;
    }

    fn refuse(&mut self, topic: &str, why: String) {
        let refusals = self.refused.entry(topic.to_string()).or_default();
        refusals.count += 1;
        refusals.last = why;
    }

    /// Puts the URDF's joints into the buffer, for links no transform topic places: fixed
    /// joints as they are, the others at the latest joint positions or at zero.
    fn place_robot(&mut self) {
        let Some(Ok(robot)) = self.robot.as_ref().map(|a| a.robot.as_ref()) else {
            return;
        };
        // Every joint at zero: fixed ones at their origins, the rest until joint states come.
        let transforms = robot.rest_transforms(0);
        let moving = match &self.joints {
            Some((positions, stamp)) => {
                robot.transforms(positions.iter().map(|(n, p)| (n.as_str(), *p)), *stamp)
            }
            None => Vec::new(),
        };
        for t in &transforms {
            if !self.published.contains(&t.child) {
                let _ = self.buffer.insert(t, TfKind::Static);
            }
        }
        for t in &moving {
            if !self.published.contains(&t.child) {
                let _ = self.buffer.insert(t, TfKind::Dynamic);
            }
        }
    }

    /// Moves the robot's links by a joint state.
    fn move_robot(&mut self, positions: &[(String, f64)], stamp: i64) {
        let Some(Ok(robot)) = self.robot.as_ref().map(|a| a.robot.as_ref()) else {
            return;
        };
        let moved: Vec<TransformStamped> =
            robot.transforms(positions.iter().map(|(n, p)| (n.as_str(), *p)), stamp);
        for t in &moved {
            if !self.published.contains(&t.child) {
                let _ = self.buffer.insert(t, TfKind::Dynamic);
            }
        }
    }

    fn take(&mut self, message: &Message) {
        let topic = &message.topic;
        let schema = topic.schema.as_str();
        let name = topic.name.as_ref();
        let transforms = carries_transforms(schema);
        let joints = is_joint_state(schema);
        let description = is_string(schema);
        let drawn = SceneKind::of(schema);
        if scene::is_picture(schema) || scene::is_calibration(schema) {
            self.take_camera(message);
            return;
        }
        if !transforms && !joints && !description && drawn.is_none() {
            return;
        }
        if let Some(kind) = drawn
            && !matches!(
                kind,
                SceneKind::Marker | SceneKind::MarkerArray | SceneKind::SceneUpdate
            )
        {
            // Scans and clouds are decoded only when drawn.
            let keep_ns = self.decay_ns.get(name).copied().unwrap_or(0);
            let entry = self
                .topics
                .entry(Arc::clone(&topic.name))
                .or_insert_with(|| Drawn::new(kind));
            entry.messages += 1;
            entry.version = self.seq + 1;
            entry.kept.push_back(Arc::new(Kept {
                received_ns: message.received_ns,
                topic: Arc::clone(topic),
                data: message.data.clone(),
                drawn: Mutex::new(None),
            }));
            while entry.kept.len() > 1
                && (entry.kept.len() > MOST_DECAYING
                    || entry.kept.front().is_some_and(|k| {
                        message.received_ns.saturating_sub(k.received_ns) > keep_ns
                    }))
            {
                entry.kept.pop_front();
            }
            self.changed();
            return;
        }
        let value = match topic.decoder.as_ref() {
            Ok(decoder) => match decoder.decode(&message.data) {
                Ok(value) => value,
                Err(error) => {
                    self.fail(name, drawn, error.to_string());
                    return;
                }
            },
            Err(why) => {
                self.fail(name, drawn, why.clone());
                return;
            }
        };
        let (slot, own) = slot_of(name);
        if transforms {
            let kind = if is_static_topic(own) {
                TfKind::Static
            } else {
                TfKind::Dynamic
            };
            match transforms_from(schema, &value) {
                Ok(list) => {
                    for t in &list {
                        let inserted = match slot {
                            Some(prefix) => self
                                .compared
                                .entry(prefix.to_string())
                                .or_default()
                                .insert(t, kind),
                            None => {
                                self.published.insert(bare(&t.child).to_string());
                                self.buffer.insert(t, kind)
                            }
                        };
                        if let Err(refused) = inserted {
                            self.refuse(name, refused.to_string());
                        }
                    }
                }
                Err(error) => self.refuse(name, error.to_string()),
            }
        } else if joints && slot.is_some() {
            // The robot drawn is the first recording's; another's joints do not move it.
            return;
        } else if joints {
            if let Some((positions, stamp)) = disrupt_urdf::joint_state(&value) {
                self.move_robot(&positions, stamp);
                self.joints = Some((positions, stamp));
            }
        } else if description {
            let Some(Value::String(text)) = value.get("data") else {
                return;
            };
            let changed = self
                .descriptions
                .get(name)
                .is_none_or(|was| **was != **text);
            if changed {
                self.descriptions
                    .insert(Arc::clone(&topic.name), Arc::from(text.as_str()));
                // Read again when next asked for.
                if self
                    .robot
                    .as_ref()
                    .is_some_and(|a| a.key == format!("topic:{name}"))
                {
                    self.robot = None;
                }
            }
        } else if let Some(kind) = drawn {
            let entry = self
                .topics
                .entry(Arc::clone(&topic.name))
                .or_insert_with(|| Drawn::new(kind));
            entry.messages += 1;
            entry.version = self.seq + 1;
            if let Err(error) =
                entry
                    .held
                    .add(&value, message.received_ns, &PointOptions::default())
            {
                entry.failed(error.to_string());
            }
        }
        self.changed();
    }

    /// Keeps a camera's latest picture as it arrived, to show when drawn, or its latest
    /// calibration, read now: it is small, and every picture drawn by it needs it.
    fn take_camera(&mut self, message: &Message) {
        let topic = &message.topic;
        let latest = if scene::is_picture(&topic.schema) {
            Camera::Picture(Arc::new(KeptPicture {
                topic: Arc::clone(topic),
                data: message.data.clone(),
                shown: Mutex::new(None),
                drawn: Mutex::new(None),
            }))
        } else {
            let read = topic
                .decoder
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|d| d.decode(&message.data).map_err(|e| e.to_string()))
                .and_then(|v| Calibration::from_message(&v).map_err(|e| e.to_string()));
            // The same calibration again, as cameras send one with every picture, changes
            // nothing drawn.
            if let (
                Ok(now),
                Some(CameraTopic {
                    latest: Camera::Calibration(Ok(was)),
                    messages,
                    ..
                }),
            ) = (&read, self.cameras.get_mut(&topic.name))
                && now.width == was.width
                && now.height == was.height
                && now.frame_id == was.frame_id
                && now.distortion_model == was.distortion_model
                && now.d == was.d
                && now.k == was.k
                && now.p == was.p
                && now.binning == was.binning
                && now.roi_offset == was.roi_offset
            {
                *messages += 1;
                return;
            }
            Camera::Calibration(read.map(Arc::new))
        };
        let version = self.seq + 1;
        let entry = self
            .cameras
            .entry(Arc::clone(&topic.name))
            .or_insert(CameraTopic {
                latest: Camera::Calibration(Err(String::new())),
                version,
                messages: 0,
            });
        entry.latest = latest;
        entry.version = version;
        entry.messages += 1;
        self.changed();
    }

    fn fail(&mut self, topic: &str, drawn: Option<SceneKind>, why: String) {
        match drawn {
            Some(kind) => self
                .topics
                .entry(Arc::from(topic))
                .or_insert_with(|| Drawn::new(kind))
                .failed(why),
            None => self.refuse(topic, why),
        }
    }
}

/// The 3D panel's processor.
pub(crate) struct ThreeD {
    source: SourceView,
    state: Mutex<State>,
    changed: Condvar,
}

pub(crate) fn make(context: &Context) -> Arc<dyn Processor> {
    Arc::new(ThreeD {
        source: context.source.clone(),
        state: Mutex::new(State::default()),
        changed: Condvar::new(),
    })
}

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct TopicSettings {
    visible: Option<bool>,
    color_mode: Option<String>,
    color_field: Option<String>,
    /// Seconds.
    decay_time: Option<f64>,
    /// A picture's calibration topic, Foxglove's `cameraInfoTopic`.
    camera_info_topic: Option<String>,
    /// Metres from the camera a picture or frustum is drawn at; 1 by default.
    distance: Option<f64>,
    /// 0 (the default) puts a picture on a sphere round the camera, 1 on a plane.
    planar_projection_factor: Option<f64>,
    /// A frustum's lines, in metres.
    width: Option<f64>,
    /// A picture's tint or a frustum's colour, as Foxglove writes colours.
    color: Option<String>,
}

impl TopicSettings {
    fn projection(&self) -> Projection {
        let distance = self.distance.filter(|d| d.is_finite() && *d > 0.0);
        let planar = self
            .planar_projection_factor
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0));
        Projection {
            distance: distance.unwrap_or(1.0),
            planar: planar.unwrap_or(0.0),
        }
    }

    /// The colour the settings give, or `fallback` when they give none that reads.
    fn colour(&self, fallback: Rgba) -> Rgba {
        self.color
            .as_deref()
            .and_then(parse_colour)
            .unwrap_or(fallback)
    }

    fn options(&self, budget: usize) -> PointOptions {
        let field = self.color_field.clone().filter(|f| !f.is_empty());
        let colour = match (self.color_mode.as_deref(), field) {
            (Some("flat"), _) => ColourBy::Flat,
            (Some("colormap" | "gradient"), Some(field)) => ColourBy::Value(field),
            (Some("rgb"), Some(field)) => ColourBy::Rgb(field),
            (Some("rgba"), Some(field)) => ColourBy::Rgba(field),
            (Some("rgba-fields"), _) => ColourBy::RgbaFields,
            _ => ColourBy::Auto,
        };
        PointOptions { budget, colour }
    }

    fn decay_ns(&self) -> i64 {
        let seconds = self.decay_time.unwrap_or(0.0);
        if seconds.is_finite() && seconds > 0.0 {
            (seconds.min(3600.0) * 1e9) as i64
        } else {
            0
        }
    }
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
struct UrdfSettings {
    visible: bool,
    /// `topic`, `url`, `filePath` or `param`, as Foxglove's URDF layer names them.
    source_type: String,
    topic: String,
    url: String,
    file_path: String,
    /// `auto`, `visual` or `collision`.
    display_mode: String,
}

impl Default for UrdfSettings {
    fn default() -> Self {
        Self {
            visible: true,
            source_type: "topic".into(),
            topic: "/robot_description".into(),
            url: String::new(),
            file_path: String::new(),
            display_mode: "auto".into(),
        }
    }
}

impl UrdfSettings {
    /// What names the robot, as `Active::key`; `None` when nothing does yet.
    fn key(&self) -> Option<String> {
        match self.source_type.as_str() {
            "url" if !self.url.trim().is_empty() => Some(format!("url:{}", self.url.trim())),
            "filePath" if !self.file_path.trim().is_empty() => {
                Some(format!("file:{}", self.file_path.trim()))
            }
            "param" => None,
            _ if !self.topic.trim().is_empty() => Some(format!("topic:{}", self.topic.trim())),
            _ => None,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Question {
    after: Option<String>,
    display_frame: Option<String>,
    follow_mode: Option<String>,
    budget: Option<usize>,
    topics: BTreeMap<String, TopicSettings>,
    urdf: UrdfSettings,
    asset: Option<String>,
    /// The version of each section of the drawing the panel holds, by topic (`urdf` for
    /// the robot): geometry is sent only for sections whose version is different now.
    known: BTreeMap<String, String>,
    /// The key of the frame list the panel holds: the names are sent when it changes.
    frames_known: Option<String>,
}

/// The disk, as `disrupt_urdf::find_package` reads it.
struct Disk;

impl PackageFiles for Disk {
    fn subfolders(&mut self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut folders: Vec<String> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.path().to_str().map(str::to_owned))
            .collect();
        folders.sort();
        folders
    }

    fn package_xml(&mut self, dir: &str) -> Option<String> {
        std::fs::read_to_string(std::path::Path::new(dir).join("package.xml")).ok()
    }
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{path} cannot be read: {e}"))?
        .len();
    if size > MOST_ASSET_BYTES {
        return Err(format!("{path} is larger than 256 MiB"));
    }
    std::fs::read(path).map_err(|e| format!("{path} cannot be read: {e}"))
}

fn read_http(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(ASSET_WAIT))
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .call()
        .map_err(|e| format!("{url} could not be fetched: {e}"))?;
    response
        .body_mut()
        .with_config()
        .limit(MOST_ASSET_BYTES)
        .read_to_vec()
        .map_err(|e| format!("{url} could not be read: {e}"))
}

impl ThreeD {
    /// A file a URDF names, fetched the first way that works.
    fn fetch(&self, reference: &str, urdf_url: Option<&str>) -> Result<Vec<u8>, String> {
        let package_path = std::env::var("ROS_PACKAGE_PATH").ok();
        let sources = disrupt_urdf::Sources {
            urdf_url,
            bridge_assets: self.source.offers_assets(),
            ros_package_path: package_path.as_deref(),
        };
        let ways = disrupt_urdf::resolve(reference, &sources).map_err(|e| e.to_string())?;
        let mut failures = Vec::new();
        for way in ways {
            let got = match way {
                Fetch::Bridge { uri } => self.fetch_from_source(&uri),
                Fetch::Package {
                    package,
                    path,
                    roots,
                } => match disrupt_urdf::find_package(&package, &roots, &mut Disk) {
                    Some(folder) => read_file(&format!("{folder}/{path}")),
                    None => Err(format!(
                        "no package `{package}` was found under ROS_PACKAGE_PATH"
                    )),
                },
                Fetch::File { path } => read_file(&path),
                Fetch::Http { url } => read_http(&url),
            };
            match got {
                Ok(bytes) => return Ok(bytes),
                Err(why) => failures.push(why),
            }
        }
        Err(failures.join("; "))
    }

    fn fetch_from_source(&self, uri: &str) -> Result<Vec<u8>, String> {
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| "files are fetched from the source only on the data link".to_string())?;
        let source = self.source.clone();
        let uri = uri.to_string();
        handle
            .block_on(async move {
                tokio::time::timeout(ASSET_WAIT, source.fetch_asset(&uri))
                    .await
                    .map_err(|_| format!("the source did not give {uri} in time"))?
            })
            .map(|bytes| bytes.to_vec())
    }

    /// Makes the robot the settings name the one drawn, reading it if it changed.
    fn choose_robot(&self, settings: &UrdfSettings) {
        let Some(key) = settings.key() else {
            let mut state = lock(&self.state);
            if state.robot.take().is_some() {
                state.changed();
            }
            return;
        };
        if lock(&self.state)
            .robot
            .as_ref()
            .is_some_and(|active| active.key == key)
        {
            return;
        }
        let (url, text): (Option<String>, Result<String, String>) =
            match settings.source_type.as_str() {
                "url" => {
                    let url = settings.url.trim().to_string();
                    let text = self
                        .fetch(&url, None)
                        .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()));
                    (Some(url), text)
                }
                "filePath" => {
                    let path = settings.file_path.trim().to_string();
                    let text = read_file(&path)
                        .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()));
                    (Some(format!("file://{path}")), text)
                }
                _ => {
                    let topic = settings.topic.trim();
                    match lock(&self.state).descriptions.get(topic) {
                        Some(text) => (None, Ok(text.to_string())),
                        // Nothing yet: asked again once the topic's message comes.
                        None => return,
                    }
                }
            };
        let robot = text.and_then(|text| disrupt_urdf::parse(&text).map_err(|e| e.to_string()));
        let mut state = lock(&self.state);
        state.robot = Some(Active { key, url, robot });
        state.robot_version = state.seq + 1;
        state.place_robot();
        state.changed();
    }

    fn wait_for_change(&self, after: Option<u64>) {
        let Some(after) = after else { return };
        let deadline = Instant::now() + CHANGE_WAIT;
        let mut state = lock(&self.state);
        let restarts = state.restarts;
        while state.seq <= after && state.restarts == restarts {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn drawing(&self, question: &Question) -> Result<Answer, String> {
        let after = question
            .after
            .as_deref()
            .map(str::parse::<u64>)
            .transpose()
            .map_err(|_| "after must be a whole number in a string".to_string())?;
        self.wait_for_change(after);
        if question.urdf.visible {
            self.choose_robot(&question.urdf);
        }
        let budget = question.budget.unwrap_or(DEFAULT_BUDGET).max(1);
        let visible: Vec<(&String, &TopicSettings)> = question
            .topics
            .iter()
            .filter(|(_, s)| s.visible.unwrap_or(true))
            .collect();

        // Scans and clouds are drawn outside the lock, and only when a new one came or the
        // settings changed: what each drew is kept with it.
        let clouds: Vec<(String, Vec<Arc<Kept>>, PointOptions)> = {
            let mut state = lock(&self.state);
            for (topic, settings) in &question.topics {
                let wanted = settings.decay_ns();
                let decay = state.decay_ns.entry(Arc::from(topic.as_str())).or_default();
                *decay = wanted;
            }
            let now = now_ns();
            let mut out = Vec::new();
            for (topic, settings) in &visible {
                let Some(drawn) = state.topics.get(topic.as_str()) else {
                    continue;
                };
                if drawn.holds_markers() {
                    continue;
                }
                let decay = settings.decay_ns();
                let kept: Vec<Arc<Kept>> = if decay > 0 {
                    drawn
                        .kept
                        .iter()
                        .filter(|k| now.saturating_sub(k.received_ns) <= decay)
                        .cloned()
                        .collect()
                } else {
                    drawn.kept.back().cloned().into_iter().collect()
                };
                out.push(((*topic).clone(), kept, (*settings).clone()));
            }
            let count: usize = out
                .iter()
                .map(|(_, kept, _)| kept.len())
                .sum::<usize>()
                .max(1);
            out.into_iter()
                .map(|(topic, kept, settings)| {
                    let options = settings.options((budget / count).max(1));
                    (topic, kept, options)
                })
                .collect()
        };
        let mut cloud_drawings: HashMap<String, (Vec<Made>, String)> = HashMap::new();
        for (topic, kept, options) in &clouds {
            let drawings = kept.iter().map(|k| k.drawing(options)).collect();
            cloud_drawings.insert(topic.clone(), (drawings, format!("{options:?}")));
        }

        // Pictures likewise: each shown and placed once, outside the lock, by the
        // calibration its settings name.
        let pictures: Vec<PictureAsked> = {
            let state = lock(&self.state);
            visible
                .iter()
                .filter_map(|(topic, settings)| {
                    let camera = state.cameras.get(topic.as_str())?;
                    let Camera::Picture(kept) = &camera.latest else {
                        return None;
                    };
                    let calibration = match settings
                        .camera_info_topic
                        .as_deref()
                        .filter(|t| !t.is_empty())
                    {
                        None => Err("No CameraInfo topic found".to_string()),
                        Some(name) => match state.cameras.get(name) {
                            Some(CameraTopic {
                                latest: Camera::Calibration(Ok(c)),
                                version,
                                ..
                            }) => Ok((Arc::clone(c), *version)),
                            Some(CameraTopic {
                                latest: Camera::Calibration(Err(why)),
                                ..
                            }) => Err(format!("The CameraInfo on `{name}` cannot be read: {why}")),
                            _ => Err(format!("No CameraInfo received on `{name}`")),
                        },
                    };
                    Some((
                        (*topic).clone(),
                        Arc::clone(kept),
                        camera.version,
                        calibration,
                    ))
                })
                .collect()
        };
        let mut picture_drawings: HashMap<String, (String, Result<PictureDrawing, String>)> =
            HashMap::new();
        for (topic, kept, version, calibration) in &pictures {
            let settings = &question.topics[topic.as_str()];
            let projection = settings.projection();
            let tint = settings.colour(Rgba([255, 255, 255, 255]));
            let made = match calibration {
                Ok((calibration, calibration_version)) => {
                    let key = format!("{calibration_version}:{projection:?}:{tint:?}");
                    let drawing = kept.drawing(calibration, &key, &projection, tint);
                    (format!("{version}:{key}"), Ok(drawing))
                }
                Err(why) => (format!("{version}:none"), Err(why.clone())),
            };
            picture_drawings.insert(topic.clone(), made);
        }

        let mut guard = lock(&self.state);
        let state = &mut *guard;
        let now = now_ns();

        // The display frame, as chosen or as Foxglove chooses one, and the root of its tree.
        let chosen = question
            .display_frame
            .as_deref()
            .map(bare)
            .filter(|f| !f.is_empty());
        let display = match chosen {
            Some(name) => state.buffer.frame(name),
            None => state.buffer.default_display_frame(),
        };
        let fixed = display.and_then(|d| state.buffer.root(d)).or(display);
        let mut display_name = display
            .and_then(|d| state.buffer.name(d).map(|n| n.to_string()))
            .or_else(|| chosen.map(str::to_owned));
        let mut fixed_name = fixed.and_then(|f| state.buffer.name(f).map(|n| n.to_string()));
        // No transform names any frame and none was chosen: drawn in the first message's
        // frame, as Foxglove does, rather than not at all.
        let falls_back = chosen.is_none() && display.is_none();
        let mut fallback_frame = if falls_back {
            state.fallback_frame.clone()
        } else {
            None
        };
        if falls_back && fallback_frame.is_some() {
            fixed_name.clone_from(&fallback_frame);
            display_name.clone_from(&fallback_frame);
        }
        let mut missing: Vec<Json> = Vec::new();
        if let (Some(name), None) = (chosen, display) {
            missing.push(json!({
                "topic": null,
                "frame": name,
                "why": format!("no transform has named a frame \"{name}\""),
            }));
        }

        // Every frame in the fixed frame, at its newest, held past its ends as Foxglove holds.
        // Their names go only when the tree changed since the panel last had them.
        let mut placement = std::mem::take(&mut state.placement);
        let tree = state.buffer.frame_tree();
        let shown_tree = &tree[..tree.len().min(MOST_FRAMES)];
        let frames_key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for (id, depth) in shown_tree {
                state.buffer.name(*id).hash(&mut hasher);
                depth.hash(&mut hasher);
            }
            format!("{}-{:x}", shown_tree.len(), hasher.finish())
        };
        let frames_json: Option<Vec<Json>> =
            (question.frames_known.as_deref() != Some(frames_key.as_str())).then(|| {
                shown_tree
                    .iter()
                    .map(|(id, depth)| {
                        let name = state
                            .buffer
                            .name(*id)
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        let parent = state
                            .buffer
                            .parent(*id)
                            .and_then(|p| state.buffer.name(p).map(|n| n.to_string()));
                        json!({ "name": name, "parent": parent, "depth": depth })
                    })
                    .collect()
            });
        let mut frame_poses: Vec<f32> = Vec::with_capacity(shown_tree.len() * 7);
        if let Some(fixed) = fixed {
            state.buffer.place(fixed, 0, i64::MAX, &mut placement);
        }
        for (id, _) in shown_tree {
            match fixed.and_then(|_| placement.get(*id).ok()) {
                Some(t) => push_pose(&mut frame_poses, &t),
                None => push_nowhere(&mut frame_poses),
            }
        }
        let follow = match question.follow_mode.as_deref() {
            Some("follow-heading") => Follow::Heading,
            Some("follow-position") => Follow::Position,
            Some("follow-none") => Follow::Off,
            _ => Follow::Pose,
        };
        let view = display
            .and_then(|d| placement.get(d).ok())
            .and_then(|t| follow.view(&t))
            .map(|t| {
                let [x, y, z] = t.translation;
                let [qx, qy, qz, qw] = t.rotation;
                json!([x, y, z, qx, qy, qz, qw])
            });

        // Each topic's groups, placed in the fixed frame at their stamps: their geometry
        // only when it changed since the panel's last answer, their places always.
        let mut sections: Vec<Section<'_>> = Vec::new();
        let mut topics_json = Vec::new();
        let no_buffer = Buffer::default();
        for (topic, settings) in &question.topics {
            let shown = settings.visible.unwrap_or(true);
            let offered = self.source.topic(topic);
            let schema = offered.as_ref().map(|t| t.schema.clone());
            let kind = schema.as_deref().and_then(SceneKind::of);
            let camera = schema.as_deref().and_then(|s| {
                if scene::is_picture(s) {
                    Some("image")
                } else if scene::is_calibration(s) {
                    Some("camera_info")
                } else {
                    None
                }
            });
            let mut problems: Vec<String> = Vec::new();
            let mut fields: Vec<Json> = Vec::new();
            let (mut points, mut of) = (0usize, 0usize);
            if let Some(schema) = schema.as_deref()
                && kind.is_none()
                && camera.is_none()
            {
                problems.push(format!("`{schema}` is not a message the 3D panel draws"));
            }
            if offered.is_none() {
                problems.push(format!("The source offers no topic `{topic}` now"));
            }
            let held = state.topics.get(topic.as_str());
            if let Some(held) = held
                && let Some(why) = &held.last_failure
            {
                problems.push(format!(
                    "{} {} could not be drawn: {why}",
                    held.failures,
                    if held.failures == 1 {
                        "message"
                    } else {
                        "messages"
                    }
                ));
            }
            let mut groups: Vec<Cow<'_, Group>> = Vec::new();
            let mut version = String::from("none");
            let held_camera = state.cameras.get(topic.as_str());
            if shown && let Some((key, made)) = picture_drawings.get(topic.as_str()) {
                version = format!("picture:{key}");
                match made {
                    Ok(made) => match made.as_ref() {
                        Ok(group) => groups.push(Cow::Borrowed(group)),
                        Err(why) => problems.push(why.clone()),
                    },
                    Err(why) => problems.push(why.clone()),
                }
            } else if shown
                && let Some(CameraTopic {
                    latest: Camera::Calibration(calibration),
                    version: made,
                    ..
                }) = held_camera
            {
                let projection = settings.projection();
                let colour = settings.colour(FRUSTUM);
                let width = settings
                    .width
                    .filter(|w| w.is_finite() && *w > 0.0)
                    .map_or(FRUSTUM_WIDTH, |w| w as f32);
                version = format!("frustum:{made}:{projection:?}:{colour:?}:{width}");
                match calibration.as_ref().map_err(Clone::clone).and_then(|c| {
                    CameraModel::new(c)
                        .map(|m| (c, m))
                        .map_err(|e| e.to_string())
                }) {
                    Ok((c, model)) => {
                        groups.push(Cow::Owned(scene::frustum(
                            c,
                            &model,
                            &projection,
                            width,
                            colour,
                        )));
                    }
                    Err(why) => problems.push(format!("The CameraInfo cannot be drawn: {why}")),
                }
            } else if shown && let Some(held) = held {
                if held.holds_markers() {
                    let made = held.held.drawing(now, budget);
                    let primitives: usize = made.groups.iter().map(primitive_count).sum();
                    version = format!(
                        "{}:{budget}:{}:{primitives}",
                        held.version,
                        made.groups.len()
                    );
                    for problem in made.problems {
                        if !problems.contains(&problem) {
                            problems.push(problem);
                        }
                    }
                    groups.extend(made.groups.into_iter().map(Cow::Owned));
                } else if let Some((made, options)) = cloud_drawings.get(topic.as_str()) {
                    version = format!("{}:{}:{options}", held.version, made.len());
                    for made in made {
                        match made.as_ref() {
                            Ok(d) => {
                                for problem in &d.problems {
                                    if !problems.contains(problem) {
                                        problems.push(problem.clone());
                                    }
                                }
                                groups.extend(d.groups.iter().map(Cow::Borrowed));
                            }
                            Err(why) => problems.push(why.clone()),
                        }
                    }
                }
            }
            if falls_back
                && fallback_frame.is_none()
                && let Some(frame) = groups
                    .iter()
                    .map(|g| bare(&g.frame_id))
                    .find(|f| !f.is_empty())
            {
                fallback_frame = Some(frame.to_string());
                fixed_name.clone_from(&fallback_frame);
                display_name.clone_from(&fallback_frame);
            }
            let mut poses = Vec::with_capacity(groups.len());
            for group in &groups {
                for p in &group.points {
                    points += p.len();
                    of += p.of;
                    if fields.is_empty() {
                        fields = p
                            .fields
                            .iter()
                            .map(|f| json!({"name": f.name, "type": f.numeric_type}))
                            .collect();
                    }
                }
                // A compared recording's topic is placed by its own transforms.
                let buffer = match slot_of(topic).0 {
                    Some(prefix) => state.compared.get(prefix).unwrap_or(&no_buffer),
                    None => &state.buffer,
                };
                match place_group(buffer, fixed_name.as_deref(), group) {
                    Ok(pose) => poses.push(Some(pose)),
                    Err(why) => {
                        poses.push(None);
                        let entry = json!({"topic": topic, "frame": group.frame_id, "why": why});
                        if !missing.contains(&entry) {
                            missing.push(entry);
                        }
                    }
                }
            }
            let send = question.known.get(topic.as_str()) != Some(&version);
            sections.push(Section {
                topic: topic.clone(),
                version,
                send,
                groups,
                poses,
            });
            topics_json.push(json!({
                "topic": topic,
                "schema": schema,
                "kind": kind.map(kind_name).or(camera),
                "messages": held.map_or(0, |h| h.messages) + held_camera.map_or(0, |c| c.messages),
                "points": points,
                "of": of,
                "fields": fields,
                "problems": problems,
            }));
        }

        // The robot, a group for each link, where the buffer places the link now.
        let mut robot_json = Json::Null;
        let mut robot = Section {
            topic: "urdf".into(),
            version: "none".into(),
            send: false,
            groups: Vec::new(),
            poses: Vec::new(),
        };
        if question.urdf.visible
            && let Some(active) = state.robot.as_ref()
        {
            match &active.robot {
                Ok(model) => {
                    let mut unplaced = Vec::new();
                    robot.version =
                        format!("{}:{}", state.robot_version, question.urdf.display_mode);
                    for link in &model.links {
                        let Some(group) = link_group(model, link, &question.urdf.display_mode)
                        else {
                            continue;
                        };
                        let placed = fixed
                            .and(state.buffer.frame(&link.name))
                            .and_then(|id| placement.get(id).ok());
                        if placed.is_none() {
                            unplaced.push(link.name.clone());
                        }
                        robot.poses.push(placed.as_ref().map(pose_of));
                        robot.groups.push(Cow::Owned(group));
                    }
                    if !unplaced.is_empty() {
                        missing.push(json!({
                            "topic": "urdf",
                            "frame": unplaced.join(", "),
                            "why": match &fixed_name {
                                Some(f) => format!("no transform joins these links to \"{f}\""),
                                None => "there is no display frame yet".to_string(),
                            },
                        }));
                    }
                    robot_json = json!({
                        "name": model.name,
                        "source": active.key,
                        "url": active.url,
                        "links": model.links.len(),
                        "joints": model.joints.len(),
                        "warnings": model.warnings.iter().map(ToString::to_string).collect::<Vec<_>>(),
                        "problem": null,
                    });
                }
                Err(why) => {
                    robot_json = json!({
                        "name": null,
                        "source": active.key,
                        "url": active.url,
                        "problem": why,
                    });
                }
            }
        } else if question.urdf.visible
            && let Some(key) = question.urdf.key()
        {
            robot_json = json!({
                "name": null,
                "source": key,
                "url": null,
                "problem": if question.urdf.source_type == "topic" || question.urdf.source_type.is_empty() {
                    format!("Nothing has come on `{}` yet", question.urdf.topic.trim())
                } else {
                    "Not read yet".to_string()
                },
            });
        } else if question.urdf.visible && question.urdf.source_type == "param" {
            robot_json = json!({
                "name": null,
                "source": "param",
                "url": null,
                "problem": "A URDF from a parameter is not read yet; use its topic, a URL or a file",
            });
        }
        robot.send = question.known.get("urdf") != Some(&robot.version);
        sections.push(robot);
        state.placement = placement;
        let no_transforms = falls_back && fallback_frame.is_some();
        if falls_back {
            state.fallback_frame = fallback_frame;
        }

        let transforms_json: Vec<Json> = state
            .refused
            .iter()
            .map(|(topic, r)| json!({"topic": topic, "count": r.count, "last": r.last}))
            .collect();
        let sections_json: Vec<Json> = sections
            .iter()
            .map(|s| {
                json!({
                    "topic": s.topic,
                    "version": s.version,
                    "sent": s.send,
                    "groups": s.groups.len(),
                })
            })
            .collect();
        let head = json!({
            "seq": state.seq.to_string(),
            "fixedFrame": fixed_name,
            "displayFrame": display_name,
            "noTransforms": no_transforms,
            "view": view,
            "frames": frames_json,
            "framesKey": frames_key,
            "sections": sections_json,
            "topics": topics_json,
            "missing": missing,
            "robot": robot_json,
            "transforms": transforms_json,
        });
        drop(guard);

        // Every group's place, then the geometry of the sections that changed.
        let mut group_poses: Vec<f32> = Vec::new();
        let mut sent: Vec<(&Group, Pose)> = Vec::new();
        for section in &sections {
            for (group, pose) in section.groups.iter().zip(&section.poses) {
                match pose {
                    Some(p) => {
                        push_pose(&mut group_poses, &Transform::new(p.position, p.orientation))
                    }
                    None => push_nowhere(&mut group_poses),
                }
                if section.send {
                    sent.push((group.as_ref(), pose.unwrap_or_default()));
                }
            }
        }
        let head = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
        let body = scene::encode_placed(&sent, &[]);
        let mut out = Vec::with_capacity(
            24 + head.len() + (frame_poses.len() + group_poses.len()) * 4 + body.len(),
        );
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&u32::try_from(head.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(&head);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        for poses in [&frame_poses, &group_poses] {
            let count = u32::try_from(poses.len() / 7).unwrap_or(u32::MAX);
            out.extend_from_slice(&count.to_le_bytes());
            for v in poses.iter() {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out.extend_from_slice(&body);
        Ok(Answer::Binary(out))
    }
}

/// One section of a drawing: a topic's groups, or the robot's links, each with its place,
/// and whether the panel needs its geometry.
struct Section<'a> {
    topic: String,
    version: String,
    send: bool,
    groups: Vec<Cow<'a, Group>>,
    poses: Vec<Option<Pose>>,
}

/// How many primitives a group holds, so that markers expiring change a section's version.
fn primitive_count(group: &Group) -> usize {
    group.cubes.len()
        + group.spheres.len()
        + group.cylinders.len()
        + group.lines.len()
        + group.triangles.len()
        + group.texts.len()
        + group.models.len()
        + group.points.len()
        + group.grids.len()
}

/// A colour as Foxglove writes one in its settings: `#rgb`, `#rrggbb`, `#rrggbbaa`, or
/// `rgba(r, g, b, a)` with `a` from 0 to 1.
fn parse_colour(text: &str) -> Option<Rgba> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix('#') {
        let digit = |i: usize, n: usize| u8::from_str_radix(hex.get(i..i + n)?, 16).ok();
        return match hex.len() {
            3 => Some(Rgba([
                digit(0, 1)? * 17,
                digit(1, 1)? * 17,
                digit(2, 1)? * 17,
                255,
            ])),
            6 => Some(Rgba([digit(0, 2)?, digit(2, 2)?, digit(4, 2)?, 255])),
            8 => Some(Rgba([
                digit(0, 2)?,
                digit(2, 2)?,
                digit(4, 2)?,
                digit(6, 2)?,
            ])),
            _ => None,
        };
    }
    let inner = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<f64> = inner
        .split(',')
        .map(|p| p.trim().parse::<f64>().ok())
        .collect::<Option<_>>()?;
    let channel = |v: f64| v.clamp(0.0, 255.0).round() as u8;
    match parts.as_slice() {
        [r, g, b] => Some(Rgba([channel(*r), channel(*g), channel(*b), 255])),
        [r, g, b, a] => Some(Rgba([
            channel(*r),
            channel(*g),
            channel(*b),
            channel(a * 255.0),
        ])),
        _ => None,
    }
}

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn kind_name(kind: SceneKind) -> &'static str {
    match kind {
        SceneKind::LaserScan => "laser_scan",
        SceneKind::FoxgloveLaserScan => "foxglove_laser_scan",
        SceneKind::PointCloud2 => "point_cloud2",
        SceneKind::FoxglovePointCloud => "foxglove_point_cloud",
        SceneKind::CompressedPointCloud => "compressed_point_cloud",
        SceneKind::Marker => "marker",
        SceneKind::MarkerArray => "marker_array",
        SceneKind::SceneUpdate => "scene_update",
        SceneKind::OccupancyGrid => "occupancy_grid",
        SceneKind::FoxgloveGrid => "foxglove_grid",
        SceneKind::Path => "path",
        SceneKind::PoseStamped => "pose_stamped",
        SceneKind::PoseArray => "pose_array",
        SceneKind::FoxglovePose => "foxglove_pose",
        SceneKind::FoxglovePoses => "foxglove_poses",
    }
}

/// A place for something that has none: x is NaN, and the renderer hides it.
fn push_nowhere(out: &mut Vec<f32>) {
    out.extend_from_slice(&[f32::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
}

fn push_pose(out: &mut Vec<f32>, t: &Transform) {
    out.extend(t.translation.iter().map(|v| *v as f32));
    out.extend(t.rotation.iter().map(|v| *v as f32));
}

fn pose_of(t: &Transform) -> Pose {
    Pose {
        position: t.translation,
        orientation: t.rotation,
    }
}

/// Where a group's contents sit in the fixed frame: its frame's place at its stamp (the
/// newest when frame-locked or unstamped), then its own pose.
fn place_group(buffer: &Buffer, fixed: Option<&str>, group: &Group) -> Result<Pose, String> {
    let fixed = fixed.ok_or("there is no display frame yet")?;
    let frame = bare(&group.frame_id);
    if frame.is_empty() {
        return Err("the message names no frame".into());
    }
    let stamp = group
        .stamp
        .sec
        .saturating_mul(1_000_000_000)
        .saturating_add(group.stamp.nsec);
    let time = if group.frame_locked { 0 } else { stamp };
    let located = buffer
        .lookup_holding(fixed, frame, time, i64::MAX)
        .map_err(|e| e.to_string())?;
    let own = Transform::new(group.pose.position, group.pose.orientation);
    Ok(pose_of(&located.transform.then(&own)))
}

/// A link's shapes as a group in its own frame: its visuals, or its collisions as
/// `mode` says (`auto` takes collisions only for a link with no visuals).
fn link_group(robot: &Robot, link: &disrupt_urdf::Link, mode: &str) -> Option<Group> {
    let visuals: Vec<(&Transform, &Geometry, Option<&disrupt_urdf::Material>)> =
        if mode == "collision" || (mode != "visual" && link.visuals.is_empty()) {
            link.collisions
                .iter()
                .map(|c| (&c.origin, &c.geometry, None))
                .collect()
        } else {
            link.visuals
                .iter()
                .map(|v| (&v.origin, &v.geometry, v.material.as_ref()))
                .collect()
        };
    if visuals.is_empty() {
        return None;
    }
    let mut group = Group::new(link.name.clone(), Time { sec: 0, nsec: 0 });
    group.frame_locked = true;
    group.owners.push(link.name.clone());
    for (origin, geometry, material) in visuals {
        let colour = material.and_then(|m| colour_of(robot, m));
        let position = origin.translation.map(|v| v as f32);
        let orientation = origin.rotation.map(|v| v as f32);
        let instance = |scale: [f64; 3]| Instance {
            position,
            orientation,
            scale: scale.map(|v| v as f32),
            colour: colour.unwrap_or(UNCOLOURED),
            owner: 0,
            bottom: 1.0,
            top: 1.0,
        };
        match geometry {
            Geometry::Box { size } => group.cubes.push(instance(*size)),
            Geometry::Sphere { radius } => group.spheres.push(instance([radius * 2.0; 3])),
            Geometry::Cylinder { radius, length } => {
                group
                    .cylinders
                    .push(instance([radius * 2.0, radius * 2.0, *length]));
            }
            Geometry::Mesh { filename, scale } => group.models.push(Model {
                owner: 0,
                position,
                orientation,
                scale: scale.map(|v| v as f32),
                colour: colour.unwrap_or(UNCOLOURED),
                own_colours: colour.is_none(),
                url: filename.clone(),
                media_type: String::new(),
                data: Vec::new(),
            }),
        }
    }
    Some(group)
}

/// A material's colour, its own or that of the robot's material of its name.
fn colour_of(robot: &Robot, material: &disrupt_urdf::Material) -> Option<Rgba> {
    let colour = material.color.or_else(|| {
        robot
            .materials
            .iter()
            .find(|m| !material.name.is_empty() && m.name == material.name)
            .and_then(|m| m.color)
    })?;
    let [r, g, b, a] = colour;
    Some(Rgba::from_unit(r, g, b, a))
}

impl Processor for ThreeD {
    fn take(&self, messages: &[Message]) {
        let mut state = lock(&self.state);
        for message in messages {
            state.take(message);
        }
        drop(state);
        self.changed.notify_all();
    }

    fn restart(&self, restart: &Restart) {
        let mut state = lock(&self.state);
        state.buffer.clear();
        state.compared.clear();
        state.published.clear();
        state.joints = None;
        state.topics.clear();
        state.cameras.clear();
        state.refused.clear();
        state.placement = Placement::new();
        state.fallback_frame = None;
        if restart.why == Why::Opened {
            state.descriptions.clear();
            state.robot = None;
        } else {
            state.place_robot();
        }
        state.restarts += 1;
        state.changed();
        drop(state);
        self.changed.notify_all();
    }

    fn ask(&self, asked: &Asked<'_>) -> Result<Answer, String> {
        let question: Question = serde_json::from_value(asked.body.clone())
            .map_err(|error| format!("malformed question: {error}"))?;
        if let Some(asset) = &question.asset {
            let url = lock(&self.state).robot.as_ref().and_then(|a| a.url.clone());
            return self.fetch(asset, url.as_deref()).map(Answer::Binary);
        }
        self.drawing(&question)
    }

    fn problems(&self) -> Vec<Problem> {
        let state = lock(&self.state);
        let mut out: Vec<Problem> = state
            .refused
            .iter()
            .map(|(topic, r)| Problem {
                level: Level::Warning,
                kind: Kind::Decoding,
                topic: Some(topic.clone()),
                message: format!(
                    "{} {} on `{topic}` could not be kept: {}",
                    r.count,
                    if r.count == 1 {
                        "transform"
                    } else {
                        "transforms"
                    },
                    r.last
                ),
                count: Some(r.count),
                from_ns: None,
                until_ns: None,
                action: None,
            })
            .collect();
        let mut failed: Vec<(&Arc<str>, &Drawn)> = state
            .topics
            .iter()
            .filter(|(_, d)| d.failures > 0)
            .collect();
        failed.sort_by(|a, b| a.0.cmp(b.0));
        out.extend(failed.into_iter().map(|(topic, d)| Problem {
            level: Level::Error,
            kind: Kind::Decoding,
            topic: Some(topic.to_string()),
            message: format!(
                "{} {} on `{topic}` could not be drawn in 3D: {}",
                d.failures,
                if d.failures == 1 {
                    "message"
                } else {
                    "messages"
                },
                d.last_failure.as_deref().unwrap_or("no reason given")
            ),
            count: Some(d.failures),
            from_ns: None,
            until_ns: None,
            action: None,
        }));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{self, Ros1};

    /// `sensor_msgs/LaserScan` as ROS 1 defines it.
    const SCAN: &str = "Header header\nfloat32 angle_min\nfloat32 angle_max\n\
        float32 angle_increment\nfloat32 time_increment\nfloat32 scan_time\n\
        float32 range_min\nfloat32 range_max\nfloat32[] ranges\nfloat32[] intensities\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n";

    const TF: &str = "geometry_msgs/TransformStamped[] transforms\n\
        ================================================================================\n\
        MSG: geometry_msgs/TransformStamped\nHeader header\nstring child_frame_id\nTransform transform\n\
        ================================================================================\n\
        MSG: std_msgs/Header\nuint32 seq\ntime stamp\nstring frame_id\n\
        ================================================================================\n\
        MSG: geometry_msgs/Transform\nVector3 translation\nQuaternion rotation\n\
        ================================================================================\n\
        MSG: geometry_msgs/Vector3\nfloat64 x\nfloat64 y\nfloat64 z\n\
        ================================================================================\n\
        MSG: geometry_msgs/Quaternion\nfloat64 x\nfloat64 y\nfloat64 z\nfloat64 w\n";

    fn scan_topic(name: &str) -> Arc<Topic> {
        testing::ros1_topic(name, "sensor_msgs/LaserScan", SCAN)
    }

    fn tf_topic() -> Arc<Topic> {
        testing::ros1_topic("/tf", "tf2_msgs/TFMessage", TF)
    }

    /// A scan of three ranges of 1 m in `frame`.
    fn scan(topic: &str, frame: &str) -> Message {
        let mut message = Ros1::default()
            .u32(0)
            .time(1_000_000_000)
            .string(frame)
            .f32(-0.1)
            .f32(0.1)
            .f32(0.1)
            .f32(0.0)
            .f32(0.1)
            .f32(0.0)
            .f32(10.0)
            .len(3);
        for _ in 0..3 {
            message = message.f32(1.0);
        }
        testing::message(&scan_topic(topic), 1_000_000_000, message.len(0).done())
    }

    /// `parent` placing `child` 2 m along x.
    fn transform(parent: &str, child: &str) -> Message {
        transform_on("/tf", parent, child, 2.0)
    }

    /// `parent` placing `child` `x` m along x, on the transform topic `topic`.
    fn transform_on(topic: &str, parent: &str, child: &str, x: f64) -> Message {
        let data = Ros1::default()
            .len(1)
            .u32(0)
            .time(1_000_000_000)
            .string(parent)
            .string(child)
            .f64(x)
            .f64(0.0)
            .f64(0.0)
            .f64(0.0)
            .f64(0.0)
            .f64(0.0)
            .f64(1.0)
            .done();
        testing::message(
            &testing::ros1_topic(topic, "tf2_msgs/TFMessage", TF),
            1_000_000_000,
            data,
        )
    }

    fn three_d() -> (crate::source::Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(
            Some("ws://robot:8765".into()),
            None,
            vec![scan_topic("/scan"), scan_topic("/sonar"), tf_topic()],
        );
        let three_d = make(&testing::context(&feed));
        (feed, three_d)
    }

    /// A drawing read back as `D3D2` lays it out: its JSON, and each group's place.
    fn drawing(three_d: &dyn Processor, body: Json) -> (Json, Vec<[f32; 7]>) {
        let bytes = testing::ask_binary(three_d, body);
        assert_eq!(&bytes[..4], MAGIC);
        let length = u32::from_le_bytes(bytes[4..8].try_into().expect("4")) as usize;
        let head: Json = serde_json::from_slice(&bytes[8..8 + length]).expect("JSON");
        let mut at = (8 + length).next_multiple_of(4);
        let mut poses = Vec::new();
        for list in 0..2 {
            let count = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
            at += 4;
            for _ in 0..count {
                let mut pose = [0f32; 7];
                for (i, v) in pose.iter_mut().enumerate() {
                    let from = at + i * 4;
                    *v = f32::from_le_bytes(bytes[from..from + 4].try_into().expect("4"));
                }
                if list == 1 {
                    poses.push(pose);
                }
                at += 28;
            }
        }
        (head, poses)
    }

    fn asking(topics: &[&str]) -> Json {
        let topics: serde_json::Map<String, Json> = topics
            .iter()
            .map(|t| (t.to_string(), json!({"visible": true})))
            .collect();
        json!({"topics": topics, "urdf": {"visible": false}})
    }

    /// A 3D panel's processor with a recording compared: its topics behind `//B`.
    fn compared() -> (crate::source::Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(
            Some("file:///run-a.mcap".into()),
            None,
            vec![
                scan_topic("/scan"),
                scan_topic("//B/scan"),
                tf_topic(),
                testing::ros1_topic("//B/tf", "tf2_msgs/TFMessage", TF),
            ],
        );
        let three_d = make(&testing::context(&feed));
        (feed, three_d)
    }

    /// The place of the one group of `topic`'s section.
    fn pose_of_topic(head: &Json, poses: &[[f32; 7]], topic: &str) -> [f32; 7] {
        let mut at = 0;
        for section in head["sections"].as_array().expect("sections") {
            let groups = section["groups"].as_u64().expect("groups") as usize;
            if section["topic"] == topic {
                assert_eq!(groups, 1, "{section}");
                return poses[at];
            }
            at += groups;
        }
        panic!("no section of {topic}: {head}");
    }

    #[test]
    fn slot_of_should_find_a_compared_recordings_prefix_and_its_own_name() {
        assert_eq!(slot_of("//B/tf"), (Some("//B"), "/tf"));
        assert_eq!(slot_of("//B/a/b"), (Some("//B"), "/a/b"));
        assert_eq!(slot_of("/tf"), (None, "/tf"));
        assert_eq!(slot_of("//B"), (None, "//B"));
    }

    #[test]
    fn compared_recordings_topic_should_be_placed_by_its_own_transforms_in_the_same_fixed_frame() {
        let (_feed, three_d) = compared();
        three_d.take(&[
            transform_on("/tf", "map", "base", 1.0),
            transform_on("//B/tf", "map", "base", 5.0),
            scan("/scan", "base"),
            scan("//B/scan", "base"),
        ]);

        let mut asked = asking(&["/scan", "//B/scan"]);
        asked["displayFrame"] = json!("map");
        let (head, poses) = drawing(&*three_d, asked);

        assert_eq!(head["fixedFrame"], "map");
        assert_eq!(head["missing"], json!([]));
        assert_eq!(poses.len(), 2);
        assert_eq!(pose_of_topic(&head, &poses, "/scan")[..3], [1.0, 0.0, 0.0]);
        assert_eq!(
            pose_of_topic(&head, &poses, "//B/scan")[..3],
            [5.0, 0.0, 0.0]
        );
        // The first's frames are its own: the compared recording's moved none of them.
        let names: Vec<&str> = head["frames"]
            .as_array()
            .expect("frames")
            .iter()
            .filter_map(|f| f["name"].as_str())
            .collect();
        assert_eq!(names, ["map", "base"]);
    }

    #[test]
    fn compared_recordings_topic_should_say_what_it_lacks_without_its_own_transform() {
        let (_feed, three_d) = compared();
        three_d.take(&[
            transform_on("/tf", "map", "base", 1.0),
            scan("/scan", "base"),
            scan("//B/scan", "base"),
        ]);

        let mut asked = asking(&["/scan", "//B/scan"]);
        asked["displayFrame"] = json!("map");
        let (head, poses) = drawing(&*three_d, asked);

        assert_eq!(pose_of_topic(&head, &poses, "/scan")[..3], [1.0, 0.0, 0.0]);
        assert!(
            pose_of_topic(&head, &poses, "//B/scan")[0].is_nan(),
            "{poses:?}"
        );
        assert_eq!(head["missing"][0]["topic"], "//B/scan");
    }

    #[test]
    fn compared_recordings_with_no_transforms_should_both_be_drawn_in_the_first_messages_frame() {
        let (_feed, three_d) = compared();
        three_d.take(&[scan("/scan", "laser"), scan("//B/scan", "laser")]);

        let (head, poses) = drawing(&*three_d, asking(&["/scan", "//B/scan"]));

        assert_eq!(head["fixedFrame"], "laser");
        assert_eq!(poses.len(), 2);
        assert_eq!(poses[0], poses[1]);
        assert_eq!(poses[1], [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn scan_with_no_transforms_should_be_drawn_in_its_own_frame() {
        let (_feed, three_d) = three_d();
        three_d.take(&[scan("/scan", "laser")]);

        let (head, poses) = drawing(&*three_d, asking(&["/scan"]));

        assert_eq!(head["noTransforms"], true);
        assert_eq!(head["fixedFrame"], "laser");
        assert_eq!(head["displayFrame"], "laser");
        assert_eq!(head["missing"], json!([]));
        assert_eq!(poses.len(), 1);
        assert_eq!(poses[0], [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn first_messages_frame_should_be_kept_when_another_topic_is_drawn() {
        let (_feed, three_d) = three_d();
        three_d.take(&[scan("/sonar", "sonar"), scan("/scan", "laser")]);
        let _ = drawing(&*three_d, asking(&["/sonar"]));

        let (head, poses) = drawing(&*three_d, asking(&["/scan", "/sonar"]));

        assert_eq!(head["fixedFrame"], "sonar");
        // `/scan` is in a frame nothing joins to `sonar`.
        assert!(poses[0][0].is_nan());
        assert_eq!(head["missing"][0]["topic"], "/scan");
        assert_eq!(head["missing"][0]["frame"], "laser");
    }

    #[test]
    fn transform_naming_a_frame_should_end_the_fallback() {
        let (_feed, three_d) = three_d();
        three_d.take(&[scan("/scan", "laser")]);
        let _ = drawing(&*three_d, asking(&["/scan"]));

        three_d.take(&[transform("map", "laser")]);
        let (head, poses) = drawing(&*three_d, asking(&["/scan"]));

        assert_eq!(head["noTransforms"], false);
        assert_eq!(head["fixedFrame"], "map");
        assert_eq!(poses[0][0], 2.0);
    }

    #[test]
    fn display_frame_chosen_that_no_transform_names_should_say_so_without_falling_back() {
        let (_feed, three_d) = three_d();
        three_d.take(&[scan("/scan", "laser")]);
        let mut asked = asking(&["/scan"]);
        asked["displayFrame"] = json!("base_link");

        let (head, _) = drawing(&*three_d, asked);

        assert_eq!(head["noTransforms"], false);
        assert_eq!(head["fixedFrame"], Json::Null);
        assert_eq!(head["displayFrame"], "base_link");
        assert_eq!(
            head["missing"][0],
            json!({"topic": null, "frame": "base_link", "why": "no transform has named a frame \"base_link\""})
        );
    }

    #[test]
    fn nothing_drawn_should_have_no_frame_and_no_fallback() {
        let (_feed, three_d) = three_d();

        let (head, _) = drawing(&*three_d, asking(&["/scan"]));

        assert_eq!(head["noTransforms"], false);
        assert_eq!(head["fixedFrame"], Json::Null);
    }

    #[test]
    fn another_source_should_forget_the_fallback_frame() {
        let (_feed, three_d) = three_d();
        three_d.take(&[scan("/scan", "laser")]);
        let _ = drawing(&*three_d, asking(&["/scan"]));

        three_d.restart(&Restart {
            why: Why::Opened,
            at_ns: None,
            epoch: 2,
        });
        three_d.take(&[scan("/sonar", "sonar")]);
        let (head, _) = drawing(&*three_d, asking(&["/sonar"]));

        assert_eq!(head["fixedFrame"], "sonar");
    }

    fn calibration_topic() -> Arc<Topic> {
        testing::json_topic("/cam/info", "foxglove.CameraCalibration")
    }

    fn picture_topic() -> Arc<Topic> {
        testing::json_topic("/cam/image", "foxglove.RawImage")
    }

    /// A 4 × 2 camera in `cam` whose focal length is 2 pixels, so its picture's corners
    /// on the plane a metre out are at x ±1, y ±0.5.
    fn calibration(fx: f64) -> Message {
        let data = json!({
            "timestamp": {"sec": 1, "nsec": 0},
            "frame_id": "cam",
            "width": 4,
            "height": 2,
            "distortion_model": "",
            "D": [],
            "K": [fx, 0, 2, 0, fx, 1, 0, 0, 1],
            "R": [1, 0, 0, 0, 1, 0, 0, 0, 1],
            "P": [fx, 0, 2, 0, 0, fx, 1, 0, 0, 0, 1, 0],
        });
        testing::message(
            &calibration_topic(),
            1_000_000_000,
            data.to_string().into_bytes(),
        )
    }

    /// A 4 × 2 picture in `cam`, every pixel the colour (10, 20, 30).
    fn picture() -> Message {
        let pixels: Vec<u8> = [10, 20, 30].repeat(8);
        let data = json!({
            "timestamp": {"sec": 1, "nsec": 0},
            "frame_id": "cam",
            "width": 4,
            "height": 2,
            "encoding": "rgb8",
            "step": 12,
            "data": pixels,
        });
        testing::message(
            &picture_topic(),
            1_000_000_000,
            data.to_string().into_bytes(),
        )
    }

    fn cameras() -> (crate::source::Feed, Arc<dyn Processor>) {
        let feed = testing::feed();
        feed.open(
            Some("ws://robot:8765".into()),
            None,
            vec![calibration_topic(), picture_topic(), tf_topic()],
        );
        let three_d = make(&testing::context(&feed));
        (feed, three_d)
    }

    fn asking_cameras(picture: Json, info: Json) -> Json {
        json!({
            "topics": {"/cam/image": picture, "/cam/info": info},
            "urdf": {"visible": false},
        })
    }

    #[test]
    fn calibration_should_be_drawn_as_its_frustum_in_its_frame() {
        let (_feed, three_d) = cameras();
        three_d.take(&[calibration(2.0)]);

        let (head, poses) = drawing(
            &*three_d,
            asking_cameras(
                json!({"visible": false}),
                json!({"visible": true, "distance": 1, "planarProjectionFactor": 1}),
            ),
        );

        let info = &head["topics"][1];
        assert_eq!(info["topic"], "/cam/info");
        assert_eq!(info["kind"], "camera_info");
        assert_eq!(info["messages"], 1);
        assert_eq!(info["problems"], json!([]));
        assert_eq!(head["sections"][1]["groups"], 1);
        assert_eq!(head["fixedFrame"], "cam");
        assert_eq!(poses.len(), 1);
    }

    #[test]
    fn same_calibration_again_should_leave_the_frustum_as_it_was() {
        let (_feed, three_d) = cameras();
        three_d.take(&[calibration(2.0)]);
        let asked = asking_cameras(json!({"visible": false}), json!({"visible": true}));
        let (first, _) = drawing(&*three_d, asked.clone());

        three_d.take(&[calibration(2.0)]);
        let (again, _) = drawing(&*three_d, asked.clone());
        three_d.take(&[calibration(3.0)]);
        let (other, _) = drawing(&*three_d, asked);

        assert_eq!(again["topics"][1]["messages"], 2);
        assert_eq!(
            again["sections"][1]["version"],
            first["sections"][1]["version"]
        );
        assert_ne!(
            other["sections"][1]["version"],
            first["sections"][1]["version"]
        );
    }

    #[test]
    fn picture_should_be_drawn_by_the_calibration_its_settings_name() {
        let (_feed, three_d) = cameras();
        three_d.take(&[calibration(2.0), picture()]);

        let bytes = testing::ask_binary(
            &*three_d,
            asking_cameras(
                json!({"visible": true, "cameraInfoTopic": "/cam/info", "color": "#ffffff"}),
                json!({"visible": false}),
            ),
        );
        let (head, _) = drawing(
            &*three_d,
            asking_cameras(
                json!({"visible": true, "cameraInfoTopic": "/cam/info"}),
                json!({"visible": false}),
            ),
        );

        let image = &head["topics"][0];
        assert_eq!(image["kind"], "image");
        assert_eq!(image["problems"], json!([]));
        assert_eq!(head["sections"][0]["groups"], 1);
        // The picture's pixels are in the drawing, as RGBA.
        let pixels = [10u8, 20, 30, 255].repeat(8);
        assert!(bytes.windows(pixels.len()).any(|w| w == pixels.as_slice()));
    }

    #[test]
    fn picture_should_say_when_its_calibration_has_not_come() {
        let (_feed, three_d) = cameras();
        three_d.take(&[picture()]);

        let (head, _) = drawing(
            &*three_d,
            asking_cameras(
                json!({"visible": true, "cameraInfoTopic": "/cam/info"}),
                json!({"visible": false}),
            ),
        );

        assert_eq!(
            head["topics"][0]["problems"],
            json!(["No CameraInfo received on `/cam/info`"])
        );
        assert_eq!(head["sections"][0]["groups"], 0);
    }

    #[test]
    fn picture_should_say_when_no_calibration_topic_is_named() {
        let (_feed, three_d) = cameras();
        three_d.take(&[picture()]);

        let (head, _) = drawing(
            &*three_d,
            asking_cameras(json!({"visible": true}), json!({"visible": false})),
        );

        assert_eq!(
            head["topics"][0]["problems"],
            json!(["No CameraInfo topic found"])
        );
    }

    #[test]
    fn calibration_foxglove_cannot_place_should_say_why() {
        let (_feed, three_d) = cameras();
        let mut fisheye = calibration(2.0);
        let mut value: Json = serde_json::from_slice(&fisheye.data).expect("JSON");
        value["distortion_model"] = json!("equidistant");
        fisheye.data = value.to_string().into_bytes().into();
        three_d.take(&[fisheye]);

        let (head, _) = drawing(
            &*three_d,
            asking_cameras(json!({"visible": false}), json!({"visible": true})),
        );

        let problems = head["topics"][1]["problems"].to_string();
        assert!(problems.contains("equidistant"), "{problems}");
    }

    #[test]
    fn parse_colour_should_read_foxglove_hex_and_rgba() {
        assert_eq!(parse_colour("#ffffff"), Some(Rgba([255, 255, 255, 255])));
        assert_eq!(parse_colour("#0a141e80"), Some(Rgba([10, 20, 30, 128])));
        assert_eq!(parse_colour("#f00"), Some(Rgba([255, 0, 0, 255])));
        assert_eq!(
            parse_colour("rgba(124, 107, 255, 1)"),
            Some(Rgba([124, 107, 255, 255]))
        );
        assert_eq!(
            parse_colour("rgba(0, 0, 0, 0.5)"),
            Some(Rgba([0, 0, 0, 128]))
        );
        assert_eq!(parse_colour("teal"), None);
    }

    /// A drawing answer with a frame tree, a topic placed through it, one that nothing
    /// places, and the robot hidden. The desktop app's reader is tested against the
    /// same bytes; after a deliberate change to the layout, write it again with
    /// `UPDATE_FIXTURES=1 cargo test -p disrupt-live fixture`.
    #[test]
    fn drawing_should_match_the_fixture_shared_with_the_reader() {
        let (_feed, three_d) = three_d();
        three_d.take(&[
            transform("map", "odom"),
            transform("odom", "laser"),
            scan("/scan", "laser"),
            scan("/sonar", "sonar"),
        ]);

        let bytes = testing::ask_binary(&*three_d, asking(&["/scan", "/sonar"]));

        testing::fixture("answers/three_d.bin", &bytes);
    }
}
