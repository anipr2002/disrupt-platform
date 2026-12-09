/**
 * Client for the engine's data link.
 *
 * The protocol is request/response and is documented in `crates/datalink/src/lib.rs`.
 * The server never sends unprompted, so a caller that asks for one frame at a time can
 * never build up a backlog.
 */

import type { FrameNode } from "../charts/flame";
import {
  type BridgeProblem,
  type BridgeReply,
  type BridgeStatus,
  type BridgeTopic,
  isBridgeReply,
  type Playback,
  readPlayback,
  readProblems,
  readStatus,
  readTopics,
  type SourceKind,
  type WireAnswer,
  type WirePlaybackReply,
  type WireProblems,
  type WireStatus,
  type WireTopics,
} from "../live/bridge";
import {
  type LaunchKind,
  type LaunchStatus,
  readLaunch,
  type WireLaunch,
} from "../live/launch";
import {
  type PlatformListing,
  type PlatformStanding,
  readListing,
  readStanding,
} from "../live/platform";
import type { Drawings } from "../scene/drawn";
import type { FrameSystem } from "../scene/frame-system";
import type { MoveLimit } from "../scene/move-limit";
import type {
  Obstacle,
  ReportedObstacles,
  StoreState,
} from "../scene/obstacles";
import {
  type Goal,
  type Plan,
  planFromWire,
  type WirePlan,
} from "../scene/plan";
import {
  type RecordedPlan,
  recordedPlanFromWire,
  type WireRecordedPlan,
} from "../scene/recorded-plans";
import { type EventType, readTypes } from "../timeline/event-types";
import {
  readEvent,
  type TimelineEvent,
  type WireEvent,
} from "../timeline/events";
import {
  type ExportState,
  readExport,
  type WireExport,
} from "../timeline/export";
import { frameMessage, type VideoFormat } from "../video-export/frames";
import {
  readVideoExport,
  type VideoExportState,
  type WireVideoExport,
} from "../video-export/state";
import { decodeAnswer, isAnswer } from "./answer";
import {
  type Board,
  type BoardSeen,
  CALIBRATION_REPLIES,
  type Calibration,
  type CameraLens,
  type CameraPlacement,
  calibrationFromWire,
  type Distortion,
  type Intrinsics,
  type Pixel,
  type Sighting,
  type WireCalibrationReply,
} from "./calibration";
import { decodeCloud, isCloud, type PointCloud } from "./cloud";
import type { DataEndpoint } from "./endpoint";
import { decodeFrame, type Frame } from "./frame";
import { decodePicture, isPicture, type Picture } from "./picture";
import { decodeSegments, isSegments, type Segments } from "./segments";

export interface SignalInfo {
  id: number;
  name: string;
  unit: string;
  /** The address of the machine it was read from, or empty when made up by the app. */
  source: string;
}

/** Where the connection to a machine stands. See `disrupt_machine::State`. */
export type MachineState = "idle" | "connecting" | "connected" | "reconnecting";

/** A component or service on the connected machine. */
/** A camera whose view vision services segment in 3D, as `DataLink.segmenters` lists it. */
export interface Segmenter {
  camera: string;
  /** The services, by name; none for a recording played back, which names its own. */
  services: string[];
}

/** A vision service on the machine, as `DataLink.visionServices` lists it. */
export interface VisionService {
  /** Its name in the machine's configuration. */
  name: string;
  /** Whether it finds things and puts boxes around them. */
  detections: boolean;
  /** Whether it labels whole pictures. */
  classifications: boolean;
  /** Whether it finds objects in a point cloud. */
  segments: boolean;
}

export interface MachineResource {
  /** Its kind, as `namespace:type:subtype`: `rdk:component:motor`. */
  api: string;
  name: string;
  /** Whether its numbers are read into signals. */
  plotted: boolean;
  /** Why reading it keeps failing, while it does. */
  problem: string | null;
  /**
   * The model that drives it, such as `rdk:builtin:fake`, when the machine's
   * configuration can be read (a machine this app runs, or one with the access
   * service); viam-server's API does not say.
   */
  model?: string | null;
  /** For an arm, how a run keeps to the speed limit. */
  pacing?: Pacing;
  /** For an arm whose driver refuses every move, such as a humanoid's body. */
  readOnly?: boolean;
}

/**
 * How a run of an arm keeps to the speed limit (`disrupt_machine::Pacing`): its driver
 * honours the limit; this app sends it small steps no faster than the limit, since its
 * driver ignores it; it is one of viam-server's arms that move nothing real; or its
 * model is not known.
 */
export type Pacing = "driver" | "paced" | "simulated" | "unknown";

/** A resource as the engine sends it. */
interface WireResource {
  api: string;
  name: string;
  plotted: boolean;
  problem: string | null;
  model: string | null;
  pacing?: Pacing;
  read_only?: boolean;
}

/**
 * A command that was not sent because it is known to drop a robot: `says` is what it
 * does, to put to the person before sending it again, confirmed.
 */
export class NeedsConfirmation extends Error {
  constructor(
    message: string,
    readonly says: string,
  ) {
    super(message);
    this.name = "NeedsConfirmation";
  }
}

/**
 * Why a machine would not let this app in, when an API key is the trouble: none was
 * given, or the one given was wrong. See `disrupt_machine::KeyProblem`.
 */
export type KeyProblem = "needed" | "refused";

/** What the machine connection is doing. See `disrupt_machine::Status`. */
export interface MachineStatus {
  state: MachineState;
  /** The address being connected to, which is also its signals' source. */
  address: string | null;
  /** Why the last attempt failed or the connection was lost. */
  problem: string | null;
  /** Whether viam-server stops what this app set moving if the app goes quiet. */
  session: boolean;
  /** The id of the API key presented, if any. The key itself never comes back. */
  keyId: string | null;
  /** Set while the last attempt failed for want of a working API key. */
  keyProblem: KeyProblem | null;
  resources: MachineResource[];
  /** Set when this app started the machine's viam-server itself. */
  run: MachineRun | null;
  /**
   * Set when Disrupt's access service runs on the machine, serving its log and its
   * configuration, which viam-server's own API cannot.
   */
  access: MachineAccess | null;
  /**
   * Set when Disrupt's sampler runs on the machine, reading the components it names
   * there and timing each reading by the machine's clock.
   */
  sampling: MachineSampling | null;
  /**
   * How each component, service and module stands, as viam-server last said while
   * connected; null until it has, while it cannot be asked, and from a viam-server too
   * old to say. See `disrupt_machine::Health`.
   */
  health: MachineHealth | null;
  /**
   * How many parts have a frame, once the machine's frame system has been read, and
   * which reading of it that is; ask `frameSystem()` again when `revision` changes. Null
   * until read, and absent from an engine too old to say.
   */
  frames?: MachineFrames | null;
}

/** What the engine knows of the machine's frame system. */
export interface MachineFrames {
  frames: number;
  revision: number;
  /** Each base with a frame, and what places it in the Scene. Absent from older engines. */
  bases?: BasePlacing[];
  /**
   * What can place a base: movement sensors that have said where they are, and SLAM
   * services, by name. Absent from older engines.
   */
  sources?: string[];
}

/** What places one base in the Scene, and why that. */
export interface BasePlacing {
  base: string;
  /** The movement sensor or SLAM service that moves its frame, or null for nothing. */
  source: string | null;
  how: PlacingHow;
}

/**
 * Why a base is placed by what it is: the person chose it (`chosen`, which includes
 * choosing nothing); the configuration says so (`configuration`: a movement sensor
 * names the base, or the base names the sensor); the source's frame hangs from the
 * base's (`mounted`); or it is the machine's only base and only source (`only`).
 * `none` when nothing places it.
 */
export type PlacingHow =
  | "chosen"
  | "configuration"
  | "mounted"
  | "only"
  | "none";

/** The machine's frame system, and which reading of it this is. */
export interface FramesReply {
  /** Null until the frame system has been read, and for a recording that keeps none. */
  revision: number | null;
  system: FrameSystem | null;
}

/** How a component or service stands, as viam-server tells it. */
export type PartState =
  | "unconfigured"
  | "configuring"
  | "ready"
  | "removing"
  | "unhealthy";

/** How a module stands, as viam-server tells it. */
export type ModuleState =
  | "pending"
  | "starting"
  | "ready"
  | "unhealthy"
  | "closing";

/** One component or service. A failed one is here though not among `resources`. */
export interface PartHealth {
  /** Its kind, as `namespace:type:subtype`: `rdk:component:motor`. */
  api: string;
  name: string;
  state: PartState;
  /** Why it failed, while it is unhealthy. */
  error: string | null;
  /** When it last changed state, in milliseconds since 1970 by the machine's clock. */
  sinceMs: number | null;
}

/** One module: a program viam-server runs beside itself, providing models. */
export interface ModuleHealth {
  name: string;
  state: ModuleState;
  /** Why it failed, until it is ready again. */
  error: string | null;
  /** viam-server's count of failed starts in a row since it was last ready. */
  failures: number;
  /** How often this app has seen it started again since connecting. */
  restarts: number;
  /** When it last changed state, in milliseconds since 1970 by the machine's clock. */
  sinceMs: number | null;
}

/** The health of a whole machine. */
export interface MachineHealth {
  /** True while viam-server is still building its parts for the first time. */
  starting: boolean;
  /** In order of kind and name. */
  parts: PartHealth[];
  /** In order of name. */
  modules: ModuleHealth[];
}

type WireHealth = {
  starting: boolean;
  parts: (Omit<PartHealth, "sinceMs"> & { since_ns: string | null })[];
  modules: (Omit<ModuleHealth, "sinceMs"> & { since_ns: string | null })[];
};

const msOf = (ns: string | null): number | null =>
  ns === null ? null : Number(BigInt(ns) / 1_000_000n);

const machineHealth = (wire: WireHealth): MachineHealth => ({
  starting: wire.starting,
  parts: wire.parts.map(({ since_ns, ...part }) => ({
    ...part,
    sinceMs: msOf(since_ns),
  })),
  modules: wire.modules.map(({ since_ns, ...module }) => ({
    ...module,
    sinceMs: msOf(since_ns),
  })),
});

/** How a part or module changed. */
export type HealthChangeKind = "failed" | "recovered" | "restarted";

/** One change in the machine's health. See `disrupt_machine::HealthChange`. */
export interface HealthChange {
  /** viam-server's time for it, by the machine's clock, as for its log. */
  tNs: bigint;
  /** The part's kind; null for a module. */
  api: string | null;
  name: string;
  change: HealthChangeKind;
  /** Why it failed, for a failure. */
  error: string | null;
}

/** The newest changes of a stretch of time, oldest first. */
export interface HealthChangePage {
  changes: HealthChange[];
  /** How many changes the stretch holds in all. */
  total: number;
}

/** What a shell on the machine wrote since it was last read. */
export interface ShellOutput {
  /** The text, with the escape sequences a terminal acts on. */
  data: string;
  /**
   * How the shell ended, once it has: `the shell exited`, `lost the machine`,
   * `closed`, or what viam-server said. Null while it runs.
   */
  ended: string | null;
}

/** What Disrupt's sampler on a machine reads. See `disrupt_machine::Sampling`. */
export interface MachineSampling {
  /** The service's name in the machine's configuration. */
  service: string;
  /** The components it reads, which this app then does not read itself. */
  components: string[];
  /** How many times a second it reads them. */
  rateHz: number;
  /** Samples lost because this app fell further behind than the sampler keeps. */
  dropped: number;
}

/** What Disrupt's access service on a machine serves, and why not when it cannot. */
export interface MachineAccess {
  /** The service's name in the machine's configuration. */
  service: string;
  /** The log file viam-server writes, if it writes one. */
  logFile: string | null;
  /** Why the log cannot be read, if it cannot. */
  logProblem: string | null;
  /** The configuration file viam-server reads, if known. */
  configFile: string | null;
  /** Why the configuration cannot be read, if it cannot. */
  configProblem: string | null;
  /** Whether the configuration may be changed through it. */
  editable: boolean;
  /** Why it may not, if it may not. */
  editProblem: string | null;
}

type WireAccess = {
  service: string;
  log_file: string | null;
  log_problem: string | null;
  config_file: string | null;
  config_problem: string | null;
  editable: boolean;
  edit_problem: string | null;
};

/** A viam-server this app started from a configuration file. */
export interface MachineRun {
  /** The configuration file. */
  config: string;
  /** False once it has stopped by itself. */
  running: boolean;
  /** How it ended, once it has: `exit status: 1`. */
  exit: string | null;
}

export type LogLevel = "debug" | "info" | "warn" | "error";

/** One entry of a machine's log. See `disrupt_machine::LogEntry`. */
export interface LogEntry {
  tNs: bigint;
  level: LogLevel;
  /** The part of viam-server that wrote it, such as `rdk.resource_manager`. */
  logger: string;
  /** The source file and line that wrote it. */
  caller: string;
  message: string;
  /** viam-server's structured fields, as JSON, or null. */
  fields: string | null;
}

/** The newest entries of a stretch of the log, oldest first. */
export interface LogPage {
  entries: LogEntry[];
  /** How many entries the stretch holds in all. */
  total: number;
}

/** A machine's configuration file and what it says. */
export interface MachineConfig {
  path: string;
  text: string;
}

/**
 * One change to a machine's configuration, kept to one component: its frame set (or
 * taken away with null), some of its attributes set (null taking one away), a whole
 * component added, or one taken out. Everything else is kept as written.
 */
export type ConfigChange =
  | {
      kind: "frame";
      component: string;
      frame: Record<string, unknown> | null;
    }
  | {
      kind: "attributes";
      component: string;
      set: Record<string, unknown>;
    }
  | { kind: "add"; component: Record<string, unknown> }
  | { kind: "remove"; component: string };

/** What a configuration was, and is or would be with changes made to it. */
export interface ConfigChanged {
  before: string;
  after: string;
  /** Whether the change was saved, or only worked out. */
  saved: boolean;
}

/** An API key for a machine, as Viam's app shows it. */
export interface ApiKey {
  id: string;
  key: string;
}

/**
 * Something to tell one component to do, in viam-server's units. See
 * `disrupt_machine::Command` for what each does.
 */
