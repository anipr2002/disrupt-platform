//! Request parsing and reply building, kept free of sockets so it can be tested directly.

use std::pin::Pin;
use std::sync::{Arc, LazyLock};

use disrupt_agent::{Call, Desk, Group, Rule};
use disrupt_assistant::Agent;
use disrupt_dashboards::{Dashboard, DashboardError, Dashboards, Kept};
use disrupt_engine::{CallNode, Engine, Query, Reading, Sample, SignalId, Window, wire};
use disrupt_machine::{
    ANSWER_WITHIN, ApiKey, Change, Command, ConfigVersion, Connector, Gains, Goal, Health,
    HealthChange, KeptPicture, KeyProblem, Level, LogEntry, LogFilter, MachineError, MadeMachine,
    MadeMachines, ModuleState, Outcome, PICTURE_MEMORY, PartState, Parts, Pose, State, Status,
    StepRun, Subject, TermSize, Viewer,
};
use disrupt_recorder::{
    Active, Episode, Found, Listing, OpenEpisode, RecordedSignal, Recordings, Replay, Search, Side,
    Stretch, Wanted, Watching,
};
use disrupt_usage_limits::{Limits, Usage};
use serde::{Deserialize, Serialize};

use crate::assistants::Assistants;
use crate::cloud;
use crate::picture::encode_seen_picture;
use crate::shells::{MOST_SHELLS, Shells};

/// Everything the data link answers from.
pub struct Link {
    /// The samples.
    pub engine: Arc<Engine>,
    /// The machine connection.
    pub connector: Arc<Connector>,
    /// Agent access, as the operator sees it.
    pub agents: Agents,
    /// Recording what happens on the machine, and the recordings to play back.
    pub recordings: Arc<Recordings>,
    /// The machines this app made, to run on this computer.
    pub machines: Arc<MadeMachines>,
    /// What programs drew with Viam's visualizer client, for the Scene.
    pub drawings: Arc<disrupt_draw::Drawings>,
    /// The dashboards arranged for each machine.
    pub dashboards: Arc<Dashboards>,
}

/// What one renderer connection shows: the machine as it is now, or a recording.
#[derive(Clone)]
pub(crate) enum View {
    /// The live engine, machine and agents, and what this connection has open and on
    /// screen.
    Live(Live),
    /// A recording, played back. Plots, logs, agent calls and pictures come from it;
    /// nothing that would change the machine is accepted, except Stop, which always
    /// reaches the live machine.
    Recording(Arc<Replay>),
}

/// Agent access, as the operator sees it: the desk that holds the rules, the questions
/// and the record of calls, and how an agent reaches this app.
pub struct Agents {
    /// Shared with the tool server agents talk to.
    pub desk: Arc<Desk>,
    /// The command an agent runs to reach this app, ready to paste into a shell, or
    /// `None` when agents cannot reach it.
    pub command: Option<String>,
    /// Why agents cannot reach this app, when they cannot.
    pub problem: Option<String>,
}

/// What to send back for one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reply {
    /// A JSON text message.
    Text(String),
    /// An encoded frame or picture.
    Binary(Vec<u8>),
}

/// What one renderer connection to the live machine holds: the shells it has open, and
/// the cameras it says it has on screen, both let go of when it ends.
#[derive(Clone)]
pub(crate) struct Live {
    pub(crate) shells: Shells,
    pub(crate) assistants: Assistants,
    pub(crate) viewer: Arc<Viewer>,
}

impl Live {
    /// A connection's own, with no shells open and no cameras on screen.
    pub(crate) fn new(connector: &Connector) -> Self {
        Self {
            shells: Shells::default(),
            assistants: Assistants::default(),
            viewer: Arc::new(connector.viewer()),
        }
    }
}

/// The most stretches given of each recording when a `find` request does not say.
const FIND_LIMIT: usize = 20;
/// The most stretches of each recording a `find` request may ask for.
const MOST_FOUND: usize = 200;

fn default_find_limit() -> usize {
    FIND_LIMIT
}

/// Which side of the value a `find` request looks on.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireSide {
    Above,
    Below,
}

impl From<Side> for WireSide {
    fn from(side: Side) -> Self {
        match side {
            Side::Above => Self::Above,
            Side::Below => Self::Below,
        }
    }
}

impl From<WireSide> for Side {
    fn from(side: WireSide) -> Self {
        match side {
            WireSide::Above => Self::Above,
            WireSide::Below => Self::Below,
        }
    }
}

/// One request from a renderer.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Request {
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
    Control {
        id: u32,
        /// The component's name in the machine's configuration.
        component: String,
        command: WireCommand,
        /// The person has confirmed a command known to drop a robot (see
        /// `disrupt_machine::drops`); without it such a command is not sent.
        #[serde(default)]
        confirmed: bool,
    },
    Run {
        id: u32,
        /// A configuration file; `~/` stands for the home folder.
        config: String,
    },
    Logs {
        id: u32,
        t0_ns: String,
        t1_ns: String,
        #[serde(default = "default_log_limit")]
        limit: usize,
        /// The least serious level wanted; absent means every level.
        #[serde(default)]
        min_level: Option<WireLevel>,
        /// Text an entry must mention, whatever its case; absent or blank means any.
        #[serde(default)]
        text: String,
    },
    /// Changes in the connected machine's health over a stretch of time.
    HealthChanges {
        id: u32,
        t0_ns: String,
        t1_ns: String,
        #[serde(default = "default_log_limit")]
        limit: usize,
    },
    /// Whether anything answers at each of `addresses`, without connecting to them.
    Probe {
        id: u32,
        addresses: Vec<String>,
    },
    /// How much of their plans the coding agents on this computer have left.
    UsageLimits {
        id: u32,
    },
    Config {
        id: u32,
    },
    /// The kept versions of the configuration of the machine this app runs.
    ConfigVersions {
        id: u32,
    },
    ConfigVersion {
        id: u32,
        /// Which, by when it was kept, as a decimal string.
        t_ns: String,
    },
    /// The machines this app made.
    Machines {
        id: u32,
    },
    /// A machine's dashboards, by its address (see `disrupt_dashboards`).
    Dashboards {
        id: u32,
        machine: String,
        /// The revision the renderer has: the same revision is answered with no
        /// dashboards.
        #[serde(default)]
        since: Option<u64>,
    },
    SaveDashboard {
        id: u32,
        machine: String,
        dashboard: Dashboard,
        /// Whether it becomes the one shown.
        #[serde(default)]
        show: bool,
    },
    DeleteDashboard {
        id: u32,
        machine: String,
        /// Its id.
        dashboard: String,
    },
    ShowDashboard {
        id: u32,
        machine: String,
        /// Its id.
        dashboard: String,
    },
    /// A Foxglove layout file's text, kept as a new dashboard (`crate::layouts`).
    ImportLayout {
        id: u32,
        machine: String,
        /// The new dashboard's id.
        dashboard: String,
        /// What it is called, such as the file's name.
        name: String,
        text: String,
        /// Whether it becomes the one shown.
        #[serde(default)]
        show: bool,
    },
    /// A dashboard as a Foxglove layout file's text.
    ExportLayout {
        id: u32,
        machine: String,
        /// As the renderer has it now.
        dashboard: Dashboard,
    },
    NewMachine {
        id: u32,
        name: String,
        parts: WireParts,
    },
    DeleteMachine {
        id: u32,
        name: String,
    },
    SaveConfig {
        id: u32,
        text: String,
    },
    /// Changes parts of the configuration (a component's frame, its attributes, a
    /// component added or taken out), keeping the rest as written.
    ChangeConfig {
        id: u32,
        changes: Vec<disrupt_machine::ConfigChange>,
        /// The configuration the changes were made against; one that says anything
        /// else now is refused, not written over.
        #[serde(default)]
        base: Option<String>,
        /// Saves the change; without it, only says what the configuration would be.
        #[serde(default)]
        save: bool,
    },
    DoCommand {
        id: u32,
        /// The component's name in the machine's configuration.
        component: String,
        /// A JSON object, carried to the component's `DoCommand` as it is.
        command: serde_json::Value,
        /// As `Control`'s.
        #[serde(default)]
        confirmed: bool,
    },
    /// Where a checkerboard's corners are in a camera's newest picture; see `calibration.rs`.
    Board {
        id: u32,
        camera: String,
        board: crate::calibration::WireBoard,
        /// A picture newer than this, as a decimal string, is waited for.
        #[serde(default)]
        after_ns: Option<String>,
    },
    /// A camera's lens, from the corners found in its pictures of a board.
    Calibrate {
        id: u32,
        board: crate::calibration::WireBoard,
        width_px: u32,
        height_px: u32,
        pictures: Vec<Vec<[f64; 2]>>,
    },
    /// Where a camera is, from pictures of a board at a known place.
    PlaceCamera {
        id: u32,
        board: crate::calibration::WireBoard,
        intrinsics: crate::calibration::WireIntrinsics,
        #[serde(default)]
        distortion: crate::calibration::WireDistortion,
        sightings: Vec<crate::calibration::WireSighting>,
    },
    /// What a camera says of its lens.
    CameraLens {
        id: u32,
        camera: String,
    },
    Image {
        id: u32,
        /// The camera's name in the machine's configuration.
        component: String,
        /// One of the camera's sensors; absent means whichever it gives first.
        #[serde(default)]
        source: Option<String>,
        /// Played back only: the picture taken at or before this time, as a decimal
        /// string. Absent means the end of the recording.
        #[serde(default)]
        at_ns: Option<String>,
        /// Live only: a vision service to take the picture through, which then comes
        /// with what it found. The service sees the camera's first sensor, so `source`
        /// is not used with it.
        #[serde(default)]
        vision: Option<String>,
        /// Live only: the time of the picture the renderer has, as a decimal string.
        /// The reply is the camera's newest picture taken after it, waited for.
        #[serde(default)]
        after_ns: Option<String>,
    },
    /// The cameras this connection has on screen now, all of them, by name.
    OnScreen {
        id: u32,
        cameras: Vec<String>,
    },
    /// The vision services whose own camera is `camera`.
    Vision {
        id: u32,
        camera: String,
    },
    Recording {
        id: u32,
    },
    Recordings {
        id: u32,
    },
    /// The cameras whose pictures this connection can show.
    Cameras {
        id: u32,
    },
    /// The machine's frame system, to draw its scene (see `scene.rs`).
    Frames {
        id: u32,
    },
    /// Where a few signals went together, thinned (see `scene.rs`).
    Path {
        id: u32,
        signals: Vec<u32>,
        t0_ns: String,
        t1_ns: String,
        points: usize,
    },
    /// What places a base in the scene: a source by name, nothing (`source` null or
    /// absent), or the app's own choice (`automatic`).
    PlaceBase {
        id: u32,
        base: String,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        automatic: bool,
    },
    /// What the machine's world state stores hold (see `scene.rs`).
    Obstacles {
        id: u32,
        /// The revision the renderer has: the same revision is answered with no
        /// obstacles.
        #[serde(default)]
        since: Option<u64>,
        /// For a recording, the moment to show what the stores held at, as a decimal
        /// string; absent means its end. Live, what they hold now.
        #[serde(default)]
        at_ns: Option<String>,
    },
    /// Plan a move of an arm's end, moving nothing (see `motion.rs`).
    Plan {
        id: u32,
        component: String,
        goal: Goal,
    },
    /// A plan kept, by its number, or one a recording played back holds.
    Planned {
        id: u32,
        plan: u64,
    },
    /// The plans a recording played back holds, with what became of each.
    RecordedPlans {
        id: u32,
    },
    /// Run a plan kept, exactly as it was planned, at the machine's speed limit, or
    /// slower when `speed_deg_s` is.
    RunPlan {
        id: u32,
        plan: u64,
        #[serde(default)]
        speed_deg_s: Option<f64>,
    },
    /// The speed limit runs of plans go at on the machine connected.
    MoveLimit {
        id: u32,
    },
    /// Set the speed limit runs of plans go at on the machine connected.
    SetMoveLimit {
        id: u32,
        speed_deg_s: f64,
    },
    /// A camera's point cloud, thinned to at most `points`.
    Cloud {
        id: u32,
        /// The camera's name in the machine's configuration.
        component: String,
        /// The most points the view asking can show: no more than its pixels.
        points: usize,
        /// The cloud taken at or before this time, as a decimal string, from those
        /// kept or recorded. Absent means a new one live, or a recording's last.
        #[serde(default)]
        at_ns: Option<String>,
    },
    /// The cameras whose point clouds this connection can show.
    Clouds {
        id: u32,
    },
    /// What a vision service finds in 3D in a camera's view, thinned to at most
    /// `points` in all (see `segments.rs`).
    Segments {
        id: u32,
        /// The camera's name in the machine's configuration.
        camera: String,
        /// The vision service to ask, live. A recording names its own.
        #[serde(default)]
        service: Option<String>,
        /// The most points the view asking can show: no more than its pixels.
        points: usize,
        /// What was found at or before this time, as a decimal string, from what is
        /// kept or recorded. Absent means found now, live, or a recording's last.
        #[serde(default)]
        at_ns: Option<String>,
    },
    /// The cameras with a vision service that segments their view in 3D.
    Segmenters {
        id: u32,
    },
    /// What programs drew, unless nothing changed since revision `since` (see `drawn.rs`).
    Drawings {
        id: u32,
        #[serde(default)]
        since: Option<u64>,
        /// For a recording, the moment to show what was drawn at, as a decimal
        /// string; absent means its end. Live, what is drawn now.
        #[serde(default)]
        at_ns: Option<String>,
    },
    /// The points of one thing drawn, thinned to at most `points`.
    DrawnPoints {
        id: u32,
        uuid: String,
        points: usize,
        /// For a recording, the points it had at this moment, as a decimal string;
        /// absent means its end.
        #[serde(default)]
        at_ns: Option<String>,
    },
    /// Takes away everything programs drew.
    ClearDrawings {
        id: u32,
    },
    /// Where a signal was above or below a value, in every finished recording.
    Find {
        id: u32,
        signal: String,
        side: WireSide,
        value: f64,
        /// The most stretches to give of each recording.
        #[serde(default = "default_find_limit")]
        limit: usize,
    },
    /// The signals the finished recordings hold.
    RecordedSignals {
        id: u32,
    },
    /// The alerts set on the machine shown.
    Alerts {
        id: u32,
    },
    /// Watch a signal of the machine connected for going above or below a value.
    SetAlert {
        id: u32,
        signal: String,
        side: WireSide,
        value: f64,
    },
    DeleteAlert {
        id: u32,
        /// The alert's number.
        alert: u64,
    },
    Record {
        id: u32,
        name: String,
    },
    EndRecording {
        id: u32,
    },
    Keep {
        id: u32,
        file: String,
    },
    Episodes {
        id: u32,
        t0_ns: String,
        t1_ns: String,
    },
    MarkEpisode {
        id: u32,
        /// Empty or absent names it by its number.
        #[serde(default)]
        name: String,
        t0_ns: String,
        t1_ns: String,
    },
    BeginEpisode {
        id: u32,
        #[serde(default)]
        name: String,
    },
    EndEpisode {
        id: u32,
    },
    RenameEpisode {
        id: u32,
        /// The episode's number.
        episode: u64,
        name: String,
    },
    NoteEpisode {
        id: u32,
        /// The episode's number.
        episode: u64,
        /// Empty takes its note away.
        note: String,
    },
    DeleteEpisode {
        id: u32,
        episode: u64,
    },
    Gains {
        id: u32,
        motor: String,
    },
    SetGains {
        id: u32,
        motor: String,
        p: f64,
        i: f64,
        d: f64,
    },
    Step {
        id: u32,
        motor: String,
        rpm: f64,
        /// How long to hold the speed.
        seconds: f64,
    },
    AutoTune {
        id: u32,
        motor: String,
    },
    Agents {
        id: u32,
    },
    Calls {
        id: u32,
        t0_ns: String,
        t1_ns: String,
        #[serde(default = "default_log_limit")]
        limit: usize,
    },
    Decide {
        id: u32,
        /// The call the operator was asked about.
        call: u64,
        allow: bool,
    },
    Rule {
        id: u32,
        group: Group,
        rule: Rule,
    },
    /// Lets agents move again after the operator's Stop held them.
    AllowAgents {
        id: u32,
    },
    ShellOpen {
        id: u32,
        /// The machine's shell service to open it through.
        service: String,
        cols: u16,
        rows: u16,
    },
    ShellWrite {
        id: u32,
        shell: u32,
        data: String,
    },
    ShellResize {
        id: u32,
        shell: u32,
        cols: u16,
        rows: u16,
    },
    ShellRead {
        id: u32,
        shell: u32,
    },
    ShellClose {
        id: u32,
        shell: u32,
    },
    AssistantStart {
        id: u32,
        agent: Agent,
        /// A model the agent's program offers; its own default when left out.
        #[serde(default)]
        model: Option<String>,
    },
    AssistantModels {
        id: u32,
        agent: Agent,
    },
    AssistantModel {
        id: u32,
        conversation: u32,
        model: String,
    },
    AssistantSay {
        id: u32,
        conversation: u32,
        text: String,
    },
    AssistantRead {
        id: u32,
        conversation: u32,
        #[serde(default)]
        after: usize,
    },
    AssistantStop {
        id: u32,
        conversation: u32,
    },
    AssistantClose {
        id: u32,
        conversation: u32,
    },
}

/// The most of what a shell wrote sent back in one reply, about.
const MOST_SHELL_READ: usize = 64 * 1024;

fn default_log_limit() -> usize {
    500
}

/// The most addresses one probe may ask about; the home screen lists at most 24.
const MOST_PROBED: usize = 64;

/// `path` with a leading `~/` read as the home folder, as a person types it.
fn expand_home(path: &str) -> std::path::PathBuf {
    let path = path.trim();
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => std::path::PathBuf::from(path),
    }
}

