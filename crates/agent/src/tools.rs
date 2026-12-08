//! The tools an agent can call, served over MCP.
//!
//! Every call is recorded on the [`Desk`] before anything else happens, checked against
//! the operator's rules (asking them when the rule says so), and only then run. What an
//! agent may do is decided here, in code, not by anything it is told.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use disrupt_engine::{Engine, GAP, Query, SeriesData, SignalMeta, Window};
use disrupt_machine::{
    Asking, Connector, Goal, Image, Level, LogEntry, MachineError, Outcome, Plan, Pose, State,
    Stopped,
};
use rmcp::handler::server::common::schema_for_type;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use disrupt_dashboards::{Dashboard, Dashboards, Node, Panel};

use crate::desk::{Desk, Group, now_ns};
use crate::episodes::{BookedEpisode, EpisodeBook, EpisodeMark};
use crate::moves::{Move, millimetres, pose_words, words};
use crate::source::{MESSAGE_PATIENCE_S, MOST_MESSAGE_PATIENCE_S, SourceLook, described_words};

/// The most signals one `read` may ask for.
pub const MAX_SIGNALS_PER_READ: usize = 16;
/// The most points one signal may be reduced to in a `read`.
pub const MAX_POINTS: u32 = 200;
/// The longest stretch `read` and `log` look back over, in seconds.
pub const MAX_SECONDS: f64 = 3_600.0;
/// How far back `episodes` looks unless told, in seconds: a day.
const EPISODES_SECONDS: f64 = 86_400.0;
/// The furthest back `episodes` looks, and the longest episode `mark_episode` marks by
/// `seconds`: thirty days.
pub const MAX_EPISODE_SECONDS: f64 = 30.0 * 86_400.0;

/// What an agent is told about this server when it connects.
pub const INSTRUCTIONS: &str = "Disrupt is a workbench beside a real robot running viam-server. \
These tools look at the machine Disrupt is connected to and tell its components what to do. \
Call `machine` first to see what is on it and what is failing, and `signals` to see what Disrupt records from it. \
When the app has a ROS bridge, rosbridge or recordings open, `source` says how it stands, every topic with its \
schema and rate, and the problems the app knows of; `message` gives a topic's latest message, decoded. \
`read` gives the recent values of signals, already reduced; it never returns every sample. \
`image` shows you what a camera sees now, and with `vision`, what a vision service found in that very picture. \
`mark_episode` marks a stretch of time, such as one attempt at a task, with a name and a note, \
so the operator can find it again and play it back; `episodes` lists those marked, by the operator too. \
Every call you make is shown to the operator on a timeline beside the robot's data. \
The operator decides what you may do without asking: by default every move is put to them, \
and `control` waits until they allow or refuse it, for up to two minutes. \
When the operator presses Stop, every move is refused until they allow agents again; looking still works. \
`plan` asks the machine's motion service how it would move an arm's end to a pose, moving nothing; \
`run_plan` runs exactly such a plan, and `control` with `arm_pose` plans and runs one, \
so the operator sees the plan before allowing it. \
Every run goes no faster than the speed limit the operator set for the machine, and the first run \
of an agent's plan on a machine is always put to the operator. \
A command known to drop a robot, such as setting a humanoid to damp or zero torque, is always put \
to the operator, whatever the rule. \
`stop` is always allowed and never asked about. Use it whenever something is not going as intended.";

