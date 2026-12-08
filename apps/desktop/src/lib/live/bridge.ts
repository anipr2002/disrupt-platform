/**
 * The source as the data link describes it (`crates/datalink/src/source.rs`): a
 * Foxglove WebSocket server, rosbridge or files, read into what the page uses: how it
 * stands, its topics, its problems, playback, and the answers of Raw Messages' and
 * Plot's processors. Kept free of React and of the socket so the reading can be tested.
 */

import {
  type ComparedRecording,
  readCompared,
  type WireCompared,
} from "./compare";

/** How the source stands. */
export type BridgeState = "idle" | "connecting" | "connected" | "reconnecting";

/** Which kind of source it is. */
export type SourceKind = "foxglove" | "rosbridge" | "files";

/** What a live source's server said about itself. */
export interface BridgeServer {
  name: string;
  protocol: string;
  rosDistro: string | null;
  /** Which ROS it runs on, when known. */
  ros: 1 | 2 | null;
  capabilities: string[];
}

/** Whether a path asked to be plotted is, and the engine signal its numbers go to. */
export interface PlotStatus {
  path: string;
  signal: number | null;
  problem: string | null;
  /** True while a recording's whole range is still being read into it. */
  loading?: boolean;
  /** True when it is read as a recording plays, not whole: a user script's output. */
  played?: boolean;
}

/** Where playback of files stands, as the engine last said. */
export interface Playback {
  startNs: bigint;
  endNs: bigint;
  /** Where the clock stood when asked. */
  atNs: bigint;
  playing: boolean;
  speed: number;
  looping: boolean;
  /** The stretch playback is held to: playing plays it, and stops or loops at its end. */
  rangeNs: readonly [bigint, bigint] | null;
}

export interface BridgeStatus {
  /** Which kind of source; null when idle. */
  kind: SourceKind | null;
  state: BridgeState;
  /** What its plotted signals name as their source: the address or the files; null when idle. */
  name: string | null;
  /** A live source's address as reached, `ws://host:port`; null otherwise. */
  url: string | null;
  /** The files open, as opened. */
  paths: string[];
  /** Why the last attempt failed, or why the connection was lost. */
  problem: string | null;
  server: BridgeServer | null;
  /** Since when it has stood so, nanoseconds since 1970. */
  sinceNs: bigint | null;
  topics: number;
  problems: number;
  /** Counts every time the panels' processors started over: a seek, a new source, a reconnection. */
  epoch: number;
  /** For files. */
  playback: Playback | null;
  /** For files: the recordings compared with them, each in its slot. */
  compared: ComparedRecording[];
  /** For a live source not connected: attempts that failed since it was opened or lost. */
  attempts?: number;
  /** For a live source not connected: when the next attempt starts; null while one is made. */
  retryNs?: bigint | null;
}

/** The source as it stands, whichever kind. */
export type SourceStatus = BridgeStatus;

export interface BridgeTopic {
  topic: string;
  schema: string;
  encoding: string;
  schemaEncoding: string;
  /** Why it cannot be read, or null when it can. */
  problem: string | null;
  subscribed: boolean;
  /** Messages a second, while subscribed and arriving. */
  rateHz: number | null;
  messages: number;
}

export type ProblemLevel = "info" | "warning" | "error";

/** What the person can do about a problem from the list. */
export type ProblemAction = "check_bridge";

export interface BridgeProblem {
  level: ProblemLevel;
  kind: string;
  topic: string | null;
  message: string;
  count: number | null;
  fromNs: bigint | null;
  untilNs: bigint | null;
  /** What the person can do about it: `check_bridge` asks the bridge again. */
  action: ProblemAction | null;
  /** When the bridge was last asked, for `check_bridge`; null if it could not be. */
  checkedNs: bigint | null;
}

/** One value of a message, as the data link cuts it down (`disrupt_live::summary`). */
export type MessageNode =
  | { t: "message"; fields: [string, MessageNode][] }
  | { t: "int"; v: string }
  | { t: "float"; v: number | string }
  | { t: "bool"; v: boolean }
  | { t: "string"; v: string; len?: number }
  | { t: "null" }
  | { t: "array"; len: number; items: MessageNode[] }
  | { t: "bytes"; len: number; items: number[] };

export interface LatestMessage {
  topic: string;
  /** Which message it is; later ones have larger numbers. */
  seq: bigint | null;
  logTimeNs: bigint | null;
  receivedNs: bigint | null;
  bytes: number | null;
  /** Null when no newer message came in time, or it would not decode. */
  message: MessageNode | null;
  /** Why it would not decode. */
  problem: string | null;
}

export interface Suggestion {
  text: string;
  detail: string;
}

export interface PathCheck {
  /** Why it cannot be plotted, with where in the text; null once it can. */
  problem: { message: string; start: number; end: number } | null;
  typeName: string | null;
  /** The part of the text a suggestion replaces, in UTF-16 units. */
  replace: [number, number];
  suggestions: Suggestion[];
}

/** An array opened further in a Raw Messages panel. */
export interface Opened {
  path: string[];
  count: number;
}

// ── The wire ───────────────────────────────────────────────────────────────────────

export interface WirePlayback {
  start_ns: string;
  end_ns: string;
  at_ns: string;
  playing: boolean;
  speed: number;
  looping: boolean;
  /** Absent from an engine older than ranges. */
  range_ns?: [string, string] | null;
}