impl Request {
    /// Whether answering may take as long as a move does. Such a request must not hold
    /// up the ones after it, least of all a stop.
    pub(crate) fn runs_long(&self) -> bool {
        // Starting a machine waits for the one before to let go of its port, and saving
        // a configuration may start it again.
        // Listing and keeping recordings read and move files.
        matches!(
            self,
            Self::Control { .. }
                | Self::DoCommand { .. }
                | Self::Image { .. }
                // Waits for a picture, then finds the board in it.
                | Self::Board { .. }
                // Solve for a camera, which takes milliseconds to tens of them.
                | Self::Calibrate { .. }
                | Self::PlaceCamera { .. }
                | Self::CameraLens { .. }
                // Asks the camera, and thins what it gives.
                | Self::Cloud { .. }
                // Asks each camera whether it gives clouds.
                | Self::Clouds { .. }
                // Waits its camera's turn, asks the service, and thins what it gives.
                | Self::Segments { .. }
                // Asks each vision service on the machine what it does.
                | Self::Segmenters { .. }
                // Asks each vision service on the machine what it does.
                | Self::Vision { .. }
                | Self::Run { .. }
                | Self::SaveConfig { .. }
                | Self::ChangeConfig { .. }
                | Self::Recordings { .. }
                // Read through every recording that holds the signal.
                | Self::Find { .. }
                | Self::RecordedSignals { .. }
                // Write the alerts down.
                | Self::SetAlert { .. }
                | Self::DeleteAlert { .. }
                | Self::Record { .. }
                | Self::EndRecording { .. }
                | Self::Keep { .. }
                // Write the episodes down.
                | Self::MarkEpisode { .. }
                | Self::EndEpisode { .. }
                | Self::RenameEpisode { .. }
                | Self::NoteEpisode { .. }
                | Self::DeleteEpisode { .. }
                | Self::SetGains { .. }
                | Self::Step { .. }
                | Self::AutoTune { .. }
                // Waits for each address to answer or give up.
                | Self::Probe { .. }
                // Starts each coding agent's program and waits for it to answer.
                | Self::UsageLimits { .. }
                // Waits for the motion service to plan, and for the arm to move.
                | Self::Plan { .. }
                | Self::RunPlan { .. }
                // Thins what a program drew, read from a recording when one is shown.
                | Self::DrawnPoints { .. }
                // Read and write the files of the machines this app made.
                | Self::Machines { .. }
                // Read and write the files the dashboards are kept in.
                | Self::Dashboards { .. }
                | Self::SaveDashboard { .. }
                | Self::DeleteDashboard { .. }
                | Self::ShowDashboard { .. }
                | Self::ImportLayout { .. }
                | Self::ExportLayout { .. }
                | Self::ConfigVersions { .. }
                | Self::ConfigVersion { .. }
                | Self::NewMachine { .. }
                | Self::DeleteMachine { .. }
                // Waits for viam-server to start the shell, and for the shell to write.
                | Self::ShellOpen { .. }
                | Self::ShellRead { .. }
                // Waits for the assistant to say or do something.
                | Self::AssistantRead { .. }
                // Starts the agent's program to ask it which models it offers.
                | Self::AssistantModels { .. }
        )
    }

    /// The id of a request that would change the machine, its configuration, the
    /// agents' rules or the recordings, or `None` for one that only looks.
    ///
    /// Marking, naming and deleting an episode are not among them: an episode is a
    /// note about a stretch of time, made as often while playing a recording back as
    /// live. Beginning and ending one are, since they happen now, on the machine
    /// connected.
    fn changes_something(&self) -> Option<u32> {
        match self {
            Self::Connect { id, .. }
            | Self::PlaceBase { id, .. }
            | Self::Disconnect { id }
            | Self::Control { id, .. }
            | Self::DoCommand { id, .. }
            | Self::RunPlan { id, .. }
            | Self::SetMoveLimit { id, .. }
            | Self::Run { id, .. }
            | Self::Config { id }
            | Self::ConfigVersions { id }
            | Self::ConfigVersion { id, .. }
            | Self::SaveConfig { id, .. }
            | Self::ChangeConfig { id, .. }
            | Self::Decide { id, .. }
            | Self::Rule { id, .. }
            | Self::AllowAgents { id }
            | Self::Record { id, .. }
            | Self::EndRecording { id }
            | Self::Keep { id, .. }
            | Self::SetAlert { id, .. }
            | Self::DeleteAlert { id, .. }
            | Self::BeginEpisode { id, .. }
            | Self::EndEpisode { id }
            | Self::NewMachine { id, .. }
            | Self::DeleteMachine { id, .. }
            | Self::SetGains { id, .. }
            | Self::Step { id, .. }
            | Self::AutoTune { id, .. }
            | Self::ShellOpen { id, .. }
            | Self::ShellWrite { id, .. }
            | Self::ShellResize { id, .. }
            | Self::ShellClose { id, .. }
            // The assistant's tools reach the live machine.
            | Self::AssistantStart { id, .. }
            | Self::AssistantSay { id, .. }
            | Self::AssistantModel { id, .. }
            | Self::ClearDrawings { id } => Some(*id),
            _ => None,
        }
    }
}

/// What a new machine starts with, as it travels.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireParts {
    Simulated,
    None,
}

impl From<WireParts> for Parts {
    fn from(parts: WireParts) -> Self {
        match parts {
            WireParts::Simulated => Self::Simulated,
            WireParts::None => Self::None,
        }
    }
}

/// A kept version of a configuration, as it travels.
#[derive(Serialize)]
struct WireConfigVersion {
    t_ns: String,
    /// `here` when this app saved it, `file` when it was found in the file.
    source: &'static str,
    bytes: u64,
}

impl From<ConfigVersion> for WireConfigVersion {
    fn from(version: ConfigVersion) -> Self {
        Self {
            t_ns: version.t_ns.to_string(),
            source: match version.source {
                disrupt_machine::Source::Here => "here",
                disrupt_machine::Source::File => "file",
            },
            bytes: version.bytes,
        }
    }
}

/// A machine this app made, as it travels.
#[derive(Serialize)]
struct WireMadeMachine {
    name: String,
    config: String,
    address: Option<String>,
    components: Vec<String>,
    problem: Option<String>,
}

impl From<MadeMachine> for WireMadeMachine {
    fn from(machine: MadeMachine) -> Self {
        Self {
            name: machine.name,
            config: machine.config.display().to_string(),
            address: machine.address,
            components: machine.components,
            problem: machine.problem,
        }
    }
}

/// A [`Command`] as it travels, named by `do`.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum WireCommand {
    Stop,
    MotorPower {
        power: f64,
    },
    MotorGoFor {
        rpm: f64,
        revolutions: f64,
    },
    MotorGoTo {
        rpm: f64,
        position: f64,
    },
    MotorRpm {
        rpm: f64,
    },
    ServoMove {
        angle: u32,
    },
    BaseVelocity {
        linear: f64,
        angular: f64,
    },
    BasePower {
        linear: f64,
        angular: f64,
    },
    BaseStraight {
        distance: i64,
        speed: f64,
    },
    BaseSpin {
        angle: f64,
        speed: f64,
    },
    GripperOpen,
    GripperGrab,
    ArmJoints {
        positions: Vec<f64>,
    },
    ArmPose {
        x: f64,
        y: f64,
        z: f64,
        o_x: f64,
        o_y: f64,
        o_z: f64,
        theta: f64,
    },
    GantryMove {
        positions: Vec<f64>,
        speeds: Vec<f64>,
    },
    GantryHome,
    SwitchSet {
        position: u32,
    },
    ButtonPush,
    BoardGpio {
        pin: String,
        high: bool,
    },
    BoardPwm {
        pin: String,
        duty: f64,
    },
    BoardPwmFrequency {
        pin: String,
        hz: u64,
    },
    BoardAnalogWrite {
        pin: String,
        value: i32,
    },
    InputEvent {
        control: String,
        event: String,
        value: f64,
    },
}