/// The tools, for one connected agent.
#[derive(Clone)]
pub struct Tools {
    engine: Arc<Engine>,
    connector: Arc<Connector>,
    desk: Arc<Desk>,
    /// Where episodes are kept, or none when nothing is recorded.
    episodes: Option<Arc<dyn EpisodeBook>>,
    /// Where each machine's dashboards are kept, or none.
    dashboards: Option<Arc<Dashboards>>,
    /// The source the app has open, or none when these tools cannot see it.
    source: Option<Arc<dyn SourceLook>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SignalsArguments {
    /// Only signals whose name contains this, ignoring case.
    matching: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadArguments {
    /// Signal names, as `signals` lists them, such as `motor1/position`. At most 16.
    signals: Vec<String>,
    /// How far back to look, in seconds, ending now (or at `end`). 10 if left out; at
    /// most 3600.
    seconds: Option<f64>,
    /// The start of an exact stretch to read instead, in Unix seconds as `read` gives
    /// times, such as a slice the person handed you. With `end`, or up to now.
    start: Option<f64>,
    /// The end of the stretch, in Unix seconds. Now if left out.
    end: Option<f64>,
    /// How many points to reduce each signal to over that stretch, each the lowest and
    /// highest value in its slice of time. 0 or left out gives only the summary and the
    /// latest value; at most 200.
    points: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LogArguments {
    /// How far back to look, in seconds, ending now. 60 if left out; at most 3600.
    seconds: Option<f64>,
    /// The least serious level to include. `info` if left out.
    level: Option<LogLevel>,
    /// The most entries to return, the newest. 100 if left out; at most 500.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ControlArguments {
    /// The component's name, as `machine` lists it, such as `motor1`.
    component: String,
    /// What to tell it to do.
    command: Move,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PlanArguments {
    /// The arm's name, as `machine` lists it, such as `arm1`. It needs a frame in the
    /// machine's configuration.
    component: String,
    /// Millimetres, in `frame`.
    x: f64,
    /// Millimetres, in `frame`.
    y: f64,
    /// Millimetres, in `frame`.
    z: f64,
    /// The direction the end is to point, which need not be of unit length but cannot be
    /// all zeros.
    o_x: f64,
    /// The direction the end is to point.
    o_y: f64,
    /// The direction the end is to point.
    o_z: f64,
    /// Degrees of turn about that direction.
    theta: f64,
    /// The frame the pose is in: `world`, or another part's name. The arm's own base if
    /// left out, the frame its `end/...` signals are read in.
    frame: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RunPlanArguments {
    /// The plan's number, as `plan` gave it.
    plan: u64,
    /// The fastest any joint may go, in degrees a second, to run slower than the
    /// operator's speed limit for the machine. A faster speed is ignored: the operator's
    /// limit is never exceeded.
    #[serde(default)]
    speed_deg_s: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DoCommandArguments {
    /// The component's name, as `machine` lists it.
    component: String,
    /// A JSON object for the component's `DoCommand`. What it means is up to the
    /// component's driver; its documentation says what it takes.
    command: serde_json::Map<String, Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MarkEpisodeArguments {
    /// What to call it, in a few words, such as `attempt 3: overshoot`. The operator sees
    /// it on the timeline. Empty names it by its number.
    name: String,
    /// What happened, in as many lines as it takes, for whoever looks at it later. At
    /// most 2000 characters.
    note: Option<String>,
    /// When it began, in Unix seconds on this computer's clock, as `read` gives times.
    start: Option<f64>,
    /// When it ended, in Unix seconds. Now if left out.
    end: Option<f64>,
    /// How long it ran, in seconds, ending at `end`: used when `start` is left out. At
    /// most thirty days.
    seconds: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EpisodesArguments {
    /// How far back to look, in seconds, ending now. A day if left out; at most thirty
    /// days.
    seconds: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadDashboardArguments {
    /// The dashboard's id, as `dashboards` lists it.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WriteDashboardArguments {
    /// The id of the dashboard to replace, as `dashboards` lists it. Left out, a new
    /// dashboard is made.
    id: Option<String>,
    /// What the operator sees it called, in a few words, such as `Arm tuning`.
    name: String,
    /// The panels, tiled for you in rows as near square as their count allows. Give
    /// this or `layout`, not both; neither makes an empty dashboard.
    panels: Option<Vec<Panel>>,
    /// The whole arrangement, for exact control: splits of the room in a row or a
    /// column, with each child's share, down to stacks of panels shown as tabs.
    layout: Option<Node>,
    /// Whether the operator's Dashboards page shows it at once. True if left out.
    show: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MessageArguments {
    /// The topic, as `source` lists it, such as `/scan`.
    topic: String,
    /// How long to wait for a message, in seconds, when none has come yet. 3 if left
    /// out; at most 10.
    seconds: Option<f64>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ImageArguments {
    /// The camera's name, as `machine` lists it, such as `cam1`.
    camera: String,
    /// One of the camera's sensors, such as `color` or `depth`. Its first if left out.
    source: Option<String>,
    /// A vision service, as `machine` lists it (`rdk:service:vision`), to take the
    /// picture through. The picture then comes with what the service found in it. The
    /// service sees the camera's first sensor, so `source` is not used with it.
    vision: Option<String>,
}

/// A failed call: what to tell the agent and record for the operator.
type Failure = String;

/// A tool's result for the agent, and a few words of it for the operator.
type Done = (Value, String);

/// What a tool gives back to the agent when it works.
trait Answer {
    fn result(self) -> CallToolResult;
}

impl Answer for Value {
    fn result(self) -> CallToolResult {
        CallToolResult::structured(self)
    }
}

/// A camera's picture, with a few facts about it the agent reads as text.
struct Picture {
    about: Value,
    image: Image,
}

impl Answer for Picture {
    fn result(self) -> CallToolResult {
        let data = base64::engine::general_purpose::STANDARD.encode(&self.image.bytes);
        CallToolResult::success(vec![
            ContentBlock::text(self.about.to_string()),
            ContentBlock::image(data, self.image.mime),
        ])
    }
}

/// Picture formats MCP clients show to a model.
const SHOWN: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

/// The most characters of a DoCommand shown to the operator when they are asked.
const SHOWN_COMMAND: usize = 120;

fn tool<T: JsonSchema + 'static>(
    name: &'static str,
    title: &str,
    description: &'static str,
) -> Tool {
    Tool::new(name, description, schema_for_type::<T>()).with_title(title)
}

/// Every tool, in the order an agent would want them.
pub fn list() -> Vec<Tool> {
    let reading = ToolAnnotations::new()
        .read_only(true)
        .destructive(false)
        .open_world(false);
    vec![
        tool::<NoArguments>(
            "machine",
            "Machine",
            "What Disrupt is connected to: the machine's address, whether it is connected, \
             whether viam-server will stop what was moved if Disrupt goes quiet, its \
             components and services by name and kind, with the model that drives each \
             when the configuration can be read (an arm marked `read_only`, such as a \
             humanoid's body, only says where its joints are and refuses every move), and \
             every part or module that is \
             failing, with viam-server's reason. A failing part is not among the \
             components, so a component you expected and cannot find is likely there. \
             `restarted` lists modules viam-server has started again since Disrupt \
             connected, which is how a module that keeps crashing shows. Call this first.",
        )
        .annotate(reading.clone()),
        tool::<SignalsArguments>(
            "signals",
            "Signals",
            "The numbers Disrupt records, by name and unit. A component's readings are named \
             `<component>/<reading>`, such as `motor1/position`. Signals whose source is \
             `demo` are made up by Disrupt and are not the robot's. Use the names with `read`.",
        )
        .annotate(reading.clone()),
        tool::<NoArguments>(
            "source",
            "Source",
            "The source the app has open besides the machine: a ROS bridge (foxglove_bridge or \
             any Foxglove WebSocket server), rosbridge, or recordings played back. Its kind, \
             address or files, whether it is connected, where playback is for recordings, \
             every topic it offers with its schema, messages a second and messages seen, and \
             the problems the app knows of (topics it cannot read, messages that would not \
             decode, stretches without a connection). `state` is `idle` when none is open.",
        )
        .annotate(reading.clone()),
        tool::<MessageArguments>(
            "message",
            "Latest message",
            "The latest message on a topic of the source, decoded into JSON as Foxglove's \
             Raw Messages shows it, with when it was logged and its size in bytes. Long \
             arrays, such as a picture's bytes or a cloud's points, are cut down and say how \
             long they were. A live topic is listened to only for as long as this takes; for \
             recordings it is the latest message before where playback is.",
        )
        .annotate(reading.clone()),
        tool::<ReadArguments>(
            "read",
            "Read signals",
            "Recent values of signals: each one's latest value and how old it is, and the \
             count, lowest, highest and mean of its samples over the last few seconds, at \
             full precision, or over an exact stretch from `start` to `end`. Ask for points \
             to see its shape over time, reduced to that many slices. Times are Unix seconds \
             on this computer's clock, the clock the log uses.",
        )
        .annotate(reading.clone()),
        tool::<LogArguments>(
            "log",
            "Machine log",
            "Recent entries of viam-server's log, newest last. Only for a machine Disrupt \
             started itself from a configuration file.",
        )
        .annotate(reading.clone()),
        tool::<ImageArguments>(
            "image",
            "Look through a camera",
            "The newest picture from a camera, as an image you can see, with its size, the \
             sensor it came from, the camera's other sensors and when it was taken (Unix \
             seconds on this computer's clock). Name a vision service as `vision` to have it \
             take the picture and say what it found in it, computed from that very picture: \
             each thing found with its label, how sure the service is from 0 to 1, and its \
             box as left, top, right and bottom in the picture's pixels; and labels for the \
             whole picture, with the same.",
        )
        .annotate(reading.clone()),
        tool::<MarkEpisodeArguments>(
            "mark_episode",
            "Mark an episode",
            "Mark a stretch of the machine's time as an episode, with a name and a note, \
             such as one attempt at a task and what came of it. It shows on the operator's \
             timeline, Disrupt keeps the recording that holds it, and the operator can play \
             it back from their list of recordings. Give `start`, or `seconds` to mark that \
             long, ending at `end` or now. Moves nothing.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(false)
                .open_world(false),
        ),
        tool::<EpisodesArguments>(
            "episodes",
            "Episodes",
            "The episodes marked on the machine connected, by the operator or an agent, \
             oldest first: each one's number, name, note, who marked it, and when it began \
             and ended (Unix seconds on this computer's clock).",
        )
        .annotate(reading.clone()),
        tool::<NoArguments>(
            "dashboards",
            "Dashboards",
            "The dashboards the operator has for the machine connected: pages of panels \
             tiled side by side (3D scenes, plots, cameras, a component's controls, the log, \
             readings), each with its id, name and panels, and which one their Dashboards \
             page shows. Read one whole with `read_dashboard`.",
        )
        .annotate(reading.clone()),
        tool::<ReadDashboardArguments>(
            "read_dashboard",
            "Read a dashboard",
            "One of the machine's dashboards, whole: how its panels are arranged, in the \
             shape `write_dashboard` takes.",
        )
        .annotate(reading.clone()),
        tool::<WriteDashboardArguments>(
            "write_dashboard",
            "Arrange a dashboard",
            "Make or replace one of the dashboards of the machine connected, for the \
             operator: name its panels and they are tiled for you, or give the whole \
             layout. A plot shows signals over the operator's stretch of time (names as \
             `signals` lists them, at most 8); readings show signals as exact numbers; a \
             camera, a scene and the log follow the same moment; a control panel drives one \
             component, but only when the operator uses it. Changes nothing on the machine. \
             The operator sees it on their Dashboards page at once, unless `show` is false.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
        ),
        tool::<PlanArguments>(
            "plan",
            "Plan an arm's move",
            "Ask the machine's motion service how it would move an arm's end to a pose, \
             moving nothing. It plans around every part of the machine that has a shape. You \
             get the plan's number, the arm's joints at each step in its own units (the first \
             is where it stands), how far each joint and the end go, and anything the arm \
             already touches where it starts, which the planner does not keep it away from. \
             The operator sees the plan in their 3D scene. Run it with `run_plan`.",
        )
        .annotate(reading),
        tool::<ControlArguments>(
            "control",
            "Control a component",
            "Tell one component to move, and wait until it has. A move over a distance, such \
             as turning a motor a number of revolutions, finishes when the move does. Unless \
             the operator allows moves outright, they are asked first and may refuse; the \
             call waits for their answer for up to two minutes. `arm_pose` is planned first \
             by the machine's motion service, as `plan` does, which needs the arm to have a \
             frame; the operator is shown the plan, and exactly that plan runs. A stop sent \
             while a move runs ends it, and the move then says it was stopped.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .open_world(false),
        ),
        tool::<RunPlanArguments>(
            "run_plan",
            "Run a plan",
            "Move an arm along a plan `plan` made, exactly as planned, and wait until it has. \
             It is a move: unless the operator allows moves outright, they are asked first, \
             with the plan in front of them; the first run of an agent's plan on a machine \
             is always put to them. No joint goes faster than the operator's speed limit for \
             the machine, which the arm's driver is sent with the run; `speed_deg_s` runs \
             it slower, never faster. Refused, moving nothing, if the arm has moved since \
             the plan was made; plan again then. A stop ends it.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .open_world(false),
        ),
        tool::<DoCommandArguments>(
            "do_command",
            "Send a DoCommand",
            "Send a component's `DoCommand` a JSON object and return its JSON answer. Every \
             component has one; what it does is up to the component's driver, and it may \
             move something, so it is treated as a move: unless the operator allows moves \
             outright, they are asked first.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(true)
                .open_world(false),
        ),
        tool::<NoArguments>(
            "stop",
            "Stop everything",
            "Stop every component on the machine that can move, at once, including moves on \
             their way, end the motion service's teleop, and refuse every move still waiting \
             for the operator. Always allowed, never asked about. Unlike the operator's Stop, \
             it does not hold your later moves.",
        )
        .annotate(
            ToolAnnotations::new()
                .read_only(false)
                .destructive(false)
                .idempotent(true)
                .open_world(false),
        ),
    ]
}

fn parse<T: for<'de> Deserialize<'de>>(arguments: &JsonObject) -> Result<T, Failure> {
    serde_json::from_value(Value::Object(arguments.clone()))
        .map_err(|e| format!("the arguments were not understood: {e}"))
}

/// Nanoseconds since 1970 as Unix seconds, to the microsecond.
fn seconds(t_ns: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "microseconds survive in an f64 for millennia"
    )]
    let micros = (t_ns / 1_000) as f64;
    micros / 1e6
}

/// `seconds` from an agent, kept to what makes sense, as nanoseconds.
/// The stretch `read` reads, in nanoseconds since 1970: from `start` to `end` when
/// given, else the last `seconds` up to `end` or now. At most [`MAX_SECONDS`] long.
fn read_window(
    seconds: Option<f64>,
    start: Option<f64>,
    end: Option<f64>,
    now: i64,
) -> Result<(i64, i64), Failure> {
    let t1 = match end {
        Some(end) => unix_ns("end", end)?,
        None => now,
    };
    let t0 = match (start, seconds) {
        (Some(_), Some(_)) => return Err("give `start` or `seconds`, not both".to_owned()),
        (Some(start), None) => unix_ns("start", start)?,
        (None, seconds) => t1 - span_ns(seconds, 10.0)?,
    };
    if t0 >= t1 {
        return Err("`start` must be before `end`".to_owned());
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an hour of nanoseconds fits easily"
    )]
    let longest = (MAX_SECONDS * 1e9) as i64;
    if t1 - t0 > longest {
        return Err(format!(
            "a stretch of at most {MAX_SECONDS} s can be read at a time"
        ));
    }
    Ok((t0, t1))
}

fn span_ns(seconds: Option<f64>, default: f64) -> Result<i64, Failure> {
    let seconds = seconds.unwrap_or(default);
    if !(seconds > 0.0 && seconds.is_finite()) {
        return Err("seconds must be more than 0".to_owned());
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "at most an hour of nanoseconds"
    )]
    Ok((seconds.min(MAX_SECONDS) * 1e9) as i64)
}

/// A time an agent gave in Unix seconds, as nanoseconds since 1970.
fn unix_ns(name: &str, seconds: f64) -> Result<i64, Failure> {
    // Up to the year 2286, which covers every clock this runs beside.
    if !(seconds.is_finite() && seconds > 0.0 && seconds < 1e10) {
        return Err(format!(
            "{name} must be a time in Unix seconds, as `read` gives them"
        ));
    }
    // To the microsecond, as the tools give times. Whole seconds and the fraction are
    // taken apart first: as one count of nanoseconds, an f64 is off by hundreds.
    let whole = seconds.trunc();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "checked above to be well inside i64 nanoseconds"
    )]
    let (whole, micros) = (whole as i64, ((seconds - whole) * 1e6).round() as i64);
    Ok(whole * 1_000_000_000 + micros * 1_000)
}

/// An episode as an agent is told of it, with times in Unix seconds.
fn episode_value(episode: &BookedEpisode) -> Value {
    json!({
        "episode": episode.id,
        "name": episode.name,
        "note": episode.note,
        "by": episode.by,
        "start": seconds(episode.t0_ns),
        "end": seconds(episode.t1_ns),
    })
}

/// Every part and module that viam-server says has failed, with why.
fn failing(health: &disrupt_machine::Health) -> Vec<Value> {
    let parts = health
        .parts
        .iter()
        .filter(|p| p.state == disrupt_machine::PartState::Unhealthy)
        .map(|p| {
            json!({
                "name": p.name.name,
                "kind": kind_of(&p.name.api),
                "api": p.name.api,
                "error": p.error,
            })
        });
    let modules = health
        .modules
        .iter()
        .filter(|m| m.state == disrupt_machine::ModuleState::Unhealthy)
        .map(|m| json!({ "module": m.name, "error": m.error, "failures": m.failures }));
    parts.chain(modules).collect()
}

/// What a vision service found, as an agent reads it.
fn seen_value(seen: &disrupt_machine::Seen) -> Value {
    json!({
        "service": seen.service,
        "detections": seen.detections.iter().map(|d| json!({
            "label": d.label,
            "confidence": d.confidence,
            "box": d.pixels,
        })).collect::<Vec<_>>(),
        "classifications": seen.classifications.iter().map(|c| json!({
            "label": c.label,
            "confidence": c.confidence,
        })).collect::<Vec<_>>(),
        "problem": seen.problem,
    })
}

/// A few words of what a vision service found, for the operator.
fn seen_words(seen: &disrupt_machine::Seen) -> String {
    if let Some(problem) = &seen.problem {
        return format!("{} failed: {problem}", seen.service);
    }
    let count = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    format!(
        "{} found {} and {}",
        seen.service,
        count(seen.detections.len(), "thing", "things"),
        count(seen.classifications.len(), "label", "labels")
    )
}

/// Runs `work`, which reads or writes files, off the async threads.
async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "the dashboard files task failed".to_owned())?
}

/// A panel as an agent is told of it in a list: its kind and what it shows.
fn panel_value(panel: &Panel) -> Value {
    serde_json::to_value(panel).unwrap_or(Value::Null)
}

/// Every panel of `node`, left to right and top to bottom.
fn panels_of(node: &Node) -> Vec<&Panel> {
    match node {
        Node::Split { children, .. } => children.iter().flat_map(panels_of).collect(),
        Node::Tabs { panels, .. } => panels.iter().collect(),
    }
}

/// The dashboards of `machine`, each with its panels, and which is shown.
fn list_dashboards(kept: &Dashboards, machine: &str) -> Result<Done, Failure> {
    let now = kept.of(machine).map_err(|e| e.to_string())?;
    let summary = match now.dashboards.len() {
        1 => "1 dashboard".to_owned(),
        n => format!("{n} dashboards"),
    };
    let listed: Vec<Value> = now
        .dashboards
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "panels": d.layout.as_ref().map(panels_of).unwrap_or_default()
                    .into_iter().map(panel_value).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok((
        json!({ "machine": machine, "shown": now.shown, "dashboards": listed }),
        summary,
    ))
}

/// The dashboard `id` of `machine`, whole.
fn read_dashboard(kept: &Dashboards, machine: &str, id: &str) -> Result<Done, Failure> {
    let now = kept.of(machine).map_err(|e| e.to_string())?;
    let found = now
        .dashboards
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| format!("the machine has no dashboard {id}; `dashboards` lists them"))?;
    let summary = format!("Read {}", found.name);
    let value = serde_json::to_value(&found).map_err(|e| e.to_string())?;
    Ok((value, summary))
}

/// Makes or replaces a dashboard of `machine` as an agent asked, one made now taking
/// its id from `now_ns`.
fn write_dashboard(
    kept: &Dashboards,
    machine: &str,
    asked: WriteDashboardArguments,
    now_ns: i64,
) -> Result<Done, Failure> {
    let layout = match (asked.layout, asked.panels) {
        (Some(_), Some(_)) => return Err("give `panels` or `layout`, not both".to_owned()),
        (Some(layout), None) => Some(layout),
        (None, Some(panels)) => disrupt_dashboards::arranged(panels),
        (None, None) => None,
    };
    let made = asked.id.is_none();
    let id = asked.id.unwrap_or_else(|| format!("agent-{now_ns}"));
    // A dashboard rewritten keeps its variables and user scripts, which an agent does
    // not write.
    let (global_variables, user_nodes) = kept
        .of(machine)
        .ok()
        .and_then(|now| now.dashboards.into_iter().find(|d| d.id == id))
        .map(|d| (d.global_variables, d.user_nodes))
        .unwrap_or_default();
    let dashboard = Dashboard {
        id,
        name: asked.name,
        layout,
        global_variables,
        user_nodes,
    };
    let id = dashboard.id.clone();
    let show = asked.show.unwrap_or(true);
    let now = kept
        .save(machine, dashboard, show)
        .map_err(|e| e.to_string())?;
    let saved = now
        .dashboards
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| "the dashboard was not kept".to_owned())?;
    let summary = format!(
        "{} {}{}",
        if made { "Made" } else { "Changed" },
        saved.name,
        if now.shown.as_deref() == Some(id.as_str()) {
            ", shown"
        } else {
            ""
        }
    );
    let value = json!({
        "dashboard": saved,
        "shown": now.shown.as_deref() == Some(id.as_str()),
    });
    Ok((value, summary))
}