export interface WireStatus {
  type: "source";
  id: number;
  kind: SourceKind | null;
  state: BridgeState;
  name: string | null;
  url: string | null;
  paths: string[];
  problem: string | null;
  server: {
    name: string;
    protocol: string;
    ros_distro: string | null;
    ros: 1 | 2 | null;
    capabilities: string[];
  } | null;
  since_ns: string | null;
  topics: number;
  problems: number;
  epoch: number;
  playback: WirePlayback | null;
  /** Absent from an engine older than comparing recordings. */
  compared?: WireCompared[];
  /** Absent from an engine older than these fields. */
  attempts?: number;
  retry_ns?: string | null;
}

export interface WireTopics {
  type: "source_topics";
  id: number;
  topics: {
    topic: string;
    schema: string;
    encoding: string;
    schema_encoding: string;
    problem: string | null;
    subscribed: boolean;
    rate_hz: number | null;
    messages: number;
  }[];
}

export interface WireProblems {
  type: "source_problems";
  id: number;
  problems: {
    level: ProblemLevel;
    kind: string;
    topic: string | null;
    message: string;
    count: number | null;
    from_ns: string | null;
    until_ns: string | null;
    action?: ProblemAction | null;
    checked_ns?: string | null;
  }[];
}

/** A processor's answer in JSON. */
export interface WireAnswer {
  type: "source_answer";
  id: number;
  epoch: number;
  body: unknown;
}

export interface WirePlaybackReply {
  type: "playback";
  id: number;
  playback: WirePlayback;
  epoch: number;
}

/** Every text reply about the source; each request knows which it gets. */
export interface BridgeReply {
  type: string;
  id: number;
  [field: string]: unknown;
}

const BRIDGE_REPLIES = new Set([
  "source",
  "source_topics",
  "source_problems",
  "source_wanted",
  "source_answer",
  "playback",
  "source_published",
  "source_unadvertised",
  "source_services",
  "source_called",
  "source_parameters",
  "source_stopped",
  "source_scripts",
  "source_script_messages",
  "source_events",
  "source_event",
  "source_event_deleted",
  "event_types",
  "source_launch",
  "source_export",
  "video_export",
  "video_export_stepped",
  "video_export_frame",
]);

/** Whether a reply's `type` is one about the source. */
export function isBridgeReply(type: string): boolean {
  return BRIDGE_REPLIES.has(type);
}

const big = (text: string | null) => (text === null ? null : BigInt(text));

export function readPlayback(wire: WirePlayback): Playback {
  return {
    startNs: BigInt(wire.start_ns),
    endNs: BigInt(wire.end_ns),
    atNs: BigInt(wire.at_ns),
    playing: wire.playing,
    speed: wire.speed,
    looping: wire.looping,
    rangeNs: wire.range_ns
      ? [BigInt(wire.range_ns[0]), BigInt(wire.range_ns[1])]
      : null,
  };
}

export function readStatus(reply: WireStatus): BridgeStatus {
  return {
    kind: reply.kind,
    state: reply.state,
    name: reply.name,
    url: reply.url,
    paths: reply.paths ?? [],
    problem: reply.problem,
    server: reply.server && {
      name: reply.server.name,
      protocol: reply.server.protocol,
      rosDistro: reply.server.ros_distro,
      ros: reply.server.ros,
      capabilities: reply.server.capabilities,
    },
    sinceNs: big(reply.since_ns),
    topics: reply.topics,
    problems: reply.problems,
    epoch: reply.epoch,
    playback: reply.playback && readPlayback(reply.playback),
    compared: (reply.compared ?? []).map(readCompared),
    attempts: reply.attempts ?? 0,
    retryNs: big(reply.retry_ns ?? null),
  };
}

export function readTopics(reply: WireTopics): BridgeTopic[] {
  return reply.topics.map((t) => ({
    topic: t.topic,
    schema: t.schema,
    encoding: t.encoding,
    schemaEncoding: t.schema_encoding,
    problem: t.problem,
    subscribed: t.subscribed,
    rateHz: t.rate_hz,
    messages: t.messages,
  }));
}

export function readProblems(reply: WireProblems): BridgeProblem[] {
  return reply.problems.map((p) => ({
    level: p.level,
    kind: p.kind,
    topic: p.topic,
    message: p.message,
    count: p.count,
    fromNs: big(p.from_ns),
    untilNs: big(p.until_ns),
    action: p.action ?? null,
    checkedNs: big(p.checked_ns ?? null),
  }));
}

/** Raw Messages' answer (`disrupt_live`'s `raw_messages` processor), as it travels. */
export interface WireLatest {
  topic: string;
  seq: string | null;
  log_time_ns: string | null;
  received_ns: string | null;
  bytes: number | null;
  message: MessageNode | null;
  problem: string | null;
}

export function readLatest(reply: WireLatest): LatestMessage {
  return {
    topic: reply.topic,
    seq: big(reply.seq),
    logTimeNs: big(reply.log_time_ns),
    receivedNs: big(reply.received_ns),
    bytes: reply.bytes,
    message: reply.message,
    problem: reply.problem,
  };
}

/** Plot's answer to a check (`{"check": …}`), as it travels. */
export interface WirePath {
  problem: { message: string; start: number; end: number } | null;
  type_name: string | null;
  replace: [number, number];
  suggestions: Suggestion[];
}

export function readPath(reply: WirePath): PathCheck {
  return {
    problem: reply.problem,
    typeName: reply.type_name,
    replace: reply.replace,
    suggestions: reply.suggestions,
  };
}