export type Command =
  | { do: "stop" }
  /** From -1 (full backwards) to 1. */
  | { do: "motor_power"; power: number }
  | { do: "motor_go_for"; rpm: number; revolutions: number }
  /** `position` in revolutions from the motor's zero. */
  | { do: "motor_go_to"; rpm: number; position: number }
  | { do: "motor_rpm"; rpm: number }
  /** Whole degrees. */
  | { do: "servo_move"; angle: number }
  /** Millimetres a second forwards; degrees a second, positive turning left. */
  | { do: "base_velocity"; linear: number; angular: number }
  /** Each from -1 to 1. */
  | { do: "base_power"; linear: number; angular: number }
  /** Whole millimetres, back if negative; millimetres a second. */
  | { do: "base_straight"; distance: number; speed: number }
  /** Degrees, positive turning left; degrees a second. */
  | { do: "base_spin"; angle: number; speed: number }
  | { do: "gripper_open" }
  | { do: "gripper_grab" }
  /** One per joint from the base out: degrees, or millimetres for a sliding joint. */
  | { do: "arm_joints"; positions: number[] }
  /**
   * Where the end of an arm should be, in its own frame: millimetres, then the
   * direction it points and degrees of turn about that direction.
   */
  | {
      do: "arm_pose";
      x: number;
      y: number;
      z: number;
      o_x: number;
      o_y: number;
      o_z: number;
      theta: number;
    }
  /** Millimetres and millimetres a second, one of each per axis. */
  | { do: "gantry_move"; positions: number[]; speeds: number[] }
  | { do: "gantry_home" }
  /** Counted from 0. */
  | { do: "switch_set"; position: number }
  | { do: "button_push" }
  | { do: "board_gpio"; pin: string; high: boolean }
  /** From 0 to 1. */
  | { do: "board_pwm"; pin: string; duty: number }
  | { do: "board_pwm_frequency"; pin: string; hz: number }
  | { do: "board_analog_write"; pin: string; value: number }
  | { do: "input_event"; control: string; event: string; value: number };

/** Kinds of agent call, by what they risk. Stopping is in none: it is always allowed. */
export type AgentGroup = "read" | "move";

/** What happens when an agent makes a call of a group. */
export type AgentRule = "allow" | "ask" | "refuse";

export type AgentPolicy = Record<AgentGroup, AgentRule>;

export type AgentCallState =
  | "asking"
  | "running"
  | "done"
  | "failed"
  | "refused";

/** Who let a call go ahead, or stopped it. */
export type AgentDecider = "rule" | "operator" | "timeout" | "stop" | "agent";

/**
 * What an entry in the record of calls is: an agent's call, or the operator holding
 * agents' moves with Stop (`hold`) or allowing them again (`allow`).
 */
export type AgentCallKind = "agent" | "hold" | "allow";

/** One call an agent made. See `disrupt_agent::Call`. */
export interface AgentCall {
  call: number;
  /** The agent, by the name it gave, such as "Claude Code". */
  agent: string;
  tool: string;
  /** What it does, in words, such as "Turn motor1 2 revolutions at 60 rpm". */
  words: string;
  arguments: Record<string, unknown>;
  /** Null for a stop. */
  group: AgentGroup | null;
  tStartNs: bigint;
  /** Null while it is still asking or running. */
  tEndNs: bigint | null;
  state: AgentCallState;
  decidedBy: AgentDecider;
  /** A short result, or why it failed or was refused. */
  outcome: string;
  kind: AgentCallKind;
  /**
   * The plan it showed or ran, to fetch with `planned`: a move of an arm's end,
   * planned before it was put to the operator. Null for any other call.
   */
  plan: number | null;
}

/** Agent access as the operator sees it. */
export interface AgentsStatus {
  /** How many agents are connected now. */
  connected: number;
  policy: AgentPolicy;
  /** Calls waiting for the operator, oldest first. */
  asking: AgentCall[];
  /**
   * When the operator's Stop began holding agents' moves, or null while agents may
   * move within the rules. Agents may look while held.
   */
  heldSinceNs: bigint | null;
  /** What an agent runs to reach this app, ready for a shell; null when none can. */
  command: string | null;
  /** Why agents cannot reach this app, when they cannot. */
  problem: string | null;
}

/** A coding agent whose usage limits the engine reads. */
export type CodingAgent = "claude" | "codex";

/** One allowance of a coding agent's plan: a share of its usage over a stretch of time. */
export interface UsageWindow {
  /** What the agent's maker calls it: `Session`, `Weekly`, `Weekly · Fable`. */
  label: string;
  /** How much of it is used, from 0 to 100. */
  usedPercent: number;
  /** When it is given back, in milliseconds since the Unix epoch, if the agent said. */
  resetsMs: number | null;
  /** How long the window is, in milliseconds, if known. */
  lengthMs: number | null;
}

/**
 * A coding agent's usage limits, as its own program reports them with the sign-in it
 * already has, or why they could not be read.
 */
export interface AgentUsage {
  agent: CodingAgent;
  /** The plan, as the agent names it (`team`, `max`, `plus`), if it said. */
  plan: string | null;
  /** Its windows; empty when there is a problem. */
  windows: UsageWindow[];
  /** Why there are no windows, in words, when there are none. */
  problem: string | null;
}

/** A model an agent's program offers, as the program lists it. */
export interface AssistantModel {
  /** What the program is told to use it by: `sonnet`, `gpt-6.2-sol`. */
  id: string;
  /** Its name as the program shows it: `Sonnet 5.5`. */
  name: string;
  description: string;
  /** Whether the program uses it when told nothing. */
  default: boolean;
}

/** A picture a tool gave the assistant, such as a camera's. */
export interface AssistantPicture {
  mime: string;
  /** Its bytes in base64. */
  data: string;
}

/** One thing that happened in a conversation with the built-in assistant, in order. */
export type AssistantEvent =
  /** The person said `text`. */
  | { kind: "said"; text: string }
  /** The next piece of the assistant's answer. */
  | { kind: "text"; text: string }
  /** The next piece of what it thought, as far as its program shows it. */
  | { kind: "thinking"; text: string }
  /** The assistant called a tool; `tool_done` with the same `call` follows. */
  | { kind: "tool"; call: number; name: string; arguments: unknown }
  /**
   * A tool answered: whether it did what was asked, the start of what it said, its
   * structured answer when it has one small enough, and its pictures.
   */
  | {
      kind: "tool_done";
      call: number;
      ok: boolean;
      text: string;
      data?: unknown;
      pictures?: AssistantPicture[];
    }
  /** The answer ended: stopped by the person, or failed with `error`. */
  | { kind: "done"; stopped: boolean; error: string | null }
  /** The agent's program has gone, and the conversation with it. */
  | { kind: "ended"; reason: string };

/** A conversation's events from some point on, and where to read from next. */
export interface AssistantRead {
  events: AssistantEvent[];
  next: number;
}

/** The newest calls of a stretch of time, oldest first. */
export interface CallPage {
  calls: AgentCall[];
  /** How many calls the stretch holds in all. */
  total: number;
}

type WireAgentCall = Omit<AgentCall, "tStartNs" | "tEndNs" | "decidedBy"> & {
  t_start_ns: string;
  t_end_ns: string | null;
  decided_by: AgentDecider;
};

const agentCall = ({
  t_start_ns,
  t_end_ns,
  decided_by,
  ...call
}: WireAgentCall): AgentCall => ({
  ...call,
  tStartNs: BigInt(t_start_ns),
  tEndNs: t_end_ns === null ? null : BigInt(t_end_ns),
  decidedBy: decided_by,
});

/** One motion service a stop told to end its teleop. */
export interface TeleopEnded {
  service: string;
  /** Why it did not say it had ended its teleop, or null when it did. */
  problem: string | null;
}

/** What a stop did besides stopping everything that can move. */
export interface Stopped {
  /** Every motion service told to end its teleop. */
  teleop: TeleopEnded[];
}

/** A kept version of the configuration of the machine this app runs. */
export interface ConfigVersionInfo {
  /** When it was kept, on this computer's clock; names it. */
  tNs: bigint;
  /** Saved by this app, or found in the file: as first run, or changed elsewhere. */
  source: "here" | "file";
  bytes: number;
}

/** The kept versions of a configuration, newest first. */
export interface ConfigVersionList {
  /** False when the engine keeps none. */
  kept: boolean;
  versions: ConfigVersionInfo[];
}

/** What a new machine starts with: viam-server's fake parts, or nothing. */
export type MachineParts = "simulated" | "none";

/** A machine this app made, to run on this computer. */
export interface MadeMachine {
  /** What it is called, which is also its file's name. */
  name: string;
  /** Its configuration file, which `run` starts it from. */
  config: string;
  /** Where it serves, from its configuration; null when that cannot be read. */
  address: string | null;
  /** The names of the components in its configuration. */
  components: string[];
  /** Why its file is not a configuration, when it is not. */
  problem: string | null;
}

/** The machines this app made, and where it keeps them. */
export interface MadeMachines {
  /** Null when this app keeps none, and so can make none. */
  folder: string | null;
  /** By name. */
  machines: MadeMachine[];
}

/** A Foxglove layout kept as a dashboard, and what of it the app does not show. */
export interface ImportedLayout extends KeptDashboards {
  /** What of the layout is not shown, in words; empty when everything is. */
  unshown: string[];
}

/** A machine's dashboards, as the engine keeps them. */
export interface KeptDashboards {
  /** False when this app keeps no dashboards; then every machine has none. */
  kept: boolean;
  /** Changes whenever any machine's dashboards do; give it back to hear only of changes. */
  revision: number;
  /** The one shown; null with `dashboards`, when nothing changed since the revision asked. */
  shown: string | null;
  /**
   * In the order they were made, as the engine keeps them, which may be older than
   * this app: read each with `loadDashboard`. Null when nothing changed.
   */
  dashboards: unknown[] | null;
}

/** A recording being written. */
export interface ActiveRecording {
  /** How to name it in other requests: its path inside the recordings folder. */
  file: string;
  /** The name the operator gave it, or empty for one made on its own. */
  name: string;
  /** The address of the machine recorded. */
  machine: string;
  startedNs: bigint;
}

/** What is being recorded now. */
export interface RecordingStatus {
  /** Where recordings are kept, or null when recording is turned off. */
  folder: string | null;
  /** The recording made on its own while a machine is connected. */
  auto: ActiveRecording | null;
  /** The recording the operator started, until they end it. */
  named: ActiveRecording | null;
  /** Why the last recording stopped early, such as a full disk. */
  problem: string | null;
  /** The episode begun and not yet ended. */
  episode: OpenEpisode | null;
}

/**
 * A stretch of a machine's time the operator named, to come back to. See
 * `disrupt_recorder::Episode`.
 */
export interface Episode {
  /** Its number, never given to another. */
  episode: number;
  name: string;
  t0Ns: bigint;
  t1Ns: bigint;
  /** What happened, in as many lines as it takes; empty until someone writes one. */
  note: string;
  /** `operator`, or the name of the agent that marked it. */
  by: string;
}

/** An episode begun and not yet ended. */
export interface OpenEpisode {
  /** The number it will have. */
  episode: number;
  name: string;
  /** The address of the machine it is happening on. */
  machine: string;
  startedNs: bigint;
}

/** The episodes in a stretch of time, and the one still open. */
export interface EpisodePage {
  /** Oldest first. */
  episodes: Episode[];
  /** The one begun and not yet ended, when it is of the machine shown. */
  open: OpenEpisode | null;
}

/** What to look for in the recordings: a signal on one side of a value. */
export interface Wanted {
  /** The signal's name, such as `motor1/position`. */
  signal: string;
  side: "above" | "below";
  value: number;
}

/** One stretch during which a signal stayed on the side looked for. */
export interface FoundStretch {
  /** The first sample on that side. */
  t0Ns: bigint;
  /** The first sample back on the other side, or the gap or last sample, that ended it. */
  t1Ns: bigint;
  /** The sample furthest on that side. */
  extreme: number;
}

/** The stretches found in one recording. */
export interface FoundIn {
  /** The recording, as `RecordingFile.file` names it. */
  file: string;
  /** The signal's unit in this recording. */
  unit: string;
  /** Oldest first. */
  stretches: FoundStretch[];
  /** How many more there were past the limit. */
  more: number;
}

/** What a search of the recordings came to. See `disrupt_recorder::Search`. */
export interface Found {
  /** The recordings with at least one stretch, newest first. */
  recordings: FoundIn[];
  /** How many recordings hold the signal and were read through. */
  searched: number;
  /** How many are being written, and are searched once they end. */
  writing: number;
  /** How many could not be searched: unfinished or unreadable. */
  unread: number;
}

/**
 * A signal of the machine connected, watched for going above or below a value; an
 * episode is marked each time it does. See `disrupt_recorder::Alert`.
 */
export interface Alert extends Wanted {
  /** Its number, never given to another. */
  alert: number;
  /** When the signal went past the value, if it is there now. */
  sinceNs: bigint | null;
}

/** A signal some recording holds. */
export interface RecordedSignal {
  name: string;
  unit: string;
}

/** One recording in the folder. */
export interface RecordingFile {
  file: string;
  /** The file's name without its extension. */
  name: string;
  /** False for one the app may delete to make room. */
  kept: boolean;
  /** The address of the machine recorded, when the file says. */
  machine: string | null;
  /** When the first and last things in it happened; null while it is being written. */
  t0Ns: bigint | null;
  t1Ns: bigint | null;
  bytes: number;
  /** True while it is being written. */
  writing: boolean;
  /** Why it cannot be played back, when it cannot. */
  problem: string | null;
  /** The episodes with any part in it, oldest first. */
  episodes: Episode[];
}

type WireActive = Omit<ActiveRecording, "startedNs"> & { started_ns: string };

const activeRecording = (wire: WireActive | null): ActiveRecording | null =>
  wire && {
    file: wire.file,
    name: wire.name,
    machine: wire.machine,
    startedNs: BigInt(wire.started_ns),
  };

type WireEpisode = Omit<Episode, "t0Ns" | "t1Ns"> & {
  t0_ns: string;
  t1_ns: string;
};

