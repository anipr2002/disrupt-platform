//! The machine connection: talks to a stock viam-server and feeds what it reports into
//! the engine.
//!
//! [`Connector`] is the whole interface for the rest of the app. Give it an address
//! and it connects, keeps a session alive, finds what is on the machine, reads every
//! number it can from it as often as [`READS_PER_SECOND`] allows, and keeps
//! reconnecting if the machine goes away. Each number becomes an engine signal named
//! `<component>/<reading>` whose source is the machine's address.
//!
//! Through the connector, a [`Command`] tells one component what to do: run a motor,
//! drive a base, close a gripper, move a gantry, set a switch or a board's pin, make an
//! input controller report a button or an axis. [`Connector::do_command`] sends a
//! component's free-form `DoCommand`, and [`Connector::images`] asks a camera for its
//! newest pictures. [`Connector::cloud`] asks a camera for its point cloud, decodes
//! it ([`decode_pcd`]) and makes it ready to thin for a view, keeping a thinned copy
//! twice a second to look back at ([`Connector::cloud_at`]). Commands travel
//! in the connector's session, so viam-server stops whatever they started if this app
//! goes quiet.
//!
//! The connector can also start viam-server itself from a configuration file
//! ([`Connector::run`]). Only then is the machine's log available, because
//! viam-server's API has no way to read it, and only then can its configuration be
//! edited ([`Connector::save_config`]), whole or one component at a time
//! ([`Connector::change_config`], [`ConfigChange`]). A viam-server started this way stops when the
//! app does, even if the app dies without warning. Given [`ConfigVersions`], it keeps
//! each version of the file it runs, as saved here or found changed, to compare and
//! put back ([`Connector::config_versions`]). [`Connector::logs_matching`] reads
//! only the entries a [`LogFilter`] lets through, so a search of the whole log never
//! has to send it all.
//!
//! [`MadeMachines`] is the folder of machines this app made itself, each a
//! configuration file that [`Connector::run`] starts on this computer: with
//! viam-server's fake parts to try the app on, or empty, for hardware plugged in here.
//!
//! A machine started anywhere else has a log and a configuration in this app when
//! Disrupt's access service (`disrupt:robot:access`, in `modules/robot`) runs on it:
//! the connector finds it among the machine's generic services, says so in
//! [`Status::access`], reads its log as it grows, and reads and writes the
//! configuration through it, so Logs and Configure work for it as for a machine run
//! here.
//!
//! While connected, the connector also asks viam-server every two seconds how each
//! component, service and module stands ([`Status::health`]): a part that failed is
//! listed there with viam-server's reason, though it is missing from the machine's
//! resources. [`Connector::health_changes`] keeps what changed: each failure and
//! recovery, and each module restarted, which is how a module that crashes once
//! running shows, since viam-server restarts it at once.
//!
//! [`Connector::look`] takes a camera's picture through one of the machine's vision
//! services, with what the service found in it ([`Seen`]): boxes around things, each
//! with a label and how sure the service is, and labels for the whole picture. The
//! results arrive with, and are kept with, the very picture they were computed from.
//! [`Connector::vision_services`] says which services there are and which camera each
//! is for. [`Connector::segments`] asks a service that segments in 3D for the objects
//! in a camera's point cloud ([`Segments`]), each its own points and a labelled box,
//! paced to at most [`SEGMENTS_PER_SECOND`] a camera, and keeps some to look back at.
//!
//! [`Connector::open_shell`] opens a [`Shell`] on the machine through viam-server's own
//! shell service, when its configuration has one: a terminal on the robot, reached the
//! same way as everything else, which ends when the connection does.
//!
//! [`Client`] is one plain connection, for calls the connector does not make itself.
//! [`answers`] says whether anything answers at an address without connecting, so the
//! machines connected to before can be shown as up or not.
//!
//! # What is read
//!
//! | Kind | Signals |
//! |---|---|
//! | sensor, movement sensor, power sensor | every number in its readings, nested ones named by path (`linear_velocity/x`) |
//! | motor | `position` in revolutions, `power` from -1 to 1 |
//! | servo | `position` in degrees |
//! | encoder | `position` in ticks or degrees, as the encoder says |
//! | arm | `joint0`, `joint1`, … from the base outwards; where its end is, `end/x`, `end/y`, `end/z` in millimetres, `end/o_x`, `end/o_y`, `end/o_z` and `end/theta` in degrees |
//! | gantry | `axis0`, `axis1`, … in millimetres |
//! | switch | `position`, counted from 0 |
//! | input controller | one signal per button or axis that has been used, by its name (`ButtonSouth`, `AbsoluteX`): 0 or 1 for a button, -1 to 1 for an axis |
//!
//! Times are taken on this computer, halfway between asking and hearing back, because
//! viam-server's API does not say when a value was measured. When a component stops
//! answering, or the machine is lost, its signals get a gap.
//!
//! # Limits
//!
//! Direct gRPC only, never WebRTC through Viam's cloud, so a machine must be reachable
//! on the network this computer is on. TLS is used when the machine offers it.