fn kind_of(api: &str) -> &str {
    api.rsplit(':').next().unwrap_or(api)
}

impl Tools {
    /// Tools that look at `engine` and drive the machine through `connector`, within the
    /// rules on `desk`.
    pub fn new(engine: Arc<Engine>, connector: Arc<Connector>, desk: Arc<Desk>) -> Self {
        Self {
            engine,
            connector,
            desk,
            episodes: None,
            dashboards: None,
            source: None,
        }
    }

    /// The same tools, looking at the source the app has open through `source`. Without
    /// it, `source` and `message` say that these tools cannot see it.
    #[must_use]
    pub fn with_source(mut self, source: Arc<dyn SourceLook>) -> Self {
        self.source = Some(source);
        self
    }

    /// The same tools, reading and writing each machine's dashboards in `dashboards`.
    /// Without it, the dashboard tools say that dashboards are not kept.
    #[must_use]
    pub fn with_dashboards(mut self, dashboards: Arc<Dashboards>) -> Self {
        self.dashboards = Some(dashboards);
        self
    }

    /// The same tools, marking and looking up episodes in `episodes`. Without it,
    /// `mark_episode` and `episodes` say that episodes are not kept.
    #[must_use]
    pub fn with_episodes(mut self, episodes: Arc<dyn EpisodeBook>) -> Self {
        self.episodes = Some(episodes);
        self
    }