const episode = ({ t0_ns, t1_ns, ...wire }: WireEpisode): Episode => ({
  ...wire,
  t0Ns: BigInt(t0_ns),
  t1Ns: BigInt(t1_ns),
});

type WireOpenEpisode = Omit<OpenEpisode, "startedNs"> & { started_ns: string };

const openEpisode = (wire: WireOpenEpisode | null): OpenEpisode | null =>
  wire && {
    episode: wire.episode,
    name: wire.name,
    machine: wire.machine,
    startedNs: BigInt(wire.started_ns),
  };

type WireRecordingFile = Omit<RecordingFile, "t0Ns" | "t1Ns" | "episodes"> & {
  t0_ns: string | null;
  t1_ns: string | null;
  episodes: WireEpisode[];
};

/** A control loop's gains. */
export interface Gains {
  p: number;
  i: number;
  d: number;
}

/**
 * How a step of a motor's control loop went. Times are in milliseconds from when the
 * speed was asked for; speeds in revolutions a minute. See `disrupt_engine::step`.
 */
export interface StepRun {
  fromNs: bigint;
  /** How long the speed was held. */
  heldMs: number;
  /** The speed asked for. */
  target: number;
  /** `[ms, rpm]` pairs, from a little before the step to a little after. */
  speeds: [number, number][];
  /** From 10 % to 90 % of the target, or null if it never got to 90 %. */
  riseMs: number | null;
  /** How far past the target it went, as a share of it; 0 if it never passed it. */
  overshoot: number;
  /** When it last entered 5 % of the target and stayed, or null if it never did. */
  settlingMs: number | null;
  /** The mean speed over the step's last quarter, less the target, or null. */
  steadyError: number | null;
  /**
   * Whether the motor's position was read on the machine by Disrupt's sampler and
   * timed there, so speed was measured over a shorter window.
   */
  sampled: boolean;
}

/** What a component said once it had done what it was told. */
export interface Controlled {
  /** After a grab: whether the gripper is holding something. Null otherwise. */
  holding: boolean | null;
}

/**
 * What places a base in the Scene: a movement sensor or SLAM service by name, nothing
 * (`source: null`), or the app's own choice (`"automatic"`).
 */
export type BaseChoice = { source: string | null } | "automatic";

/** One moment of a path: the signals' values then, in the order asked, NaN for a gap. */
export interface PathPoint {
  tNs: bigint;
  values: number[];
}

export interface Catalog {
  signals: SignalInfo[];
  /** Newest timestamp held by the engine, or null when it has no data. */
  latestNs: bigint | null;
}

export interface FrameRequest {
  signals: number[];
  /** Length of the window in nanoseconds. */
  spanNs: number;
  /** Number of min/max buckets, normally the plot width in device pixels. */
  buckets: number;
  /** End of the window. Omit to follow the newest data. */
  t1Ns?: bigint;
}

export interface ReadRequest {
  signals: number[];
  /** Both ends of the stretch to read, nanoseconds since the Unix epoch, included. */
  t0Ns: bigint;
  t1Ns: bigint;
}

/** One sample exactly as the engine stored it. */
export interface Sample {
  tNs: bigint;
  /** `NaN` where the signal has a gap. */
  value: number;
}

/**
 * What one signal did over a stretch of time, at full precision. See
 * `disrupt_engine::Reading` for what each part means.
 */
export interface Reading {
  signalId: number;
  /** The newest sample at or before the start, or null if none is stored. */
  atStart: Sample | null;
  /** The newest sample at or before the end, or null if none is stored. */
  atEnd: Sample | null;
  /** The samples from start to end, both included, or null when none is a number. */
  summary: { count: number; min: number; max: number; mean: number } | null;
}

interface Pending<T> {
  resolve: (value: T) => void;
  reject: (reason: Error) => void;
}

interface WireSample {
  t_ns: string;
  /** JSON has no way to write `NaN`, so a gap arrives as null. */
  value: number | null;
}

interface WireReading {
  signal: number;
  at_start: WireSample | null;
  at_end: WireSample | null;
  summary: Reading["summary"];
}

const sample = (wire: WireSample | null): Sample | null =>
  wire && { tNs: BigInt(wire.t_ns), value: wire.value ?? Number.NaN };

interface WireAlert extends Wanted {
  alert: number;
  since_ns: string | null;
}

function alert({ since_ns, ...wire }: WireAlert): Alert {
  return { ...wire, sinceNs: since_ns === null ? null : BigInt(since_ns) };
}

type TextReply =
  | { type: "catalog"; signals: SignalInfo[]; latest_ns: string | null }
  | { type: "reading"; id: number; readings: WireReading[] }
  | { type: "profile"; id: number; root: FrameNode }
  | ({
      type: "machine";
      id: number;
      key_id: string | null;
      key_problem: KeyProblem | null;
      access: WireAccess | null;
      sampling: {
        service: string;
        components: string[];
        rate_hz: number;
        dropped: number;
      } | null;
      health: WireHealth | null;
      resources: WireResource[];
    } & Omit<
      MachineStatus,
      "keyId" | "keyProblem" | "access" | "sampling" | "health" | "resources"
    >)
  | { type: "stopped"; id: number; teleop: TeleopEnded[] }
  | {
      type: "frames";
      id: number;
      revision: number | null;
      system: FrameSystem | null;
    }
  | {
      type: "path";
      id: number;
      points: Array<{ t_ns: string; values: Array<number | null> }>;
    }
  | { type: "placed_base"; id: number }
  | {
      type: "obstacles";
      id: number;
      revision: number;
      obstacles: Obstacle[] | null;
      stores: StoreState[];
    }
  | WireCalibrationReply
  | { type: "plan"; id: number; plan: WirePlan }
  | { type: "plan_ran"; id: number }
  | {
      type: "move_limit";
      id: number;
      speed_deg_s: number;
      accel_deg_s2: number;
    }
  | { type: "recorded_plans"; id: number; plans: WireRecordedPlan[] }
  | ({ type: "drawings"; id: number; cleared_ns: string | null } & Omit<
      Drawings,
      "clearedNs"
    >)
  | { type: "drawings_cleared"; id: number; removed: number }
  | { type: "controlled"; id: number; holding: boolean | null }
  | { type: "command_result"; id: number; result: Record<string, unknown> }
  | {
      type: "logs";
      id: number;
      entries: (Omit<LogEntry, "tNs"> & { t_ns: string })[];
      total: number;
    }
  | { type: "probed"; id: number; up: boolean[] }
  | {
      type: "usage_limits";
      id: number;
      agents: {
        agent: CodingAgent;
        plan: string | null;
        windows: {
          label: string;
          used_percent: number;
          resets_ms: number | null;
          length_ms: number | null;
        }[];
        problem: string | null;
        checked_ms: number;
      }[];
    }
  | { type: "config"; id: number; path: string; text: string }
  | { type: "config_saved"; id: number }
  | {
      type: "config_changed";
      id: number;
      before: string;
      after: string;
      saved: boolean;
    }
  | {
      type: "machines";
      id: number;
      folder: string | null;
      machines: MadeMachine[];
    }
  | { type: "made"; id: number; machine: MadeMachine }
  | {
      type: "dashboards";
      id: number;
      kept: boolean;
      revision: number;
      shown: string | null;
      dashboards: unknown[] | null;
    }
  | {
      type: "imported";
      id: number;
      kept: boolean;
      revision: number;
      shown: string | null;
      dashboards: unknown[] | null;
      unshown: string[];
    }
  | { type: "layout"; id: number; text: string }
  | {
      type: "config_versions";
      id: number;
      kept: boolean;
      versions: { t_ns: string; source: "here" | "file"; bytes: number }[];
    }
  | { type: "config_version"; id: number; t_ns: string; text: string }
  | {
      type: "agents";
      id: number;
      connected: number;
      policy: AgentPolicy;
      asking: WireAgentCall[];
      held_since_ns: string | null;
      command: string | null;
      problem: string | null;
    }
  | { type: "calls"; id: number; calls: WireAgentCall[]; total: number }
  | {
      type: "health_changes";
      id: number;
      changes: (Omit<HealthChange, "tNs"> & { t_ns: string })[];
      total: number;
    }
  | { type: "decided"; id: number; found: boolean }
  | {
      type: "recording";
      id: number;
      folder: string | null;
      auto: WireActive | null;
      named: WireActive | null;
      problem: string | null;
      episode: WireOpenEpisode | null;
    }
  | { type: "recordings"; id: number; files: WireRecordingFile[] }
  | {
      type: "episodes";
      id: number;
      episodes: WireEpisode[];
      open: WireOpenEpisode | null;
    }
  | { type: "episode"; id: number; episode: WireEpisode }
  | { type: "episode_deleted"; id: number }
  | { type: "kept"; id: number; file: string }
  | {
      type: "found";
      id: number;
      recordings: {
        file: string;
        unit: string;
        stretches: { t0_ns: string; t1_ns: string; extreme: number }[];
        more: number;
      }[];
      searched: number;
      writing: number;
      unread: number;
    }
  | { type: "recorded_signals"; id: number; signals: RecordedSignal[] }
  | { type: "cameras"; id: number; cameras: string[] }
  | { type: "clouds"; id: number; cameras: string[] }
  | { type: "segmenters"; id: number; cameras: Segmenter[] }
  | { type: "vision"; id: number; services: VisionService[] }
  | { type: "alerts"; id: number; alerts: WireAlert[] }
  | { type: "alert"; id: number; alert: WireAlert }
  | { type: "alert_deleted"; id: number }
  | { type: "gains"; id: number; motor: string; gains: Gains | null }
  | {
      type: "step";
      id: number;
      from_ns: string;
      held_ms: number;
      target: number;
      speeds: [number, number][];
      rise_ms: number | null;
      overshoot: number;
      settling_ms: number | null;
      steady_error: number | null;
      sampled: boolean;
    }
  | { type: "shell_opened"; id: number; shell: number }
  | { type: "shell_written"; id: number }
  | { type: "shell_resized"; id: number }
  | { type: "shell_output"; id: number; data: string; ended: string | null }
  | { type: "shell_closed"; id: number }
  | { type: "assistant_started"; id: number; conversation: number }
  | {
      type: "assistant_models";
      id: number;
      agent: CodingAgent;
      models: AssistantModel[];
    }
  | { type: "assistant_model_set"; id: number }
  | { type: "assistant_said"; id: number }
  | { type: "assistant_stopped"; id: number }
  | { type: "assistant_closed"; id: number }
  | {
      type: "assistant_events";
      id: number;
      events: AssistantEvent[];
      next: number;
    }
  | { type: "on_screen"; id: number }
  | { type: "platform_recordings"; id: number }
  | { type: "platform_link"; id: number; link: string }
  | { type: "platform_account"; id: number; standing: unknown }
  | { type: "error"; id: number | null; message: string; confirm?: string };

/** Gives a reply to the request waiting for it, if one is. */
function settle<T>(waiting: Map<number, Pending<T>>, id: number, value: T) {
  const pending = waiting.get(id);
  waiting.delete(id);
  pending?.resolve(value);
}

export class DataLink {
  private nextId = 1;
  private readonly frames = new Map<number, Pending<Frame>>();
  private readonly reads = new Map<number, Pending<Reading[]>>();
  private readonly profiles = new Map<number, Pending<FrameNode>>();
  private readonly machines = new Map<number, Pending<MachineStatus>>();
  private readonly stops = new Map<number, Pending<Stopped>>();
  private readonly controls = new Map<number, Pending<Controlled>>();
  private readonly logPages = new Map<number, Pending<LogPage>>();
  private readonly configs = new Map<number, Pending<MachineConfig>>();
  private readonly saves = new Map<number, Pending<void>>();
  private readonly configChanges = new Map<number, Pending<ConfigChanged>>();
  private readonly commandResults = new Map<
    number,
    Pending<Record<string, unknown>>
  >();
  private readonly pictures = new Map<number, Pending<Picture>>();
  private readonly onScreenSaid = new Map<number, Pending<void>>();
  /** How many panels have each camera on screen, by name. */
  private readonly onScreen = new Map<string, number>();
  /** The cameras the engine was last told are on screen, so it is not told twice. */
  private onScreenTold = "[]";
  /** Set while telling the engine waits for the end of the current task. */
  private onScreenTelling = false;
  private readonly cloudReplies = new Map<number, Pending<PointCloud>>();
  private readonly cloudLists = new Map<number, Pending<string[]>>();
  private readonly segmentReplies = new Map<number, Pending<Segments>>();
  private readonly segmenterLists = new Map<number, Pending<Segmenter[]>>();
  private readonly agentStatuses = new Map<number, Pending<AgentsStatus>>();
  private readonly callPages = new Map<number, Pending<CallPage>>();
  private readonly healthPages = new Map<number, Pending<HealthChangePage>>();
  private readonly decisions = new Map<number, Pending<boolean>>();
  private readonly recordingStatuses = new Map<
    number,
    Pending<RecordingStatus>
  >();
  private readonly recordingLists = new Map<number, Pending<RecordingFile[]>>();
  private readonly keeps = new Map<number, Pending<string>>();
  private readonly finds = new Map<number, Pending<Found>>();
  private readonly signalLists = new Map<number, Pending<RecordedSignal[]>>();
  private readonly cameraLists = new Map<number, Pending<string[]>>();
  private readonly visionLists = new Map<number, Pending<VisionService[]>>();
  private readonly frameSystems = new Map<number, Pending<FramesReply>>();
  private readonly paths = new Map<number, Pending<PathPoint[]>>();
  private readonly basePlacings = new Map<number, Pending<void>>();
  private readonly obstacleLists = new Map<
    number,
    Pending<ReportedObstacles>
  >();
  private readonly plans = new Map<number, Pending<Plan>>();
  /** Every calibration reply; each request knows which it gets. */
  private readonly calibrations = new Map<number, Pending<unknown>>();
  private readonly planRuns = new Map<number, Pending<void>>();
  private readonly moveLimits = new Map<number, Pending<MoveLimit>>();
  private readonly drawingLists = new Map<number, Pending<Drawings>>();
  private readonly recordedPlanLists = new Map<
    number,
    Pending<RecordedPlan[]>
  >();
  private readonly drawingClears = new Map<number, Pending<number>>();
  private readonly alertLists = new Map<number, Pending<Alert[]>>();
  private readonly alertReplies = new Map<number, Pending<Alert>>();
  private readonly alertDeletes = new Map<number, Pending<void>>();
  private readonly episodePages = new Map<number, Pending<EpisodePage>>();
  private readonly episodeReplies = new Map<number, Pending<Episode>>();
  private readonly episodeDeletes = new Map<number, Pending<void>>();
  private readonly gainReplies = new Map<number, Pending<Gains | null>>();
  private readonly steps = new Map<number, Pending<StepRun>>();
  private readonly probes = new Map<number, Pending<boolean[]>>();
  private readonly usageLimitReads = new Map<number, Pending<AgentUsage[]>>();
  private readonly madeLists = new Map<number, Pending<MadeMachines>>();
  private readonly mades = new Map<number, Pending<MadeMachine>>();
  private readonly dashboardReplies = new Map<
    number,
    Pending<KeptDashboards>
  >();
  private readonly layoutImports = new Map<number, Pending<ImportedLayout>>();
  private readonly layoutExports = new Map<number, Pending<string>>();
  private readonly versionLists = new Map<number, Pending<ConfigVersionList>>();
  private readonly versionTexts = new Map<number, Pending<string>>();
  private readonly shellOpens = new Map<number, Pending<number>>();
  /** Typing, changes of size and closing, which only say they were done. */
  private readonly shellDones = new Map<number, Pending<void>>();
  private readonly shellReads = new Map<number, Pending<ShellOutput>>();
  private readonly assistantStarts = new Map<number, Pending<number>>();
  /** Saying, stopping and closing, which only say they were done. */
  private readonly assistantDones = new Map<number, Pending<void>>();
  private readonly assistantReads = new Map<number, Pending<AssistantRead>>();
  private readonly assistantModelLists = new Map<
    number,
    Pending<AssistantModel[]>
  >();
  /** Every reply about the ROS bridge; each request knows which it gets. */
  private readonly bridgeReplies = new Map<number, Pending<BridgeReply>>();
  /** Data platform servers' recordings, and where one is read from. */
  private readonly platformListings = new Map<
    number,
    Pending<PlatformListing>
  >();
  private readonly platformLinks = new Map<number, Pending<string>>();
  /** Where the app stands with servers' sign-in. */
  private readonly platformAccounts = new Map<
    number,
    Pending<PlatformStanding>
  >();
  /** Catalog requests carry no id; replies arrive in the order they were asked. */
  private readonly catalogs: Pending<Catalog>[] = [];
  /** What the engine said before it closed the link, when it said anything. */
  private closing: string | null = null;