mod access;
mod capture;
mod client;
mod collide;
mod command;
mod config_edit;
mod connector;
mod drivers;
mod frames;
mod health;
mod kinematics;
mod lens;
mod limit;
mod local;
mod made;
mod motion;
mod obstacles;
mod pace;
mod pictures;
mod plan_log;
mod point_cloud;
mod proto;
mod reach;
mod readings;
mod rover;
mod sample;
mod segments;
mod shell;
mod solve;
mod teleop;
mod tune;
mod versions;
mod vision;
mod visuals;
mod watch;

pub use access::Access;
pub use capture::{KEPT_PER_SECOND, LIVE_PATIENCE, SHOWN_PER_SECOND};
pub use client::{ApiKey, Client, Image, ResourceName};
pub use command::{Command, Outcome, Pose, can_move};
pub use config_edit::{ConfigChange, change_config, with_attributes, with_frame};
pub use connector::{
    Asking, Connector, KeyProblem, READS_PER_SECOND, Resource, RunStatus, SEGMENTS_PER_SECOND,
    Snapshot, State, Status, TakenCloud, TakenSegments, Viewer,
};
pub use drivers::{Asked, Pacing, drops, pacing, read_only};
pub use frames::{
    Frame, FrameSystem, FramesSeen, Geometry, Joint, JointKind, Link, Model, Placement, Rotation,
    Shape, WORLD,
};
pub use health::{
    Change, Health, HealthChange, MOST_CHANGES, ModuleHealth, ModuleState, PartHealth, PartState,
    Subject,
};
pub use lens::{CameraLens, LensDistortion, LensIntrinsics};
pub use limit::{ACCELERATION_PER_SPEED, DEFAULT_SPEED, FASTEST, MoveLimit, SLOWEST};
pub use local::{LOG_CAPACITY, Level, LogEntry, LogFilter, address_of, find_viam_server};
pub use made::{LONGEST_NAME, MadeMachine, MadeMachines, Parts, check_name};
pub use motion::{Goal, MOST_PLANS, Plan, START_TOLERANCE, Touch};
pub use obstacles::Obstacle;
pub use pace::{STEP_EVERY, steps_of};
pub use pictures::{KeptPicture, PICTURE_MEMORY, TakenPictures};
pub use plan_log::{MOST_PLAN_EVENTS, OPERATOR, PlanEvent, PlanHappened, PlanRun, RunState};
pub use point_cloud::{PCD, decode_pcd};
pub use reach::{ANSWER_WITHIN, answers};
pub use rover::{BasePlacing, How};
pub use sample::Sampling;
pub use segments::{Segments, segments_of};
pub use shell::{SHELL, Shell, ShellOutput, TermSize};
pub use teleop::{BUILTIN_MOTION, MOTION, Stopped, TELEOP_PATIENCE, TeleopEnded};
pub use tune::{Gains, LONGEST_STEP, StepRun, StopMark, gains_in, with_gains};
pub use versions::{ConfigVersion, ConfigVersions, MOST_VERSIONS, Source};
pub use vision::{Classification, Detection, Look, Seen, VISION, VisionService};
pub use visuals::{
    CHECK_EVERY, Following, MOST_VISUAL_EVENTS, POLL_EVERY, StoreState, VisualChange, VisualEvent,
    Visuals, VisualsNow,
};

/// What a machine does by itself once this app can no longer reach it.
fn after_losing(session_ms: Option<u64>) -> String {
    match session_ms {
        Some(ms) => format!("viam-server stops only what this app moved, {ms} ms after losing it"),
        None => "Its sessions are off, so nothing on it stops by itself".to_owned(),
    }
}