    /// Runs the tool `name` for `agent`, recording it on the desk. Never fails as a
    /// call: problems come back as an error result the agent can read.
    pub async fn call(&self, agent: &str, name: &str, arguments: JsonObject) -> CallToolResult {
        let shown = Value::Object(arguments.clone());
        match name {
            "machine" => {
                let work = async { parse::<NoArguments>(&arguments).map(|_| self.machine()) };
                self.record(
                    agent,
                    name,
                    "Look at the machine".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "signals" => {
                let work = async { parse::<SignalsArguments>(&arguments).map(|a| self.signals(a)) };
                self.record(
                    agent,
                    name,
                    "List the signals".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "source" => {
                let work = async {
                    parse::<NoArguments>(&arguments)?;
                    self.source_described()
                };
                self.record(
                    agent,
                    name,
                    "Look at the source".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "message" => {
                let words = match parse::<MessageArguments>(&arguments) {
                    Ok(a) => format!("Read the latest message on {}", a.topic),
                    Err(_) => "Read a message".to_owned(),
                };
                let work = async { self.message(parse(&arguments)?).await };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "read" => {
                let words = match parse::<ReadArguments>(&arguments) {
                    Ok(a) => format!("Read {}", a.signals.join(", ")),
                    Err(_) => "Read signals".to_owned(),
                };
                let work = async { self.read(parse(&arguments)?).await };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "log" => {
                let work = async { self.log(parse(&arguments)?) };
                self.record(
                    agent,
                    name,
                    "Read the log".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "mark_episode" => {
                let words = match parse::<MarkEpisodeArguments>(&arguments) {
                    Ok(a) if !a.name.trim().is_empty() => format!("Mark episode {}", a.name.trim()),
                    _ => "Mark an episode".to_owned(),
                };
                let work = async { self.mark_episode(agent, parse(&arguments)?).await };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "episodes" => {
                let work = async { self.episodes(parse(&arguments)?).await };
                self.record(
                    agent,
                    name,
                    "List episodes".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "dashboards" => {
                let work = async {
                    parse::<NoArguments>(&arguments)?;
                    let (kept, machine) = self.kept_dashboards()?;
                    off_thread(move || list_dashboards(&kept, &machine)).await
                };
                self.record(
                    agent,
                    name,
                    "List the dashboards".into(),
                    shown,
                    Some(Group::Read),
                    work,
                )
                .await
            }
            "read_dashboard" => {
                let words = match parse::<ReadDashboardArguments>(&arguments) {
                    Ok(a) => format!("Read dashboard {}", a.id),
                    Err(_) => "Read a dashboard".to_owned(),
                };
                let work = async {
                    let asked: ReadDashboardArguments = parse(&arguments)?;
                    let (kept, machine) = self.kept_dashboards()?;
                    off_thread(move || read_dashboard(&kept, &machine, &asked.id)).await
                };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "write_dashboard" => {
                let words = match parse::<WriteDashboardArguments>(&arguments) {
                    Ok(a) => format!("Arrange dashboard {}", a.name.trim()),
                    Err(_) => "Arrange a dashboard".to_owned(),
                };
                let work = async {
                    let asked: WriteDashboardArguments = parse(&arguments)?;
                    let (kept, machine) = self.kept_dashboards()?;
                    off_thread(move || write_dashboard(&kept, &machine, asked, now_ns())).await
                };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "plan" => match parse::<PlanArguments>(&arguments) {
                Ok(a) => {
                    let goal = Goal {
                        frame: a.frame.clone(),
                        part: None,
                        pose: Pose {
                            x: a.x,
                            y: a.y,
                            z: a.z,
                            o_x: a.o_x,
                            o_y: a.o_y,
                            o_z: a.o_z,
                            theta: a.theta,
                        },
                    };
                    let words = format!(
                        "Plan a move of {}'s end to {}{}",
                        a.component,
                        pose_words(&goal.pose),
                        a.frame
                            .as_deref()
                            .map(|f| format!(" in {f}"))
                            .unwrap_or_default()
                    );
                    self.planned(
                        agent,
                        name,
                        words,
                        shown,
                        Planning::Make {
                            component: a.component,
                            goal,
                            run: false,
                        },
                    )
                    .await
                }
                Err(failure) => {
                    let work = async { Err::<Done, _>(failure) };
                    self.record(agent, name, "Plan an arm's move".into(), shown, None, work)
                        .await
                }
            },
            "run_plan" => match parse::<RunPlanArguments>(&arguments) {
                Ok(RunPlanArguments { plan, speed_deg_s }) => {
                    let words = match self.connector.planned(plan) {
                        Some(kept) => format!(
                            "Move {} along plan {plan}: its end to {}",
                            kept.component,
                            pose_words(&kept.goal.pose)
                        ),
                        None => format!("Run plan {plan}"),
                    };
                    self.planned(
                        agent,
                        name,
                        words,
                        shown,
                        Planning::Kept {
                            plan,
                            slower: speed_deg_s,
                        },
                    )
                    .await
                }
                Err(failure) => {
                    let work = async { Err::<Done, _>(failure) };
                    self.record(agent, name, "Run a plan".into(), shown, None, work)
                        .await
                }
            },
            "control" => match parse::<ControlArguments>(&arguments) {
                Ok(ControlArguments {
                    component,
                    command:
                        order @ Move::ArmPose {
                            x,
                            y,
                            z,
                            o_x,
                            o_y,
                            o_z,
                            theta,
                        },
                }) => {
                    let words = words(&component, &order);
                    let goal = Goal {
                        frame: None,
                        part: None,
                        pose: Pose {
                            x,
                            y,
                            z,
                            o_x,
                            o_y,
                            o_z,
                            theta,
                        },
                    };
                    self.planned(
                        agent,
                        name,
                        words,
                        shown,
                        Planning::Make {
                            component,
                            goal,
                            run: true,
                        },
                    )
                    .await
                }
                Ok(ControlArguments { component, command }) => {
                    let words = words(&component, &command);
                    // Stopping one component is never asked about, like stopping them all.
                    let group = (command != Move::Stop).then_some(Group::Move);
                    // A command known to drop the robot is put to the operator whatever
                    // the rule, and only then sent, as confirmed.
                    let drops = self
                        .connector
                        .drops_if(&component, Asking::Command(command.clone().into()))
                        .await;
                    let work = |id| self.control(id, group, &component, command, drops.is_some());
                    self.record_dropping(agent, name, words, shown, group, drops, work)
                        .await
                }
                Err(failure) => {
                    let work = async { Err::<Done, _>(failure) };
                    self.record(agent, name, "Control a component".into(), shown, None, work)
                        .await
                }
            },
            "image" => {
                let words = match parse::<ImageArguments>(&arguments) {
                    Ok(ImageArguments {
                        camera,
                        vision: Some(service),
                        ..
                    }) => format!("Look through {camera} with {service}"),
                    Ok(a) => format!("Look through {}", a.camera),
                    Err(_) => "Look through a camera".to_owned(),
                };
                let work = async { self.image(parse(&arguments)?).await };
                self.record(agent, name, words, shown, Some(Group::Read), work)
                    .await
            }
            "do_command" => match parse::<DoCommandArguments>(&arguments) {
                Ok(DoCommandArguments { component, command }) => {
                    let command = Value::Object(command);
                    let words = format!(
                        "Send {component} DoCommand {}",
                        shorten(&command.to_string(), SHOWN_COMMAND)
                    );
                    let drops = self
                        .connector
                        .drops_if(&component, Asking::DoCommand(command.clone()))
                        .await;
                    let work = |id| async move {
                        let sent = self.connector.do_command_confirmed(
                            &component,
                            &command,
                            drops.is_some(),
                        );
                        self.unheld(id, Some(Group::Move))?;
                        sent.await
                            .map(|answer| (answer, "Answered".to_owned()))
                            .map_err(|e| e.to_string())
                    };
                    self.record_dropping(agent, name, words, shown, Some(Group::Move), drops, work)
                        .await
                }
                Err(failure) => {
                    let work = async { Err::<Done, _>(failure) };
                    self.record(agent, name, "Send a DoCommand".into(), shown, None, work)
                        .await
                }
            },
            "stop" => {
                // An agent's own stop holds no agent's later moves; only the operator's
                // does. See `docs/plan.md`.
                let work = async {
                    parse::<NoArguments>(&arguments)?;
                    self.desk.refuse_all();
                    self.connector
                        .stop_all()
                        .await
                        .map(|stopped| stopped_answer(&stopped))
                        .map_err(|e| e.to_string())
                };
                self.record(agent, name, "Stop everything".into(), shown, None, work)
                    .await
            }
            other => {
                let failure = format!("there is no tool called {other}");
                let work = async { Err::<Done, _>(failure) };
                self.record(agent, name, format!("Call {other}"), shown, None, work)
                    .await
            }
        }
    }

    /// Records a call, asks whether it may go ahead, runs `work` if so, and records how
    /// it ended.
    async fn record<A: Answer>(
        &self,
        agent: &str,
        tool: &str,
        words: String,
        arguments: Value,
        group: Option<Group>,
        work: impl Future<Output = Result<(A, String), Failure>>,
    ) -> CallToolResult {
        self.record_as(agent, tool, words, arguments, group, |_| work)
            .await
    }

    /// [`Tools::record`], for `work` that needs the call's id.
    async fn record_as<A: Answer, Work: Future<Output = Result<(A, String), Failure>>>(
        &self,
        agent: &str,
        tool: &str,
        words: String,
        arguments: Value,
        group: Option<Group>,
        work: impl FnOnce(u64) -> Work,
    ) -> CallToolResult {
        self.record_dropping(agent, tool, words, arguments, group, None, work)
            .await
    }

    /// [`Tools::record_as`], for a call that may be known to drop a robot: one that is,
    /// saying so in `drops`, is put to the operator whatever the rule
    /// ([`Desk::permit_dropping`]).
    #[expect(
        clippy::too_many_arguments,
        reason = "record_as, and what the call does"
    )]
    async fn record_dropping<A: Answer, Work: Future<Output = Result<(A, String), Failure>>>(
        &self,
        agent: &str,
        tool: &str,
        words: String,
        arguments: Value,
        group: Option<Group>,
        drops: Option<&str>,
        work: impl FnOnce(u64) -> Work,
    ) -> CallToolResult {
        let id = self.desk.begin(agent, tool, words, arguments, group);
        let permitted = match (group, drops) {
            (Some(_), Some(says)) => self.desk.permit_dropping(id, says).await,
            (Some(group), None) => self.desk.permit(id, group).await,
            (None, _) => Ok(()),
        };
        if let Err(refusal) = permitted {
            return CallToolResult::error(vec![ContentBlock::text(refused(&refusal))]);
        }
        match work(id).await {
            Ok((answer, summary)) => {
                self.desk.finish(id, Ok(summary));
                answer.result()
            }
            Err(failure) => {
                self.desk.finish(id, Err(failure.clone()));
                CallToolResult::error(vec![ContentBlock::text(failure)])
            }
        }
    }

    /// Records a call that makes, shows or runs a plan, and does it. Looking at a plan
    /// is asked about first, as any look is. A move is planned first and then put to the
    /// operator with its plan, so they see exactly what will run; only that plan runs.
    async fn planned(
        &self,
        agent: &str,
        tool: &str,
        words: String,
        arguments: Value,
        how: Planning,
    ) -> CallToolResult {
        let runs = !matches!(how, Planning::Make { run: false, .. });
        let group = if runs { Group::Move } else { Group::Read };
        let slower = match how {
            Planning::Kept { slower, .. } => slower,
            Planning::Make { .. } => None,
        };
        // The limit is taken before the operator is asked, so they are asked about the
        // speed that will be sent.
        let limit = runs.then(|| self.connector.run_limit(slower));
        let words = match &limit {
            Some(Ok(limit)) => format!("{words}, at up to {} °/s", limit.speed_deg_s),
            _ => words,
        };
        let id = self.desk.begin(agent, tool, words, arguments, Some(group));
        let failed = |failure: String| CallToolResult::error(vec![ContentBlock::text(failure)]);
        let limit = match limit {
            Some(Err(error)) => {
                let failure = error.to_string();
                self.desk.finish(id, Err(failure.clone()));
                return failed(failure);
            }
            Some(Ok(limit)) => Some(limit),
            None => None,
        };
        if !runs && let Err(refusal) = self.desk.permit(id, group).await {
            return failed(refused(&refusal));
        }
        // A move held since the operator's Stop is not even planned.
        if runs && let Err(failure) = self.unheld(id, Some(group)) {
            return failed(failure);
        }
        let plan = match how {
            Planning::Make {
                component, goal, ..
            } => self.connector.plan_by(agent, &component, &goal).await,
            Planning::Kept { plan, .. } => self
                .connector
                .planned(plan)
                .ok_or(MachineError::NoSuchPlan { plan }),
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                let failure = error.to_string();
                self.desk.finish(id, Err(failure.clone()));
                return failed(failure);
            }
        };
        self.desk.attach_plan(id, plan.plan);
        if !runs {
            self.desk.finish(id, Ok(plan_summary(&plan)));
            return CallToolResult::structured(plan_value(&plan));
        }
        // The first run of an agent's plan on a machine is put to the operator whatever
        // the rule; see `Desk::permit_run`.
        let machine = self.connector.status().address.unwrap_or_default();
        if let Err(refusal) = self.desk.permit_run(id, &machine).await {
            return failed(refused(&refusal));
        }
        let speed = limit.map(|limit| limit.speed_deg_s);
        // Placed among the machine's stops first, then checked against a hold once more,
        // so a Stop pressed while the operator decided is never overtaken. Run at the
        // speed the operator was asked about, or the limit now if they lowered it since.
        let running = self.connector.run_plan_by(agent, plan.plan, speed);
        if let Err(failure) = self.unheld(id, Some(group)) {
            return failed(failure);
        }
        match running.await {
            Ok(()) => {
                self.desk
                    .finish(id, Ok(format!("Done along plan {}", plan.plan)));
                CallToolResult::structured(
                    json!({ "done": true, "plan": plan.plan, "speed_deg_s": speed }),
                )
            }
            Err(error) => {
                let failure = error.to_string();
                self.desk.finish(id, Err(failure.clone()));
                failed(failure)
            }
        }
    }

    fn machine(&self) -> Done {
        let status = self.connector.status();
        let entry = |r: &disrupt_machine::Resource| {
            let mut entry = json!({ "name": r.name, "kind": kind_of(&r.api), "api": r.api });
            if let Some(model) = &r.model {
                entry["model"] = json!(model);
            }
            // An arm that only says where its joints are: moving it is refused.
            if r.api == "rdk:component:arm" && disrupt_machine::read_only(r.model.as_deref()) {
                entry["read_only"] = json!(true);
            }
            entry
        };
        let state = match status.state {
            State::Idle => "not connected",
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Reconnecting => "reconnecting",
        };
        let value = json!({
            "state": state,
            "address": status.address,
            "problem": status.problem,
            "session": status.session,
            "run_by_disrupt": status.run.as_ref().map(|run| json!({
                "config": run.config,
                "running": run.running,
            })),
            "components": status.resources.iter()
                .filter(|r| r.api.contains(":component:")).map(entry).collect::<Vec<_>>(),
            "services": status.resources.iter()
                .filter(|r| r.api.contains(":service:")).map(entry).collect::<Vec<_>>(),
            "failing": status.health.as_ref().map(failing),
            "restarted": status.health.as_ref().map(|health| health.modules.iter()
                .filter(|m| m.restarts > 0)
                .map(|m| json!({ "module": m.name, "times": m.restarts }))
                .collect::<Vec<_>>()),
        });
        let failures = value["failing"].as_array().map_or(0, Vec::len);
        let mut summary = match &status.address {
            Some(address) => format!("{address}, {state}"),
            None => state.to_owned(),
        };
        if failures > 0 {
            summary.push_str(&format!(", {failures} failing"));
        }
        (value, summary)
    }

    fn source(meta: &SignalMeta) -> &str {
        if meta.source.is_empty() {
            "demo"
        } else {
            &meta.source
        }
    }

    fn signals(&self, arguments: SignalsArguments) -> Done {
        let wanted = arguments.matching.map(|m| m.to_lowercase());
        let signals: Vec<Value> = self
            .engine
            .catalog()
            .iter()
            .filter(|s| {
                wanted
                    .as_ref()
                    .is_none_or(|w| s.name.to_lowercase().contains(w))
            })
            .map(|s| json!({ "name": s.name, "unit": s.unit, "source": Self::source(s) }))
            .collect();
        let summary = format!("{} signals", signals.len());
        (json!({ "signals": signals }), summary)
    }

    /// The signal called `name`, preferring the connected machine's over made-up ones of
    /// the same name.
    fn find(&self, catalog: &[SignalMeta], name: &str) -> Option<SignalMeta> {
        let address = self.connector.status().address;
        let named = catalog.iter().filter(|s| s.name == name);
        named
            .clone()
            .find(|s| address.as_deref() == Some(s.source.as_str()))
            .or_else(|| named.clone().next())
            .cloned()
    }

    async fn read(&self, arguments: ReadArguments) -> Result<Done, Failure> {
        if arguments.signals.is_empty() {
            return Err("name at least one signal".to_owned());
        }
        if arguments.signals.len() > MAX_SIGNALS_PER_READ {
            return Err(format!("at most {MAX_SIGNALS_PER_READ} signals at a time"));
        }
        let points = arguments.points.unwrap_or(0).min(MAX_POINTS);
        let now = now_ns();
        let (t0, t1) = read_window(arguments.seconds, arguments.start, arguments.end, now)?;
        let span = t1 - t0;
        let catalog = self.engine.catalog();
        let mut metas = Vec::new();
        let mut unknown = Vec::new();
        for name in &arguments.signals {
            match self.find(&catalog, name) {
                Some(meta) => metas.push(meta),
                None => unknown.push(name.as_str()),
            }
        }
        if !unknown.is_empty() {
            return Err(format!(
                "no signal called {}; `signals` lists them",
                unknown.join(", ")
            ));
        }
        let ids: Vec<_> = metas.iter().map(|m| m.id).collect();

        // Reading scans every sample in the stretch: off the async threads.
        let engine = Arc::clone(&self.engine);
        let query_ids = ids.clone();
        let (readings, frame) = tokio::task::spawn_blocking(move || {
            let readings = engine.read(&query_ids, t0, t1);
            let frame = (points > 0).then(|| {
                engine.query(&Query {
                    signals: query_ids,
                    window: Window::Range {
                        t0_ns: t0,
                        t1_ns: t1,
                    },
                    buckets: points,
                })
            });
            (readings, frame)
        })
        .await
        .map_err(|e| format!("reading failed: {e}"))?;
        let readings = readings.map_err(|e| e.to_string())?;
        let frame = frame.transpose().map_err(|e| e.to_string())?;

        let signals: Vec<Value> = metas
            .iter()
            .zip(&readings)
            .enumerate()
            .map(|(i, (meta, reading))| {
                let mut signal = json!({
                    "name": meta.name,
                    "unit": meta.unit,
                    "source": Self::source(meta),
                    "latest": reading.at_end.filter(|s| !s.value.is_nan()).map(|s| json!({
                        "value": s.value,
                        "at": seconds(s.t_ns),
                        "seconds_ago": seconds(now - s.t_ns),
                    })),
                    "summary": reading.summary.map(|s| json!({
                        "count": s.count, "min": s.min, "max": s.max, "mean": s.mean,
                    })),
                });
                if let Some(frame) = &frame
                    && let Some(series) = frame.series.get(i)
                {
                    signal["points"] = Value::Array(shape(&series.data, frame.t0_ns, frame.t1_ns));
                }
                signal
            })
            .collect();
        let summary = format!(
            "{} signal{} over {} s",
            signals.len(),
            if signals.len() == 1 { "" } else { "s" },
            seconds(span)
        );
        Ok((
            json!({ "from": seconds(t0), "to": seconds(t1), "signals": signals }),
            summary,
        ))
    }

    fn log(&self, arguments: LogArguments) -> Result<Done, Failure> {
        if self.connector.status().run.is_none() {
            return Err(
                "the log is only available for a machine Disrupt started itself \
                        from a configuration file"
                    .to_owned(),
            );
        }
        let span = span_ns(arguments.seconds, 60.0)?;
        let least = match arguments.level.unwrap_or(LogLevel::Info) {
            LogLevel::Debug => Level::Debug,
            LogLevel::Info => Level::Info,
            LogLevel::Warn => Level::Warn,
            LogLevel::Error => Level::Error,
        };
        let limit = arguments.limit.unwrap_or(100).min(500) as usize;
        let t1 = now_ns();
        let (entries, _) = self
            .connector
            .logs(t1 - span, t1, disrupt_machine::LOG_CAPACITY);
        let kept: Vec<&LogEntry> = entries.iter().filter(|e| e.level >= least).collect();
        let shown: Vec<Value> = kept
            .iter()
            .skip(kept.len().saturating_sub(limit))
            .map(|e| {
                json!({
                    "at": seconds(e.t_ns),
                    "level": match e.level {
                        Level::Debug => "debug",
                        Level::Info => "info",
                        Level::Warn => "warn",
                        Level::Error => "error",
                    },
                    "logger": e.logger,
                    "message": e.message,
                    "fields": e.fields.as_deref().and_then(|f| serde_json::from_str::<Value>(f).ok()),
                })
            })
            .collect();
        let summary = format!("{} of {} entries", shown.len(), kept.len());
        Ok((json!({ "entries": shown, "total": kept.len() }), summary))
    }

    /// Where episodes are kept, or why there is nowhere.
    fn book(&self) -> Result<Arc<dyn EpisodeBook>, Failure> {
        self.episodes
            .clone()
            .ok_or_else(|| "episodes are not kept: Disrupt is not recording".to_owned())
    }

    /// Where dashboards are kept, and the machine connected, whose they are.
    fn kept_dashboards(&self) -> Result<(Arc<Dashboards>, String), Failure> {
        let kept = self
            .dashboards
            .clone()
            .filter(|kept| kept.folder().is_some())
            .ok_or_else(|| "dashboards are not kept on this computer".to_owned())?;
        Ok((kept, self.connected()?))
    }

    /// The address of the machine connected, whose episodes these are.
    fn connected(&self) -> Result<String, Failure> {
        let status = self.connector.status();
        match (status.state, status.address) {
            (State::Idle, _) | (_, None) => Err("Disrupt is not connected to a machine".to_owned()),
            (_, Some(address)) => Ok(address),
        }
    }

    async fn mark_episode(
        &self,
        agent: &str,
        arguments: MarkEpisodeArguments,
    ) -> Result<Done, Failure> {
        let book = self.book()?;
        let machine = self.connected()?;
        let t1_ns = match arguments.end {
            Some(end) => unix_ns("end", end)?,
            None => now_ns(),
        };
        let t0_ns = match (arguments.start, arguments.seconds) {
            (Some(start), _) => unix_ns("start", start)?,
            (None, Some(seconds)) => {
                if !(seconds > 0.0 && seconds.is_finite()) {
                    return Err("seconds must be more than 0".to_owned());
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "at most thirty days of nanoseconds"
                )]
                let span = (seconds.min(MAX_EPISODE_SECONDS) * 1e9) as i64;
                t1_ns.saturating_sub(span)
            }
            (None, None) => {
                return Err(
                    "give `start`, or `seconds` to mark that long ending at `end` or now"
                        .to_owned(),
                );
            }
        };
        let mark = EpisodeMark {
            machine,
            name: arguments.name,
            note: arguments.note.unwrap_or_default(),
            by: agent.to_owned(),
            t0_ns,
            t1_ns,
        };
        let booked = tokio::task::spawn_blocking(move || book.mark(mark))
            .await
            .map_err(|_| "marking the episode failed".to_owned())??;
        let summary = format!("Marked {}", booked.name);
        Ok((episode_value(&booked), summary))
    }

    fn looked_at_source(&self) -> Result<Arc<dyn SourceLook>, Failure> {
        self.source.clone().ok_or_else(|| {
            "Disrupt does not show its source to agents connected this way; the assistant \
             built into the app can see it"
                .to_owned()
        })
    }

    fn source_described(&self) -> Result<Done, Failure> {
        let described = self.looked_at_source()?.describe();
        let words = described_words(&described);
        Ok((described, words))
    }

    async fn message(&self, arguments: MessageArguments) -> Result<Done, Failure> {
        let source = self.looked_at_source()?;
        let topic = arguments.topic.trim().to_owned();
        if topic.is_empty() {
            return Err("topic must name a topic, as `source` lists it".to_owned());
        }
        let seconds = arguments.seconds.unwrap_or(MESSAGE_PATIENCE_S);
        if !(seconds >= 0.0 && seconds.is_finite()) {
            return Err("seconds must be 0 or more".to_owned());
        }
        let patience = Duration::from_secs_f64(seconds.min(MOST_MESSAGE_PATIENCE_S));
        let message = source.latest(topic.clone(), patience).await?;
        let bytes = message.get("bytes").and_then(Value::as_u64);
        let words = match bytes {
            Some(bytes) => format!("Latest on {topic}, {bytes} bytes"),
            None => format!("Latest on {topic}"),
        };
        Ok((message, words))
    }

    async fn episodes(&self, arguments: EpisodesArguments) -> Result<Done, Failure> {
        let book = self.book()?;
        let machine = self.connected()?;
        let seconds = arguments.seconds.unwrap_or(EPISODES_SECONDS);
        if !(seconds > 0.0 && seconds.is_finite()) {
            return Err("seconds must be more than 0".to_owned());
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "at most thirty days of nanoseconds"
        )]
        let span = (seconds.min(MAX_EPISODE_SECONDS) * 1e9) as i64;
        let t1_ns = now_ns();
        let asked = machine.clone();
        let found = tokio::task::spawn_blocking(move || book.within(&asked, t1_ns - span, t1_ns))
            .await
            .map_err(|_| "looking up the episodes failed".to_owned())?;
        let summary = match found.len() {
            1 => "1 episode".to_owned(),
            n => format!("{n} episodes"),
        };
        Ok((
            json!({
                "machine": machine,
                "episodes": found.iter().map(episode_value).collect::<Vec<_>>(),
            }),
            summary,
        ))
    }

    async fn image(&self, arguments: ImageArguments) -> Result<(Picture, String), Failure> {
        let ImageArguments {
            camera,
            source,
            vision,
        } = arguments;
        let (snapshot, seen) = match vision {
            Some(service) => {
                let look = self
                    .connector
                    .look(&camera, &service)
                    .await
                    .map_err(|e| e.to_string())?;
                (look.snapshot, Some(look.seen))
            }
            None => {
                let snapshot = self
                    .connector
                    .images(&camera, source.as_deref())
                    .await
                    .map_err(|e| e.to_string())?;
                (snapshot, None)
            }
        };
        let sources: Vec<&str> = snapshot.images.iter().map(|i| i.source.as_str()).collect();
        let image = source
            .as_deref()
            .and_then(|wanted| snapshot.images.iter().find(|i| i.source == wanted))
            .or_else(|| snapshot.images.first())
            .cloned()
            .ok_or_else(|| format!("{camera} sent no pictures"))?;
        if !SHOWN.contains(&image.mime.as_str()) {
            return Err(format!(
                "{camera} sent its picture as {}, which cannot be shown to an agent",
                image.mime
            ));
        }
        let mut about = json!({
            "camera": camera,
            "source": image.source,
            "sources": sources,
            "mime": image.mime,
            "bytes": image.bytes.len(),
            "taken_at": seconds(snapshot.t_ns),
        });
        let mut summary = format!(
            "{} picture, {} kB",
            image.mime,
            image.bytes.len().div_ceil(1000)
        );
        if let Some(seen) = &seen {
            about["vision"] = seen_value(seen);
            summary.push_str(&format!("; {}", seen_words(seen)));
        }
        Ok((Picture { about, image }, summary))
    }

    /// Checks call `id` against a hold once more, after its move has been placed among
    /// the machine's stops (see [`Desk::recheck`]). A refused call is ended by the
    /// desk, and keeps that ending.
    fn unheld(&self, id: u64, group: Option<Group>) -> Result<(), Failure> {
        match group {
            Some(group) => self.desk.recheck(id, group).map_err(|r| refused(&r)),
            None => Ok(()),
        }
    }

    async fn control(
        &self,
        id: u64,
        group: Option<Group>,
        component: &str,
        command: Move,
        confirmed: bool,
    ) -> Result<Done, Failure> {
        let sent = self
            .connector
            .command_confirmed(component, &command.into(), confirmed);
        self.unheld(id, group)?;
        match sent.await {
            Ok(Outcome::Done) => Ok((json!({ "done": true }), "Done".to_owned())),
            Ok(Outcome::Grabbed { holding }) => Ok((
                json!({ "done": true, "holding": holding }),
                if holding {
                    "Done, holding something"
                } else {
                    "Done, holding nothing"
                }
                .to_owned(),
            )),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// What an agent is told when a call may not go ahead.
fn refused(refusal: &crate::Refusal) -> String {
    format!("Not done: {refusal}.")
}

/// What an agent is told after its stop: that everything was stopped, and each motion
/// service that did not say it ended its teleop, with why.
fn stopped_answer(stopped: &Stopped) -> Done {
    let problems: Vec<String> = stopped
        .teleop
        .iter()
        .filter_map(|t| t.problem.as_ref().map(|p| format!("{}: {p}", t.service)))
        .collect();
    let summary = if problems.is_empty() {
        "Stopped".to_owned()
    } else {
        format!("Stopped; teleop not ended on {}", problems.join("; "))
    };
    let teleop: Vec<Value> = stopped
        .teleop
        .iter()
        .map(
            |t| json!({ "service": t.service, "ended": t.problem.is_none(), "problem": t.problem }),
        )
        .collect();
    (json!({ "stopped": true, "teleop": teleop }), summary)
}

/// Where a planned call's plan comes from.
enum Planning {
    /// Plan a move of `component`'s end to `goal`, and run it if `run`.
    Make {
        component: String,
        goal: Goal,
        run: bool,
    },
    /// Run plan `plan`, made before, slower than the operator's limit if `slower` is.
    Kept { plan: u64, slower: Option<f64> },
}

/// A plan in a few words, for the operator: `3 steps, end goes 412.5 mm`.
fn plan_summary(plan: &Plan) -> String {
    let steps = plan.steps.len();
    let mut summary = format!(
        "Plan {}: {steps} {}, end goes {}",
        plan.plan,
        if steps == 1 { "step" } else { "steps" },
        millimetres(plan.path_mm)
    );
    if let Some(warning) = touching_words(plan) {
        summary.push_str(". ");
        summary.push_str(&warning);
    }
    summary
}

/// What the arm already touches where a plan starts, which the planner did not keep it
/// away from, in a sentence; nothing if it touches nothing.
fn touching_words(plan: &Plan) -> Option<String> {
    if plan.touching.is_empty() {
        return None;
    }
    let each: Vec<String> = plan
        .touching
        .iter()
        .map(|t| format!("{} ({})", t.obstacle, t.parts.join(", ")))
        .collect();
    Some(format!(
        "{} already touches {} where it starts, and the planner does not keep it away from {} for the whole move",
        plan.component,
        each.join(" and "),
        if plan.touching.len() == 1 {
            "it"
        } else {
            "them"
        }
    ))
}

/// A plan as an agent reads it.
fn plan_value(plan: &Plan) -> Value {
    let mut value = serde_json::to_value(plan).unwrap_or_else(|_| json!({ "plan": plan.plan }));
    if let (Some(warning), Value::Object(fields)) = (touching_words(plan), &mut value) {
        fields.insert("warning".to_owned(), json!(warning));
    }
    value
}

/// `text`, cut to at most `most` characters with an ellipsis where it was cut.
fn shorten(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        text.to_owned()
    } else {
        let kept: String = text.chars().take(most.saturating_sub(1)).collect();
        format!("{kept}…")
    }
}

/// A reduced series as points an agent can read: each slice's time and its lowest and
/// highest values, or each sample's time and value when there are fewer samples than
/// slices. Empty slices are left out, and a break in the signal is marked.
fn shape(data: &SeriesData, t0_ns: i64, t1_ns: i64) -> Vec<Value> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a window's length in nanoseconds"
    )]
    let width = (t1_ns - t0_ns) as f64;
    #[expect(clippy::cast_possible_truncation, reason = "a time inside the window")]
    let at = |x: f64| seconds(t0_ns + (x * width) as i64);
    match data {
        SeriesData::Buckets(pairs) => {
            let n = pairs.len() / 2;
            #[expect(clippy::cast_precision_loss, reason = "at most 200 buckets")]
            let slice = |i: usize| i as f64 / n as f64;
            pairs
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .filter_map(|(i, pair)| {
                    if *pair == GAP {
                        Some(json!({ "at": at(slice(i)), "gap": true }))
                    } else if pair[0].is_nan() {
                        None
                    } else {
                        Some(json!({ "at": at(slice(i)), "min": pair[0], "max": pair[1] }))
                    }
                })
                .collect()
        }
        SeriesData::Points(pairs) => pairs
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|p| (0.0..=1.0).contains(&p[0]))
            .map(|p| {
                if p[1].is_nan() {
                    json!({ "at": at(f64::from(p[0])), "gap": true })
                } else {
                    json!({ "at": at(f64::from(p[0])), "value": p[1] })
                }
            })
            .collect(),
    }
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("disrupt", env!("CARGO_PKG_VERSION")).with_title("Disrupt"),
            )
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(list()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let agent = context.client_info().map_or_else(
            || "An agent".to_owned(),
            |info| info.title.unwrap_or(info.name),
        );
        let arguments = request.arguments.unwrap_or_default();
        Ok(self.call(&agent, &request.name, arguments).await.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_000_000_000_000_000;

    #[test]
    fn read_window_should_end_now_and_go_back_ten_seconds_unless_told() {
        assert_eq!(
            read_window(None, None, None, NOW),
            Ok((NOW - 10_000_000_000, NOW))
        );
    }

    #[test]
    fn read_window_should_read_exactly_from_start_to_end_to_the_microsecond() {
        assert_eq!(
            read_window(
                None,
                Some(1_795_000_000.25),
                Some(1_795_000_012.840_001),
                NOW
            ),
            Ok((1_795_000_000_250_000_000, 1_795_000_012_840_001_000))
        );
    }

    #[test]
    fn read_window_should_go_back_seconds_from_an_end_given() {
        assert_eq!(
            read_window(Some(2.0), None, Some(1_795_000_010.0), NOW),
            Ok((1_795_000_008_000_000_000, 1_795_000_010_000_000_000))
        );
    }

    #[test]
    fn read_window_should_refuse_a_start_and_seconds_together() {
        assert_eq!(
            read_window(Some(5.0), Some(1_795_000_000.0), None, NOW),
            Err("give `start` or `seconds`, not both".to_owned())
        );
    }

    #[test]
    fn read_window_should_refuse_a_start_after_its_end() {
        assert_eq!(
            read_window(None, Some(1_795_000_010.0), Some(1_795_000_000.0), NOW),
            Err("`start` must be before `end`".to_owned())
        );
    }

    #[test]
    fn read_window_should_refuse_a_stretch_longer_than_an_hour() {
        assert_eq!(
            read_window(None, Some(1_795_000_000.0), Some(1_795_003_600.5), NOW),
            Err("a stretch of at most 3600 s can be read at a time".to_owned())
        );
    }

    #[test]
    fn every_tool_should_have_an_object_schema() {
        for tool in list() {
            assert_eq!(
                tool.input_schema.get("type"),
                Some(&json!("object")),
                "{}",
                tool.name
            );
        }
    }

    /// As MCP reads the hints: a tool may harm unless it is read-only or says it is not
    /// destructive, and a hint left out counts as the worse case.
    #[test]
    fn only_the_tools_that_move_should_be_marked_as_able_to_harm() {
        let harmful: Vec<_> = list()
            .into_iter()
            .filter(|t| {
                let hints = t.annotations.clone().unwrap_or_default();
                !hints.read_only_hint.unwrap_or(false) && hints.destructive_hint.unwrap_or(true)
            })
            .map(|t| t.name)
            .collect();

        assert_eq!(harmful, ["control", "run_plan", "do_command"]);
    }

    /// A book no test here should reach.
    struct Untouched;

    impl EpisodeBook for Untouched {
        fn mark(&self, _: EpisodeMark) -> Result<BookedEpisode, String> {
            Err("the book was reached".to_owned())
        }

        fn within(&self, _: &str, _: i64, _: i64) -> Vec<BookedEpisode> {
            Vec::new()
        }
    }

    fn unconnected() -> Tools {
        let engine = Arc::new(Engine::new(1));
        let connector = Arc::new(Connector::new(
            Arc::clone(&engine),
            std::time::Duration::from_secs(60),
        ));
        Tools::new(engine, connector, Arc::new(Desk::default()))
    }

    fn said(result: &CallToolResult) -> String {
        result
            .content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.clone()))
            .collect()
    }

    #[tokio::test]
    async fn the_episode_tools_should_say_when_nothing_is_recorded() {
        let tools = unconnected();

        for (tool, arguments) in [
            ("mark_episode", json!({ "name": "", "seconds": 1 })),
            ("episodes", json!({})),
        ] {
            let Value::Object(arguments) = arguments else {
                unreachable!()
            };
            let result = tools.call("agent", tool, arguments).await;

            assert_eq!(
                said(&result),
                "episodes are not kept: Disrupt is not recording",
                "{tool}"
            );
        }
    }

    #[tokio::test]
    async fn the_episode_tools_should_say_when_no_machine_is_connected() {
        let tools = unconnected().with_episodes(Arc::new(Untouched));

        for (tool, arguments) in [
            ("mark_episode", json!({ "name": "", "seconds": 1 })),
            ("episodes", json!({})),
        ] {
            let Value::Object(arguments) = arguments else {
                unreachable!()
            };
            let result = tools.call("agent", tool, arguments).await;

            assert_eq!(
                said(&result),
                "Disrupt is not connected to a machine",
                "{tool}"
            );
        }
    }

    #[tokio::test]
    async fn the_dashboard_tools_should_say_when_dashboards_are_not_kept() {
        let tools = unconnected();

        for (tool, arguments) in [
            ("dashboards", json!({})),
            ("read_dashboard", json!({ "id": "d" })),
            ("write_dashboard", json!({ "name": "Arm" })),
        ] {
            let Value::Object(arguments) = arguments else {
                unreachable!()
            };
            let result = tools.call("agent", tool, arguments).await;

            assert_eq!(
                said(&result),
                "dashboards are not kept on this computer",
                "{tool}"
            );
        }
    }

    #[tokio::test]
    async fn the_dashboard_tools_should_say_when_no_machine_is_connected() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let tools = unconnected().with_dashboards(Arc::new(Dashboards::at(folder.path())));

        let Value::Object(arguments) = json!({}) else {
            unreachable!()
        };
        let result = tools.call("agent", "dashboards", arguments).await;

        assert_eq!(said(&result), "Disrupt is not connected to a machine");
    }

    #[tokio::test]
    async fn the_dashboard_tools_should_be_in_the_group_that_looks() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let tools = unconnected().with_dashboards(Arc::new(Dashboards::at(folder.path())));
        tools.desk.set_rule(Group::Read, crate::Rule::Refuse);

        let Value::Object(arguments) = json!({ "name": "Arm" }) else {
            unreachable!()
        };
        let result = tools.call("agent", "write_dashboard", arguments).await;

        assert_eq!(
            said(&result),
            "Not done: the operator does not allow agents to read the machine."
        );
    }

    fn write_asked(arguments: Value) -> WriteDashboardArguments {
        serde_json::from_value(arguments).expect("arguments a tool takes")
    }

    #[test]
    fn write_dashboard_should_tile_the_panels_named_and_show_it() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let kept = Dashboards::at(folder.path());
        let asked = write_asked(json!({
            "name": "Arm",
            "panels": [
                { "kind": "scene", "id": "s" },
                { "kind": "plot", "id": "p", "signals": ["arm1/joint0"] },
            ],
        }));

        let (value, summary) = write_dashboard(&kept, "m", asked, 7).expect("written");

        assert_eq!(summary, "Made Arm, shown");
        assert_eq!(value["dashboard"]["id"], "agent-7");
        assert_eq!(value["dashboard"]["layout"]["kind"], "split");
        assert_eq!(
            kept.of("m").map(|k| k.shown),
            Ok(Some("agent-7".to_owned()))
        );
    }

    #[test]
    fn write_dashboard_should_replace_the_one_named_without_showing_it_when_asked() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let kept = Dashboards::at(folder.path());
        write_dashboard(&kept, "m", write_asked(json!({ "name": "First" })), 1).expect("written");
        write_dashboard(&kept, "m", write_asked(json!({ "name": "Second" })), 2).expect("written");

        let (_, summary) = write_dashboard(
            &kept,
            "m",
            write_asked(json!({ "id": "agent-1", "name": "Renamed", "show": false })),
            3,
        )
        .expect("written");

        let now = kept.of("m").expect("read");
        assert_eq!(summary, "Changed Renamed");
        assert_eq!(
            (now.shown.as_deref(), now.dashboards[0].name.as_str()),
            (Some("agent-2"), "Renamed")
        );
    }

    #[test]
    fn write_dashboard_should_refuse_both_panels_and_a_layout() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let asked = write_asked(json!({
            "name": "Arm",
            "panels": [{ "kind": "log", "id": "l" }],
            "layout": { "kind": "tabs", "active": 0, "panels": [{ "kind": "log", "id": "l" }] },
        }));

        let written = write_dashboard(&Dashboards::at(folder.path()), "m", asked, 1);

        assert_eq!(
            written.map(|(_, s)| s),
            Err("give `panels` or `layout`, not both".to_owned())
        );
    }

    #[test]
    fn write_dashboard_should_say_what_is_wrong_with_a_layout() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let asked = write_asked(json!({
            "name": "Arm",
            "layout": { "kind": "tabs", "active": 3, "panels": [{ "kind": "log", "id": "l" }] },
        }));

        let written = write_dashboard(&Dashboards::at(folder.path()), "m", asked, 1);

        assert_eq!(
            written.map(|(_, s)| s),
            Err("active is 3, but the stack holds 1 panels, counted from 0".to_owned())
        );
    }

    #[test]
    fn list_and_read_dashboard_should_give_what_was_written() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let kept = Dashboards::at(folder.path());
        let asked = write_asked(json!({
            "name": "Arm",
            "panels": [{ "kind": "camera", "id": "c", "camera": "cam" }],
        }));
        write_dashboard(&kept, "m", asked, 5).expect("written");

        let (listed, _) = list_dashboards(&kept, "m").expect("listed");
        let (read, _) = read_dashboard(&kept, "m", "agent-5").expect("read");

        assert_eq!(listed["shown"], "agent-5");
        assert_eq!(
            listed["dashboards"][0]["panels"][0],
            json!({ "kind": "camera", "id": "c", "camera": "cam" })
        );
        assert_eq!(read["layout"]["panels"][0]["camera"], "cam");
        assert!(read_dashboard(&kept, "m", "nope").is_err());
    }