  private constructor(private readonly socket: WebSocket) {
    socket.binaryType = "arraybuffer";
    socket.onmessage = (event) => this.onMessage(event.data);
    socket.onclose = () =>
      this.failAll(new Error(this.closing ?? "data link closed"));
  }

  /**
   * Opens a link to the engine.
   *
   * Pass `signal` when the caller might stop wanting the link, such as a component
   * that can be unmounted while still connecting. Aborting it closes the socket
   * whether it is still connecting or already open, so a caller that gives up can
   * never leave a connection behind.
   *
   * Pass `recording`, a file from `recordings()`, to play that recording back instead:
   * the link then answers plots, logs, agent calls and pictures from it, refuses
   * anything that would change the machine, and still stops the live machine.
   */
  static connect(
    endpoint: DataEndpoint,
    signal?: AbortSignal,
    recording?: string,
  ): Promise<DataLink> {
    return new Promise((resolve, reject) => {
      const abandoned = () => new Error("connection abandoned");
      if (signal?.aborted) {
        reject(abandoned());
        return;
      }
      const played =
        recording === undefined
          ? ""
          : `&recording=${encodeURIComponent(recording)}`;
      const url = `${endpoint.url}/?token=${encodeURIComponent(endpoint.token)}${played}`;
      const socket = new WebSocket(url);
      signal?.addEventListener(
        "abort",
        () => {
          socket.close();
          reject(abandoned());
        },
        { once: true },
      );
      socket.onopen = () => {
        // Closing a socket that is still connecting does not always stop it opening.
        if (signal?.aborted) socket.close();
        else resolve(new DataLink(socket));
      };
      // The browser hides the reason (refused, wrong token, …) from scripts.
      socket.onerror = () =>
        reject(new Error(`could not connect to the engine at ${endpoint.url}`));
    });
  }

  /** How many requests have been sent and not yet answered. */
  get waiting(): number {
    return (
      this.frames.size +
      this.reads.size +
      this.profiles.size +
      this.machines.size +
      this.stops.size +
      this.controls.size +
      this.logPages.size +
      this.configs.size +
      this.saves.size +
      this.configChanges.size +
      this.commandResults.size +
      this.pictures.size +
      this.onScreenSaid.size +
      this.cloudReplies.size +
      this.cloudLists.size +
      this.segmentReplies.size +
      this.segmenterLists.size +
      this.agentStatuses.size +
      this.callPages.size +
      this.healthPages.size +
      this.decisions.size +
      this.recordingStatuses.size +
      this.recordingLists.size +
      this.keeps.size +
      this.finds.size +
      this.signalLists.size +
      this.cameraLists.size +
      this.visionLists.size +
      this.frameSystems.size +
      this.paths.size +
      this.basePlacings.size +
      this.obstacleLists.size +
      this.plans.size +
      this.calibrations.size +
      this.planRuns.size +
      this.moveLimits.size +
      this.drawingLists.size +
      this.recordedPlanLists.size +
      this.drawingClears.size +
      this.alertLists.size +
      this.alertReplies.size +
      this.alertDeletes.size +
      this.episodePages.size +
      this.episodeReplies.size +
      this.episodeDeletes.size +
      this.gainReplies.size +
      this.steps.size +
      this.probes.size +
      this.usageLimitReads.size +
      this.madeLists.size +
      this.mades.size +
      this.dashboardReplies.size +
      this.layoutImports.size +
      this.layoutExports.size +
      this.versionLists.size +
      this.versionTexts.size +
      this.shellOpens.size +
      this.shellDones.size +
      this.shellReads.size +
      this.assistantStarts.size +
      this.assistantDones.size +
      this.assistantReads.size +
      this.assistantModelLists.size +
      this.platformListings.size +
      this.platformLinks.size +
      this.platformAccounts.size +
      this.catalogs.length
    );
  }

  catalog(): Promise<Catalog> {
    return new Promise((resolve, reject) => {
      const pending = { resolve, reject };
      this.catalogs.push(pending);
      this.send({ type: "catalog" }, (error) => {
        this.catalogs.splice(this.catalogs.indexOf(pending), 1);
        reject(error);
      });
    });
  }

