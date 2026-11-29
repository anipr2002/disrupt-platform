/**
 * A ROS bridge as the data link describes it (`crates/datalink/src/bridge.rs`), read
 * into what the page uses: how it stands, its topics, its problems, a topic's latest
 * message, and a path being typed for a plot. Kept free of React and of the socket so
 * the reading can be tested.
 */

/** How the connection to the bridge stands. */
export type BridgeState = "idle" | "connecting" | "connected" | "reconnecting";

/** What the bridge said about itself. */
export interface BridgeServer {
  name: string;
  protocol: string;
  rosDistro: string | null;
  capabilities: string[];
}

/** Whether a path asked to be plotted is, and the engine signal its numbers go to. */
export interface PlotStatus {
  path: string;
  signal: number | null;
  problem: string | null;
}

export interface BridgeStatus {
  state: BridgeState;
  /** The address as reached, `ws://host:port`; null when idle. */
  url: string | null;
  /** Why the last attempt failed, or why the connection was lost. */
  problem: string | null;
  server: BridgeServer | null;
  /** Since when it has stood so, nanoseconds since 1970. */
  sinceNs: bigint | null;
  topics: number;
  problems: number;
  /** How each path this window plots stands. */
  plots: PlotStatus[];
}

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

export interface BridgeProblem {
  level: ProblemLevel;
  kind: string;
  topic: string | null;
  message: string;
  count: number | null;
  fromNs: bigint | null;
  untilNs: bigint | null;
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

/** What one window shows of the bridge. */
export interface Wants {
  topics: string[];
  paths: string[];
  all: boolean;
}

// ── The wire ───────────────────────────────────────────────────────────────────────

export interface WirePlot {
  path: string;
  signal: number | null;
  problem: string | null;
}

export interface WireStatus {
  type: "bridge";
  id: number;
  state: BridgeState;
  url: string | null;
  problem: string | null;
  server: {
    name: string;
    protocol: string;
    ros_distro: string | null;
    capabilities: string[];
  } | null;
  since_ns: string | null;
  topics: number;
  problems: number;
  plots: WirePlot[];
}

export interface WireTopics {
  type: "bridge_topics";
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
  type: "bridge_problems";
  id: number;
  problems: {
    level: ProblemLevel;
    kind: string;
    topic: string | null;
    message: string;
    count: number | null;
    from_ns: string | null;
    until_ns: string | null;
  }[];
}

export interface WireWants {
  type: "bridge_wants";
  id: number;
  plots: WirePlot[];
}

export interface WireLatest {
  type: "bridge_latest";
  id: number;
  topic: string;
  seq: string | null;
  log_time_ns: string | null;
  received_ns: string | null;
  bytes: number | null;
  message: MessageNode | null;
  problem: string | null;
}

export interface WirePath {
  type: "bridge_path";
  id: number;
  problem: { message: string; start: number; end: number } | null;
  type_name: string | null;
  replace: [number, number];
  suggestions: Suggestion[];
}

/** Every reply about the bridge. */
export type BridgeReply =
  | WireStatus
  | WireTopics
  | WireProblems
  | WireWants
  | WireLatest
  | WirePath;

const BRIDGE_REPLIES = new Set([
  "bridge",
  "bridge_topics",
  "bridge_problems",
  "bridge_wants",
  "bridge_latest",
  "bridge_path",
]);

/** Whether a reply's `type` is one about the bridge. */
export function isBridgeReply(type: string): boolean {
  return BRIDGE_REPLIES.has(type);
}

const big = (text: string | null) => (text === null ? null : BigInt(text));

export function readPlots(plots: WirePlot[]): PlotStatus[] {
  return plots.map(({ path, signal, problem }) => ({ path, signal, problem }));
}

export function readStatus(reply: WireStatus): BridgeStatus {
  return {
    state: reply.state,
    url: reply.url,
    problem: reply.problem,
    server: reply.server && {
      name: reply.server.name,
      protocol: reply.server.protocol,
      rosDistro: reply.server.ros_distro,
      capabilities: reply.server.capabilities,
    },
    sinceNs: big(reply.since_ns),
    topics: reply.topics,
    problems: reply.problems,
    plots: readPlots(reply.plots),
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
  }));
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

export function readPath(reply: WirePath): PathCheck {
  return {
    problem: reply.problem,
    typeName: reply.type_name,
    replace: reply.replace,
    suggestions: reply.suggestions,
  };
}