    fn a_plan(touching: Vec<disrupt_machine::Touch>) -> Plan {
        serde_json::from_value(json!({
            "plan": 4, "component": "arm1",
            "goal": { "frame": null, "pose": { "x": 0, "y": 0, "z": 0, "o_x": 0, "o_y": 0, "o_z": 1, "theta": 0 } },
            "steps": [[0.0], [1.0], [2.0]], "units": ["deg"], "travel": [2.0], "path_mm": 412.46,
            "touching": touching, "unchecked": [], "planned_ms": 20.0, "t_ns": "5",
        }))
        .expect("a plan")
    }

    #[test]
    fn plan_summary_should_say_how_many_steps_and_how_far_the_end_goes() {
        assert_eq!(
            plan_summary(&a_plan(Vec::new())),
            "Plan 4: 3 steps, end goes 412.5 mm"
        );
    }

    #[test]
    fn touching_words_should_say_what_the_planner_does_not_keep_the_arm_from() {
        let plan = a_plan(vec![disrupt_machine::Touch {
            obstacle: "crate".to_owned(),
            parts: vec!["ee_link".to_owned(), "wrist_3_link".to_owned()],
        }]);

        assert_eq!(
            touching_words(&plan).as_deref(),
            Some(
                "arm1 already touches crate (ee_link, wrist_3_link) where it starts, and the planner does not keep it away from it for the whole move"
            )
        );
        assert!(plan_value(&plan)["warning"].is_string());
    }