  /** Reads values off the engine's stored samples, at full precision. */
  read(request: ReadRequest): Promise<Reading[]> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.reads.set(id, { resolve, reject });
      this.send(
        {
          type: "read",
          id,
          signals: request.signals,
          t0_ns: request.t0Ns.toString(),
          t1_ns: request.t1Ns.toString(),
        },
        (error) => {
          this.reads.delete(id);
          reject(error);
        },
      );
    });
  }

  /**
   * Where the robot's software spent its time from `t0Ns` up to `t1Ns`: every call
   * stack sampled then, summed into one call tree under a root called `all`.
   */
  profile(request: { t0Ns: bigint; t1Ns: bigint }): Promise<FrameNode> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.profiles.set(id, { resolve, reject });
      this.send(
        {
          type: "profile",
          id,
          t0_ns: request.t0Ns.toString(),
          t1_ns: request.t1Ns.toString(),
        },
        (error) => {
          this.profiles.delete(id);
          reject(error);
        },
      );
    });
  }

  frame(request: FrameRequest): Promise<Frame> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.frames.set(id, { resolve, reject });
      this.send(
        {
          type: "frame",
          id,
          signals: request.signals,
          span_ns: request.spanNs,
          buckets: request.buckets,
          // Absolute nanosecond timestamps exceed what a JSON number can hold exactly.
          t1_ns: request.t1Ns?.toString(),
        },
        (error) => {
          this.frames.delete(id);
          reject(error);
        },
      );
    });
  }

  /**
   * Starts connecting to the viam-server at `address` (`host:port`), dropping any
   * machine connected now. Answers at once; ask for `machine()` to follow how it goes.
   * Without `key`, the engine presents the key last given for this address, if any.
   */
  connectMachine(address: string, key?: ApiKey): Promise<MachineStatus> {
    return this.ask(
      key
        ? { type: "connect", address, key_id: key.id, key: key.key }
        : { type: "connect", address },
    );
  }

  /** Drops the machine connected now, if any. */
  disconnectMachine(): Promise<MachineStatus> {
    return this.ask({ type: "disconnect" });
  }

  /** What the machine connection is doing. */
  machine(): Promise<MachineStatus> {
    return this.ask({ type: "machine" });
  }

  /**
   * Stops everything on the connected machine that can move, ends every motion
   * service's teleop, and holds agents' moves until `allowAgents`.
   */
  stop(): Promise<Stopped> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.stops.set(id, { resolve, reject });
      this.send({ type: "stop", id }, (error) => {
        this.stops.delete(id);
        reject(error);
      });
    });
  }

  /**
   * Tells the component called `component` to do `command`, and finishes once it has.
   * A move over a distance finishes when the move does, which can take minutes; other
   * requests, a stop above all, are answered meanwhile.
   */
  control(
    component: string,
    command: Command,
    confirmed = false,
  ): Promise<Controlled> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.controls.set(id, { resolve, reject });
      const message = { type: "control", id, component, command };
      this.send(confirmed ? { ...message, confirmed } : message, (error) => {
        this.controls.delete(id);
        reject(error);
      });
    });
  }

  /**
   * Starts viam-server from the configuration file `config` on this computer and
   * connects to it. `~/` stands for the home folder. Answers once it has started.
   */
  runMachine(config: string): Promise<MachineStatus> {
    return this.ask({ type: "run", config });
  }

  /**
   * The newest `limit` entries the machine this app started wrote from `t0Ns` to
   * `t1Ns`, oldest first. Empty for a machine this app did not start.
   */
  logs(request: {
    t0Ns: bigint;
    t1Ns: bigint;
    limit?: number;
    /** The least serious level wanted; every level when absent. */
    minLevel?: LogLevel;
    /** Text an entry must mention, whatever its case; anything when absent. */
    text?: string;
  }): Promise<LogPage> {
    return this.request(this.logPages, {
      type: "logs",
      t0_ns: request.t0Ns.toString(),
      t1_ns: request.t1Ns.toString(),
      limit: request.limit,
      min_level: request.minLevel,
      text: request.text,
    });
  }

  /**
   * Whether anything answers at each of `addresses`, in the same order, without
   * connecting to them. The engine gives each a moment before counting it as down.
   */
  probe(addresses: readonly string[]): Promise<boolean[]> {
    return this.request(this.probes, { type: "probe", addresses });
  }

  /** The machines this app made, by name, and where it keeps them. */
  madeMachines(): Promise<MadeMachines> {
    return this.request(this.madeLists, { type: "machines" });
  }

  /**
   * Makes a machine called `name` to run on this computer, with `parts`, and resolves
   * with it once its configuration is written; `run` its `config` to start it.
   */
  newMachine(name: string, parts: MachineParts): Promise<MadeMachine> {
    return this.request(this.mades, { type: "new_machine", name, parts });
  }

  /** Deletes the machine this app made called `name`, and lists what is left. */
  deleteMachine(name: string): Promise<MadeMachines> {
    return this.request(this.madeLists, { type: "delete_machine", name });
  }

  /**
   * The dashboards of the machine at `machine`, its address, and which is shown; none
   * of them when nothing changed since revision `since`.
   */
  dashboards(machine: string, since?: number): Promise<KeptDashboards> {
    return this.request(this.dashboardReplies, {
      type: "dashboards",
      machine,
      ...(since === undefined ? {} : { since }),
    });
  }

  /**
   * Keeps `dashboard` for `machine`, in place of the one with its id or after the
   * others, and shows it if `show`. Refused, saying why, if the engine cannot show it.
   */
  saveDashboard(
    machine: string,
    dashboard: unknown,
    show = false,
  ): Promise<KeptDashboards> {
    return this.request(this.dashboardReplies, {
      type: "save_dashboard",
      machine,
      dashboard,
      show,
    });
  }

  /** Deletes the dashboard `id` of `machine`. */
  deleteDashboard(machine: string, id: string): Promise<KeptDashboards> {
    return this.request(this.dashboardReplies, {
      type: "delete_dashboard",
      machine,
      dashboard: id,
    });
  }

  /**
   * Keeps the Foxglove layout `text` as the dashboard `dashboard` of `machine`, called
   * `name`, and shows it if `show`; says what of it is not shown. Refused, saying why,
   * when `text` is not a layout.
   */
  importLayout(
    machine: string,
    dashboard: string,
    name: string,
    text: string,
    show = true,
  ): Promise<ImportedLayout> {
    return this.request(this.layoutImports, {
      type: "import_layout",
      machine,
      dashboard,
      name,
      text,
      show,
    });
  }

  /**
   * `dashboard` of `machine` as a Foxglove layout's text: written into the layout it was
   * imported from, byte for byte where nothing changed, else into one of its own.
   */
  exportLayout(machine: string, dashboard: unknown): Promise<string> {
    return this.request(this.layoutExports, {
      type: "export_layout",
      machine,
      dashboard,
    });
  }

  /** Shows the dashboard `id` of `machine`. */
  showDashboard(machine: string, id: string): Promise<KeptDashboards> {
    return this.request(this.dashboardReplies, {
      type: "show_dashboard",
      machine,
      dashboard: id,
    });
  }

  /** The configuration file of the machine this app started, and what it says. */
  config(): Promise<MachineConfig> {
    return this.request(this.configs, { type: "config" });
  }

  /** The kept versions of the configuration of the machine this app started, newest first. */
  configVersions(): Promise<ConfigVersionList> {
    return this.request(this.versionLists, { type: "config_versions" });
  }

  /** The text of the version kept at `tNs`. */
  configVersion(tNs: bigint): Promise<string> {
    return this.request(this.versionTexts, {
      type: "config_version",
      t_ns: tNs.toString(),
    });
  }

  /** Writes the configuration of the machine this app started; viam-server applies it. */
  saveConfig(text: string): Promise<void> {
    return this.request(this.saves, { type: "save_config", text });
  }

  /**
   * Makes `changes` to the configuration of the machine connected to, keeping all
   * else as written, and with `save` saves it as `saveConfig` does. Given `base`, the
   * text the changes were made against, it is refused when the configuration says
   * anything else now, rather than written over. Gives the text before and after.
   */
  changeConfig(
    changes: readonly ConfigChange[],
    options: { base?: string; save?: boolean } = {},
  ): Promise<ConfigChanged> {
    return this.request(this.configChanges, {
      type: "change_config",
      changes,
      base: options.base ?? null,
      save: options.save ?? false,
    });
  }

  /**
   * Sends `command`, a JSON object, to the `DoCommand` of the component called
   * `component`, and gives back its answer. What it means is up to the component's
   * driver. Like `control`, it may take as long as a move.
   */
  doCommand(
    component: string,
    command: Record<string, unknown>,
    confirmed = false,
  ): Promise<Record<string, unknown>> {
    return this.request(this.commandResults, {
      type: "do_command",
      component,
      command,
      ...(confirmed ? { confirmed } : {}),
    });
  }

  /**
   * The newest picture from the camera called `component`, from its sensor called
   * `source` when one is named. The engine takes every camera on its own; with
   * `atNs`, this gives the picture taken by then, from those kept or the recording
   * played back. Other requests are answered meanwhile.
   *
   * To show a camera live, give the time of the picture on screen as `afterNs` and
   * ask again when each arrives: the engine answers as soon as the camera has a newer
   * one, and asking is what tells it the camera is shown, so it takes it faster.
   * Naming a vision service as `vision` has it take each picture, from the camera's
   * first sensor, and say what it found in it (`Picture.vision`).
   */
  image(
    component: string,
    source?: string,
    atNs?: bigint,
    vision?: string,
    afterNs?: bigint,
  ): Promise<Picture> {
    return this.request(this.pictures, {
      type: "image",
      component,
      source,
      // The picture taken by then.
      at_ns: atNs?.toString(),
      vision,
      // Live only: one newer than this, waited for.
      after_ns: afterNs?.toString(),
    });
  }

  /**
   * Says the camera called `camera` is on screen, until the function given back is
   * called. Over a network the engine takes a camera only while something shows it or
   * a recording asks for it, so a panel that may show the camera's pictures of a
   * moment, not only live ones, says so for as long as it is open: its pictures are
   * then still taken, and there are some to show when it looks. Any number of panels
   * may say so of one camera; the engine hears only when the set of cameras changes,
   * once per task however many panels open or close in it.
   */
  showCamera(camera: string): () => void {
    this.onScreen.set(camera, (this.onScreen.get(camera) ?? 0) + 1);
    this.tellOnScreen();
    let released = false;
    return () => {
      if (released) return;
      released = true;
      const left = (this.onScreen.get(camera) ?? 1) - 1;
      if (left > 0) this.onScreen.set(camera, left);
      else this.onScreen.delete(camera);
      this.tellOnScreen();
    };
  }

  /** Tells the engine which cameras are on screen, once the current task ends. */
  private tellOnScreen(): void {
    if (this.onScreenTelling) return;
    this.onScreenTelling = true;
    queueMicrotask(() => {
      this.onScreenTelling = false;
      const cameras = [...this.onScreen.keys()].sort();
      const told = JSON.stringify(cameras);
      if (told === this.onScreenTold) return;
      this.onScreenTold = told;
      // Nothing to do if it fails: a link that closed has nothing on screen.
      this.request(this.onScreenSaid, { type: "on_screen", cameras }).catch(
        () => {},
      );
    });
  }

  /**
   * The newest point cloud from the camera called `component`, thinned by the engine
   * to at most `points`: no more than the view showing it has pixels. With `atNs`, the
   * one taken by then, from those kept or the recording played back. A camera can be
   * slow, so other requests are answered meanwhile; to show a cloud live, ask again
   * when each arrives.
   */
  cloud(component: string, points: number, atNs?: bigint): Promise<PointCloud> {
    return this.request(this.cloudReplies, {
      type: "cloud",
      component,
      points,
      at_ns: atNs?.toString(),
    });
  }

  /**
   * The cameras this link can show point clouds of, by name: the machine's that say
   * they give them, or those a recording played back has clouds of.
   */
  clouds(): Promise<string[]> {
    return this.request(this.cloudLists, { type: "clouds" });
  }

  /**
   * What the vision service called `service` finds in 3D in the view of the camera
   * called `camera` now, its objects' points thinned by the engine to at most `points`
   * in all. With `atNs`, what was found by then, from what is kept or the recording
   * played back, which needs no service. The engine asks a camera at most ten times a
   * second, so to show them live, ask again when each arrives.
   */
  segments(
    camera: string,
    service: string | null,
    points: number,
    atNs?: bigint,
  ): Promise<Segments> {
    return this.request(this.segmentReplies, {
      type: "segments",
      camera,
      service: service ?? undefined,
      points,
      at_ns: atNs?.toString(),
    });
  }

  /**
   * The cameras whose view a vision service segments in 3D, each with those services:
   * the machine's, or the cameras a recording played back has segments of.
   */
  segmenters(): Promise<Segmenter[]> {
    return this.request(this.segmenterLists, { type: "segmenters" });
  }

  /**
   * The vision services whose own camera is `camera`, by name. None for a recording
   * played back.
   */
  visionServices(camera: string): Promise<VisionService[]> {
    return this.request(this.visionLists, { type: "vision", camera });
  }

  /**
   * The gains of `motor`'s control loop, or null when it has none. Only a machine this
   * app runs has a configuration to read them from.
   */
  gains(motor: string): Promise<Gains | null> {
    return this.request(this.gainReplies, { type: "gains", motor });
  }

  /** Sets `motor`'s gains, once viam-server has rebuilt the motor with them. */
  setGains(motor: string, gains: Gains): Promise<Gains | null> {
    return this.request(this.gainReplies, {
      type: "set_gains",
      motor,
      ...gains,
    });
  }

  /**
   * Asks `motor` for `rpm` from rest, holds it for `seconds`, stops it, and measures
   * how it went. Stop ends it at once.
   */
  step(motor: string, rpm: number, seconds: number): Promise<StepRun> {
    return this.request(this.steps, { type: "step", motor, rpm, seconds });
  }

  /**
   * Has viam-server tune `motor`'s loop, and puts the gains it found into the
   * configuration. The motor moves meanwhile, and Stop does not end it.
   */
  autoTune(motor: string): Promise<Gains | null> {
    return this.request(this.gainReplies, { type: "auto_tune", motor });
  }

  /** What is being recorded now. */
  recording(): Promise<RecordingStatus> {
    return this.request(this.recordingStatuses, { type: "recording" });
  }

  /** Every recording, newest first. */
  recordings(): Promise<RecordingFile[]> {
    return this.request(this.recordingLists, { type: "recordings" });
  }

  /** Starts a recording called `name` of the machine connected, kept until deleted. */
  record(name: string): Promise<RecordingStatus> {
    return this.request(this.recordingStatuses, { type: "record", name });
  }

  /** Ends the recording started by `record`, once its file is finished. */
  endRecording(): Promise<RecordingStatus> {
    return this.request(this.recordingStatuses, { type: "end_recording" });
  }

  /**
   * Keeps a recording made on its own, so it is never deleted to make room. Keeping the
   * one being written finishes it and starts another. Resolves with its new file.
   */
  keep(file: string): Promise<string> {
    return this.request(this.keeps, { type: "keep", file });
  }

  /**
   * The stretches during which a signal was above or below a value, in every
   * finished recording. Reads through the recordings, so it can take a while.
   */
  find(wanted: Wanted): Promise<Found> {
    return this.request(this.finds, { type: "find", ...wanted });
  }

  /** The signals the finished recordings hold, by name. */
  recordedSignals(): Promise<RecordedSignal[]> {
    return this.request(this.signalLists, { type: "recorded_signals" });
  }

  /** The alerts set on the machine this link shows, oldest first. */
  alerts(): Promise<Alert[]> {
    return this.request(this.alertLists, { type: "alerts" });
  }

  /**
   * Watches a signal of the machine connected from now on, and marks an episode each
   * time it goes past the value and has come back.
   */
  setAlert(wanted: Wanted): Promise<Alert> {
    return this.request(this.alertReplies, { type: "set_alert", ...wanted });
  }

  /** Stops watching. A stretch under way is not marked. */
  deleteAlert(alert: number): Promise<void> {
    return this.request(this.alertDeletes, { type: "delete_alert", alert });
  }

  /**
   * The cameras this link can show pictures of, by name: the machine's, or those a
   * recording played back has pictures of.
   */
  cameras(): Promise<string[]> {
    return this.request(this.cameraLists, { type: "cameras" });
  }

  /**
   * The machine's frame system, to draw its scene: where each part sits, its shape,
   * and the signals that move its joints. See `disrupt_machine::FrameSystem`.
   */
  /**
   * Where `signals` went from `t0Ns` to `t1Ns`, as at most `points` moments: at each,
   * the first signal's newest sample in its stretch of the window, with the others'
   * values then. For drawing a path a rover drove, which needs pairs of values and not
   * each signal's range. A gap in a signal is NaN.
   */
  path(
    signals: readonly number[],
    t0Ns: bigint,
    t1Ns: bigint,
    points: number,
  ): Promise<PathPoint[]> {
    return this.request(this.paths, {
      type: "path",
      signals,
      t0_ns: t0Ns.toString(),
      t1_ns: t1Ns.toString(),
      points,
    });
  }

  /** Says what places `base` in the Scene (see `BaseChoice`). */
  placeBase(base: string, choice: BaseChoice): Promise<void> {
    return this.request(this.basePlacings, {
      type: "place_base",
      base,
      ...(choice === "automatic" ? { automatic: true } : choice),
    });
  }

  frameSystem(): Promise<FramesReply> {
    return this.request(this.frameSystems, { type: "frames" });
  }

  /**
   * What the machine's world state stores hold, each placed in a frame, as the engine
   * follows them, and how each store is followed. `obstacles` is null when nothing
   * changed since revision `since`. A recording played back gives what they held at
   * `atNs`, or at its end.
   */
  obstacles(since?: number, atNs?: bigint): Promise<ReportedObstacles> {
    return this.request(this.obstacleLists, {
      type: "obstacles",
      since,
      at_ns: atNs === undefined ? undefined : String(atNs),
    });
  }

  /**
   * How the machine's motion service would move the end of the arm `component` to
   * `goal`, moving nothing. The engine keeps the plan to run with `runPlan`. Fails with
   * viam-server's reason when there is no way there. See `disrupt_machine::Plan`.
   */
  plan(component: string, goal: Goal): Promise<Plan> {
    return this.request(this.plans, { type: "plan", component, goal });
  }

  /**
   * Where `board`'s corners are in the newest picture from the camera called
   * `camera`, waiting for one newer than `afterNs` when given; `corners` is null when
   * not every one shows. The picture is the `image` at the time given back.
   */
  board(camera: string, board: Board, afterNs?: bigint): Promise<BoardSeen> {
    return this.request(this.calibrations, {
      type: "board",
      camera,
      board,
      after_ns: afterNs?.toString(),
    }) as Promise<BoardSeen>;
  }

  /** The lens of a camera whose pictures of `board` had these corners. */
  calibrate(
    board: Board,
    widthPx: number,
    heightPx: number,
    pictures: readonly (readonly Pixel[])[],
  ): Promise<Calibration> {
    return this.request(this.calibrations, {
      type: "calibrate",
      board,
      width_px: widthPx,
      height_px: heightPx,
      pictures,
    }) as Promise<Calibration>;
  }

  /**
   * Where a camera with this lens is in its parent frame, from pictures of `board`
   * at places in that frame it was known to be.
   */
  placeCamera(
    board: Board,
    intrinsics: Intrinsics,
    distortion: Distortion,
    sightings: readonly Sighting[],
  ): Promise<CameraPlacement> {
    return this.request(this.calibrations, {
      type: "place_camera",
      board,
      intrinsics,
      distortion,
      sightings: sightings.map((s) => ({
        corners: s.corners,
        board_in_parent: s.boardInParent,
      })),
    }) as Promise<CameraPlacement>;
  }

  /** What the camera called `camera` says of its lens. */
  cameraLens(camera: string): Promise<CameraLens> {
    return this.request(this.calibrations, {
      type: "camera_lens",
      camera,
    }) as Promise<CameraLens>;
  }

  /**
   * The plans a recording played back holds, oldest first, each with who asked and
   * what became of its runs. None live. Only to be looked at: none can be run.
   */
  recordedPlans(): Promise<RecordedPlan[]> {
    return this.request(this.recordedPlanLists, { type: "recorded_plans" });
  }

  /** Plan `plan`, as the engine kept it, or as a recording played back holds it. */
  planned(plan: number): Promise<Plan> {
    return this.request(this.plans, { type: "planned", plan });
  }

  /**
   * Runs plan `plan` exactly as planned, and answers once the arm has gone through
   * every step. No joint goes faster than the machine's speed limit, or than
   * `speedDegS` when that is slower: pass the limit the person was shown, so the run
   * never goes faster than what they agreed to. Refused, moving nothing, when the arm
   * has moved since the plan was made. Stop ends it, and it then fails as stopped.
   */
  runPlan(plan: number, speedDegS?: number): Promise<void> {
    return this.request(
      this.planRuns,
      speedDegS === undefined
        ? { type: "run_plan", plan }
        : { type: "run_plan", plan, speed_deg_s: speedDegS },
    );
  }

  /**
   * The speed limit every run of a plan on the machine connected is sent with. Kept
   * by the engine for each machine while it runs; 10 °/s until set.
   */
  moveLimit(): Promise<MoveLimit> {
    return this.request(this.moveLimits, { type: "move_limit" });
  }

  /** Sets the machine's speed limit, from 0.1 to 180 °/s, and gives back the limit set. */
  setMoveLimit(speedDegS: number): Promise<MoveLimit> {
    return this.request(this.moveLimits, {
      type: "set_move_limit",
      speed_deg_s: speedDegS,
    });
  }

  /**
   * What programs drew with Viam's visualizer client, and whether they can draw here.
   * With `since`, the revision last seen, `entities` is null when nothing changed, so
   * the scene can ask often for little. A recording played back answers as of
   * `atNs`, or its end: what was drawn then, rebuilt from the changes it holds.
   */
  drawings(since?: number, atNs?: bigint): Promise<Drawings> {
    return this.request(this.drawingLists, {
      type: "drawings",
      since,
      at_ns: atNs === undefined ? undefined : String(atNs),
    });
  }

  /**
   * The points of the drawn thing `uuid`, thinned to at most `points`: no more than
   * the view showing them has pixels. In metres, in the thing's own frame. A
   * recording played back gives those it had at `atNs`, or at its end.
   */
  drawnPoints(
    uuid: string,
    points: number,
    atNs?: bigint,
  ): Promise<PointCloud> {
    return this.request(this.cloudReplies, {
      type: "drawn_points",
      uuid,
      points,
      at_ns: atNs === undefined ? undefined : String(atNs),
    });
  }

  /** Takes away everything programs drew; resolves with how many things there were. */
  clearDrawings(): Promise<number> {
    return this.request(this.drawingClears, { type: "clear_drawings" });
  }

  /**
   * The episodes of the machine this link shows with any part from `t0Ns` to `t1Ns`,
   * oldest first, and the one begun and not yet ended.
   */
  episodes(request: { t0Ns: bigint; t1Ns: bigint }): Promise<EpisodePage> {
    return this.request(this.episodePages, {
      type: "episodes",
      t0_ns: request.t0Ns.toString(),
      t1_ns: request.t1Ns.toString(),
    });
  }

  /**
   * Marks a stretch already past as an episode, on the machine this link shows:
   * the one connected, or the one a recording played back is of. With no name it is
   * called by its number.
   */
  markEpisode(request: {
    name?: string;
    t0Ns: bigint;
    t1Ns: bigint;
  }): Promise<Episode> {
    return this.request(this.episodeReplies, {
      type: "mark_episode",
      name: request.name,
      t0_ns: request.t0Ns.toString(),
      t1_ns: request.t1Ns.toString(),
    });
  }

  /** Begins an episode now on the machine connected, to be ended later. */
  beginEpisode(name?: string): Promise<RecordingStatus> {
    return this.request(this.recordingStatuses, {
      type: "begin_episode",
      name,
    });
  }

  /** Ends the episode begun, now, and keeps it. */
  endEpisode(): Promise<Episode> {
    return this.request(this.episodeReplies, { type: "end_episode" });
  }

  /** Gives an episode another name; an empty one puts back its number. */
  renameEpisode(episode: number, name: string): Promise<Episode> {
    return this.request(this.episodeReplies, {
      type: "rename_episode",
      episode,
      name,
    });
  }

  /** Gives an episode a note; an empty one takes its note away. */
  noteEpisode(episode: number, note: string): Promise<Episode> {
    return this.request(this.episodeReplies, {
      type: "note_episode",
      episode,
      note,
    });
  }

  /** Forgets an episode. What was recorded over it stays. */
  deleteEpisode(episode: number): Promise<void> {
    return this.request(this.episodeDeletes, {
      type: "delete_episode",
      episode,
    });
  }

  /** Agent access as the operator sees it: rules, questions waiting, how to connect. */
  agents(): Promise<AgentsStatus> {
    return this.request(this.agentStatuses, { type: "agents" });
  }

  /**
   * How much of their plans Claude Code and Codex have left, in that order. The engine
   * asks each one's own program, signed in as it already is, and keeps the answer for
   * 30 s; it can take a few seconds when it asks.
   */
  usageLimits(): Promise<AgentUsage[]> {
    return this.request(this.usageLimitReads, { type: "usage_limits" });
  }

  /** Sets what happens when an agent makes a call of `group`. */
  setRule(group: AgentGroup, rule: AgentRule): Promise<AgentsStatus> {
    return this.request(this.agentStatuses, { type: "rule", group, rule });
  }

  /** Lets agents move again, within the rules, after the operator's Stop held them. */
  allowAgents(): Promise<AgentsStatus> {
    return this.request(this.agentStatuses, { type: "allow_agents" });
  }

  /**
   * Answers the question an agent's call `call` put to the operator. Resolves false
   * when nothing was waiting any more: it was answered, or the agent gave up.
   */
  decide(call: number, allow: boolean): Promise<boolean> {
    return this.request(this.decisions, { type: "decide", call, allow });
  }

  /** The newest `limit` agent calls under way at some point from `t0Ns` to `t1Ns`. */
  calls(request: {
    t0Ns: bigint;
    t1Ns: bigint;
    limit?: number;
  }): Promise<CallPage> {
    return this.request(this.callPages, {
      type: "calls",
      t0_ns: request.t0Ns.toString(),
      t1_ns: request.t1Ns.toString(),
      limit: request.limit,
    });
  }

  /**
   * The newest `limit` changes in the connected machine's health from `t0Ns` to
   * `t1Ns`: parts and modules failing and recovering, and modules restarted. None
   * while a recording is played back.
   */
  healthChanges(request: {
    t0Ns: bigint;
    t1Ns: bigint;
    limit?: number;
  }): Promise<HealthChangePage> {
    return this.request(this.healthPages, {
      type: "health_changes",
      t0_ns: request.t0Ns.toString(),
      t1_ns: request.t1Ns.toString(),
      limit: request.limit,
    });
  }

  /**
   * Opens a shell on the connected machine through its shell service `service`, in a
   * terminal `cols` characters across and `rows` down, and gives back its number.
   * Shells belong to this link and close with it.
   */
  openShell(service: string, cols: number, rows: number): Promise<number> {
    return this.request(this.shellOpens, {
      type: "shell_open",
      service,
      cols,
      rows,
    });
  }

  /**
   * Types `data` into shell `shell`, as a terminal sends keys. Answered in the order
   * sent, so what is typed arrives as typed.
   */
  writeShell(shell: number, data: string): Promise<void> {
    return this.request(this.shellDones, { type: "shell_write", shell, data });
  }

  /** Tells shell `shell` its terminal is now `cols` across and `rows` down. */
  resizeShell(shell: number, cols: number, rows: number): Promise<void> {
    return this.request(this.shellDones, {
      type: "shell_resize",
      shell,
      cols,
      rows,
    });
  }

  /**
   * What shell `shell` writes next: answered once it has written something, with all
   * it has written by then. Ask again as each answer arrives, until one says it ended.
   */
  readShell(shell: number): Promise<ShellOutput> {
    return this.request(this.shellReads, { type: "shell_read", shell });
  }

  /** Ends shell `shell`, and what runs in it. */
  closeShell(shell: number): Promise<void> {
    return this.request(this.shellDones, { type: "shell_close", shell });
  }

  /**
   * Starts a conversation with the built-in assistant: the person's own Claude Code or
   * Codex, started by the engine with the sign-in it already has. Gives the number the
   * other assistant requests name it by. The conversation ends with this connection.
   */
  startAssistant(agent: CodingAgent, model?: string | null): Promise<number> {
    return this.request(this.assistantStarts, {
      type: "assistant_start",
      agent,
      ...(model ? { model } : {}),
    });
  }

  /**
   * The models `agent`'s own program offers. The engine starts the program to ask,
   * which takes a second or two the first time, and keeps the answer a while.
   */
  assistantModels(agent: CodingAgent): Promise<AssistantModel[]> {
    return this.request(this.assistantModelLists, {
      type: "assistant_models",
      agent,
    });
  }

  /** Answers from now on with `model`, keeping what was said. */
  setAssistantModel(conversation: number, model: string): Promise<void> {
    return this.request(this.assistantDones, {
      type: "assistant_model",
      conversation,
      model,
    });
  }

  /** Says `text` to the assistant; refused while it is still answering. */
  sayToAssistant(conversation: number, text: string): Promise<void> {
    return this.request(this.assistantDones, {
      type: "assistant_say",
      conversation,
      text,
    });
  }

  /**
   * The conversation's events from `after` on: answered once there is one. Ask again
   * from `next` as each answer arrives, until an `ended` event.
   */
  readAssistant(conversation: number, after: number): Promise<AssistantRead> {
    return this.request(this.assistantReads, {
      type: "assistant_read",
      conversation,
      after,
    });
  }

  /** Stops the answer under way, which then ends with a `done` event, `stopped`. */
  stopAssistant(conversation: number): Promise<void> {
    return this.request(this.assistantDones, {
      type: "assistant_stop",
      conversation,
    });
  }

  /** Ends the conversation and its program. */
  closeAssistant(conversation: number): Promise<void> {
    return this.request(this.assistantDones, {
      type: "assistant_close",
      conversation,
    });
  }

  /**
   * Opens a source, letting go of any other: a Foxglove WebSocket server or rosbridge
   * at `url` (`ws://` and the protocol's port are added when left out), answered at once
   * with the connection being made; or files (paths on the engine's computer, or
   * `http(s)://` URLs), answered once their indexes are read.
   */
  async sourceOpen(
    kind: SourceKind,
    target:
      | { url: string }
      | {
          paths: string[];
          /** Recordings to compare with them, each slid by an offset from starting with them. */
          compare?: { paths: string[]; offsetNs: bigint }[];
        },
  ): Promise<BridgeStatus> {
    const { compare, ...rest } = target as {
      compare?: { paths: string[]; offsetNs: bigint }[];
    };
    const reply = await this.request(this.bridgeReplies, {
      type: "source_open",
      kind,
      ...rest,
      ...(compare === undefined
        ? {}
        : {
            compare: compare.map((other) => ({
              paths: other.paths,
              offset_ns: other.offsetNs.toString(),
            })),
          }),
    });
    return readStatus(reply as unknown as WireStatus);
  }

  /**
   * The recordings a data platform server at `server` keeps, newest first, and its
   * devices; only `deviceId`'s when given. The engine asks the server, not this window.
   * Refused, saying why, when nothing answers there.
   */
  platformRecordings(
    server: string,
    deviceId: string | null = null,
  ): Promise<PlatformListing> {
    return this.request(this.platformListings, {
      type: "platform_recordings",
      server,
      ...(deviceId === null ? {} : { device_id: deviceId }),
    });
  }

  /** Where the recording `recording` of the server at `server` is read from, by range. */
  platformLink(server: string, recording: string): Promise<string> {
    return this.request(this.platformLinks, {
      type: "platform_link",
      server,
      recording,
    });
  }

  /**
   * Where the app stands with the sign-in of the server at `server`. The engine keeps
   * the session, in the system's keychain; this window only hears who it is.
   */
  platformAccount(server: string): Promise<PlatformStanding> {
    return this.request(this.platformAccounts, {
      type: "platform_account",
      server,
    });
  }

  /**
   * Asks the server's sign-in for a code to type on its page; the engine waits for it
   * to be typed, and `platformAccount` then says who signed in.
   */
  platformSignIn(server: string): Promise<PlatformStanding> {
    return this.request(this.platformAccounts, {
      type: "platform_sign_in",
      server,
    });
  }

  /** Ends the session at the server's sign-in and forgets it, or stops waiting. */
  platformSignOut(server: string): Promise<PlatformStanding> {
    return this.request(this.platformAccounts, {
      type: "platform_sign_out",
      server,
    });
  }

  /** Opens the page the waiting code is typed on in the system's browser. */
  platformOpenPage(server: string): Promise<PlatformStanding> {
    return this.request(this.platformAccounts, {
      type: "platform_open_page",
      server,
    });
  }

  /** Lets go of the source. */
  async sourceClose(): Promise<BridgeStatus> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_close",
    });
    return readStatus(reply as unknown as WireStatus);
  }

  /** How the source stands. */
  async source(): Promise<BridgeStatus> {
    const reply = await this.request(this.bridgeReplies, { type: "source" });
    return readStatus(reply as unknown as WireStatus);
  }

  /** Every topic the source offers, by name. */
  async sourceTopics(): Promise<BridgeTopic[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_topics",
    });
    return readTopics(reply as unknown as WireTopics);
  }

  /** What the app knows is wrong with the source. */
  async sourceProblems(): Promise<BridgeProblem[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_problems",
    });
    return readProblems(reply as unknown as WireProblems);
  }

  /**
   * Asks the ROS 2 foxglove_bridge connected to again how many messages it keeps per
   * topic, which the engine remembers; gives the problems as they then stand. While it
   * answers, the bridge sends nothing to anyone for about a second.
   */
  async sourceCheckBridge(): Promise<BridgeProblem[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_check_bridge",
    });
    return readProblems(reply as unknown as WireProblems);
  }

  /**
   * The ROS bridge started from here, and every way each kind could be started; with
   * `look`, Docker's contexts asked again first.
   */
  async sourceLaunch(look = false): Promise<LaunchStatus> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_launch",
      ...(look ? { look: true } : {}),
    });
    return readLaunch(reply as unknown as WireLaunch);
  }

  /**
   * Starts a bridge the way `way` names (in `distro`, for a new container), stopping
   * one started before; answered at once.
   * The engine connects to it once it says it listens. Rejects saying why it cannot
   * be started at all.
   */
  async sourceLaunchStart(
    kind: LaunchKind,
    way?: string,
    distro?: string,
  ): Promise<LaunchStatus> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_launch_start",
      kind,
      ...(way ? { way } : {}),
      ...(distro ? { distro } : {}),
    });
    return readLaunch(reply as unknown as WireLaunch);
  }

  /** Stops the bridge started on this computer. */
  async sourceLaunchStop(): Promise<LaunchStatus> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_launch_stop",
    });
    return readLaunch(reply as unknown as WireLaunch);
  }

  /**
   * The topics panel `panel` needs now, replacing what it said before; none forgets
   * the panel. A topic is subscribed to only while some panel wants it.
   */
  async sourceWant(panel: string, topics: readonly string[]): Promise<void> {
    await this.request(this.bridgeReplies, {
      type: "source_want",
      panel,
      topics,
    });
  }

  /**
   * Asks `processor` for panel `panel`. A binary answer arrives as an ArrayBuffer;
   * `epoch` is the source's when it was asked.
   */
  async sourceAsk(
    panel: string,
    processor: string,
    body: unknown,
  ): Promise<{ epoch: number; body: unknown }> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_ask",
      panel,
      processor,
      body,
    })) as unknown as WireAnswer;
    return { epoch: reply.epoch, body: reply.body };
  }

  /**
   * The output topics this window's user scripts write from now on, replacing what it
   * said before, each with its type's name and JSON Schema. Gives, for each in turn,
   * null when taken or why it was refused.
   */
  async sourceScripts(
    outputs: readonly { topic: string; schemaName: string; schema: string }[],
  ): Promise<(string | null)[]> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_scripts",
      outputs: outputs.map((o) => ({
        topic: o.topic,
        schema_name: o.schemaName,
        schema: o.schema,
      })),
    })) as unknown as { taken: (string | null)[] };
    return reply.taken;
  }

  /**
   * Hands what this window's user scripts returned to every panel's processor, unless
   * the processors started over since `epoch`. Gives how many were handed on.
   */
  async sourceScriptMessages(
    epoch: number,
    messages: readonly { topic: string; logTimeNs: bigint; message: unknown }[],
  ): Promise<number> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_script_messages",
      epoch,
      messages: messages.map((m) => ({
        topic: m.topic,
        log_time_ns: m.logTimeNs.toString(),
        message: m.message,
      })),
    })) as unknown as { handed: number };
    return reply.handed;
  }

  /** Changes playback of the files open; what is left out stays as it is. */
  async playback(change: {
    playing?: boolean;
    seekNs?: bigint;
    speed?: number;
    looping?: boolean;
    /** Holds playback to a stretch; null lets it go. */
    rangeNs?: readonly [bigint, bigint] | null;
  }): Promise<{ playback: Playback; epoch: number }> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "playback",
      ...(change.playing === undefined ? {} : { playing: change.playing }),
      ...(change.seekNs === undefined
        ? {}
        : { seek_ns: change.seekNs.toString() }),
      ...(change.speed === undefined ? {} : { speed: change.speed }),
      ...(change.looping === undefined ? {} : { looping: change.looping }),
      ...(change.rangeNs === undefined
        ? {}
        : {
            range_ns:
              change.rangeNs === null
                ? null
                : [change.rangeNs[0].toString(), change.rangeNs[1].toString()],
          }),
    })) as unknown as WirePlaybackReply;
    return { playback: readPlayback(reply.playback), epoch: reply.epoch };
  }

  /**
   * The events of the recordings open, by when they start, and whether this app keeps
   * the ones made here.
   */
  async sourceEvents(): Promise<{ kept: boolean; events: TimelineEvent[] }> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_events",
    })) as unknown as { kept: boolean; events: WireEvent[] };
    return { kept: reply.kept, events: reply.events.map(readEvent) };
  }

  /** Makes an event of the recordings open, or changes the one made here with `id`. */
  async saveEvent(change: {
    id?: string;
    startNs: bigint;
    endNs: bigint;
    metadata: Record<string, string>;
  }): Promise<TimelineEvent> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_event_save",
      ...(change.id === undefined ? {} : { event: change.id }),
      start_ns: change.startNs.toString(),
      end_ns: change.endNs.toString(),
      metadata: change.metadata,
    })) as unknown as { event: WireEvent };
    return readEvent(reply.event);
  }

  /** The event types kept on this computer, in the order made. */
  async eventTypes(): Promise<EventType[]> {
    return readTypes(
      await this.request(this.bridgeReplies, { type: "event_types" }),
    );
  }

  /** Makes an event type, or changes the one named `was`; gives every type. */
  async saveEventType(
    was: string | null,
    type: EventType,
  ): Promise<EventType[]> {
    return readTypes(
      await this.request(this.bridgeReplies, {
        type: "event_type_save",
        ...(was === null ? {} : { was }),
        event_type: type,
      }),
    );
  }

  /** Lets go of the event type named `name`; gives the types left. */
  async deleteEventType(name: string): Promise<EventType[]> {
    return readTypes(
      await this.request(this.bridgeReplies, {
        type: "event_type_delete",
        name,
      }),
    );
  }

  /** Deletes the event made here with `id`. */
  async deleteEvent(id: string): Promise<void> {
    await this.request(this.bridgeReplies, {
      type: "source_event_delete",
      event: id,
    });
  }

  /**
   * Starts writing `rangeNs` of the recording open to a new MCAP file at `path`, with
   * `topics` or every topic when null; answered at once, while it is written. `replace`
   * lets it write over a file already there, as when the save dialog asked.
   */
  async exportRange(change: {
    path: string;
    rangeNs: readonly [bigint, bigint];
    topics: readonly string[] | null;
    replace: boolean;
  }): Promise<ExportState> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_export",
      path: change.path,
      range_ns: [change.rangeNs[0].toString(), change.rangeNs[1].toString()],
      topics: change.topics,
      replace: change.replace,
    })) as unknown as { export: WireExport };
    return readExport(reply.export);
  }

  /** How the export under way, or the last one, stands. */
  async exportState(): Promise<ExportState> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_export_state",
    })) as unknown as { export: WireExport };
    return readExport(reply.export);
  }

  /** Cancels the export under way; answered once nothing is left at its destination. */
  async cancelExport(): Promise<ExportState> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "source_export_cancel",
    })) as unknown as { export: WireExport };
    return readExport(reply.export);
  }

  /**
   * Starts a video of the recording open: `frames` frames of `width` × `height` at
   * `fps`, written to `path`, each drawn by this window and sent with
   * `sendVideoFrame`. Answered at once; an MP4 then fetches Cisco's library if it must.
   */
  async startVideoExport(start: {
    path: string;
    format: VideoFormat;
    width: number;
    height: number;
    fps: number;
    frames: number;
    replace: boolean;
  }): Promise<VideoExportState> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "video_export",
      ...start,
    })) as unknown as { export: WireVideoExport };
    return readVideoExport(reply.export);
  }

  /**
   * Steps the recording open to `atNs`, paused, answered once every panel's processor
   * has taken the messages up to it; with the playback and the source's epoch then.
   */
  async stepVideoExport(
    atNs: bigint,
  ): Promise<{ playback: Playback; epoch: number }> {
    const reply = (await this.request(this.bridgeReplies, {
      type: "video_export_step",
      at_ns: atNs.toString(),
    })) as unknown as WirePlaybackReply;
    return { playback: readPlayback(reply.playback), epoch: reply.epoch };
  }

  /** Sends frame `index`'s RGBA pixels; answered once it is encoded. */
  sendVideoFrame(
    index: number,
    pixels: Uint8ClampedArray | Uint8Array,
  ): Promise<VideoExportState> {
    return new Promise((resolve, reject) => {
      if (this.socket.readyState !== WebSocket.OPEN) {
        reject(new Error("data link is not open"));
        return;
      }
      const id = this.takeId();
      this.bridgeReplies.set(id, {
        resolve: (reply) =>
          resolve(
            readVideoExport(
              (reply as unknown as { export: WireVideoExport }).export,
            ),
          ),
        reject,
      });
      this.socket.send(frameMessage(id, index, pixels));
    });
  }

  /** Ends the video once every frame sent is encoded; answered when it is written. */
  async finishVideoExport(): Promise<VideoExportState> {
    return this.videoExportReply("video_export_finish");
  }

  /** How the video export under way, or the last one, stands. */
  async videoExportState(): Promise<VideoExportState> {
    return this.videoExportReply("video_export_state");
  }

  /** Cancels the video export under way; answered once nothing is left of it. */
  async cancelVideoExport(): Promise<VideoExportState> {
    return this.videoExportReply("video_export_cancel");
  }

  private async videoExportReply(type: string): Promise<VideoExportState> {
    const reply = (await this.request(this.bridgeReplies, {
      type,
    })) as unknown as { export: WireVideoExport };
    return readVideoExport(reply.export);
  }

  /** Publishes one message, written as JSON with its type's field names. */
  async sourcePublish(
    topic: string,
    schema: string | null,
    message: unknown,
  ): Promise<{ topic: string; schema: string; encoding: string }> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_publish",
      topic,
      ...(schema === null ? {} : { schema }),
      message,
    });
    return reply as unknown as {
      topic: string;
      schema: string;
      encoding: string;
    };
  }

  /** Says this app will publish on `topic`, as `schema`. */
  async sourceAdvertise(topic: string, schema: string): Promise<void> {
    await this.request(this.bridgeReplies, {
      type: "source_advertise",
      topic,
      schema,
    });
  }

  /** Stops publishing on `topic`. */
  async sourceUnadvertise(topic: string): Promise<void> {
    await this.request(this.bridgeReplies, {
      type: "source_unadvertise",
      topic,
    });
  }

  /** The services the source answers, with their types. */
  async sourceServices(): Promise<{ name: string; type: string }[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_services",
    });
    return (reply as unknown as { services: { name: string; type: string }[] })
      .services;
  }

  /** Calls `service` with a request written as JSON; gives its answer as JSON. */
  async sourceCall(service: string, request: unknown): Promise<unknown> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_call",
      service,
      request,
    });
    return (reply as unknown as { response: unknown }).response;
  }

  /** The parameters named, or every one for none. */
  async sourceParameters(
    names: readonly string[] = [],
  ): Promise<{ name: string; value: unknown }[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_parameters",
      names,
    });
    return (
      reply as unknown as { parameters: { name: string; value: unknown }[] }
    ).parameters;
  }

  /** Sets parameters; gives them as the source then has them. */
  async sourceSetParameters(
    parameters: readonly { name: string; value: unknown }[],
  ): Promise<{ name: string; value: unknown }[]> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_set_parameters",
      parameters,
    });
    return (
      reply as unknown as { parameters: { name: string; value: unknown }[] }
    ).parameters;
  }

  /**
   * Stops everything this app publishes at once: a zero velocity on each topic it
   * advertised as one, then every topic unadvertised. Says what it did and could not.
   */
  async sourceStop(): Promise<{
    zeroed: string[];
    unadvertised: string[];
    failed: { topic: string; why: string }[];
    cannot: string;
  }> {
    const reply = await this.request(this.bridgeReplies, {
      type: "source_stop",
    });
    return reply as unknown as {
      zeroed: string[];
      unadvertised: string[];
      failed: { topic: string; why: string }[];
      cannot: string;
    };
  }

  close(): void {
    this.socket.close();
  }

  private request<T>(
    waiting: Map<number, Pending<T>>,
    message: Record<string, unknown>,
  ): Promise<T> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      waiting.set(id, { resolve, reject });
      this.send({ ...message, id }, (error) => {
        waiting.delete(id);
        reject(error);
      });
    });
  }

  private ask(message: Record<string, unknown>): Promise<MachineStatus> {
    return new Promise((resolve, reject) => {
      const id = this.takeId();
      this.machines.set(id, { resolve, reject });
      this.send({ ...message, id }, (error) => {
        this.machines.delete(id);
        reject(error);
      });
    });
  }

  /** Every request with an id shares one run of them, so an error names exactly one. */
  private takeId(): number {
    const id = this.nextId;
    this.nextId = (this.nextId % 0xffffffff) + 1;
    return id;
  }

  private send(message: object, onError: (error: Error) => void): void {
    if (this.socket.readyState !== WebSocket.OPEN) {
      onError(new Error("data link is not open"));
      return;
    }
    this.socket.send(JSON.stringify(message));
  }

  private onMessage(data: unknown): void {
    if (data instanceof ArrayBuffer) {
      let frame: Frame;
      try {
        if (isAnswer(data)) {
          const answer = decodeAnswer(data);
          settle(this.bridgeReplies, answer.requestId, {
            type: "source_answer",
            id: answer.requestId,
            epoch: answer.epoch,
            body: answer.bytes,
          });
          return;
        }
        if (isPicture(data)) {
          const picture = decodePicture(data);
          settle(this.pictures, picture.requestId, picture);
          return;
        }
        if (isCloud(data)) {
          const cloud = decodeCloud(data);
          settle(this.cloudReplies, cloud.requestId, cloud);
          return;
        }
        if (isSegments(data)) {
          const found = decodeSegments(data);
          settle(this.segmentReplies, found.requestId, found);
          return;
        }
        frame = decodeFrame(data);
      } catch (error) {
        // A frame we cannot parse means the two sides disagree on the format; nothing
        // after it can be trusted.
        this.failAll(error instanceof Error ? error : new Error(String(error)));
        this.socket.close();
        return;
      }
      const pending = this.frames.get(frame.requestId);
      this.frames.delete(frame.requestId);
      pending?.resolve(frame);
      return;
    }

    if (typeof data !== "string") return;
    const reply = JSON.parse(data) as TextReply;
    if (isBridgeReply(reply.type)) {
      const about = reply as unknown as BridgeReply;
      settle(this.bridgeReplies, about.id, about);
      return;
    }
    if (reply.type === "platform_recordings") {
      settle(this.platformListings, reply.id, readListing(reply));
      return;
    }
    if (reply.type === "platform_link") {
      settle(this.platformLinks, reply.id, reply.link);
      return;
    }
    if (reply.type === "platform_account") {
      settle(this.platformAccounts, reply.id, readStanding(reply.standing));
      return;
    }
    if (reply.type === "catalog") {
      this.catalogs.shift()?.resolve({
        signals: reply.signals,
        latestNs: reply.latest_ns === null ? null : BigInt(reply.latest_ns),
      });
    } else if (reply.type === "reading") {
      const pending = this.reads.get(reply.id);
      this.reads.delete(reply.id);
      pending?.resolve(
        reply.readings.map((wire) => ({
          signalId: wire.signal,
          atStart: sample(wire.at_start),
          atEnd: sample(wire.at_end),
          summary: wire.summary,
        })),
      );
    } else if (reply.type === "profile") {
      const pending = this.profiles.get(reply.id);
      this.profiles.delete(reply.id);
      pending?.resolve(reply.root);
    } else if (reply.type === "machine") {
      const pending = this.machines.get(reply.id);
      this.machines.delete(reply.id);
      pending?.resolve({
        state: reply.state,
        address: reply.address,
        problem: reply.problem,
        session: reply.session,
        keyId: reply.key_id,
        keyProblem: reply.key_problem,
        resources: reply.resources.map((r) => ({
          api: r.api,
          name: r.name,
          plotted: r.plotted,
          problem: r.problem,
          model: r.model,
          ...(r.pacing ? { pacing: r.pacing } : {}),
          ...(r.read_only ? { readOnly: true } : {}),
        })),
        run: reply.run,
        access: reply.access && {
          service: reply.access.service,
          logFile: reply.access.log_file,
          logProblem: reply.access.log_problem,
          configFile: reply.access.config_file,
          configProblem: reply.access.config_problem,
          editable: reply.access.editable,
          editProblem: reply.access.edit_problem,
        },
        sampling: reply.sampling && {
          service: reply.sampling.service,
          components: reply.sampling.components,
          rateHz: reply.sampling.rate_hz,
          dropped: reply.sampling.dropped,
        },
        health: reply.health && machineHealth(reply.health),
        frames: reply.frames ?? null,
      });
    } else if (reply.type === "stopped") {
      const pending = this.stops.get(reply.id);
      this.stops.delete(reply.id);
      pending?.resolve({ teleop: reply.teleop });
    } else if (reply.type === "logs") {
      settle(this.logPages, reply.id, {
        total: reply.total,
        entries: reply.entries.map(({ t_ns, ...entry }) => ({
          ...entry,
          tNs: BigInt(t_ns),
        })),
      });
    } else if (reply.type === "probed") {
      settle(this.probes, reply.id, reply.up);
    } else if (reply.type === "usage_limits") {
      settle(
        this.usageLimitReads,
        reply.id,
        reply.agents.map(({ agent, plan, windows, problem }) => ({
          agent,
          plan,
          problem,
          windows: windows.map((window) => ({
            label: window.label,
            usedPercent: window.used_percent,
            resetsMs: window.resets_ms,
            lengthMs: window.length_ms,
          })),
        })),
      );
    } else if (reply.type === "config") {
      settle(this.configs, reply.id, { path: reply.path, text: reply.text });
    } else if (reply.type === "config_saved") {
      settle(this.saves, reply.id, undefined);
    } else if (reply.type === "config_changed") {
      settle(this.configChanges, reply.id, {
        before: reply.before,
        after: reply.after,
        saved: reply.saved,
      });
    } else if (reply.type === "machines") {
      settle(this.madeLists, reply.id, {
        folder: reply.folder,
        machines: reply.machines,
      });
    } else if (reply.type === "made") {
      settle(this.mades, reply.id, reply.machine);
    } else if (reply.type === "dashboards") {
      settle(this.dashboardReplies, reply.id, {
        kept: reply.kept,
        revision: reply.revision,
        shown: reply.shown,
        dashboards: reply.dashboards,
      });
    } else if (reply.type === "imported") {
      settle(this.layoutImports, reply.id, {
        kept: reply.kept,
        revision: reply.revision,
        shown: reply.shown,
        dashboards: reply.dashboards,
        unshown: reply.unshown,
      });
    } else if (reply.type === "layout") {
      settle(this.layoutExports, reply.id, reply.text);
    } else if (reply.type === "config_versions") {
      settle(this.versionLists, reply.id, {
        kept: reply.kept,
        versions: reply.versions.map(({ t_ns, ...version }) => ({
          ...version,
          tNs: BigInt(t_ns),
        })),
      });
    } else if (reply.type === "config_version") {
      settle(this.versionTexts, reply.id, reply.text);
    } else if (reply.type === "command_result") {
      settle(this.commandResults, reply.id, reply.result);
    } else if (reply.type === "agents") {
      settle(this.agentStatuses, reply.id, {
        connected: reply.connected,
        policy: reply.policy,
        asking: reply.asking.map(agentCall),
        heldSinceNs:
          reply.held_since_ns === null ? null : BigInt(reply.held_since_ns),
        command: reply.command,
        problem: reply.problem,
      });
    } else if (reply.type === "calls") {
      settle(this.callPages, reply.id, {
        calls: reply.calls.map(agentCall),
        total: reply.total,
      });
    } else if (reply.type === "health_changes") {
      settle(this.healthPages, reply.id, {
        changes: reply.changes.map(({ t_ns, ...change }) => ({
          ...change,
          tNs: BigInt(t_ns),
        })),
        total: reply.total,
      });
    } else if (reply.type === "decided") {
      settle(this.decisions, reply.id, reply.found);
    } else if (reply.type === "recording") {
      settle(this.recordingStatuses, reply.id, {
        folder: reply.folder,
        auto: activeRecording(reply.auto),
        named: activeRecording(reply.named),
        problem: reply.problem,
        episode: openEpisode(reply.episode),
      });
    } else if (reply.type === "recordings") {
      settle(
        this.recordingLists,
        reply.id,
        reply.files.map(({ t0_ns, t1_ns, episodes, ...file }) => ({
          ...file,
          t0Ns: t0_ns === null ? null : BigInt(t0_ns),
          t1Ns: t1_ns === null ? null : BigInt(t1_ns),
          episodes: episodes.map(episode),
        })),
      );
    } else if (reply.type === "episodes") {
      settle(this.episodePages, reply.id, {
        episodes: reply.episodes.map(episode),
        open: openEpisode(reply.open),
      });
    } else if (reply.type === "episode") {
      settle(this.episodeReplies, reply.id, episode(reply.episode));
    } else if (reply.type === "episode_deleted") {
      settle(this.episodeDeletes, reply.id, undefined);
    } else if (reply.type === "kept") {
      settle(this.keeps, reply.id, reply.file);
    } else if (reply.type === "found") {
      settle(this.finds, reply.id, {
        recordings: reply.recordings.map((found) => ({
          ...found,
          stretches: found.stretches.map((stretch) => ({
            t0Ns: BigInt(stretch.t0_ns),
            t1Ns: BigInt(stretch.t1_ns),
            extreme: stretch.extreme,
          })),
        })),
        searched: reply.searched,
        writing: reply.writing,
        unread: reply.unread,
      });
    } else if (reply.type === "recorded_signals") {
      settle(this.signalLists, reply.id, reply.signals);
    } else if (reply.type === "cameras") {
      settle(this.cameraLists, reply.id, reply.cameras);
    } else if (reply.type === "clouds") {
      settle(this.cloudLists, reply.id, reply.cameras);
    } else if (reply.type === "segmenters") {
      settle(this.segmenterLists, reply.id, reply.cameras);
    } else if (reply.type === "vision") {
      settle(this.visionLists, reply.id, reply.services);
    } else if (reply.type === "obstacles") {
      settle(this.obstacleLists, reply.id, {
        revision: reply.revision,
        obstacles: reply.obstacles,
        stores: reply.stores,
      });
    } else if (CALIBRATION_REPLIES.has(reply.type)) {
      const calibration = reply as WireCalibrationReply;
      settle(
        this.calibrations,
        calibration.id,
        calibrationFromWire(calibration),
      );
    } else if (reply.type === "plan") {
      settle(this.plans, reply.id, planFromWire(reply.plan));
    } else if (reply.type === "plan_ran") {
      settle(this.planRuns, reply.id, undefined);
    } else if (reply.type === "move_limit") {
      settle(this.moveLimits, reply.id, {
        speedDegS: reply.speed_deg_s,
        accelDegS2: reply.accel_deg_s2,
      });
    } else if (reply.type === "drawings") {
      settle(this.drawingLists, reply.id, {
        revision: reply.revision,
        listening: reply.listening,
        count: reply.count,
        entities: reply.entities,
        clearedNs: reply.cleared_ns ? BigInt(reply.cleared_ns) : null,
      });
    } else if (reply.type === "recorded_plans") {
      settle(
        this.recordedPlanLists,
        reply.id,
        reply.plans.map(recordedPlanFromWire),
      );
    } else if (reply.type === "drawings_cleared") {
      settle(this.drawingClears, reply.id, reply.removed);
    } else if (reply.type === "path") {
      settle(
        this.paths,
        reply.id,
        reply.points.map((point) => ({
          tNs: BigInt(point.t_ns),
          values: point.values.map((value) => value ?? Number.NaN),
        })),
      );
    } else if (reply.type === "placed_base") {
      settle(this.basePlacings, reply.id, undefined);
    } else if (reply.type === "frames") {
      settle(this.frameSystems, reply.id, {
        revision: reply.revision,
        system: reply.system,
      });
    } else if (reply.type === "alerts") {
      settle(this.alertLists, reply.id, reply.alerts.map(alert));
    } else if (reply.type === "alert") {
      settle(this.alertReplies, reply.id, alert(reply.alert));
    } else if (reply.type === "alert_deleted") {
      settle(this.alertDeletes, reply.id, undefined);
    } else if (reply.type === "gains") {
      settle(this.gainReplies, reply.id, reply.gains);
    } else if (reply.type === "step") {
      settle(this.steps, reply.id, {
        fromNs: BigInt(reply.from_ns),
        heldMs: reply.held_ms,
        target: reply.target,
        speeds: reply.speeds,
        riseMs: reply.rise_ms,
        overshoot: reply.overshoot,
        settlingMs: reply.settling_ms,
        steadyError: reply.steady_error,
        sampled: reply.sampled,
      });
    } else if (reply.type === "shell_opened") {
      settle(this.shellOpens, reply.id, reply.shell);
    } else if (
      reply.type === "shell_written" ||
      reply.type === "shell_resized" ||
      reply.type === "shell_closed"
    ) {
      settle(this.shellDones, reply.id, undefined);
    } else if (reply.type === "assistant_started") {
      settle(this.assistantStarts, reply.id, reply.conversation);
    } else if (reply.type === "assistant_models") {
      settle(this.assistantModelLists, reply.id, reply.models);
    } else if (
      reply.type === "assistant_said" ||
      reply.type === "assistant_model_set" ||
      reply.type === "assistant_stopped" ||
      reply.type === "assistant_closed"
    ) {
      settle(this.assistantDones, reply.id, undefined);
    } else if (reply.type === "assistant_events") {
      settle(this.assistantReads, reply.id, {
        events: reply.events,
        next: reply.next,
      });
    } else if (reply.type === "on_screen") {
      settle(this.onScreenSaid, reply.id, undefined);
    } else if (reply.type === "shell_output") {
      settle(this.shellReads, reply.id, {
        data: reply.data,
        ended: reply.ended,
      });
    } else if (reply.type === "controlled") {
      const pending = this.controls.get(reply.id);
      this.controls.delete(reply.id);
      pending?.resolve({ holding: reply.holding });
    } else if (reply.type === "error") {
      const error = reply.confirm
        ? new NeedsConfirmation(reply.message, reply.confirm)
        : new Error(reply.message);
      if (reply.id !== null) {
        this.frames.get(reply.id)?.reject(error);
        this.frames.delete(reply.id);
        this.reads.get(reply.id)?.reject(error);
        this.reads.delete(reply.id);
        this.profiles.get(reply.id)?.reject(error);
        this.profiles.delete(reply.id);
        this.machines.get(reply.id)?.reject(error);
        this.machines.delete(reply.id);
        this.stops.get(reply.id)?.reject(error);
        this.stops.delete(reply.id);
        this.controls.get(reply.id)?.reject(error);
        this.controls.delete(reply.id);
        for (const waiting of this.textWaits()) {
          (waiting as Map<number, Pending<unknown>>)
            .get(reply.id)
            ?.reject(error);
          waiting.delete(reply.id);
        }
      } else if (this.catalogs.length > 0) {
        this.catalogs.shift()?.reject(error);
      } else {
        // Said just before the engine closes the link, such as why a recording
        // cannot be played back; kept to say when the link closes.
        this.closing = reply.message;
      }
    }
  }

  /** The requests answered through `request`, whose replies are settled by id. */
  private textWaits(): Map<number, Pending<never>>[] {
    return [
      this.logPages,
      this.configs,
      this.saves,
      this.configChanges,
      this.commandResults,
      this.pictures,
      this.onScreenSaid,
      this.cloudReplies,
      this.cloudLists,
      this.segmentReplies,
      this.segmenterLists,
      this.agentStatuses,
      this.callPages,
      this.healthPages,
      this.decisions,
      this.recordingStatuses,
      this.recordingLists,
      this.keeps,
      this.finds,
      this.signalLists,
      this.cameraLists,
      this.visionLists,
      this.frameSystems,
      this.paths,
      this.basePlacings,
      this.obstacleLists,
      this.plans,
      this.calibrations,
      this.planRuns,
      this.moveLimits,
      this.drawingLists,
      this.recordedPlanLists,
      this.drawingClears,
      this.alertLists,
      this.alertReplies,
      this.alertDeletes,
      this.episodePages,
      this.episodeReplies,
      this.episodeDeletes,
      this.gainReplies,
      this.steps,
      this.probes,
      this.usageLimitReads,
      this.madeLists,
      this.mades,
      this.dashboardReplies,
      this.layoutImports,
      this.layoutExports,
      this.versionLists,
      this.versionTexts,
      this.shellOpens,
      this.shellDones,
      this.shellReads,
      this.assistantStarts,
      this.assistantDones,
      this.assistantReads,
      this.assistantModelLists,
      this.bridgeReplies,
      this.platformListings,
      this.platformLinks,
      this.platformAccounts,
    ] as Map<number, Pending<never>>[];
  }

  private failAll(error: Error): void {
    for (const pending of this.frames.values()) pending.reject(error);
    this.frames.clear();
    for (const pending of this.reads.values()) pending.reject(error);
    this.reads.clear();
    for (const pending of this.profiles.values()) pending.reject(error);
    this.profiles.clear();
    for (const pending of this.machines.values()) pending.reject(error);
    this.machines.clear();
    for (const pending of this.stops.values()) pending.reject(error);
    this.stops.clear();
    for (const pending of this.controls.values()) pending.reject(error);
    this.controls.clear();
    for (const waiting of this.textWaits()) {
      for (const pending of waiting.values()) pending.reject(error);
      waiting.clear();
    }
    for (const pending of this.catalogs.splice(0)) pending.reject(error);
  }
}