/// Why talking to a machine failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MachineError {
    /// Nothing answered at the address, or it was not a viam-server.
    #[error("could not reach {address}: {reason}")]
    Unreachable {
        /// The address tried.
        address: String,
        /// What the connection library said.
        reason: String,
    },
    /// The machine wants an API key and none was given.
    #[error("{address} needs an API key")]
    NeedsKey {
        /// The machine's address.
        address: String,
    },
    /// The machine refused the API key given.
    #[error("{address} refused the API key")]
    KeyRefused {
        /// The machine's address.
        address: String,
    },
    /// viam-server answered a call with an error.
    #[error("{method} failed: {reason}")]
    Call {
        /// The method called, such as `GetReadings`.
        method: String,
        /// What viam-server said.
        reason: String,
    },
    /// No answer came in time.
    #[error("timed out {what}")]
    TimedOut {
        /// What was being waited for.
        what: String,
    },
    /// viam-server sent something this app cannot use.
    #[error("viam-server sent something unexpected: {what}")]
    Protocol {
        /// What it was.
        what: String,
    },
    /// The request needs a connected machine and there is none.
    #[error("not connected to a machine")]
    NotConnected,
    /// A stop could not reach the machine: it was lost and is being reconnected, or
    /// it did not answer in time. Whatever moves there may still be moving.
    #[error(
        "{address} cannot be reached and may still be moving. {}",
        after_losing(*.session_ms)
    )]
    OutOfReach {
        /// The machine's address.
        address: String,
        /// How long viam-server waits to hear from this app before it stops what the
        /// app set moving, in milliseconds; `None` on a machine with sessions off,
        /// where nothing stops by itself.
        session_ms: Option<u64>,
    },
    /// A command that does not fit the component it was sent to, or that this app
    /// will not send at all.
    #[error("{reason}")]
    InvalidCommand {
        /// What is wrong with it, in words a person can act on.
        reason: String,
    },
    /// A configuration file that cannot be read or is not a configuration.
    #[error("{reason}")]
    BadConfig {
        /// What is wrong with it.
        reason: String,
    },
    /// viam-server could not be started.
    #[error("{reason}")]
    CannotRun {
        /// Why not.
        reason: String,
    },
    /// The configuration is no longer what a change was made against: something else
    /// changed it since it was read, so the change was not saved over it.
    #[error(
        "the configuration was changed elsewhere since it was read, so nothing was saved; read it again"
    )]
    ChangedElsewhere,
    /// The request is only for a machine this app started itself.
    #[error("this machine was not started by this app")]
    NotRun,
    /// This app was started with no folder to keep the machines it makes in.
    #[error("this app keeps no folder of machines, so it cannot make one")]
    NoFolder,
    /// A name a machine cannot have.
    #[error("{reason}")]
    BadName {
        /// What is wrong with it.
        reason: String,
    },
    /// No machine this app made has the name asked for.
    #[error("no machine is called {name}")]
    UnknownMachine {
        /// The name asked for.
        name: String,
    },
    /// No version of the configuration was kept at the time asked for.
    #[error("no version of the configuration was kept at {t_ns}")]
    NoSuchVersion {
        /// The time asked for, in nanoseconds since 1970.
        t_ns: i64,
    },
    /// A file of the machines this app made could not be read, written or deleted.
    #[error("{reason}")]
    Files {
        /// Which file, and what the system said.
        reason: String,
    },
    /// The connection to the machine was lost or dropped while a command was running,
    /// so whether it finished is not known.
    #[error("lost the machine before {method} finished")]
    Lost {
        /// The command's method, such as `GoFor`.
        method: String,
    },
    /// A stop was asked for while the command was on its way or running, so the
    /// component was stopped, and stopped again once the command had ended.
    #[error("{method} was stopped")]
    Stopped {
        /// The command's method, such as `GoFor`.
        method: String,
    },
    /// The shell typed into has ended.
    #[error("the shell has ended")]
    ShellEnded,
    /// A part has moved since a plan was made, so the plan no longer starts where it
    /// stands, and was not run.
    #[error(
        "{component} has moved since the plan was made: its joint {joint} is {off} {unit} from where the plan starts"
    )]
    MovedSincePlanned {
        /// The part that moved.
        component: String,
        /// Which of its joints is furthest out, counted from 0 at the base.
        joint: usize,
        /// How far that joint is from where the plan starts, to two places.
        off: String,
        /// Its unit: `deg` or `mm`.
        unit: String,
    },
    /// No plan of that number is kept for the machine connected now.
    #[error("no plan {plan} is kept for this machine; plan the move again")]
    NoSuchPlan {
        /// The plan's number.
        plan: u64,
    },
    /// A world state store on the machine could not say what it holds, so a plan
    /// could not be kept clear of it, and none was made.
    #[error(
        "the world state store {store} {reason}, so the obstacles it holds are unknown and nothing was planned"
    )]
    ObstaclesUnknown {
        /// The store, by name.
        store: String,
        /// Why: `did not answer (…)`, or `has failed: …` with viam-server's reason.
        reason: String,
    },
    /// A move of an arm whose driver refuses every move, such as a humanoid's body,
    /// which only says where its joints are.
    #[error("{component} only says where its joints are; its driver refuses every move")]
    ReadOnly {
        /// The arm, by name.
        component: String,
    },
    /// A command known to drop a robot, sent without saying it was meant: it was not
    /// sent. `says` is what happens, for the person or the operator to confirm.
    #[error("{says} Confirm to send it.")]
    NeedsConfirmation {
        /// What the command does, in plain words.
        says: String,
    },
}