    #[test]
    fn touching_words_should_say_nothing_when_the_arm_touches_nothing() {
        assert_eq!(touching_words(&a_plan(Vec::new())), None);
        assert!(plan_value(&a_plan(Vec::new())).get("warning").is_none());
    }

    #[test]
    fn shorten_should_leave_short_text_alone() {
        assert_eq!(shorten(r#"{"ping":1}"#, 120), r#"{"ping":1}"#);
    }

    #[test]
    fn shorten_should_cut_long_text_to_the_most_with_an_ellipsis() {
        let cut = shorten(&"é".repeat(200), 120);

        assert_eq!((cut.chars().count(), cut.ends_with('…')), (120, true));
    }

    #[test]
    fn shape_should_give_slices_and_mark_gaps() {
        let data =
            SeriesData::Buckets(vec![1.0, 2.0, f32::NAN, f32::NAN, GAP[0], GAP[1], 3.0, 4.0]);

        let points = shape(&data, 0, 4_000_000_000);

        assert_eq!(
            points,
            [
                json!({ "at": 0.0, "min": 1.0, "max": 2.0 }),
                json!({ "at": 2.0, "gap": true }),
                json!({ "at": 3.0, "min": 3.0, "max": 4.0 }),
            ]
        );
    }

    #[test]
    fn shape_should_leave_out_samples_outside_the_window() {
        let data = SeriesData::Points(vec![-0.5, 9.0, 0.5, 1.5, 1.5, 9.0]);

        let points = shape(&data, 0, 2_000_000_000);

        assert_eq!(points, [json!({ "at": 1.0, "value": 1.5 })]);
    }

    #[test]
    fn span_should_refuse_a_stretch_of_no_time() {
        assert!(span_ns(Some(0.0), 10.0).is_err());
        assert!(span_ns(Some(f64::NAN), 10.0).is_err());
    }

    #[test]
    fn span_should_keep_to_an_hour() {
        assert_eq!(span_ns(Some(1e9), 10.0).unwrap(), 3_600_000_000_000);
    }

    #[test]
    fn write_dashboard_should_keep_the_variables_and_scripts_of_the_dashboard_it_rewrites() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let kept = Dashboards::at(folder.path());
        let mut first = Dashboard {
            id: "bench".to_owned(),
            name: "Bench".to_owned(),
            layout: None,
            global_variables: serde_json::Map::new(),
            user_nodes: serde_json::Map::new(),
        };
        first
            .global_variables
            .insert("speed".to_owned(), json!(0.5));
        first.user_nodes.insert(
            "s1".to_owned(),
            json!({"name": "Echo", "sourceCode": "export const inputs = [];"}),
        );
        kept.save("m", first, true).expect("saved");

        write_dashboard(
            &kept,
            "m",
            write_asked(
                json!({ "id": "bench", "name": "Arm", "panels": [{ "kind": "log", "id": "l" }] }),
            ),
            3,
        )
        .expect("written");

        let now = kept.of("m").expect("read");
        assert_eq!(now.dashboards[0].name, "Arm");
        assert_eq!(
            now.dashboards[0].global_variables.get("speed"),
            Some(&json!(0.5))
        );
        assert_eq!(
            now.dashboards[0].user_nodes.get("s1").map(|s| &s["name"]),
            Some(&json!("Echo"))
        );
    }

    #[test]
    fn write_dashboard_should_make_a_new_dashboard_with_no_variables() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let kept = Dashboards::at(folder.path());

        write_dashboard(&kept, "m", write_asked(json!({ "name": "Arm" })), 4).expect("written");

        let now = kept.of("m").expect("read");
        assert!(now.dashboards[0].global_variables.is_empty());
    }