impl From<WireCommand> for Command {
    fn from(wire: WireCommand) -> Self {
        match wire {
            WireCommand::Stop => Self::Stop,
            WireCommand::MotorPower { power } => Self::MotorPower { power },
            WireCommand::MotorGoFor { rpm, revolutions } => Self::MotorGoFor { rpm, revolutions },
            WireCommand::MotorGoTo { rpm, position } => Self::MotorGoTo { rpm, position },
            WireCommand::MotorRpm { rpm } => Self::MotorRpm { rpm },
            WireCommand::ServoMove { angle } => Self::ServoMove { angle },
            WireCommand::BaseVelocity { linear, angular } => Self::BaseVelocity { linear, angular },
            WireCommand::BasePower { linear, angular } => Self::BasePower { linear, angular },
            WireCommand::BaseStraight { distance, speed } => Self::BaseStraight { distance, speed },
            WireCommand::BaseSpin { angle, speed } => Self::BaseSpin { angle, speed },
            WireCommand::GripperOpen => Self::GripperOpen,
            WireCommand::GripperGrab => Self::GripperGrab,
            WireCommand::ArmJoints { positions } => Self::ArmJoints { positions },
            WireCommand::ArmPose {
                x,
                y,
                z,
                o_x,
                o_y,
                o_z,
                theta,
            } => Self::ArmPose {
                pose: Pose {
                    x,
                    y,
                    z,
                    o_x,
                    o_y,
                    o_z,
                    theta,
                },
            },
            WireCommand::GantryMove { positions, speeds } => Self::GantryMove { positions, speeds },
            WireCommand::GantryHome => Self::GantryHome,
            WireCommand::SwitchSet { position } => Self::SwitchSet { position },
            WireCommand::ButtonPush => Self::ButtonPush,
            WireCommand::BoardGpio { pin, high } => Self::BoardGpio { pin, high },
            WireCommand::BoardPwm { pin, duty } => Self::BoardPwm { pin, duty },
            WireCommand::BoardPwmFrequency { pin, hz } => Self::BoardPwmFrequency { pin, hz },
            WireCommand::BoardAnalogWrite { pin, value } => Self::BoardAnalogWrite { pin, value },
            WireCommand::InputEvent {
                control,
                event,
                value,
            } => Self::InputEvent {
                control,
                event,
                value,
            },
        }
    }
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

/// One call an agent made, with its times as decimal strings.
#[derive(Serialize)]
struct WireAgentCall {
    call: u64,
    agent: String,
    tool: String,
    words: String,
    arguments: serde_json::Value,
    group: Option<Group>,
    t_start_ns: String,
    t_end_ns: Option<String>,
    state: disrupt_agent::CallState,
    decided_by: disrupt_agent::Decider,
    outcome: String,
    kind: disrupt_agent::CallKind,
    /// The plan the call showed or ran, to fetch with `planned`.
    plan: Option<u64>,
}

/// One motion service told to end its teleop by a stop.
#[derive(Serialize)]
pub(crate) struct WireTeleop {
    service: String,
    /// Why it did not say it had ended its teleop, or null when it did.
    problem: Option<String>,
}

impl From<disrupt_machine::TeleopEnded> for WireTeleop {
    fn from(ended: disrupt_machine::TeleopEnded) -> Self {
        Self {
            service: ended.service,
            problem: ended.problem,
        }
    }
}

impl From<Call> for WireAgentCall {
    fn from(call: Call) -> Self {
        Self {
            call: call.id,
            agent: call.agent,
            tool: call.tool,
            words: call.words,
            arguments: call.arguments,
            group: call.group,
            t_start_ns: call.t_start_ns.to_string(),
            t_end_ns: call.t_end_ns.map(|t| t.to_string()),
            state: call.state,
            decided_by: call.decided_by,
            outcome: call.outcome,
            kind: call.kind,
            plan: call.plan,
        }
    }
}

#[derive(Serialize)]
struct WireActive {
    file: String,
    name: String,
    machine: String,
    started_ns: String,
}

impl From<Active> for WireActive {
    fn from(active: Active) -> Self {
        Self {
            file: active.file,
            name: active.name,
            machine: active.machine,
            started_ns: active.started_ns.to_string(),
        }
    }
}

#[derive(Serialize)]
struct WireStretch {
    t0_ns: String,
    t1_ns: String,
    /// The sample furthest on the side looked for.
    extreme: f64,
}

impl From<Stretch> for WireStretch {
    fn from(stretch: Stretch) -> Self {
        Self {
            t0_ns: stretch.t0_ns.to_string(),
            t1_ns: stretch.t1_ns.to_string(),
            extreme: stretch.extreme,
        }
    }
}

/// The stretches found in one recording.
#[derive(Serialize)]
struct WireFound {
    file: String,
    unit: String,
    /// Oldest first.
    stretches: Vec<WireStretch>,
    /// How many more there were past the limit.
    more: usize,
}

impl From<Found> for WireFound {
    fn from(found: Found) -> Self {
        Self {
            file: found.file,
            unit: found.unit,
            stretches: found.stretches.into_iter().map(Into::into).collect(),
            more: found.more,
        }
    }
}

/// An alert, and since when its signal has been past the value.
#[derive(Serialize)]
struct WireAlert {
    /// Its number.
    alert: u64,
    signal: String,
    side: WireSide,
    value: f64,
    /// Null unless the signal is past the value now.
    since_ns: Option<String>,
}

impl From<Watching> for WireAlert {
    fn from(watching: Watching) -> Self {
        Self {
            alert: watching.alert.id,
            signal: watching.alert.signal,
            side: watching.alert.side.into(),
            value: watching.alert.value,
            since_ns: watching.since_ns.map(|ns| ns.to_string()),
        }
    }
}

#[derive(Serialize)]
struct WireRecordedSignal {
    name: String,
    unit: String,
}

impl From<RecordedSignal> for WireRecordedSignal {
    fn from(signal: RecordedSignal) -> Self {
        Self {
            name: signal.name,
            unit: signal.unit,
        }
    }
}

#[derive(Serialize)]
struct WireEpisode {
    /// Its number.
    episode: u64,
    name: String,
    t0_ns: String,
    t1_ns: String,
    note: String,
    /// `operator`, or the agent that marked it.
    by: String,
}

impl From<Episode> for WireEpisode {
    fn from(episode: Episode) -> Self {
        Self {
            episode: episode.id,
            name: episode.name,
            t0_ns: episode.t0_ns.to_string(),
            t1_ns: episode.t1_ns.to_string(),
            note: episode.note,
            by: episode.by,
        }
    }
}

#[derive(Serialize)]
struct WireOpenEpisode {
    /// The number it will have.
    episode: u64,
    name: String,
    machine: String,
    started_ns: String,
}

impl From<OpenEpisode> for WireOpenEpisode {
    fn from(open: OpenEpisode) -> Self {
        Self {
            episode: open.id,
            name: open.name,
            machine: open.machine,
            started_ns: open.started_ns.to_string(),
        }
    }
}

#[derive(Serialize)]
struct WireListing {
    file: String,
    name: String,
    kept: bool,
    machine: Option<String>,
    t0_ns: Option<String>,
    t1_ns: Option<String>,
    bytes: u64,
    writing: bool,
    problem: Option<String>,
    /// The episodes with any part in it, oldest first.
    episodes: Vec<WireEpisode>,
}

impl From<Listing> for WireListing {
    fn from(listing: Listing) -> Self {
        Self {
            file: listing.file,
            name: listing.name,
            kept: listing.kept,
            machine: listing.machine,
            t0_ns: listing.t0_ns.map(|t| t.to_string()),
            t1_ns: listing.t1_ns.map(|t| t.to_string()),
            bytes: listing.bytes,
            writing: listing.writing,
            problem: listing.problem,
            episodes: listing
                .episodes
                .into_iter()
                .map(WireEpisode::from)
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct WireGains {
    p: f64,
    i: f64,
    d: f64,
}

impl From<Gains> for WireGains {
    fn from(gains: Gains) -> Self {
        Self {
            p: gains.p,
            i: gains.i,
            d: gains.d,
        }
    }
}

/// A step, with times in milliseconds from when the speed was asked for: short enough
/// to be exact as JSON numbers, and what a chart of it needs.
#[derive(Serialize)]
struct WireStep {
    id: u32,
    from_ns: String,
    /// How long the speed was held.
    held_ms: f64,
    target: f64,
    /// `[ms, rpm]` pairs.
    speeds: Vec<[f64; 2]>,
    rise_ms: Option<f64>,
    overshoot: f64,
    settling_ms: Option<f64>,
    steady_error: Option<f64>,
    /// Whether the motor's position was read on the machine by Disrupt's sampler.
    sampled: bool,
}

fn ms(ns: i64) -> f64 {
    ns as f64 / 1e6
}

/// The columns a step's speeds are thinned to, at most two speeds each: more than the
/// Tuning panel's chart is wide.
const STEP_COLUMNS: usize = 400;

fn step_reply(id: u32, run: StepRun) -> Reply {
    let m = run.measures;
    text(&TextReply::Step(WireStep {
        id,
        from_ns: run.from_ns.to_string(),
        held_ms: ms(run.until_ns - run.from_ns),
        target: m.target,
        // The chart is a few hundred pixels wide; a step read a thousand times a second
        // has far more speeds than that.
        speeds: disrupt_engine::step::thin(&run.speeds, STEP_COLUMNS)
            .iter()
            .map(|s| [ms(s.t_ns - run.from_ns), s.value])
            .collect(),
        rise_ms: m.rise_ns.map(ms),
        overshoot: m.overshoot,
        settling_ms: m.settling_ns.map(ms),
        steady_error: m.steady_error,
        sampled: run.sampled,
    }))
}

fn gains_reply(id: u32, motor: String, gains: Option<Gains>) -> Reply {
    text(&TextReply::Gains {
        id,
        motor,
        gains: gains.map(WireGains::from),
    })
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
    /// The model that drives it, when the configuration can be read.
    model: Option<String>,
    /// For an arm, how a run keeps to the speed limit (`disrupt_machine::Pacing`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pacing: Option<disrupt_machine::Pacing>,
    /// For an arm, whether its driver refuses every move.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    read_only: bool,
}

/// A viam-server this app started. See `disrupt_machine::RunStatus`.
#[derive(Serialize)]
struct WireRun {
    config: String,
    running: bool,
    exit: Option<String>,
}

/// What Disrupt's access service on the machine serves, as it travels.
#[derive(Serialize)]
struct WireAccess {
    service: String,
    log_file: Option<String>,
    log_problem: Option<String>,
    config_file: Option<String>,
    config_problem: Option<String>,
    editable: bool,
    edit_problem: Option<String>,
}

impl From<disrupt_machine::Access> for WireAccess {
    fn from(access: disrupt_machine::Access) -> Self {
        Self {
            service: access.service,
            log_file: access.log_file,
            log_problem: access.log_problem,
            config_file: access.config_file,
            config_problem: access.config_problem,
            editable: access.editable,
            edit_problem: access.edit_problem,
        }
    }
}

/// What Disrupt's sampler on the machine reads, as it travels.
#[derive(Serialize)]
struct WireSampling {
    service: String,
    components: Vec<String>,
    rate_hz: u32,
    dropped: u64,
}

impl From<disrupt_machine::Sampling> for WireSampling {
    fn from(sampling: disrupt_machine::Sampling) -> Self {
        Self {
            service: sampling.service,
            components: sampling.components,
            rate_hz: sampling.rate_hz,
            dropped: sampling.dropped,
        }
    }
}

/// How each part of the machine stands, as it travels. See `disrupt_machine::Health`.
#[derive(Serialize)]
struct WireHealth {
    starting: bool,
    parts: Vec<WirePartHealth>,
    modules: Vec<WireModuleHealth>,
}

#[derive(Serialize)]
struct WirePartHealth {
    api: String,
    name: String,
    /// `unconfigured`, `configuring`, `ready`, `removing` or `unhealthy`.
    state: &'static str,
    error: Option<String>,
    since_ns: Option<String>,
}

#[derive(Serialize)]
struct WireModuleHealth {
    name: String,
    /// `pending`, `starting`, `ready`, `unhealthy` or `closing`.
    state: &'static str,
    error: Option<String>,
    failures: u32,
    restarts: u32,
    since_ns: Option<String>,
}

impl From<Health> for WireHealth {
    fn from(health: Health) -> Self {
        Self {
            starting: health.starting,
            parts: health
                .parts
                .into_iter()
                .map(|part| WirePartHealth {
                    api: part.name.api,
                    name: part.name.name,
                    state: match part.state {
                        PartState::Unconfigured => "unconfigured",
                        PartState::Configuring => "configuring",
                        PartState::Ready => "ready",
                        PartState::Removing => "removing",
                        PartState::Unhealthy => "unhealthy",
                    },
                    error: part.error,
                    since_ns: part.since_ns.map(|t| t.to_string()),
                })
                .collect(),
            modules: health
                .modules
                .into_iter()
                .map(|module| WireModuleHealth {
                    name: module.name,
                    state: match module.state {
                        ModuleState::Pending => "pending",
                        ModuleState::Starting => "starting",
                        ModuleState::Ready => "ready",
                        ModuleState::Unhealthy => "unhealthy",
                        ModuleState::Closing => "closing",
                    },
                    error: module.error,
                    failures: module.failures,
                    restarts: module.restarts,
                    since_ns: module.since_ns.map(|t| t.to_string()),
                })
                .collect(),
        }
    }
}

/// One change in the machine's health, its time as a decimal string. A part has its
/// kind in `api`; a module has none.
#[derive(Serialize)]
struct WireHealthChange {
    t_ns: String,
    api: Option<String>,
    name: String,
    /// `failed`, `recovered` or `restarted`.
    change: &'static str,
    error: Option<String>,
}

impl From<HealthChange> for WireHealthChange {
    fn from(change: HealthChange) -> Self {
        let (api, name) = match change.subject {
            Subject::Part(part) => (Some(part.api), part.name),
            Subject::Module(module) => (None, module),
        };
        Self {
            t_ns: change.t_ns.to_string(),
            api,
            name,
            change: match change.change {
                Change::Failed => "failed",
                Change::Recovered => "recovered",
                Change::Restarted => "restarted",
            },
            error: change.error,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WireLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl From<WireLevel> for Level {
    fn from(level: WireLevel) -> Self {
        match level {
            WireLevel::Debug => Self::Debug,
            WireLevel::Info => Self::Info,
            WireLevel::Warn => Self::Warn,
            WireLevel::Error => Self::Error,
        }
    }
}

/// One log entry, its time as a decimal string. See `disrupt_machine::LogEntry`.
#[derive(Serialize)]
struct WireLogEntry {
    t_ns: String,
    level: WireLevel,
    logger: String,
    caller: String,
    message: String,
    fields: Option<String>,
}

impl From<LogEntry> for WireLogEntry {
    fn from(entry: LogEntry) -> Self {
        Self {
            t_ns: entry.t_ns.to_string(),
            level: match entry.level {
                Level::Debug => WireLevel::Debug,
                Level::Info => WireLevel::Info,
                Level::Warn => WireLevel::Warn,
                Level::Error => WireLevel::Error,
            },
            logger: entry.logger,
            caller: entry.caller,
            message: entry.message,
            fields: entry.fields,
        }
    }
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
            .map(|r| {
                let arm = r.api == "rdk:component:arm";
                WireResource {
                    pacing: arm.then(|| disrupt_machine::pacing(r.model.as_deref())),
                    read_only: arm && disrupt_machine::read_only(r.model.as_deref()),
                    api: r.api,
                    name: r.name,
                    plotted: r.plotted,
                    problem: r.problem,
                    model: r.model,
                }
            })
            .collect(),
        run: status.run.map(|run| WireRun {
            config: run.config.display().to_string(),
            running: run.running,
            exit: run.exit,
        }),
        access: status.access.map(WireAccess::from),
        sampling: status.sampling.map(WireSampling::from),
        health: status.health.map(WireHealth::from),
        frames: status.frames.map(|seen| WireFrames {
            frames: seen.frames,
            revision: seen.revision,
            bases: seen.bases,
            sources: seen.sources,
        }),
    }
}

/// How many parts of the machine have a frame, and which reading of its frame system
/// that is, as it travels.
#[derive(Serialize)]
struct WireFrames {
    frames: usize,
    revision: u64,
    /// Each base with a frame, what places it and why.
    bases: Vec<disrupt_machine::BasePlacing>,
    /// What can place a base.
    sources: Vec<String>,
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
        run: Option<WireRun>,
        access: Option<WireAccess>,
        sampling: Option<WireSampling>,
        health: Option<WireHealth>,
        frames: Option<WireFrames>,
    },
    Logs {
        id: u32,
        entries: Vec<WireLogEntry>,
        /// How many entries the window holds in all, of which the newest were sent.
        total: usize,
    },
    HealthChanges {
        id: u32,
        changes: Vec<WireHealthChange>,
        /// How many changes the window holds in all, of which the newest were sent.
        total: usize,
    },
    Probed {
        id: u32,
        /// Whether each address asked about answered, in the order asked.
        up: Vec<bool>,
    },
    UsageLimits {
        id: u32,
        /// Each coding agent's limits, Claude Code's then Codex's.
        agents: Vec<Usage>,
    },
    Config {
        id: u32,
        path: String,
        text: String,
    },
    ConfigSaved {
        id: u32,
    },
    ConfigChanged {
        id: u32,
        /// The configuration as it was read.
        before: String,
        /// And with the changes made.
        after: String,
        /// Whether it was saved.
        saved: bool,
    },
    ConfigVersions {
        id: u32,
        /// Whether versions are kept at all.
        kept: bool,
        /// Newest first.
        versions: Vec<WireConfigVersion>,
    },
    ConfigVersion {
        id: u32,
        t_ns: String,
        text: String,
    },
    Machines {
        id: u32,
        /// Where they are kept, or null when this app keeps none.
        folder: Option<String>,
        /// By name.
        machines: Vec<WireMadeMachine>,
    },
    Made {
        id: u32,
        machine: WireMadeMachine,
    },
    Dashboards {
        id: u32,
        /// Whether this app keeps dashboards at all.
        kept: bool,
        /// Changes whenever any machine's dashboards do.
        revision: u64,
        /// The id of the one shown.
        shown: Option<String>,
        /// In the order they were made; null when unchanged since the revision asked.
        dashboards: Option<Vec<Dashboard>>,
    },
    /// A layout imported: the source's dashboards as a `dashboards` reply gives them, and
    /// what of the layout the new one does not show.
    Imported {
        id: u32,
        kept: bool,
        revision: u64,
        shown: Option<String>,
        dashboards: Vec<Dashboard>,
        /// In words, in the order met in the file.
        unshown: Vec<String>,
    },
    /// A dashboard as a Foxglove layout.
    Layout {
        id: u32,
        /// The layout file's text.
        text: String,
    },
    /// A component's answer to a `do_command`.
    CommandResult {
        id: u32,
        result: serde_json::Value,
    },
    Stopped {
        id: u32,
        /// Every motion service told to end its teleop, and why one did not.
        teleop: Vec<WireTeleop>,
    },
    Controlled {
        id: u32,
        /// After a grab: whether the gripper is holding something. Null otherwise.
        holding: Option<bool>,
    },
    Agents {
        id: u32,
        /// How many agents are connected now.
        connected: usize,
        policy: disrupt_agent::Policy,
        /// Calls waiting for the operator, oldest first.
        asking: Vec<WireAgentCall>,
        /// When the operator's Stop began holding agents' moves, as a decimal string,
        /// or null when agents may move within the rules.
        held_since_ns: Option<String>,
        command: Option<String>,
        problem: Option<String>,
    },
    Calls {
        id: u32,
        calls: Vec<WireAgentCall>,
        /// How many calls the window holds in all, of which the newest were sent.
        total: usize,
    },
    Decided {
        id: u32,
        /// False when nothing was waiting: the call had already been answered, or had
        /// given up.
        found: bool,
    },
    Recording {
        id: u32,
        /// Where recordings are kept, or null when recording is turned off.
        folder: Option<String>,
        /// The recording made on its own while a machine is connected.
        auto: Option<WireActive>,
        /// The recording the operator started.
        named: Option<WireActive>,
        /// Why the last recording stopped early.
        problem: Option<String>,
        /// The episode begun and not yet ended.
        episode: Option<WireOpenEpisode>,
    },
    Episodes {
        id: u32,
        /// Oldest first.
        episodes: Vec<WireEpisode>,
        /// The one begun and not yet ended, when it is of the machine shown.
        open: Option<WireOpenEpisode>,
    },
    Episode {
        id: u32,
        episode: WireEpisode,
    },
    EpisodeDeleted {
        id: u32,
    },
    Recordings {
        id: u32,
        /// Newest first.
        files: Vec<WireListing>,
    },
    Kept {
        id: u32,
        /// Its name now.
        file: String,
    },
    Cameras {
        id: u32,
        /// By name.
        cameras: Vec<String>,
    },
    Clouds {
        id: u32,
        /// By name.
        cameras: Vec<String>,
    },
    Found {
        id: u32,
        /// The recordings with at least one stretch, newest first.
        recordings: Vec<WireFound>,
        /// How many recordings hold the signal and were read through.
        searched: usize,
        /// How many are being written, and are searched once they end.
        writing: usize,
        /// How many could not be searched: unfinished or unreadable.
        unread: usize,
    },
    RecordedSignals {
        id: u32,
        /// By name.
        signals: Vec<WireRecordedSignal>,
    },
    Alerts {
        id: u32,
        /// Oldest first.
        alerts: Vec<WireAlert>,
    },
    Alert {
        id: u32,
        alert: WireAlert,
    },
    AlertDeleted {
        id: u32,
    },
    Gains {
        id: u32,
        motor: String,
        /// Null when the motor has no control loop.
        gains: Option<WireGains>,
    },
    Step(WireStep),
    ShellOpened {
        id: u32,
        /// The number every other request about it names it by.
        shell: u32,
    },
    ShellWritten {
        id: u32,
    },
    ShellResized {
        id: u32,
    },
    ShellOutput {
        id: u32,
        /// What the shell wrote, escape sequences and all.
        data: String,
        /// How it ended, once it has; null while it runs.
        ended: Option<String>,
    },
    ShellClosed {
        id: u32,
    },
    AssistantStarted {
        id: u32,
        /// The number every other request about it names it by.
        conversation: u32,
    },
    AssistantModels {
        id: u32,
        agent: Agent,
        models: Vec<disrupt_assistant::Model>,
    },
    AssistantModelSet {
        id: u32,
    },
    AssistantSaid {
        id: u32,
    },
    AssistantEvents {
        id: u32,
        events: Vec<disrupt_assistant::Event>,
        /// Where to read from next.
        next: usize,
    },
    AssistantStopped {
        id: u32,
    },
    AssistantClosed {
        id: u32,
    },
    Error {
        /// The request id, when the request got far enough to have one.
        id: Option<u32>,
        message: String,
        /// For a command known to drop a robot, sent unconfirmed: what it does, to put
        /// to the person before sending it again confirmed.
        #[serde(skip_serializing_if = "Option::is_none")]
        confirm: Option<String>,
    },
}

fn text(reply: &TextReply) -> Reply {
    // These types hold only strings, integers and floats; serde_json writes a float
    // that is not finite as null rather than failing, so this cannot fail.
    Reply::Text(serde_json::to_string(reply).unwrap_or_else(|_| {
        r#"{"type":"error","id":null,"message":"reply serialisation failed"}"#.to_owned()
    }))
}

pub(crate) fn error(id: Option<u32>, message: impl Into<String>) -> Reply {
    text(&TextReply::Error {
        id,
        message: message.into(),
        confirm: None,
    })
}

/// The error reply for a command that failed: one that needs confirming says what it
/// does, so the page can ask.
fn command_error(id: u32, e: &MachineError) -> Reply {
    text(&TextReply::Error {
        id: Some(id),
        message: e.to_string(),
        confirm: match e {
            MachineError::NeedsConfirmation { says } => Some(says.clone()),
            _ => None,
        },
    })
}

/// Why a recording played back cannot be calibrated from.
const CALIBRATE_LIVE: &str =
    "a camera is calibrated with its machine connected, not from a recording played back";

/// Reads one request, or says why it cannot be read.
pub(crate) fn parse(request_json: &str) -> Result<Request, Reply> {
    serde_json::from_str::<Request>(request_json)
        .map_err(|e| error(None, format!("malformed request: {e}")))
}

/// Answers one request. Never fails: problems come back as an error reply.
#[cfg(test)]
pub(crate) async fn handle(link: &Link, request_json: &str) -> Reply {
    match parse(request_json) {
        Ok(request) => answer(link, &View::Live(Live::new(&link.connector)), request).await,
        Err(reply) => reply,
    }
}

/// Starts answering a request that [runs long](Request::runs_long), for running on a
/// task of its own. A command to a component takes its place among stops here, in the
/// order requests arrived, rather than whenever its task first runs: a stop asked for
/// after it must end it.
pub(crate) fn start(
    link: &Arc<Link>,
    view: &View,
    request: Request,
) -> Pin<Box<dyn Future<Output = Reply> + Send>> {
    if let Some(reply) = refused(view, &request) {
        return Box::pin(async move { reply });
    }
    match (view, request) {
        (
            View::Live(_),
            Request::Control {
                id,
                component,
                command,
                confirmed,
            },
        ) => {
            let command = Command::from(command);
            link.recordings.command(&component, &command);
            let running = link
                .connector
                .command_confirmed(&component, &command, confirmed);
            Box::pin(async move { controlled(id, running.await) })
        }
        (
            View::Live(_),
            Request::DoCommand {
                id,
                component,
                command,
                confirmed,
            },
        ) => {
            link.recordings.do_command(&component, &command);
            let running = link
                .connector
                .do_command_confirmed(&component, &command, confirmed);
            Box::pin(async move { command_result(id, running.await) })
        }
        // A picture of a moment past is looked up in `answer`; this one is waited for.
        (
            View::Live(_),
            Request::Image {
                id,
                component,
                source,
                at_ns: None,
                vision,
                after_ns,
            },
        ) => {
            let after_ns = match after_ns.as_deref().map(str::parse::<i64>).transpose() {
                Ok(after_ns) => after_ns,
                Err(_) => {
                    return Box::pin(async move {
                        error(Some(id), "after_ns must be an integer in a string")
                    });
                }
            };
            let waiting = link.connector.next_picture(
                &component,
                source.as_deref(),
                after_ns,
                vision.as_deref(),
            );
            Box::pin(async move { live_picture(id, waiting.await) })
        }
        (View::Live(_), Request::Vision { id, camera }) => {
            let asking = link.connector.vision_services();
            Box::pin(async move { crate::vision::services_reply(id, &camera, asking.await) })
        }
        (
            View::Live(_),
            Request::Step {
                id,
                motor,
                rpm,
                seconds,
            },
        ) => {
            // Marked now, so a stop asked for after this request ends the step.
            let mark = link.connector.mark_stops(&motor);
            let link = Arc::clone(link);
            Box::pin(async move {
                let Ok(hold) = std::time::Duration::try_from_secs_f64(seconds) else {
                    return error(Some(id), "seconds must be a number of seconds");
                };
                link.recordings.command(&motor, &Command::MotorRpm { rpm });
                match link.connector.step_marked(mark, &motor, rpm, hold).await {
                    Ok(run) => step_reply(id, run),
                    Err(e) => error(Some(id), e.to_string()),
                }
            })
        }
        (
            View::Live(Live { shells, .. }),
            Request::ShellOpen {
                id,
                service,
                cols,
                rows,
            },
        ) => {
            let opening = link.connector.open_shell(&service, TermSize { cols, rows });
            let shells = shells.clone();
            Box::pin(async move {
                match opening.await {
                    Ok(shell) => match shells.add(shell) {
                        Some(shell) => text(&TextReply::ShellOpened { id, shell }),
                        None => error(
                            Some(id),
                            format!("at most {MOST_SHELLS} shells can be open at once"),
                        ),
                    },
                    Err(e) => error(Some(id), e.to_string()),
                }
            })
        }
        (
            View::Live(Live { assistants, .. }),
            Request::AssistantRead {
                id,
                conversation,
                after,
            },
        ) => {
            let found = assistants.get(conversation);
            Box::pin(async move {
                let Some(found) = found else {
                    return no_conversation(id, conversation);
                };
                let read = found.read(after).await;
                text(&TextReply::AssistantEvents {
                    id,
                    events: read.events,
                    next: read.next,
                })
            })
        }
        (View::Live(Live { shells, .. }), Request::ShellRead { id, shell }) => {
            let shells = shells.clone();
            Box::pin(async move {
                let Some(open) = shells.get(shell) else {
                    return no_shell(id, shell);
                };
                let read = open.read(MOST_SHELL_READ).await;
                if read.ended.is_some() {
                    shells.remove(shell);
                }
                text(&TextReply::ShellOutput {
                    id,
                    data: read.text,
                    ended: read.ended,
                })
            })
        }
        (view, request) => {
            let link = Arc::clone(link);
            let view = view.clone();
            Box::pin(async move { answer(&link, &view, request).await })
        }
    }
}

fn no_conversation(id: u32, conversation: u32) -> Reply {
    error(Some(id), format!("no conversation {conversation} is going"))
}

/// The conversations this connection has going, which a recording's has none of.
fn assistants(view: &View) -> Option<&Assistants> {
    match view {
        View::Live(Live { assistants, .. }) => Some(assistants),
        View::Recording(_) => None,
    }
}

fn no_shell(id: u32, shell: u32) -> Reply {
    error(Some(id), format!("no shell {shell} is open"))
}

/// The shell numbered `shell` this connection has open, if any.
fn open_shell(view: &View, shell: u32) -> Option<Arc<disrupt_machine::Shell>> {
    match view {
        View::Live(Live { shells, .. }) => shells.get(shell),
        View::Recording(_) => None,
    }
}

/// The refusal of a request that would change something, on a connection that plays
/// back a recording.
fn refused(view: &View, request: &Request) -> Option<Reply> {
    match view {
        View::Live(_) => None,
        View::Recording(_) => request.changes_something().map(|id| {
            error(
                Some(id),
                "this connection plays back a recording, which cannot be changed",
            )
        }),
    }
}

/// A camera's newest picture, as its loop took it.
fn live_picture(id: u32, picture: Result<KeptPicture, MachineError>) -> Reply {
    match picture {
        Ok(kept) => Reply::Binary(encode_seen_picture(
            id,
            kept.t_ns,
            &kept.image,
            kept.sources.iter().map(String::as_str).collect(),
            kept.seen.as_ref(),
        )),
        Err(e) => error(Some(id), e.to_string()),
    }
}

/// The kind of resource a camera is.
const CAMERA_API: &str = "rdk:component:camera";

/// The newest picture `camera` took at or before `at_ns` that the machine connection
/// still keeps.
fn kept_picture(
    connector: &Connector,
    id: u32,
    camera: &str,
    source: Option<&str>,
    at_ns: &str,
) -> Reply {
    let Ok(at_ns) = at_ns.parse::<i64>() else {
        return error(Some(id), "at_ns must be an integer in a string");
    };
    match connector.picture_at(camera, source, at_ns) {
        Some(kept) => Reply::Binary(encode_seen_picture(
            id,
            kept.t_ns,
            &kept.image,
            kept.sources.iter().map(String::as_str).collect(),
            kept.seen.as_ref(),
        )),
        None => error(
            Some(id),
            no_picture_kept(camera, connector.every_camera_taken()),
        ),
    }
}

/// Why there is no picture of `camera` at a moment past, when every camera is taken
/// whether shown or not (`every_camera_taken`) or only while something wants it.
fn no_picture_kept(camera: &str, every_camera_taken: bool) -> String {
    if every_camera_taken {
        format!(
            "no picture {camera} took by then is kept: pictures are kept from connecting, the newest {} MB",
            PICTURE_MEMORY / (1024 * 1024)
        )
    } else {
        format!(
            "no picture {camera} took by then is kept: across a network a camera is taken only while it is shown or a recording by hand is on"
        )
    }
}

/// The picture `camera` took at or before `at_ns` in a recording, or at its end.
async fn replayed_picture(
    replay: Arc<Replay>,
    id: u32,
    camera: String,
    source: Option<String>,
    at_ns: Option<String>,
) -> Reply {
    let at_ns = match at_ns {
        None => replay.span().map_or(0, |(_, end)| end),
        Some(raw) => match raw.parse::<i64>() {
            Ok(at_ns) => at_ns,
            Err(_) => return error(Some(id), "at_ns must be an integer in a string"),
        },
    };
    let name = camera.clone();
    let found =
        tokio::task::spawn_blocking(move || replay.picture(&camera, source.as_deref(), at_ns))
            .await;
    match found {
        Ok(Ok(Some(found))) => Reply::Binary(encode_seen_picture(
            id,
            found.t_ns,
            &found.image,
            found.sources.iter().map(String::as_str).collect(),
            found.seen.as_ref(),
        )),
        Ok(Ok(None)) => error(Some(id), format!("{name} had taken no picture by then")),
        Ok(Err(e)) => error(Some(id), e.to_string()),
        Err(_) => error(Some(id), "picture task failed"),
    }
}

fn recording_reply(id: u32, recordings: &Recordings) -> Reply {
    let status = recordings.status();
    text(&TextReply::Recording {
        id,
        folder: status.folder.map(|folder| folder.display().to_string()),
        auto: status.auto.map(WireActive::from),
        named: status.named.map(WireActive::from),
        problem: status.problem,
        episode: status.episode.map(WireOpenEpisode::from),
    })
}

/// The machine a connection shows, whose episodes it sees and marks: the one
/// connected, or the one a recording is of.
fn machine_shown(view: &View, connector: &Connector) -> Option<String> {
    match view {
        View::Live(_) => disrupt_recorder::Machine::address(connector),
        View::Recording(replay) => Some(replay.machine().to_owned()),
    }
}

fn episode_reply(id: u32, episode: Episode) -> Reply {
    text(&TextReply::Episode {
        id,
        episode: episode.into(),
    })
}

fn found_reply(id: u32, search: Search) -> Reply {
    text(&TextReply::Found {
        id,
        recordings: search.found.into_iter().map(Into::into).collect(),
        searched: search.searched,
        writing: search.writing,
        unread: search.unread,
    })
}

/// Runs `work`, which reads or writes files, off the async threads, and makes its
/// answer a reply.
async fn on_files<T: Send + 'static>(
    id: u32,
    recordings: &Arc<Recordings>,
    work: impl FnOnce(&Recordings) -> Result<T, disrupt_recorder::RecordError> + Send + 'static,
    reply: impl FnOnce(T) -> Reply,
) -> Reply {
    let recordings = Arc::clone(recordings);
    match tokio::task::spawn_blocking(move || work(&recordings)).await {
        Ok(Ok(done)) => reply(done),
        Ok(Err(e)) => error(Some(id), e.to_string()),
        Err(_) => error(Some(id), "recording task failed"),
    }
}

/// Runs `work` on the machines this app made, which reads or writes files, off the
/// async threads, and makes its answer a reply.
async fn on_machines<T: Send + 'static>(
    id: u32,
    machines: &Arc<MadeMachines>,
    work: impl FnOnce(&MadeMachines) -> Result<T, MachineError> + Send + 'static,
    reply: impl FnOnce(T) -> Reply,
) -> Reply {
    let machines = Arc::clone(machines);
    match tokio::task::spawn_blocking(move || work(&machines)).await {
        Ok(Ok(done)) => reply(done),
        Ok(Err(e)) => error(Some(id), e.to_string()),
        Err(_) => error(Some(id), "machine files task failed"),
    }
}

/// Runs `work` on the dashboards, which reads or writes files, off the async threads,
/// and answers with the machine's dashboards as they then are.
async fn on_dashboards(
    id: u32,
    dashboards: &Arc<Dashboards>,
    work: impl FnOnce(&Dashboards) -> Result<Kept, DashboardError> + Send + 'static,
) -> Reply {
    let dashboards = Arc::clone(dashboards);
    let kept = dashboards.folder().is_some();
    // Read before the files, so a change made meanwhile is asked for again.
    let revision = dashboards.revision();
    match tokio::task::spawn_blocking(move || work(&dashboards)).await {
        Ok(Ok(now)) => text(&TextReply::Dashboards {
            id,
            kept,
            revision,
            shown: now.shown,
            dashboards: Some(now.dashboards),
        }),
        Ok(Err(e)) => error(Some(id), e.to_string()),
        Err(_) => error(Some(id), "dashboard files task failed"),
    }
}

/// The machines this app made, as a reply.
fn machines_reply(id: u32, made: &MadeMachines, listed: Vec<MadeMachine>) -> Reply {
    text(&TextReply::Machines {
        id,
        folder: made.folder().map(|folder| folder.display().to_string()),
        machines: listed.into_iter().map(WireMadeMachine::from).collect(),
    })
}

/// The coding agents' usage limits, read for every connection of this app at once:
/// they are the computer's sign-ins, not a machine's.
static USAGE_LIMITS: LazyLock<Limits> = LazyLock::new(Limits::on_this_computer);

fn usage_limits_reply(id: u32, agents: Vec<Usage>) -> Reply {
    text(&TextReply::UsageLimits { id, agents })
}

fn agents_reply(id: u32, agents: &Agents) -> Reply {
    text(&TextReply::Agents {
        id,
        connected: agents.desk.connected(),
        policy: agents.desk.policy(),
        asking: agents
            .desk
            .asking()
            .into_iter()
            .map(WireAgentCall::from)
            .collect(),
        held_since_ns: agents.desk.held_since().map(|t| t.to_string()),
        command: agents.command.clone(),
        problem: agents.problem.clone(),
    })
}

fn command_result(id: u32, result: Result<serde_json::Value, MachineError>) -> Reply {
    match result {
        Ok(result) => text(&TextReply::CommandResult { id, result }),
        Err(e) => command_error(id, &e),
    }
}

fn controlled(id: u32, outcome: Result<Outcome, MachineError>) -> Reply {
    match outcome {
        Ok(Outcome::Done) => text(&TextReply::Controlled { id, holding: None }),
        Ok(Outcome::Grabbed { holding }) => text(&TextReply::Controlled {
            id,
            holding: Some(holding),
        }),
        Err(e) => command_error(id, &e),
    }
}

/// Answers one request that has been read. Never fails: problems come back as an
/// error reply.
pub(crate) async fn answer(link: &Link, view: &View, request: Request) -> Reply {
    if let Some(reply) = refused(view, &request) {
        return reply;
    }
    let Link {
        engine: live,
        connector,
        agents,
        recordings,
        machines,
        drawings: _,
        dashboards,
    } = link;
    let engine = match view {
        View::Live(_) => live,
        View::Recording(replay) => replay.engine(),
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
            // A recording ends where the last thing in it happened, which may be an
            // agent's call or a log entry after its last sample, or in place of any.
            let end_of_recording = match view {
                View::Recording(replay) => replay.span().map(|(_, end)| end.saturating_add(1)),
                View::Live(_) => None,
            };
            let window = match (t1_ns, end_of_recording) {
                (None, Some(t1_ns)) => Window::Range {
                    t0_ns: t1_ns.saturating_sub(span_ns),
                    t1_ns,
                },
                (None, None) => Window::Latest { span_ns },
                (Some(raw), _) => match raw.parse::<i64>() {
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

        Request::Stop { id } => {
            recordings.stop();
            // Stop wins over moves still waiting for the operator, and holds agents'
            // moves until the operator allows them again. Held before the machine is
            // told, so that an agent's move placed after the stop is refused, and one
            // placed before it is stopped by it.
            agents.desk.hold();
            match connector.stop_all().await {
                Ok(stopped) => text(&TextReply::Stopped {
                    id,
                    teleop: stopped.teleop.into_iter().map(WireTeleop::from).collect(),
                }),
                Err(e) => error(Some(id), e.to_string()),
            }
        }

        Request::Control {
            id,
            component,
            command,
            confirmed,
        } => {
            let command = Command::from(command);
            recordings.command(&component, &command);
            controlled(
                id,
                connector
                    .command_confirmed(&component, &command, confirmed)
                    .await,
            )
        }

        Request::DoCommand {
            id,
            component,
            command,
            confirmed,
        } => {
            recordings.do_command(&component, &command);
            command_result(
                id,
                connector
                    .do_command_confirmed(&component, &command, confirmed)
                    .await,
            )
        }

        Request::Image {
            id,
            component,
            source,
            at_ns,
            vision,
            after_ns,
        } => match view {
            View::Live(_) => match at_ns {
                None => {
                    let Ok(after_ns) = after_ns.as_deref().map(str::parse::<i64>).transpose()
                    else {
                        return error(Some(id), "after_ns must be an integer in a string");
                    };
                    live_picture(
                        id,
                        connector
                            .next_picture(
                                &component,
                                source.as_deref(),
                                after_ns,
                                vision.as_deref(),
                            )
                            .await,
                    )
                }
                Some(raw) => kept_picture(connector, id, &component, source.as_deref(), &raw),
            },
            View::Recording(replay) => {
                replayed_picture(Arc::clone(replay), id, component, source, at_ns).await
            }
        },

        Request::Board {
            id,
            camera,
            board,
            after_ns,
        } => match view {
            View::Live(_) => {
                let Ok(after_ns) = after_ns.as_deref().map(str::parse::<i64>).transpose() else {
                    return error(Some(id), "after_ns must be an integer in a string");
                };
                let picture = connector.next_picture(&camera, None, after_ns, None).await;
                crate::calibration::board(id, board, picture).await
            }
            View::Recording(_) => error(Some(id), CALIBRATE_LIVE),
        },
        Request::Calibrate {
            id,
            board,
            width_px,
            height_px,
            pictures,
        } => crate::calibration::calibrate(id, board, width_px, height_px, pictures).await,
        Request::PlaceCamera {
            id,
            board,
            intrinsics,
            distortion,
            sightings,
        } => crate::calibration::place(id, board, intrinsics, distortion, sightings).await,
        Request::CameraLens { id, camera } => match view {
            View::Live(_) => crate::calibration::lens(id, connector, &camera).await,
            View::Recording(_) => error(Some(id), CALIBRATE_LIVE),
        },

        Request::OnScreen { id, cameras } => {
            // A recording played back takes no pictures, so it has nothing to say.
            if let View::Live(live) = view {
                live.viewer.on_screen(cameras);
            }
            Reply::Text(serde_json::json!({ "type": "on_screen", "id": id }).to_string())
        }

        Request::Vision { id, camera } => match view {
            View::Live(_) => {
                crate::vision::services_reply(id, &camera, connector.vision_services().await)
            }
            View::Recording(_) => crate::vision::no_services(id),
        },

        Request::Cameras { id } => text(&TextReply::Cameras {
            id,
            cameras: match view {
                View::Live(_) => {
                    let mut cameras: Vec<String> = connector
                        .status()
                        .resources
                        .into_iter()
                        .filter(|r| r.api == CAMERA_API)
                        .map(|r| r.name)
                        .collect();
                    cameras.sort();
                    cameras
                }
                View::Recording(replay) => replay.cameras(),
            },
        }),

        Request::Frames { id } => crate::scene::frames_reply(id, view, connector),
        Request::Path {
            id,
            signals,
            t0_ns,
            t1_ns,
            points,
        } => crate::scene::path_reply(id, engine, signals, &t0_ns, &t1_ns, points).await,
        Request::PlaceBase {
            id,
            base,
            source,
            automatic,
        } => {
            connector.place_base(&base, (!automatic).then_some(source));
            Reply::Text(serde_json::json!({ "type": "placed_base", "id": id }).to_string())
        }
        Request::Obstacles { id, since, at_ns } => {
            crate::scene::obstacles_reply(id, since, at_ns.as_deref(), view, connector)
        }
        Request::Plan {
            id,
            component,
            goal,
        } => crate::motion::plan(id, view, connector, &component, &goal).await,
        Request::Planned { id, plan } => crate::motion::planned(id, view, connector, plan),
        Request::RecordedPlans { id } => crate::motion::recorded(id, view),
        Request::MoveLimit { id } => crate::motion::limit_reply(id, connector.move_limit()),
        Request::SetMoveLimit { id, speed_deg_s } => {
            crate::motion::limit_reply(id, connector.set_move_limit(speed_deg_s))
        }
        Request::RunPlan {
            id,
            plan,
            speed_deg_s,
        } => {
            let running = connector.run_plan_by(disrupt_machine::OPERATOR, plan, speed_deg_s);
            if let Some(kept) = connector.planned(plan) {
                recordings.ran_plan(&kept);
            }
            crate::motion::ran(id, running.await)
        }
        Request::Drawings { id, since, at_ns } => {
            crate::drawn::drawings_reply(id, since, at_ns.as_deref(), view, link)
        }
        Request::DrawnPoints {
            id,
            uuid,
            points,
            at_ns,
        } => crate::drawn::points_reply(id, &uuid, points, at_ns, view, link).await,
        Request::ClearDrawings { id } => crate::drawn::clear_reply(id, link),
        Request::Cloud {
            id,
            component,
            points,
            at_ns,
        } => {
            let sent = match view {
                View::Live(_) => match at_ns {
                    None => cloud::taken(link, id, &component, points).await,
                    Some(raw) => cloud::kept(connector, id, &component, &raw, points).await,
                },
                View::Recording(replay) => {
                    cloud::replayed(Arc::clone(replay), id, component, at_ns, points).await
                }
            };
            match sent {
                Ok(bytes) => Reply::Binary(bytes),
                Err(message) => error(Some(id), message),
            }
        }

        Request::Segments {
            id,
            camera,
            service,
            points,
            at_ns,
        } => {
            let sent = match (view, at_ns, service) {
                (View::Live(_), Some(raw), _) => {
                    crate::segments::kept(connector, id, &camera, &raw, points).await
                }
                (View::Live(_), None, Some(service)) => {
                    crate::segments::taken(link, id, &camera, &service, points).await
                }
                (View::Live(_), None, None) => {
                    Err("name the vision service to find objects with".to_owned())
                }
                (View::Recording(replay), at_ns, _) => {
                    crate::segments::replayed(Arc::clone(replay), id, camera, at_ns, points).await
                }
            };
            match sent {
                Ok(bytes) => Reply::Binary(bytes),
                Err(message) => error(Some(id), message),
            }
        }

        Request::Segmenters { id } => match view {
            View::Live(_) => crate::segments::segmenters_reply(id, connector.segmenters().await),
            View::Recording(replay) => crate::segments::recorded_segmenters(id, replay.segmented()),
        },

        Request::Clouds { id } => text(&TextReply::Clouds {
            id,
            cameras: match view {
                View::Live(_) => connector.cloud_cameras().await,
                View::Recording(replay) => replay.clouds(),
            },
        }),

        Request::Recording { id } => recording_reply(id, recordings),

        Request::Recordings { id } => {
            on_files(id, recordings, Recordings::list, |files| {
                text(&TextReply::Recordings {
                    id,
                    files: files.into_iter().map(WireListing::from).collect(),
                })
            })
            .await
        }

        Request::Record { id, name } => {
            let reply_from = Arc::clone(recordings);
            on_files(
                id,
                recordings,
                move |recordings| recordings.record(&name),
                move |_| recording_reply(id, &reply_from),
            )
            .await
        }

        Request::EndRecording { id } => {
            let reply_from = Arc::clone(recordings);
            on_files(id, recordings, Recordings::end, move |_| {
                recording_reply(id, &reply_from)
            })
            .await
        }

        Request::Gains { id, motor } => match connector.gains(&motor).await {
            Ok(gains) => gains_reply(id, motor, gains),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::SetGains { id, motor, p, i, d } => {
            let gains = Gains { p, i, d };
            match connector.set_gains(&motor, gains).await {
                Ok(()) => gains_reply(id, motor, Some(gains)),
                Err(e) => error(Some(id), e.to_string()),
            }
        }

        Request::Step {
            id,
            motor,
            rpm,
            seconds,
        } => {
            let Ok(hold) = std::time::Duration::try_from_secs_f64(seconds) else {
                return error(Some(id), "seconds must be a number of seconds");
            };
            recordings.command(&motor, &Command::MotorRpm { rpm });
            match connector.step(&motor, rpm, hold).await {
                Ok(run) => step_reply(id, run),
                Err(e) => error(Some(id), e.to_string()),
            }
        }

        Request::AutoTune { id, motor } => match connector.auto_tune(&motor).await {
            Ok(gains) => gains_reply(id, motor, Some(gains)),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::Keep { id, file } => {
            on_files(
                id,
                recordings,
                move |recordings| recordings.keep(&file),
                |file| text(&TextReply::Kept { id, file }),
            )
            .await
        }

        Request::Find {
            id,
            signal,
            side,
            value,
            limit,
        } => {
            if signal.is_empty() {
                return error(Some(id), "name the signal to look in");
            }
            let wanted = Wanted {
                signal,
                side: side.into(),
                value,
            };
            let limit = limit.clamp(1, MOST_FOUND);
            on_files(
                id,
                recordings,
                move |recordings| recordings.find(&wanted, limit),
                |search| found_reply(id, search),
            )
            .await
        }

        Request::RecordedSignals { id } => {
            on_files(id, recordings, Recordings::recorded_signals, |signals| {
                text(&TextReply::RecordedSignals {
                    id,
                    signals: signals.into_iter().map(Into::into).collect(),
                })
            })
            .await
        }

        Request::Alerts { id } => {
            let alerts = machine_shown(view, connector)
                .map(|machine| recordings.alerts(&machine))
                .unwrap_or_default();
            text(&TextReply::Alerts {
                id,
                alerts: alerts.into_iter().map(Into::into).collect(),
            })
        }

        Request::SetAlert {
            id,
            signal,
            side,
            value,
        } => {
            let machine = machine_shown(view, connector);
            let wanted = Wanted {
                signal,
                side: side.into(),
                value,
            };
            on_files(
                id,
                recordings,
                move |recordings| {
                    let machine = machine.ok_or(disrupt_recorder::RecordError::NoMachine)?;
                    recordings.add_alert(&machine, &wanted)
                },
                |alert| {
                    text(&TextReply::Alert {
                        id,
                        alert: Watching {
                            alert,
                            since_ns: None,
                        }
                        .into(),
                    })
                },
            )
            .await
        }

        Request::DeleteAlert { id, alert } => {
            on_files(
                id,
                recordings,
                move |recordings| recordings.delete_alert(alert),
                |()| text(&TextReply::AlertDeleted { id }),
            )
            .await
        }

        Request::Episodes { id, t0_ns, t1_ns } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            let machine = machine_shown(view, connector);
            let episodes = machine
                .as_deref()
                .map(|machine| recordings.episodes(machine, t0_ns, t1_ns))
                .unwrap_or_default();
            // An episode is begun on the machine connected; a recording has none open.
            let open = match view {
                View::Live(_) => recordings
                    .status()
                    .episode
                    .filter(|open| Some(&open.machine) == machine.as_ref()),
                View::Recording(_) => None,
            };
            text(&TextReply::Episodes {
                id,
                episodes: episodes.into_iter().map(WireEpisode::from).collect(),
                open: open.map(WireOpenEpisode::from),
            })
        }

        Request::MarkEpisode {
            id,
            name,
            t0_ns,
            t1_ns,
        } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            let machine = machine_shown(view, connector);
            on_files(
                id,
                recordings,
                move |recordings| {
                    let machine = machine.ok_or(disrupt_recorder::RecordError::NoMachine)?;
                    recordings.mark_episode(&machine, &name, t0_ns, t1_ns)
                },
                |episode| episode_reply(id, episode),
            )
            .await
        }

        Request::BeginEpisode { id, name } => match recordings.begin_episode(&name) {
            Ok(_) => recording_reply(id, recordings),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::EndEpisode { id } => {
            on_files(id, recordings, Recordings::end_episode, |episode| {
                episode_reply(id, episode)
            })
            .await
        }

        Request::RenameEpisode { id, episode, name } => {
            on_files(
                id,
                recordings,
                move |recordings| recordings.rename_episode(episode, &name),
                |episode| episode_reply(id, episode),
            )
            .await
        }

        Request::NoteEpisode { id, episode, note } => {
            on_files(
                id,
                recordings,
                move |recordings| recordings.note_episode(episode, &note),
                |episode| episode_reply(id, episode),
            )
            .await
        }

        Request::DeleteEpisode { id, episode } => {
            on_files(
                id,
                recordings,
                move |recordings| recordings.delete_episode(episode),
                |()| text(&TextReply::EpisodeDeleted { id }),
            )
            .await
        }

        Request::ConfigVersions { id } => match connector.config_versions().await {
            Ok((kept, versions)) => text(&TextReply::ConfigVersions {
                id,
                kept,
                versions: versions.into_iter().map(WireConfigVersion::from).collect(),
            }),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::ConfigVersion { id, t_ns } => {
            let Ok(at) = t_ns.parse::<i64>() else {
                return error(Some(id), "t_ns must be an integer in a string");
            };
            match connector.config_version(at).await {
                Ok(text_kept) => text(&TextReply::ConfigVersion {
                    id,
                    t_ns,
                    text: text_kept,
                }),
                Err(e) => error(Some(id), e.to_string()),
            }
        }

        Request::Machines { id } => {
            let made = Arc::clone(machines);
            on_machines(id, machines, MadeMachines::list, move |listed| {
                machines_reply(id, &made, listed)
            })
            .await
        }

        Request::Dashboards { id, machine, since } => {
            let revision = dashboards.revision();
            if since == Some(revision) {
                // Unchanged, which shown among them too: nothing to read.
                return text(&TextReply::Dashboards {
                    id,
                    kept: dashboards.folder().is_some(),
                    revision,
                    shown: None,
                    dashboards: None,
                });
            }
            on_dashboards(id, dashboards, move |kept| kept.of(&machine)).await
        }

        Request::SaveDashboard {
            id,
            machine,
            dashboard,
            show,
        } => {
            on_dashboards(id, dashboards, move |kept| {
                kept.save(&machine, dashboard, show)
            })
            .await
        }

        Request::DeleteDashboard {
            id,
            machine,
            dashboard,
        } => {
            on_dashboards(id, dashboards, move |kept| {
                kept.delete(&machine, &dashboard)
            })
            .await
        }

        Request::ShowDashboard {
            id,
            machine,
            dashboard,
        } => on_dashboards(id, dashboards, move |kept| kept.show(&machine, &dashboard)).await,

        Request::ImportLayout {
            id,
            machine,
            dashboard,
            name,
            text: layout,
            show,
        } => {
            let store = Arc::clone(dashboards);
            let kept = store.folder().is_some();
            let revision = store.revision();
            let work =
                move || crate::layouts::import(&store, &machine, &dashboard, &name, layout, show);
            match tokio::task::spawn_blocking(work).await {
                Ok(Ok(imported)) => text(&TextReply::Imported {
                    id,
                    kept,
                    revision,
                    shown: imported.kept.shown,
                    dashboards: imported.kept.dashboards,
                    unshown: imported.unshown,
                }),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(_) => error(Some(id), "dashboard files task failed"),
            }
        }

        Request::ExportLayout {
            id,
            machine,
            dashboard,
        } => {
            let store = Arc::clone(dashboards);
            let work = move || crate::layouts::export(&store, &machine, &dashboard);
            match tokio::task::spawn_blocking(work).await {
                Ok(Ok(layout)) => text(&TextReply::Layout { id, text: layout }),
                Ok(Err(e)) => error(Some(id), e.to_string()),
                Err(_) => error(Some(id), "dashboard files task failed"),
            }
        }

        Request::NewMachine { id, name, parts } => {
            on_machines(
                id,
                machines,
                move |machines| machines.make(&name, parts.into()),
                |machine| {
                    text(&TextReply::Made {
                        id,
                        machine: machine.into(),
                    })
                },
            )
            .await
        }

        Request::DeleteMachine { id, name } => {
            // The machine open now keeps its file: viam-server is running from it.
            let open = connector.status().run.map(|run| run.config);
            let made = Arc::clone(machines);
            on_machines(
                id,
                machines,
                move |machines| {
                    let machine = machines.find(&name)?;
                    if open.as_ref() == Some(&machine.config) {
                        return Err(MachineError::BadName {
                            reason: format!(
                                "{} is open; disconnect from it before deleting it",
                                machine.name
                            ),
                        });
                    }
                    machines.delete(&machine.name)?;
                    machines.list()
                },
                move |listed| machines_reply(id, &made, listed),
            )
            .await
        }

        Request::Run { id, config } => {
            if config.trim().is_empty() {
                return error(Some(id), "a configuration file is needed");
            }
            match connector.run(&expand_home(&config)).await {
                Ok(()) => text(&machine(id, connector.status())),
                Err(e) => error(Some(id), e.to_string()),
            }
        }

        Request::Logs {
            id,
            t0_ns,
            t1_ns,
            limit,
            min_level,
            text: wanted,
        } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            let filter = LogFilter {
                min_level: min_level.map(Level::from),
                text: wanted,
            };
            let (entries, total) = match view {
                View::Live(_) => connector.logs_matching(t0_ns, t1_ns, limit, &filter),
                View::Recording(replay) => replay.logs_matching(t0_ns, t1_ns, limit, &filter),
            };
            text(&TextReply::Logs {
                id,
                entries: entries.into_iter().map(WireLogEntry::from).collect(),
                total,
            })
        }

        Request::HealthChanges {
            id,
            t0_ns,
            t1_ns,
            limit,
        } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            // A recording keeps no health changes, so playing one back shows none.
            let (changes, total) = match view {
                View::Live(_) => connector.health_changes(t0_ns, t1_ns, limit),
                View::Recording(_) => (Vec::new(), 0),
            };
            text(&TextReply::HealthChanges {
                id,
                changes: changes.into_iter().map(WireHealthChange::from).collect(),
                total,
            })
        }

        Request::Probe { id, addresses } => {
            if addresses.len() > MOST_PROBED {
                return error(
                    Some(id),
                    format!("at most {MOST_PROBED} addresses can be asked about at once"),
                );
            }
            let up = futures_util::future::join_all(
                addresses
                    .iter()
                    .map(|address| disrupt_machine::answers(address, ANSWER_WITHIN)),
            )
            .await;
            text(&TextReply::Probed { id, up })
        }

        Request::Agents { id } => agents_reply(id, agents),

        Request::UsageLimits { id } => usage_limits_reply(id, USAGE_LIMITS.read().await),

        Request::Calls {
            id,
            t0_ns,
            t1_ns,
            limit,
        } => {
            let (Ok(t0_ns), Ok(t1_ns)) = (t0_ns.parse::<i64>(), t1_ns.parse::<i64>()) else {
                return error(Some(id), "t0_ns and t1_ns must be integers in strings");
            };
            let (calls, total) = match view {
                View::Live(_) => agents.desk.calls(t0_ns, t1_ns, limit),
                View::Recording(replay) => replay.calls(t0_ns, t1_ns, limit),
            };
            text(&TextReply::Calls {
                id,
                calls: calls.into_iter().map(WireAgentCall::from).collect(),
                total,
            })
        }

        Request::Decide { id, call, allow } => text(&TextReply::Decided {
            id,
            found: agents.desk.decide(call, allow),
        }),

        Request::Rule { id, group, rule } => {
            agents.desk.set_rule(group, rule);
            agents_reply(id, agents)
        }

        Request::AllowAgents { id } => {
            agents.desk.allow_again();
            agents_reply(id, agents)
        }

        Request::ShellWrite { id, shell, data } => match open_shell(view, shell) {
            Some(open) => match open.write(&data) {
                Ok(()) => text(&TextReply::ShellWritten { id }),
                Err(e) => error(Some(id), e.to_string()),
            },
            None => no_shell(id, shell),
        },

        Request::ShellResize {
            id,
            shell,
            cols,
            rows,
        } => match open_shell(view, shell) {
            Some(open) => {
                open.resize(TermSize { cols, rows });
                text(&TextReply::ShellResized { id })
            }
            None => no_shell(id, shell),
        },

        // Kept until a read sees it end, so the renderer reading it learns that it did.
        Request::ShellClose { id, shell } => {
            if let Some(open) = open_shell(view, shell) {
                open.close();
            }
            text(&TextReply::ShellClosed { id })
        }

        Request::AssistantStart { id, agent, model } => match assistants(view) {
            Some(assistants) => match assistants.start(link, agent, model.as_deref()) {
                Ok(conversation) => text(&TextReply::AssistantStarted { id, conversation }),
                Err(message) => error(Some(id), message),
            },
            None => error(Some(id), "a recording has no assistant"),
        },
        Request::AssistantSay {
            id,
            conversation,
            text: said,
        } => match assistants(view).and_then(|a| a.get(conversation)) {
            Some(found) => match found.say(&said) {
                Ok(()) => text(&TextReply::AssistantSaid { id }),
                Err(e) => error(Some(id), e.to_string()),
            },
            None => no_conversation(id, conversation),
        },
        Request::AssistantModels { id, agent } => match disrupt_assistant::models(agent).await {
            Ok(models) => text(&TextReply::AssistantModels { id, agent, models }),
            Err(e) => error(Some(id), e.to_string()),
        },
        Request::AssistantModel {
            id,
            conversation,
            model,
        } => match assistants(view).and_then(|a| a.get(conversation)) {
            Some(found) => match found.set_model(&model) {
                Ok(()) => text(&TextReply::AssistantModelSet { id }),
                Err(e) => error(Some(id), e.to_string()),
            },
            None => no_conversation(id, conversation),
        },
        Request::AssistantStop { id, conversation } => {
            match assistants(view).and_then(|a| a.get(conversation)) {
                Some(found) => {
                    found.stop();
                    text(&TextReply::AssistantStopped { id })
                }
                None => no_conversation(id, conversation),
            }
        }
        Request::AssistantClose { id, conversation } => {
            if let Some(assistants) = assistants(view) {
                assistants.close(conversation);
            }
            text(&TextReply::AssistantClosed { id })
        }
        // Answered by `start` on a live connection; a recording's has no conversations.
        Request::AssistantRead {
            id, conversation, ..
        } => no_conversation(id, conversation),

        // Answered by `start` on a live connection; a recording's has no shells.
        Request::ShellOpen { id, .. } | Request::ShellRead { id, .. } => {
            error(Some(id), "a recording has no shells")
        }

        Request::Config { id } => match connector.config().await {
            Ok((path, config)) => text(&TextReply::Config {
                id,
                path: path.display().to_string(),
                text: config,
            }),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::SaveConfig { id, text: config } => match connector.save_config(&config).await {
            Ok(()) => text(&TextReply::ConfigSaved { id }),
            Err(e) => error(Some(id), e.to_string()),
        },

        Request::ChangeConfig {
            id,
            changes,
            base,
            save,
        } => match connector
            .change_config(&changes, base.as_deref(), save)
            .await
        {
            Ok((before, after)) => text(&TextReply::ConfigChanged {
                id,
                before,
                after,
                saved: save,
            }),
            Err(e) => error(Some(id), e.to_string()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link to `engine` with no machine connected and no agent able to reach it.
    fn link(engine: &Arc<Engine>) -> Link {
        Link {
            engine: Arc::clone(engine),
            connector: Arc::new(Connector::new(
                Arc::clone(engine),
                std::time::Duration::from_secs(1),
            )),
            agents: Agents {
                desk: Arc::new(Desk::default()),
                command: None,
                problem: Some("not served".to_owned()),
            },
            recordings: Arc::new(Recordings::off()),
            machines: Arc::new(MadeMachines::off()),
            drawings: Arc::default(),
            dashboards: Arc::new(Dashboards::off()),
        }
    }

    /// Answers `request` with no machine connected.
    async fn ask(engine: &Arc<Engine>, request: &str) -> Reply {
        handle(&link(engine), request).await
    }

    fn engine() -> Arc<Engine> {
        let engine = Engine::new(100);
        let id = engine.register("motor/current", "A");
        engine
            .append(id, &[0, 10, 20, 30], &[1.0, 5.0, -2.0, 3.0])
            .expect("samples are ordered");
        Arc::new(engine)
    }

    /// A link to `engine` that keeps dashboards in `folder`.
    fn link_keeping_dashboards(engine: &Arc<Engine>, folder: &std::path::Path) -> Link {
        Link {
            dashboards: Arc::new(Dashboards::at(folder)),
            ..link(engine)
        }
    }

    fn reply_json(reply: Reply) -> serde_json::Value {
        match reply {
            Reply::Text(text) => serde_json::from_str(&text).expect("a JSON reply"),
            Reply::Binary(_) => panic!("a text reply"),
        }
    }

    #[tokio::test]
    async fn dashboards_should_say_none_are_kept_without_a_folder() {
        let reply =
            reply_json(ask(&engine(), r#"{"type":"dashboards","id":1,"machine":"m"}"#).await);

        assert_eq!(
            (&reply["kept"], &reply["dashboards"]),
            (&serde_json::json!(false), &serde_json::json!([]))
        );
    }

    #[tokio::test]
    async fn save_dashboard_should_keep_it_and_show_it() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());

        handle(
            &link,
            r#"{"type":"save_dashboard","id":2,"machine":"localhost:8080","dashboard":{"id":"d1","name":"Arm","layout":{"kind":"tabs","active":0,"panels":[{"kind":"scene","id":"s"}]}}}"#,
        )
        .await;
        let reply = reply_json(
            handle(
                &link,
                r#"{"type":"dashboards","id":3,"machine":"localhost:8080"}"#,
            )
            .await,
        );

        assert_eq!(reply["shown"], "d1");
        assert_eq!(
            reply["dashboards"][0]["layout"]["panels"][0]["kind"],
            "scene"
        );
    }

    #[tokio::test]
    async fn import_layout_should_keep_the_layout_as_a_dashboard_and_export_it_back() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());
        let layout =
            r#"{"configById": {"Markdown!m": {"markdown": "Hi"}}, "layout": "Markdown!m"}"#;
        let request = serde_json::json!({"type": "import_layout", "id": 4, "machine":
            "ws://127.0.0.1:8765", "dashboard": "d2", "name": "Bench", "text": layout,
            "show": true});

        let imported = reply_json(handle(&link, &request.to_string()).await);
        let export = serde_json::json!({"type": "export_layout", "id": 5, "machine":
            "ws://127.0.0.1:8765", "dashboard": imported["dashboards"][0]});
        let exported = reply_json(handle(&link, &export.to_string()).await);

        assert_eq!(
            (
                &imported["type"],
                &imported["shown"],
                &imported["unshown"],
                &imported["dashboards"][0]["layout"]["panels"][0]["type"],
                &exported["type"],
                &exported["text"]
            ),
            (
                &serde_json::json!("imported"),
                &serde_json::json!("d2"),
                &serde_json::json!([]),
                &serde_json::json!("Markdown"),
                &serde_json::json!("layout"),
                &serde_json::json!(layout)
            )
        );
    }

    #[tokio::test]
    async fn import_layout_should_say_why_text_is_not_a_layout() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());

        let reply = reply_json(
            handle(
                &link,
                r#"{"type":"import_layout","id":6,"machine":"m","dashboard":"d","name":"x","text":"{\"layout\": 7}"}"#,
            )
            .await,
        );

        assert_eq!(reply["type"], "error");
    }

    #[tokio::test]
    async fn dashboards_should_send_none_when_unchanged_since_the_revision_asked() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());
        let first =
            reply_json(handle(&link, r#"{"type":"dashboards","id":4,"machine":"m"}"#).await);

        let again = reply_json(
            handle(
                &link,
                &format!(
                    r#"{{"type":"dashboards","id":5,"machine":"m","since":{}}}"#,
                    first["revision"]
                ),
            )
            .await,
        );

        assert_eq!(again["dashboards"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn save_dashboard_should_say_what_is_wrong_with_one_it_cannot_show() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());

        let reply = reply_json(
            handle(
                &link,
                r#"{"type":"save_dashboard","id":6,"machine":"m","dashboard":{"id":"d1","name":"Arm","layout":{"kind":"tabs","active":0,"panels":[]}}}"#,
            )
            .await,
        );

        assert_eq!(
            (&reply["type"], &reply["message"]),
            (
                &serde_json::json!("error"),
                &serde_json::json!("a stack of tabs needs at least one panel")
            )
        );
    }

    #[tokio::test]
    async fn delete_and_show_dashboard_should_change_what_is_kept() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let link = link_keeping_dashboards(&engine(), folder.path());
        for id in ["d1", "d2", "d3"] {
            handle(
                &link,
                &format!(
                    r#"{{"type":"save_dashboard","id":7,"machine":"m","dashboard":{{"id":"{id}","name":"{id}","layout":null}}}}"#
                ),
            )
            .await;
        }

        handle(
            &link,
            r#"{"type":"show_dashboard","id":8,"machine":"m","dashboard":"d3"}"#,
        )
        .await;
        let reply = reply_json(
            handle(
                &link,
                r#"{"type":"delete_dashboard","id":9,"machine":"m","dashboard":"d2"}"#,
            )
            .await,
        );

        assert_eq!(reply["shown"], "d3");
        assert_eq!(reply["dashboards"].as_array().map(Vec::len), Some(2));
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
                r#"{"type":"machine","id":4,"state":"idle","address":null,"problem":null,"session":false,"key_id":null,"key_problem":null,"resources":[],"run":null,"access":null,"sampling":null,"health":null,"frames":null}"#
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
            run: None,
            access: None,
            sampling: None,
            health: None,
            frames: None,
        };

        let reply = text(&machine(7, status));

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""key_problem":"refused""#)));
    }

    #[test]
    fn machine_should_say_what_the_access_service_serves() {
        let status = Status {
            state: State::Connected,
            address: Some("pi:8080".to_owned()),
            resources: Vec::new(),
            problem: None,
            session: true,
            key_id: None,
            key_problem: None,
            run: None,
            access: Some(disrupt_machine::Access {
                service: "disrupt".to_owned(),
                log_file: None,
                log_problem: Some("viam-server writes no log file".to_owned()),
                config_file: Some("/etc/viam.json".to_owned()),
                config_problem: None,
                editable: true,
                edit_problem: None,
            }),
            sampling: None,
            health: None,
            frames: None,
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(
                r#""access":{"service":"disrupt","log_file":null,"log_problem":"viam-server writes no log file","config_file":"/etc/viam.json","config_problem":null,"editable":true,"edit_problem":null}"#
            )),
            "{reply:?}"
        );
    }

    #[test]
    fn machine_should_say_what_the_sampler_reads() {
        let status = Status {
            state: State::Connected,
            address: Some("pi:8080".to_owned()),
            resources: Vec::new(),
            problem: None,
            session: true,
            key_id: None,
            key_problem: None,
            run: None,
            access: None,
            sampling: Some(disrupt_machine::Sampling {
                service: "sampler".to_owned(),
                components: vec!["motor1".to_owned()],
                rate_hz: 1000,
                dropped: 3,
            }),
            health: None,
            frames: None,
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(
                r#""sampling":{"service":"sampler","components":["motor1"],"rate_hz":1000,"dropped":3}"#
            )),
            "{reply:?}"
        );
    }

    #[test]
    fn machine_should_say_which_file_a_machine_this_app_started_runs_from() {
        let status = Status {
            state: State::Connected,
            address: Some("localhost:8080".to_owned()),
            resources: Vec::new(),
            problem: None,
            session: true,
            key_id: None,
            key_problem: None,
            run: Some(disrupt_machine::RunStatus {
                config: "/robot/machine.json".into(),
                running: false,
                exit: Some("exit status: 1".to_owned()),
            }),
            access: None,
            sampling: None,
            health: None,
            frames: None,
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(
                r#""run":{"config":"/robot/machine.json","running":false,"exit":"exit status: 1"}"#
            )),
            "{reply:?}"
        );
    }