    /// A source with one topic, which says what it was asked for.
    struct OneTopic;

    impl SourceLook for OneTopic {
        fn describe(&self) -> Value {
            json!({"state": "connected", "topics": [{"topic": "/scan"}], "problems": []})
        }

        fn latest(&self, topic: String, patience: Duration) -> crate::source::Latest {
            Box::pin(async move {
                if topic != "/scan" {
                    return Err(format!("The source offers no topic `{topic}` now"));
                }
                Ok(json!({"topic": topic, "bytes": 12, "waited_ms": patience.as_millis()}))
            })
        }
    }

    fn object(value: Value) -> JsonObject {
        let Value::Object(object) = value else {
            unreachable!()
        };
        object
    }

    #[tokio::test]
    async fn the_source_tools_should_say_when_they_cannot_see_the_source() {
        let tools = unconnected();

        for (tool, arguments) in [
            ("source", json!({})),
            ("message", json!({"topic": "/scan"})),
        ] {
            let result = tools.call("agent", tool, object(arguments)).await;

            assert_eq!(result.is_error, Some(true), "{tool}");
            assert!(said(&result).contains("does not show its source"), "{tool}");
        }
    }

    #[tokio::test]
    async fn source_should_give_what_the_source_describes_and_record_it_in_words() {
        let tools = unconnected().with_source(Arc::new(OneTopic));

        let result = tools.call("agent", "source", object(json!({}))).await;

        assert_eq!(
            result.structured_content,
            Some(json!({"state": "connected", "topics": [{"topic": "/scan"}], "problems": []}))
        );
        let (calls, _) = tools.desk.calls(0, i64::MAX, 10);
        assert_eq!(
            calls.last().map(|c| c.outcome.as_str()),
            Some("connected, 1 topic")
        );
    }

    #[tokio::test]
    async fn message_should_wait_three_seconds_unless_told() {
        let tools = unconnected().with_source(Arc::new(OneTopic));

        let result = tools
            .call("agent", "message", object(json!({"topic": "/scan"})))
            .await;

        let given = result.structured_content.expect("a message");
        assert_eq!(given["waited_ms"], 3000);
    }

    #[tokio::test]
    async fn message_should_wait_no_longer_than_ten_seconds() {
        let tools = unconnected().with_source(Arc::new(OneTopic));

        let result = tools
            .call(
                "agent",
                "message",
                object(json!({"topic": "/scan", "seconds": 600})),
            )
            .await;

        let given = result.structured_content.expect("a message");
        assert_eq!(given["waited_ms"], 10_000);
    }

    #[tokio::test]
    async fn message_should_pass_on_why_the_source_has_no_such_topic() {
        let tools = unconnected().with_source(Arc::new(OneTopic));

        let result = tools
            .call("agent", "message", object(json!({"topic": "/odom"})))
            .await;

        assert_eq!(result.is_error, Some(true));
        assert_eq!(said(&result), "The source offers no topic `/odom` now");
    }

    #[tokio::test]
    async fn message_should_refuse_an_empty_topic_and_a_negative_wait() {
        let tools = unconnected().with_source(Arc::new(OneTopic));

        for arguments in [
            json!({"topic": "  "}),
            json!({"topic": "/scan", "seconds": -1}),
        ] {
            let result = tools.call("agent", "message", object(arguments)).await;

            assert_eq!(result.is_error, Some(true));
        }
    }
}