    #[tokio::test]
    async fn connect_should_reply_at_once_with_the_machine_connecting() {
        let link = link(&engine());

        let reply = handle(
            &link,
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
        let link = link(&engine());
        link.connector.connect("localhost:1", None);

        let reply = handle(&link, r#"{"type":"disconnect","id":3}"#).await;

        assert!(matches!(reply, Reply::Text(json) if json.contains(r#""state":"idle""#)));
    }

    #[tokio::test]
    async fn logs_should_be_empty_for_a_machine_this_app_did_not_start() {
        let reply = ask(
            &engine(),
            r#"{"type":"logs","id":3,"t0_ns":"0","t1_ns":"100"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"logs","id":3,"entries":[],"total":0}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn health_changes_should_be_empty_before_anything_is_connected() {
        let reply = ask(
            &engine(),
            r#"{"type":"health_changes","id":3,"t0_ns":"0","t1_ns":"100"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"health_changes","id":3,"changes":[],"total":0}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn health_changes_should_reject_a_time_that_is_not_an_integer_in_a_string() {
        let reply = ask(
            &engine(),
            r#"{"type":"health_changes","id":3,"t0_ns":"0","t1_ns":"later"}"#,
        )
        .await;

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains("must be integers")),
            "{reply:?}"
        );
    }

    #[test]
    fn health_changes_should_only_look() {
        let request = parse(r#"{"type":"health_changes","id":3,"t0_ns":"0","t1_ns":"1"}"#);

        assert!(request.is_ok_and(|r| !r.runs_long() && r.changes_something().is_none()));
    }

    #[test]
    fn health_change_should_travel_with_a_part_s_kind_and_a_module_without_one() {
        let part = WireHealthChange::from(HealthChange {
            t_ns: 5,
            subject: Subject::Part(disrupt_machine::ResourceName {
                api: "rdk:component:motor".to_owned(),
                name: "motor1".to_owned(),
            }),
            change: Change::Failed,
            error: Some("no encoder".to_owned()),
        });
        let module = WireHealthChange::from(HealthChange {
            t_ns: 6,
            subject: Subject::Module("disrupt".to_owned()),
            change: Change::Restarted,
            error: None,
        });

        assert_eq!(
            serde_json::to_string(&[part, module]).ok().as_deref(),
            Some(
                r#"[{"t_ns":"5","api":"rdk:component:motor","name":"motor1","change":"failed","error":"no encoder"},{"t_ns":"6","api":null,"name":"disrupt","change":"restarted","error":null}]"#
            )
        );
    }

    #[test]
    fn machine_should_say_how_many_parts_have_a_frame() {
        let status = Status {
            frames: Some(disrupt_machine::FramesSeen {
                frames: 5,
                revision: 2,
                bases: Vec::new(),
                sources: Vec::new(),
            }),
            ..link(&engine()).connector.status()
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(r#""frames":{"frames":5,"revision":2,"#)),
            "{reply:?}"
        );
    }

    #[test]
    fn machine_should_say_what_places_each_base_and_why() {
        let status = Status {
            frames: Some(disrupt_machine::FramesSeen {
                frames: 2,
                revision: 4,
                bases: vec![disrupt_machine::BasePlacing {
                    base: "rover".to_owned(),
                    source: Some("odometry".to_owned()),
                    how: disrupt_machine::How::Configuration,
                }],
                sources: vec!["gps".to_owned(), "odometry".to_owned()],
            }),
            ..link(&engine()).connector.status()
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(
                r#""bases":[{"base":"rover","source":"odometry","how":"configuration"}],"sources":["gps","odometry"]"#
            )),
            "{reply:?}"
        );
    }

    #[tokio::test]
    async fn path_should_pair_signals_moment_by_moment_with_gaps_as_null() {
        let engine = engine();
        let x = engine.register("odo/pose/x", "mm");
        let y = engine.register("odo/pose/y", "mm");
        engine.append(x, &[10, 20], &[1.0, 2.0]).expect("x appends");
        engine
            .append(y, &[10, 20], &[5.0, f64::NAN])
            .expect("y appends");
        let request = format!(
            r#"{{"type":"path","id":9,"signals":[{},{}],"t0_ns":"0","t1_ns":"100","points":50}}"#,
            x.0, y.0
        );

        let reply = ask(&engine, &request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"path","id":9,"points":[{"t_ns":"10","values":[1.0,5.0]},{"t_ns":"20","values":[2.0,null]}]}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn path_should_refuse_a_window_that_ends_before_it_starts() {
        let engine = engine();
        let x = engine.register("odo/pose/x", "mm");

        let reply = ask(
            &engine,
            &format!(
                r#"{{"type":"path","id":3,"signals":[{}],"t0_ns":"9","t1_ns":"1","points":5}}"#,
                x.0
            ),
        )
        .await;

        assert!(
            matches!(&reply, Reply::Text(json) if json.starts_with(r#"{"type":"error","id":3"#)),
            "{reply:?}"
        );
    }

    #[test]
    fn no_picture_kept_should_say_a_camera_across_a_network_was_not_taken() {
        assert_eq!(
            no_picture_kept("cam1", false),
            "no picture cam1 took by then is kept: across a network a camera is taken only \
             while it is shown or a recording by hand is on"
        );
    }

    #[test]
    fn no_picture_kept_should_say_how_long_pictures_are_kept_when_all_are_taken() {
        assert_eq!(
            no_picture_kept("cam1", true),
            "no picture cam1 took by then is kept: pictures are kept from connecting, the \
             newest 128 MB"
        );
    }

    #[tokio::test]
    async fn on_screen_should_be_answered_when_live() {
        let reply = ask(
            &engine(),
            r#"{"type":"on_screen","id":14,"cameras":["cam1","cam2"]}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"on_screen","id":14}"#.to_owned())
        );
    }

    #[test]
    fn on_screen_should_need_its_cameras() {
        let refused = parse(r#"{"type":"on_screen","id":14}"#).err();

        assert!(refused.is_some());
    }

    #[tokio::test]
    async fn place_base_should_be_answered_when_live() {
        let reply = ask(
            &engine(),
            r#"{"type":"place_base","id":12,"base":"rover","source":"gps"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"placed_base","id":12}"#.to_owned())
        );
    }

    #[test]
    fn place_base_should_count_as_a_change_a_recording_refuses() {
        let request = parse(r#"{"type":"place_base","id":4,"base":"rover","automatic":true}"#);

        assert!(request.is_ok_and(|r| r.changes_something() == Some(4)));
    }

    #[tokio::test]
    async fn obstacles_should_be_none_when_no_machine_is_connected() {
        let reply = ask(&engine(), r#"{"type":"obstacles","id":55}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"obstacles","id":55,"revision":0,"obstacles":[],"stores":[]}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn obstacles_should_send_none_when_nothing_changed_since_the_revision_given() {
        let reply = ask(&engine(), r#"{"type":"obstacles","id":56,"since":0}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"obstacles","id":56,"revision":0,"obstacles":null,"stores":[]}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn clear_drawings_should_be_a_change_a_recording_refuses() {
        let request = parse(r#"{"type":"clear_drawings","id":68}"#).expect("parses");

        assert_eq!(request.changes_something(), Some(68));
    }

    #[test]
    fn drawn_points_should_be_answered_out_of_order() {
        let request =
            parse(r#"{"type":"drawn_points","id":67,"uuid":"ab","points":10}"#).expect("parses");

        assert!(request.runs_long());
    }

    #[tokio::test]
    async fn drawings_should_say_nothing_is_drawn_and_programs_cannot_draw_when_not_listening() {
        let reply = ask(&engine(), r#"{"type":"drawings","id":66}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"drawings","id":66,"revision":0,"listening":{"state":"off"},"count":0,"entities":[],"cleared_ns":null}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn frames_should_be_null_before_the_frame_system_is_read() {
        let reply = ask(&engine(), r#"{"type":"frames","id":54}"#).await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"frames","id":54,"revision":null,"system":null}"#.to_owned())
        );
    }

    #[test]
    fn machine_should_say_how_each_part_stands() {
        let status = Status {
            state: State::Connected,
            address: Some("pi:8080".to_owned()),
            resources: Vec::new(),
            problem: None,
            session: true,
            key_id: None,
            key_problem: None,
            run: None,
            access: None,
            sampling: None,
            health: Some(Health {
                starting: false,
                parts: vec![disrupt_machine::PartHealth {
                    name: disrupt_machine::ResourceName {
                        api: "rdk:component:motor".to_owned(),
                        name: "motor1".to_owned(),
                    },
                    state: PartState::Unhealthy,
                    error: Some("no encoder".to_owned()),
                    since_ns: Some(1_700_000_000_000_000_000),
                }],
                modules: vec![disrupt_machine::ModuleHealth {
                    name: "disrupt".to_owned(),
                    state: ModuleState::Ready,
                    error: None,
                    failures: 0,
                    restarts: 2,
                    since_ns: None,
                }],
            }),
            frames: None,
        };

        let reply = text(&machine(7, status));

        assert!(
            matches!(&reply, Reply::Text(json) if json.contains(
                r#""health":{"starting":false,"parts":[{"api":"rdk:component:motor","name":"motor1","state":"unhealthy","error":"no encoder","since_ns":"1700000000000000000"}],"modules":[{"name":"disrupt","state":"ready","error":null,"failures":0,"restarts":2,"since_ns":null}]}"#
            )),
            "{reply:?}"
        );
    }

    #[tokio::test]
    async fn logs_should_reject_a_time_that_is_not_an_integer_in_a_string() {
        let reply = ask(
            &engine(),
            r#"{"type":"logs","id":3,"t0_ns":"soon","t1_ns":"100"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":3,"message":"t0_ns and t1_ns must be integers in strings"}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn log_entry_should_travel_with_its_time_as_a_string() {
        let entry = WireLogEntry::from(LogEntry {
            t_ns: 1_794_588_801_586_000_000,
            level: Level::Warn,
            logger: "rdk".to_owned(),
            caller: "a.go:1".to_owned(),
            message: "careful".to_owned(),
            fields: None,
        });

        assert_eq!(
            serde_json::to_string(&entry).expect("serialises"),
            r#"{"t_ns":"1794588801586000000","level":"warn","logger":"rdk","caller":"a.go:1","message":"careful","fields":null}"#
        );
    }

    #[tokio::test]
    async fn run_should_say_why_a_file_cannot_be_run() {
        let reply = ask(
            &engine(),
            r#"{"type":"run","id":4,"config":"/nowhere/machine.json"}"#,
        )
        .await;

        let Reply::Text(json) = reply else {
            panic!("expected text")
        };
        assert!(
            json.contains(r#""id":4"#) && json.contains("cannot read /nowhere/machine.json"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn run_should_ask_for_a_file() {
        let reply = ask(&engine(), r#"{"type":"run","id":4,"config":"  "}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":4,"message":"a configuration file is needed"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn config_should_refuse_a_machine_this_app_did_not_start() {
        let reply = ask(&engine(), r#"{"type":"config","id":5}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":5,"message":"this machine was not started by this app"}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn logs_should_take_a_level_and_text_to_look_for() {
        let request = parse(
            r#"{"type":"logs","id":3,"t0_ns":"0","t1_ns":"1","min_level":"warn","text":"motor"}"#,
        );

        assert!(matches!(
            request,
            Ok(Request::Logs { min_level: Some(WireLevel::Warn), ref text, .. }) if text == "motor"
        ));
    }

    #[test]
    fn logs_should_refuse_a_level_it_does_not_know() {
        let request = parse(r#"{"type":"logs","id":3,"t0_ns":"0","t1_ns":"1","min_level":"loud"}"#);

        assert!(matches!(request, Err(Reply::Text(json)) if json.contains(r#""type":"error""#)));
    }

    #[tokio::test]
    async fn logs_should_be_empty_whatever_is_looked_for_on_a_machine_this_app_did_not_start() {
        let reply = ask(
            &engine(),
            r#"{"type":"logs","id":3,"t0_ns":"0","t1_ns":"100","min_level":"error","text":"x"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"logs","id":3,"entries":[],"total":0}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn probe_should_say_which_addresses_answer_in_the_order_asked() {
        let listening = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let up = listening.local_addr().expect("bound");
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let down = closed.local_addr().expect("bound");
        drop(closed);

        let reply = ask(
            &engine(),
            &format!(r#"{{"type":"probe","id":4,"addresses":["{down}","{up}",""]}}"#),
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"probed","id":4,"up":[false,true,false]}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn probe_should_refuse_more_addresses_than_a_list_can_hold() {
        let addresses = vec![r#""localhost:1""#; MOST_PROBED + 1].join(",");

        let reply = ask(
            &engine(),
            &format!(r#"{{"type":"probe","id":4,"addresses":[{addresses}]}}"#),
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":4,"message":"at most 64 addresses can be asked about at once"}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn usage_limits_should_run_long_and_be_asked_of_a_recording_too() {
        let request = parse(r#"{"type":"usage_limits","id":1}"#);

        assert!(request.as_ref().is_ok_and(Request::runs_long));
        assert!(request.is_ok_and(|r| r.changes_something().is_none()));
    }

    #[test]
    fn assistant_read_should_run_long() {
        let request = parse(r#"{"type":"assistant_read","id":1,"conversation":2,"after":3}"#);

        assert!(request.is_ok_and(|r| r.runs_long()));
    }

    #[test]
    fn assistant_start_and_say_should_be_refused_on_a_recording() {
        for request in [
            r#"{"type":"assistant_start","id":1,"agent":"claude"}"#,
            r#"{"type":"assistant_say","id":1,"conversation":1,"text":"hi"}"#,
        ] {
            assert_eq!(
                parse(request).ok().and_then(|r| r.changes_something()),
                Some(1),
                "{request}"
            );
        }
    }

    #[test]
    fn assistant_start_should_read_either_agent() {
        assert!(parse(r#"{"type":"assistant_start","id":1,"agent":"codex"}"#).is_ok());
        assert!(parse(r#"{"type":"assistant_start","id":1,"agent":"gemini"}"#).is_err());
    }

    #[test]
    fn assistant_events_should_travel_with_each_events_kind() {
        let reply = json(text(&TextReply::AssistantEvents {
            id: 4,
            events: vec![
                disrupt_assistant::Event::Text {
                    text: "Two motors.".into(),
                },
                disrupt_assistant::Event::Done {
                    stopped: false,
                    error: None,
                },
            ],
            next: 6,
        }));

        assert_eq!(
            reply,
            serde_json::json!({
                "type": "assistant_events",
                "id": 4,
                "events": [
                    {"kind": "text", "text": "Two motors."},
                    {"kind": "done", "stopped": false, "error": null},
                ],
                "next": 6,
            })
        );
    }

    #[test]
    fn usage_limits_reply_should_give_each_agents_windows_and_problem() {
        let claude = Usage {
            agent: disrupt_usage_limits::Agent::Claude,
            plan: Some("team".into()),
            windows: vec![disrupt_usage_limits::Window {
                label: "Session".into(),
                used_percent: 42.0,
                resets_ms: Some(1_796_090_399_826),
                length_ms: Some(18_000_000),
            }],
            problem: None,
            checked_ms: 1_796_083_330_034,
        };
        let codex = Usage {
            agent: disrupt_usage_limits::Agent::Codex,
            plan: None,
            windows: Vec::new(),
            problem: Some("Codex is not signed in with ChatGPT, so it has no usage limits".into()),
            checked_ms: 1_796_083_330_034,
        };

        let reply = json(usage_limits_reply(7, vec![claude, codex]));

        assert_eq!(
            reply,
            serde_json::json!({
                "type": "usage_limits",
                "id": 7,
                "agents": [
                    {
                        "agent": "claude",
                        "plan": "team",
                        "windows": [{
                            "label": "Session",
                            "used_percent": 42.0,
                            "resets_ms": 1_796_090_399_826_i64,
                            "length_ms": 18_000_000,
                        }],
                        "problem": null,
                        "checked_ms": 1_796_083_330_034_i64,
                    },
                    {
                        "agent": "codex",
                        "plan": null,
                        "windows": [],
                        "problem": "Codex is not signed in with ChatGPT, so it has no usage limits",
                        "checked_ms": 1_796_083_330_034_i64,
                    },
                ],
            })
        );
    }

    #[test]
    fn probe_should_run_long_so_a_stop_is_not_held_up() {
        let probe = parse(r#"{"type":"probe","id":1,"addresses":[]}"#);

        assert!(probe.is_ok_and(|r| r.runs_long()));
    }

    #[test]
    fn run_and_save_config_should_run_long() {
        let run = parse(r#"{"type":"run","id":1,"config":"/a.json"}"#);
        let save = parse(r#"{"type":"save_config","id":2,"text":"{}"}"#);
        let logs = parse(r#"{"type":"logs","id":3,"t0_ns":"0","t1_ns":"1"}"#);

        assert!(run.is_ok_and(|r| r.runs_long()));
        assert!(save.is_ok_and(|r| r.runs_long()));
        assert!(logs.is_ok_and(|r| !r.runs_long()));
    }

    #[test]
    fn expand_home_should_read_a_tilde_as_the_home_folder() {
        let home = std::env::var("HOME").expect("tests run with a home folder");

        assert_eq!(
            (
                expand_home("~/robot/machine.json"),
                expand_home("/etc/machine.json")
            ),
            (
                std::path::Path::new(&home).join("robot/machine.json"),
                std::path::PathBuf::from("/etc/machine.json")
            )
        );
    }

    #[tokio::test]
    async fn control_should_report_that_nothing_is_connected() {
        let reply = ask(
            &engine(),
            r#"{"type":"control","id":9,"component":"motor1","command":{"do":"motor_power","power":0.5}}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":9,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn control_should_reject_a_command_it_does_not_know() {
        let reply = ask(
            &engine(),
            r#"{"type":"control","id":9,"component":"motor1","command":{"do":"fly"}}"#,
        )
        .await;

        let Reply::Text(json) = reply else {
            panic!("expected text")
        };
        assert!(json.contains("malformed request"), "{json}");
    }

    #[test]
    fn control_should_run_long_and_nothing_else_should() {
        let control = parse(r#"{"type":"control","id":1,"component":"m","command":{"do":"stop"}}"#);
        let stop = parse(r#"{"type":"stop","id":2}"#);

        assert!(control.is_ok_and(|r| r.runs_long()));
        assert!(stop.is_ok_and(|r| !r.runs_long()));
    }

    #[tokio::test]
    async fn do_command_should_report_that_nothing_is_connected() {
        let reply = ask(
            &engine(),
            r#"{"type":"do_command","id":17,"component":"gen1","command":{"ping":1}}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":17,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[test]
    fn do_command_should_run_long() {
        let request = parse(r#"{"type":"do_command","id":1,"component":"g","command":{}}"#);

        assert!(request.is_ok_and(|r| r.runs_long()));
    }

    #[tokio::test]
    async fn image_should_report_that_nothing_is_connected() {
        let reply = ask(&engine(), r#"{"type":"image","id":18,"component":"cam1"}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":18,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn segments_should_report_that_nothing_is_connected() {
        let reply = ask(
            &engine(),
            r#"{"type":"segments","id":70,"camera":"cam1","service":"finder","points":1000}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":70,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn segments_at_a_moment_past_should_say_when_none_are_kept() {
        let reply = ask(
            &engine(),
            r#"{"type":"segments","id":71,"camera":"cam1","points":1000,"at_ns":"5"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":71,"message":"no objects found in cam1 by then are kept: they are kept while the Scene shows them"}"#.to_owned()
            )
        );
    }

    #[test]
    fn segments_should_need_the_points_a_view_can_show() {
        let request = parse(r#"{"type":"segments","id":1,"camera":"cam1","service":"f"}"#);

        assert!(request.is_err());
    }

    #[test]
    fn segments_and_segmenters_should_run_long() {
        let segments =
            parse(r#"{"type":"segments","id":1,"camera":"cam1","service":"f","points":10}"#);
        let segmenters = parse(r#"{"type":"segmenters","id":2}"#);

        assert!(segments.is_ok_and(|r| r.runs_long()));
        assert!(segmenters.is_ok_and(|r| r.runs_long()));
    }

    #[tokio::test]
    async fn segmenters_should_say_when_nothing_is_connected() {
        let reply = ask(&engine(), r#"{"type":"segmenters","id":72}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":72,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn cloud_should_report_that_nothing_is_connected() {
        let reply = ask(
            &engine(),
            r#"{"type":"cloud","id":60,"component":"cam1","points":1000}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":60,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    #[tokio::test]
    async fn cloud_at_a_moment_past_should_say_when_none_is_kept() {
        let reply = ask(
            &engine(),
            r#"{"type":"cloud","id":61,"component":"cam1","points":1000,"at_ns":"5"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":61,"message":"no point cloud cam1 took by then is kept: clouds are kept while a camera's cloud is shown"}"#.to_owned()
            )
        );
    }

    #[test]
    fn cloud_should_need_the_points_a_view_can_show() {
        let request = parse(r#"{"type":"cloud","id":1,"component":"cam1"}"#);

        assert!(request.is_err());
    }

    #[test]
    fn cloud_should_run_long() {
        // A camera can take a while to answer, and thinning a million points is work.
        let request = parse(r#"{"type":"cloud","id":1,"component":"cam1","points":10}"#);

        assert!(request.is_ok_and(|r| r.runs_long()));
    }

    #[tokio::test]
    async fn clouds_should_name_no_cameras_with_no_machine() {
        let reply = ask(&engine(), r#"{"type":"clouds","id":62}"#).await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"clouds","id":62,"cameras":[]}"#.to_owned())
        );
    }

    #[test]
    fn image_should_run_long() {
        // A camera can take a while to answer, and a frame must not wait for it.
        let request = parse(r#"{"type":"image","id":1,"component":"cam1","source":"color"}"#);

        assert!(request.is_ok_and(|r| r.runs_long()));
    }

    #[test]
    fn command_result_should_carry_the_components_answer() {
        let reply = command_result(5, Ok(serde_json::json!({ "pong": 1 })));

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"command_result","id":5,"result":{"pong":1}}"#.to_owned())
        );
    }

    #[test]
    fn a_command_that_drops_a_robot_should_come_back_saying_what_it_does() {
        let says = "Damp makes every motor go limp.".to_owned();
        let needs = || MachineError::NeedsConfirmation { says: says.clone() };

        for reply in [controlled(4, Err(needs())), command_result(4, Err(needs()))] {
            let Reply::Text(json) = reply else {
                panic!("not text");
            };
            let read: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(read["type"], "error");
            assert_eq!(read["confirm"], says.as_str());
        }
        let Reply::Text(json) = controlled(4, Err(MachineError::NotConnected)) else {
            panic!("not text");
        };
        assert!(!json.contains("confirm"), "{json}");
    }

    #[test]
    fn control_and_do_command_should_be_unconfirmed_unless_they_say() {
        let read = |json: &str| match parse(json) {
            Ok(Request::Control { confirmed, .. } | Request::DoCommand { confirmed, .. }) => {
                confirmed
            }
            _ => panic!("{json}"),
        };
        assert!(!read(
            r#"{"type":"control","id":1,"component":"mode","command":{"do":"switch_set","position":1}}"#
        ));
        assert!(read(
            r#"{"type":"control","id":1,"component":"mode","command":{"do":"switch_set","position":1},"confirmed":true}"#
        ));
        assert!(!read(
            r#"{"type":"do_command","id":1,"component":"g1","command":{}}"#
        ));
        assert!(read(
            r#"{"type":"do_command","id":1,"component":"g1","command":{},"confirmed":true}"#
        ));
    }

    #[test]
    fn machine_should_say_how_each_arm_moves_from_its_model() {
        let resource = |name: &str, api: &str, model: Option<&str>| disrupt_machine::Resource {
            api: api.to_owned(),
            name: name.to_owned(),
            plotted: true,
            problem: None,
            model: model.map(str::to_owned),
        };
        let status = Status {
            state: State::Connected,
            address: Some("g1:8080".to_owned()),
            resources: vec![
                resource(
                    "body",
                    "rdk:component:arm",
                    Some("erh:viam-unitree:g1-body"),
                ),
                resource(
                    "left-arm",
                    "rdk:component:arm",
                    Some("erh:viam-unitree:g1-left-arm"),
                ),
                resource("arm", "rdk:component:arm", None),
                resource(
                    "mode",
                    "rdk:component:switch",
                    Some("erh:viam-unitree:g1-mode"),
                ),
            ],
            problem: None,
            session: true,
            key_id: None,
            key_problem: None,
            run: None,
            access: None,
            sampling: None,
            health: None,
            frames: None,
        };

        let Reply::Text(json) = text(&machine(7, status)) else {
            panic!("not text");
        };
        let read: serde_json::Value = serde_json::from_str(&json).unwrap();
        let resources = &read["resources"];
        assert_eq!(resources[0]["read_only"], true);
        assert_eq!(resources[1]["pacing"], "paced");
        assert_eq!(resources[1]["model"], "erh:viam-unitree:g1-left-arm");
        assert_eq!(resources[1].get("read_only"), None);
        assert_eq!(resources[2]["pacing"], "unknown");
        assert_eq!(resources[3].get("pacing"), None);
    }

    #[test]
    fn controlled_should_say_what_a_grab_found() {
        let reply = text(&TextReply::Controlled {
            id: 4,
            holding: Some(true),
        });

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"controlled","id":4,"holding":true}"#.to_owned())
        );
    }

    #[test]
    fn every_wire_command_should_read_into_a_command() {
        let cases = [
            (r#"{"do":"stop"}"#, Command::Stop),
            (
                r#"{"do":"motor_power","power":0.5}"#,
                Command::MotorPower { power: 0.5 },
            ),
            (
                r#"{"do":"motor_go_for","rpm":60,"revolutions":2}"#,
                Command::MotorGoFor {
                    rpm: 60.0,
                    revolutions: 2.0,
                },
            ),
            (
                r#"{"do":"motor_go_to","rpm":60,"position":-1.5}"#,
                Command::MotorGoTo {
                    rpm: 60.0,
                    position: -1.5,
                },
            ),
            (
                r#"{"do":"motor_rpm","rpm":-30}"#,
                Command::MotorRpm { rpm: -30.0 },
            ),
            (
                r#"{"do":"servo_move","angle":90}"#,
                Command::ServoMove { angle: 90 },
            ),
            (
                r#"{"do":"base_velocity","linear":200,"angular":15}"#,
                Command::BaseVelocity {
                    linear: 200.0,
                    angular: 15.0,
                },
            ),
            (
                r#"{"do":"base_power","linear":0.2,"angular":-0.1}"#,
                Command::BasePower {
                    linear: 0.2,
                    angular: -0.1,
                },
            ),
            (
                r#"{"do":"base_straight","distance":-300,"speed":100}"#,
                Command::BaseStraight {
                    distance: -300,
                    speed: 100.0,
                },
            ),
            (
                r#"{"do":"base_spin","angle":90,"speed":45}"#,
                Command::BaseSpin {
                    angle: 90.0,
                    speed: 45.0,
                },
            ),
            (r#"{"do":"gripper_open"}"#, Command::GripperOpen),
            (r#"{"do":"gripper_grab"}"#, Command::GripperGrab),
            (
                r#"{"do":"arm_joints","positions":[0,45.5,-90]}"#,
                Command::ArmJoints {
                    positions: vec![0.0, 45.5, -90.0],
                },
            ),
            (
                r#"{"do":"arm_pose","x":300,"y":-20,"z":150,"o_x":0,"o_y":0,"o_z":1,"theta":45}"#,
                Command::ArmPose {
                    pose: Pose {
                        x: 300.0,
                        y: -20.0,
                        z: 150.0,
                        o_x: 0.0,
                        o_y: 0.0,
                        o_z: 1.0,
                        theta: 45.0,
                    },
                },
            ),
            (
                r#"{"do":"gantry_move","positions":[10,20],"speeds":[50,60]}"#,
                Command::GantryMove {
                    positions: vec![10.0, 20.0],
                    speeds: vec![50.0, 60.0],
                },
            ),
            (r#"{"do":"gantry_home"}"#, Command::GantryHome),
            (
                r#"{"do":"switch_set","position":2}"#,
                Command::SwitchSet { position: 2 },
            ),
            (r#"{"do":"button_push"}"#, Command::ButtonPush),
            (
                r#"{"do":"board_gpio","pin":"11","high":true}"#,
                Command::BoardGpio {
                    pin: "11".to_owned(),
                    high: true,
                },
            ),
            (
                r#"{"do":"board_pwm","pin":"12","duty":0.25}"#,
                Command::BoardPwm {
                    pin: "12".to_owned(),
                    duty: 0.25,
                },
            ),
            (
                r#"{"do":"board_pwm_frequency","pin":"12","hz":800}"#,
                Command::BoardPwmFrequency {
                    pin: "12".to_owned(),
                    hz: 800,
                },
            ),
            (
                r#"{"do":"board_analog_write","pin":"out1","value":512}"#,
                Command::BoardAnalogWrite {
                    pin: "out1".to_owned(),
                    value: 512,
                },
            ),
            (
                r#"{"do":"input_event","control":"ButtonSouth","event":"ButtonPress","value":1}"#,
                Command::InputEvent {
                    control: "ButtonSouth".to_owned(),
                    event: "ButtonPress".to_owned(),
                    value: 1.0,
                },
            ),
        ];

        for (json, expected) in cases {
            let wire: WireCommand = serde_json::from_str(json).expect(json);

            assert_eq!(Command::from(wire), expected, "{json}");
        }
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
        let link = link(&engine());

        let reply = handle(
            &link,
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

    #[tokio::test]
    async fn config_versions_should_refuse_a_machine_this_app_did_not_start() {
        let reply = ask(&engine(), r#"{"type":"config_versions","id":5}"#).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":5,"message":"this machine was not started by this app"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn config_version_should_refuse_a_time_that_is_not_a_number() {
        let reply = ask(
            &engine(),
            r#"{"type":"config_version","id":6,"t_ns":"soon"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":6,"message":"t_ns must be an integer in a string"}"#
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_plan_should_be_read_with_its_goal_and_run_long() {
        let parsed = parse(
            r#"{"type":"plan","id":1,"component":"arm1","goal":{"frame":"world","pose":{"x":300,"y":0,"z":200,"o_x":0,"o_y":0,"o_z":-1,"theta":0}}}"#,
        )
        .expect("a request");

        assert!(parsed.runs_long());
        assert!(
            matches!(&parsed, Request::Plan { goal, .. } if goal.frame.as_deref() == Some("world") && goal.pose.o_z == -1.0)
        );
    }

    #[test]
    fn running_a_plan_should_be_refused_on_a_recording_and_run_long() {
        let parsed = parse(r#"{"type":"run_plan","id":1,"plan":3}"#).expect("a request");

        assert_eq!(parsed.changes_something(), Some(1));
        assert!(parsed.runs_long());
    }

    #[test]
    fn running_a_plan_should_take_a_slower_speed() {
        let parsed =
            parse(r#"{"type":"run_plan","id":1,"plan":3,"speed_deg_s":5}"#).expect("a request");

        assert!(matches!(
            parsed,
            Request::RunPlan {
                speed_deg_s: Some(5.0),
                ..
            }
        ));
    }

    #[test]
    fn setting_the_speed_limit_should_be_refused_on_a_recording_and_answered_at_once() {
        let parsed =
            parse(r#"{"type":"set_move_limit","id":2,"speed_deg_s":20}"#).expect("a request");

        assert_eq!(parsed.changes_something(), Some(2));
        assert!(!parsed.runs_long());
    }

    #[test]
    fn reading_the_speed_limit_should_change_nothing() {
        let parsed = parse(r#"{"type":"move_limit","id":3}"#).expect("a request");

        assert!(parsed.changes_something().is_none() && !parsed.runs_long());
    }

    #[test]
    fn a_kept_plan_should_be_looked_up_at_once() {
        let parsed = parse(r#"{"type":"planned","id":1,"plan":3}"#).expect("a request");

        assert!(!parsed.runs_long() && parsed.changes_something().is_none());
    }

    #[test]
    fn config_versions_should_be_refused_on_a_recording_and_run_long() {
        for request in [
            r#"{"type":"config_versions","id":1}"#,
            r#"{"type":"config_version","id":1,"t_ns":"1"}"#,
        ] {
            let parsed = parse(request).expect("a request");

            assert_eq!(parsed.changes_something(), Some(1), "{request}");
            assert!(parsed.runs_long(), "{request}");
        }
    }

    /// A link that keeps the machines it makes in a fresh temporary folder.
    fn link_with_machines(engine: &Arc<Engine>) -> (tempfile::TempDir, Link) {
        let dir = tempfile::tempdir().expect("temporary folder");
        let mut link = link(engine);
        link.machines = Arc::new(MadeMachines::at(dir.path()));
        (dir, link)
    }

    #[tokio::test]
    async fn new_machine_should_make_it_and_say_where_its_configuration_is() {
        let (dir, link) = link_with_machines(&engine());

        let reply = json(
            handle(
                &link,
                r#"{"type":"new_machine","id":3,"name":"bench arm","parts":"none"}"#,
            )
            .await,
        );

        assert_eq!(reply["type"], "made");
        assert_eq!(reply["id"], 3);
        assert_eq!(reply["machine"]["name"], "bench arm");
        assert_eq!(
            reply["machine"]["config"],
            dir.path().join("bench arm.json").display().to_string()
        );
        assert_eq!(reply["machine"]["components"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn new_machine_should_give_simulated_parts_when_asked() {
        let (_dir, link) = link_with_machines(&engine());

        let reply = json(
            handle(
                &link,
                r#"{"type":"new_machine","id":3,"name":"sim","parts":"simulated"}"#,
            )
            .await,
        );

        let components = reply["machine"]["components"]
            .as_array()
            .expect("components");
        assert!(
            components.contains(&serde_json::json!("motor-1")),
            "{components:?}"
        );
    }

    #[tokio::test]
    async fn new_machine_should_say_why_a_name_will_not_do() {
        let (_dir, link) = link_with_machines(&engine());

        let reply = handle(
            &link,
            r#"{"type":"new_machine","id":3,"name":"../arm","parts":"none"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":3,"message":"a machine's name starts with a letter or a digit"}"#
                    .to_owned()
            )
        );
    }

    #[tokio::test]
    async fn machines_should_list_what_was_made_with_the_folder() {
        let (dir, link) = link_with_machines(&engine());
        handle(
            &link,
            r#"{"type":"new_machine","id":1,"name":"arm","parts":"none"}"#,
        )
        .await;

        let reply = json(handle(&link, r#"{"type":"machines","id":2}"#).await);

        assert_eq!(reply["folder"], dir.path().display().to_string());
        assert_eq!(reply["machines"][0]["name"], "arm");
        assert!(
            reply["machines"][0]["address"]
                .as_str()
                .is_some_and(|address| address.starts_with("localhost:"))
        );
    }

    #[tokio::test]
    async fn machines_should_have_no_folder_when_this_app_keeps_none() {
        let reply = json(ask(&engine(), r#"{"type":"machines","id":2}"#).await);

        assert_eq!(reply["folder"], serde_json::Value::Null);
        assert_eq!(reply["machines"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn delete_machine_should_list_what_is_left() {
        let (_dir, link) = link_with_machines(&engine());
        for name in ["arm", "base"] {
            handle(
                &link,
                &format!(r#"{{"type":"new_machine","id":1,"name":"{name}","parts":"none"}}"#),
            )
            .await;
        }

        let reply = json(handle(&link, r#"{"type":"delete_machine","id":4,"name":"arm"}"#).await);

        assert_eq!(reply["type"], "machines");
        assert_eq!(reply["id"], 4);
        let names: Vec<&str> = reply["machines"]
            .as_array()
            .expect("machines")
            .iter()
            .filter_map(|machine| machine["name"].as_str())
            .collect();
        assert_eq!(names, ["base"]);
    }

    #[test]
    fn making_and_deleting_machines_should_be_refused_on_a_recording() {
        for request in [
            r#"{"type":"new_machine","id":1,"name":"arm","parts":"none"}"#,
            r#"{"type":"delete_machine","id":1,"name":"arm"}"#,
        ] {
            let parsed = parse(request).expect("a request");

            assert_eq!(parsed.changes_something(), Some(1), "{request}");
        }
    }

    #[test]
    fn machine_files_should_run_long_so_a_stop_is_not_held_up() {
        for request in [
            r#"{"type":"machines","id":1}"#,
            r#"{"type":"new_machine","id":1,"name":"arm","parts":"none"}"#,
            r#"{"type":"delete_machine","id":1,"name":"arm"}"#,
        ] {
            assert!(parse(request).is_ok_and(|r| r.runs_long()), "{request}");
        }
    }

    #[test]
    fn shell_requests_that_change_something_should_be_refused_on_a_recording() {
        for request in [
            r#"{"type":"shell_open","id":1,"service":"shell","cols":80,"rows":24}"#,
            r#"{"type":"shell_write","id":1,"shell":1,"data":"ls\r"}"#,
            r#"{"type":"shell_resize","id":1,"shell":1,"cols":80,"rows":24}"#,
            r#"{"type":"shell_close","id":1,"shell":1}"#,
        ] {
            let parsed = parse(request).expect("a request");

            assert_eq!(parsed.changes_something(), Some(1), "{request}");
        }
    }

    #[test]
    fn opening_and_reading_a_shell_should_run_long_so_they_hold_nothing_up() {
        for request in [
            r#"{"type":"shell_open","id":1,"service":"shell","cols":80,"rows":24}"#,
            r#"{"type":"shell_read","id":1,"shell":1}"#,
        ] {
            assert!(parse(request).is_ok_and(|r| r.runs_long()), "{request}");
        }
    }

    #[test]
    fn typing_into_a_shell_should_be_answered_in_order() {
        for request in [
            r#"{"type":"shell_write","id":1,"shell":1,"data":"ls\r"}"#,
            r#"{"type":"shell_resize","id":1,"shell":1,"cols":80,"rows":24}"#,
        ] {
            assert!(parse(request).is_ok_and(|r| !r.runs_long()), "{request}");
        }
    }

    #[tokio::test]
    async fn shell_write_should_say_no_shell_is_open_by_that_number() {
        let reply = ask(
            &engine(),
            r#"{"type":"shell_write","id":4,"shell":3,"data":"ls\r"}"#,
        )
        .await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"error","id":4,"message":"no shell 3 is open"}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn shell_close_should_be_done_for_a_shell_already_gone() {
        let reply = ask(&engine(), r#"{"type":"shell_close","id":5,"shell":3}"#).await;

        assert_eq!(
            reply,
            Reply::Text(r#"{"type":"shell_closed","id":5}"#.to_owned())
        );
    }

    #[tokio::test]
    async fn shell_open_should_say_no_machine_is_connected() {
        let link = Arc::new(link(&engine()));
        let request =
            parse(r#"{"type":"shell_open","id":6,"service":"shell","cols":80,"rows":24}"#)
                .expect("a request");

        let reply = start(&link, &View::Live(Live::new(&link.connector)), request).await;

        assert_eq!(
            reply,
            Reply::Text(
                r#"{"type":"error","id":6,"message":"not connected to a machine"}"#.to_owned()
            )
        );
    }

    fn json(reply: Reply) -> serde_json::Value {
        let Reply::Text(text) = reply else {
            panic!("expected text, got {reply:?}");
        };
        serde_json::from_str(&text).expect("the reply is JSON")
    }

    #[tokio::test]
    async fn agents_should_say_the_rules_and_how_an_agent_reaches_this_app() {
        let mut link = link(&engine());
        link.agents.command = Some("/opt/disrupt mcp".to_owned());
        link.agents.problem = None;

        let reply = json(handle(&link, r#"{"type":"agents","id":4}"#).await);

        assert_eq!(
            reply,
            serde_json::json!({
                "type": "agents",
                "id": 4,
                "connected": 0,
                "policy": { "read": "allow", "move": "ask" },
                "asking": [],
                "held_since_ns": null,
                "command": "/opt/disrupt mcp",
                "problem": null,
            })
        );
    }

    #[tokio::test]
    async fn stop_should_hold_agents_moves_even_with_nothing_connected() {
        let link = link(&engine());

        let stopped = handle(&link, r#"{"type":"stop","id":7}"#).await;
        let reply = json(handle(&link, r#"{"type":"agents","id":8}"#).await);

        assert_eq!(json(stopped)["message"], "not connected to a machine");
        let since = link.agents.desk.held_since().expect("held");
        assert_eq!(reply["held_since_ns"], since.to_string());
    }

    #[tokio::test]
    async fn allow_agents_should_end_the_hold_and_say_so() {
        let link = link(&engine());
        handle(&link, r#"{"type":"stop","id":7}"#).await;

        let reply = json(handle(&link, r#"{"type":"allow_agents","id":8}"#).await);

        assert_eq!(
            (&reply["type"], &reply["id"]),
            (&serde_json::json!("agents"), &serde_json::json!(8))
        );
        assert_eq!(reply["held_since_ns"], serde_json::Value::Null);
        assert_eq!(link.agents.desk.held_since(), None);
    }

    #[tokio::test]
    async fn a_hold_and_its_end_should_be_among_the_calls_as_the_operators() {
        let link = link(&engine());
        handle(&link, r#"{"type":"stop","id":7}"#).await;
        handle(&link, r#"{"type":"allow_agents","id":8}"#).await;

        let reply = json(
            handle(
                &link,
                r#"{"type":"calls","id":9,"t0_ns":"0","t1_ns":"9223372036854775807","limit":10}"#,
            )
            .await,
        );

        let kinds: Vec<_> = reply["calls"]
            .as_array()
            .expect("calls")
            .iter()
            .map(|c| (c["kind"].clone(), c["agent"].clone()))
            .collect();
        assert_eq!(
            kinds,
            [
                (serde_json::json!("hold"), serde_json::json!("Operator")),
                (serde_json::json!("allow"), serde_json::json!("Operator")),
            ]
        );
    }

    #[test]
    fn allow_agents_should_be_refused_on_a_recording_and_answer_at_once() {
        let parsed = parse(r#"{"type":"allow_agents","id":1}"#).expect("a request");

        assert_eq!(parsed.changes_something(), Some(1));
        assert!(!parsed.runs_long());
    }

    #[tokio::test]
    async fn rule_should_change_the_policy_and_say_so() {
        let link = link(&engine());

        let reply = json(
            handle(
                &link,
                r#"{"type":"rule","id":5,"group":"move","rule":"allow"}"#,
            )
            .await,
        );

        assert_eq!(reply["policy"]["move"], "allow");
        assert_eq!(link.agents.desk.policy().moves, Rule::Allow);
    }

    #[tokio::test]
    async fn rule_should_refuse_a_group_it_does_not_know() {
        let link = link(&engine());

        let reply = json(
            handle(
                &link,
                r#"{"type":"rule","id":5,"group":"fly","rule":"allow"}"#,
            )
            .await,
        );

        assert_eq!(reply["type"], "error");
    }

    /// A move put to the operator by an agent, waiting on `link`'s desk.
    async fn waiting_move(
        link: &Link,
    ) -> (
        u64,
        tokio::task::JoinHandle<Result<(), disrupt_agent::Refusal>>,
    ) {
        let desk = Arc::clone(&link.agents.desk);
        let id = desk.begin(
            "Claude Code",
            "control",
            "Turn motor1 1 revolution at 60 rpm".into(),
            serde_json::json!({ "component": "motor1" }),
            Some(Group::Move),
        );
        let waiting = {
            let desk = Arc::clone(&desk);
            tokio::spawn(async move { desk.permit(id, Group::Move).await })
        };
        while desk.asking().is_empty() {
            tokio::task::yield_now().await;
        }
        (id, waiting)
    }

    #[tokio::test]
    async fn agents_should_list_the_moves_waiting_for_the_operator() {
        let link = link(&engine());
        let (id, _waiting) = waiting_move(&link).await;

        let reply = json(handle(&link, r#"{"type":"agents","id":4}"#).await);

        let asking = &reply["asking"][0];
        assert_eq!(asking["call"], id);
        assert_eq!(asking["agent"], "Claude Code");
        assert_eq!(asking["words"], "Turn motor1 1 revolution at 60 rpm");
        assert_eq!(asking["state"], "asking");
        assert!(asking["t_start_ns"].is_string(), "{asking}");
    }

    #[tokio::test]
    async fn decide_should_answer_the_question_asked() {
        let link = link(&engine());
        let (id, waiting) = waiting_move(&link).await;

        let reply = json(
            handle(
                &link,
                &format!(r#"{{"type":"decide","id":6,"call":{id},"allow":true}}"#),
            )
            .await,
        );

        assert_eq!(
            reply,
            serde_json::json!({ "type": "decided", "id": 6, "found": true })
        );
        assert_eq!(waiting.await.expect("ran"), Ok(()));
    }

    #[tokio::test]
    async fn decide_should_say_when_nothing_was_waiting() {
        let reply = ask(
            &engine(),
            r#"{"type":"decide","id":6,"call":99,"allow":true}"#,
        )
        .await;

        assert_eq!(json(reply)["found"], false);
    }

    #[tokio::test]
    async fn stop_should_refuse_the_moves_waiting_for_the_operator() {
        let link = link(&engine());
        let (_, waiting) = waiting_move(&link).await;

        handle(&link, r#"{"type":"stop","id":7}"#).await;

        assert_eq!(
            waiting.await.expect("ran"),
            Err(disrupt_agent::Refusal::Stopped)
        );
    }

    #[tokio::test]
    async fn calls_should_give_the_calls_in_the_window() {
        let link = link(&engine());
        let id = link.agents.desk.begin(
            "Codex",
            "read",
            "Read motor1/position".into(),
            serde_json::json!({}),
            Some(Group::Read),
        );
        link.agents.desk.finish(id, Ok("1 signal over 10 s".into()));

        let reply = json(
            handle(
                &link,
                r#"{"type":"calls","id":8,"t0_ns":"0","t1_ns":"9223372036854775807","limit":10}"#,
            )
            .await,
        );

        assert_eq!(reply["total"], 1);
        let call = &reply["calls"][0];
        assert_eq!(
            (
                &call["agent"],
                &call["tool"],
                &call["state"],
                &call["outcome"]
            ),
            (
                &serde_json::json!("Codex"),
                &serde_json::json!("read"),
                &serde_json::json!("done"),
                &serde_json::json!("1 signal over 10 s")
            )
        );
        assert!(call["t_end_ns"].is_string(), "{call}");
    }

    #[tokio::test]
    async fn find_should_refuse_a_request_that_names_no_signal() {
        let reply = json(
            ask(
                &engine(),
                r#"{"type":"find","id":8,"signal":"","side":"above","value":2}"#,
            )
            .await,
        );

        assert_eq!(
            (reply["type"].as_str(), reply["message"].as_str()),
            (Some("error"), Some("name the signal to look in"))
        );
    }

    #[tokio::test]
    async fn find_should_say_recording_is_off_when_it_is() {
        for request in [
            r#"{"type":"find","id":8,"signal":"motor1/position","side":"below","value":2.5}"#,
            r#"{"type":"recorded_signals","id":8}"#,
        ] {
            let reply = json(ask(&engine(), request).await);

            assert_eq!(
                (reply["type"].as_str(), reply["id"].as_u64()),
                (Some("error"), Some(8)),
                "{request}"
            );
        }
    }

    #[tokio::test]
    async fn alerts_should_be_none_while_recording_is_turned_off() {
        let reply = json(ask(&engine(), r#"{"type":"alerts","id":8}"#).await);

        assert_eq!(
            (reply["type"].as_str(), &reply["alerts"]),
            (Some("alerts"), &serde_json::json!([]))
        );
    }

    #[test]
    fn setting_and_deleting_an_alert_should_run_long_and_count_as_a_change() {
        for request in [
            r#"{"type":"set_alert","id":4,"signal":"a","side":"above","value":2}"#,
            r#"{"type":"delete_alert","id":4,"alert":1}"#,
        ] {
            let parsed = serde_json::from_str::<Request>(request).expect("parses");

            assert_eq!(
                (parsed.runs_long(), parsed.changes_something()),
                (true, Some(4)),
                "{request}"
            );
        }
    }

    #[test]
    fn assistant_start_should_take_a_model_or_leave_it_to_the_program() {
        let chosen = r#"{"type":"assistant_start","id":1,"agent":"claude","model":"haiku"}"#;
        let plain = r#"{"type":"assistant_start","id":2,"agent":"codex"}"#;

        let chosen = serde_json::from_str::<Request>(chosen).expect("parses");
        let plain = serde_json::from_str::<Request>(plain).expect("parses");

        assert!(
            matches!(&chosen, Request::AssistantStart { model: Some(m), .. } if m == "haiku"),
            "{chosen:?}"
        );
        assert!(
            matches!(plain, Request::AssistantStart { model: None, .. }),
            "{plain:?}"
        );
    }

    #[test]
    fn asking_for_models_should_run_long_and_change_nothing_and_a_model_should_count() {
        let models = r#"{"type":"assistant_models","id":3,"agent":"codex"}"#;
        let model = r#"{"type":"assistant_model","id":4,"conversation":1,"model":"gpt-a"}"#;

        let models = serde_json::from_str::<Request>(models).expect("parses");
        let model = serde_json::from_str::<Request>(model).expect("parses");

        assert_eq!(
            (models.runs_long(), models.changes_something()),
            (true, None)
        );
        assert_eq!(model.changes_something(), Some(4));
    }

    #[tokio::test]
    async fn assistant_model_should_say_no_conversation_is_going() {
        let reply = json(
            ask(
                &engine(),
                r#"{"type":"assistant_model","id":5,"conversation":9,"model":"haiku"}"#,
            )
            .await,
        );

        assert_eq!(reply["type"], "error");
        assert_eq!(reply["message"], "no conversation 9 is going");
    }

    #[test]
    fn find_should_refuse_a_side_that_is_neither_above_nor_below() {
        let request = r#"{"type":"find","id":8,"signal":"a","side":"near","value":2}"#;

        assert!(serde_json::from_str::<Request>(request).is_err());
    }

    #[test]
    fn find_should_give_twenty_stretches_of_each_recording_unless_told() {
        let request = r#"{"type":"find","id":8,"signal":"a","side":"above","value":2}"#;

        let parsed = serde_json::from_str::<Request>(request).expect("parses");

        assert!(
            matches!(parsed, Request::Find { limit: 20, .. }),
            "{parsed:?}"
        );
    }

    #[test]
    fn searching_recordings_should_run_long_and_change_nothing() {
        for request in [
            r#"{"type":"find","id":1,"signal":"a","side":"above","value":2}"#,
            r#"{"type":"recorded_signals","id":1}"#,
        ] {
            let parsed = serde_json::from_str::<Request>(request).expect("parses");

            assert_eq!(
                (parsed.runs_long(), parsed.changes_something()),
                (true, None),
                "{request}"
            );
        }
    }

    #[tokio::test]
    async fn episodes_should_refuse_times_that_are_not_numbers() {
        for request in [
            r#"{"type":"episodes","id":8,"t0_ns":"soon","t1_ns":"later"}"#,
            r#"{"type":"mark_episode","id":8,"t0_ns":"soon","t1_ns":"later"}"#,
        ] {
            let reply = json(ask(&engine(), request).await);

            assert_eq!(
                (reply["type"].as_str(), reply["id"].as_u64()),
                (Some("error"), Some(8)),
                "{request}"
            );
        }
    }

    #[tokio::test]
    async fn episodes_should_be_none_while_recording_is_turned_off() {
        let reply = json(
            ask(
                &engine(),
                r#"{"type":"episodes","id":8,"t0_ns":"0","t1_ns":"10"}"#,
            )
            .await,
        );

        assert_eq!(
            (&reply["episodes"], &reply["open"]),
            (&serde_json::json!([]), &serde_json::Value::Null)
        );
    }

    #[test]
    fn writing_an_episode_down_should_run_long_so_a_stop_is_not_held_up() {
        for request in [
            r#"{"type":"mark_episode","id":1,"t0_ns":"1","t1_ns":"2"}"#,
            r#"{"type":"end_episode","id":1}"#,
            r#"{"type":"rename_episode","id":1,"episode":1,"name":"x"}"#,
            r#"{"type":"note_episode","id":1,"episode":1,"note":"x"}"#,
            r#"{"type":"delete_episode","id":1,"episode":1}"#,
        ] {
            assert!(parse(request).expect("parses").runs_long(), "{request}");
        }
    }

    #[test]
    fn marking_an_episode_should_be_allowed_on_a_recording_and_beginning_one_should_not() {
        let allowed = |request: &str| {
            parse(request)
                .expect("parses")
                .changes_something()
                .is_none()
        };

        assert!(allowed(
            r#"{"type":"mark_episode","id":1,"t0_ns":"1","t1_ns":"2"}"#
        ));
        assert!(allowed(
            r#"{"type":"rename_episode","id":1,"episode":1,"name":"x"}"#
        ));
        assert!(allowed(
            r#"{"type":"note_episode","id":1,"episode":1,"note":"x"}"#
        ));
        assert!(allowed(r#"{"type":"delete_episode","id":1,"episode":1}"#));
        assert!(!allowed(r#"{"type":"begin_episode","id":1}"#));
        assert!(!allowed(r#"{"type":"end_episode","id":1}"#));
    }

    #[tokio::test]
    async fn calls_should_refuse_times_that_are_not_numbers() {
        let reply = ask(
            &engine(),
            r#"{"type":"calls","id":8,"t0_ns":"soon","t1_ns":"later"}"#,
        )
        .await;

        assert_eq!(json(reply)["type"], "error");
    }
}
