/**
 * How each of this app's tools reads in the assistant's answer: the words for a call
 * under way and done, and what of its answer is worth drawing (a `read`'s values and
 * their shape, `machine`'s parts and failures, `log`'s entries). Tool answers arrive
 * as JSON the program was given; everything here reads them defensively, and anything
 * it does not know is shown as data.
 */

import type { OrbState } from "thinking-orbs";
import type { LogLevel } from "@/lib/datalink/client";

/** What a call to each tool says while it runs, and once it has. */
const WORDS: Record<string, [running: string, done: string]> = {
  machine: ["Looking at the machine", "Looked at the machine"],
  signals: ["Listing signals", "Listed signals"],
  source: ["Looking at the source", "Looked at the source"],
  message: ["Reading a message", "Read a message"],
  read: ["Reading signals", "Read signals"],
  log: ["Reading the log", "Read the log"],
  image: ["Looking through a camera", "Looked through a camera"],
  mark_episode: ["Marking an episode", "Marked an episode"],
  episodes: ["Listing episodes", "Listed episodes"],
  dashboards: ["Listing dashboards", "Listed dashboards"],
  read_dashboard: ["Reading a dashboard", "Read a dashboard"],
  write_dashboard: ["Arranging a dashboard", "Arranged a dashboard"],
  plan: ["Planning a move", "Planned a move"],
  control: ["Moving", "Moved"],
  run_plan: ["Running a plan", "Ran a plan"],
  do_command: ["Sending a command", "Sent a command"],
  stop: ["Stopping", "Stopped"],
};

/** The tools that can move the machine, which the operator may be asked about. */
export const MOVING_TOOLS: ReadonlySet<string> = new Set([
  "control",
  "run_plan",
  "do_command",
]);

/**
 * The orb a call under way shows, for the kind of work it is: looking something up,
 * arranging a dashboard, planning a move, or anything else.
 */
export function toolOrb(name: string): OrbState {
  switch (name) {
    case "machine":
    case "signals":
    case "read":
    case "log":
    case "image":
    case "source":
    case "message":
    case "episodes":
    case "dashboards":
    case "read_dashboard":
      return "searching";
    case "write_dashboard":
      return "shaping";
    case "plan":
      return "weaving";
    default:
      return "working";
  }
}

/** What a call says: under way, done, or failed. */
export function toolWords(
  name: string,
  state: "running" | "done" | "failed",
): string {
  const words = WORDS[name];
  if (!words) return name;
  if (state === "failed") return `${words[0]} failed`;
  return state === "running" ? words[0] : words[1];
}

/** One signal of a `read`. */
export interface ReadRow {
  name: string;
  unit: string;
  /** Whether Disrupt made it up, rather than the robot. */
  demo: boolean;
  latest: number | null;
  secondsAgo: number | null;
  min: number | null;
  max: number | null;
  mean: number | null;
  count: number;
  /** The lowest and highest value of each slice of time, oldest first. */
  points: { min: number; max: number }[];
}

/** A part of the machine, as `machine` lists it. */
export interface MachinePart {
  name: string;
  kind: string;
  model: string | null;
}

/** Something on the machine that is failing, with viam-server's reason. */
export interface Failing {
  name: string;
  reason: string;
}

/** One entry of viam-server's log. */
export interface LogLine {
  at: number;
  level: LogLevel;
  logger: string;
  message: string;
}

/** What of a tool's answer is drawn. */
export type ToolView =
  | { kind: "read"; rows: ReadRow[] }
  | {
      kind: "machine";
      state: string;
      address: string | null;
      problem: string | null;
      components: MachinePart[];
      services: MachinePart[];
      failing: Failing[];
    }
  | { kind: "log"; entries: LogLine[]; total: number }
  | {
      kind: "signals";
      signals: { name: string; unit: string; demo: boolean }[];
    }
  | { kind: "data"; value: unknown };

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function list(value: unknown): Json[] {
  return Array.isArray(value) ? value.filter(isObject) : [];
}

function num(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function str(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

const LEVELS: readonly LogLevel[] = ["debug", "info", "warn", "error"];

function part(entry: Json): MachinePart {
  return {
    name: str(entry.name) ?? "",
    kind: str(entry.kind) ?? "",
    model: str(entry.model),
  };
}

/** What of tool `name`'s answer `data` is drawn, or null when there is nothing. */
export function toolView(name: string, data: unknown): ToolView | null {
  if (data === null || data === undefined) return null;
  if (!isObject(data)) return { kind: "data", value: data };
  if (name === "read" && Array.isArray(data.signals)) {
    return {
      kind: "read",
      rows: list(data.signals).map((signal) => {
        const latest = isObject(signal.latest) ? signal.latest : {};
        const summary = isObject(signal.summary) ? signal.summary : {};
        return {
          name: str(signal.name) ?? "",
          unit: str(signal.unit) ?? "",
          demo: signal.source === "demo",
          latest: num(latest.value),
          secondsAgo: num(latest.seconds_ago),
          min: num(summary.min),
          max: num(summary.max),
          mean: num(summary.mean),
          count: num(summary.count) ?? 0,
          points: list(signal.points).flatMap((point) => {
            const min = num(point.min);
            const max = num(point.max);
            return min === null || max === null ? [] : [{ min, max }];
          }),
        };
      }),
    };
  }
  if (name === "machine" && typeof data.state === "string") {
    return {
      kind: "machine",
      state: data.state,
      address: str(data.address),
      problem: str(data.problem),
      components: list(data.components).map(part),
      services: list(data.services).map(part),
      failing: list(data.failing).map((failing) => ({
        name: str(failing.name) ?? str(failing.module) ?? "",
        reason: str(failing.error) ?? "",
      })),
    };
  }
  if (name === "log" && Array.isArray(data.entries)) {
    return {
      kind: "log",
      total: num(data.total) ?? 0,
      entries: list(data.entries).map((entry) => {
        const level = LEVELS.find((l) => l === entry.level) ?? "info";
        return {
          at: num(entry.at) ?? 0,
          level,
          logger: str(entry.logger) ?? "",
          message: str(entry.message) ?? "",
        };
      }),
    };
  }
  if (name === "signals" && Array.isArray(data.signals)) {
    return {
      kind: "signals",
      signals: list(data.signals).map((signal) => ({
        name: str(signal.name) ?? "",
        unit: str(signal.unit) ?? "",
        demo: signal.source === "demo",
      })),
    };
  }
  return { kind: "data", value: data };
}

/**
 * A reading as shown: six significant figures, enough to tell readings apart without
 * a run of digits the eye cannot take in. The whole number is kept for its title.
 */
export function readingWords(value: number): string {
  if (Number.isInteger(value)) return String(value);
  return String(Number(value.toPrecision(6)));
}

/** How old a reading is, in words: `0.55 s ago`, `12 s ago`, `3 min ago`. */
export function ageWords(seconds: number): string {
  if (seconds < 10) return `${seconds.toFixed(seconds < 1 ? 2 : 1)} s ago`;
  if (seconds < 120) return `${Math.round(seconds)} s ago`;
  return `${Math.round(seconds / 60)} min ago`;
}

/**
 * The band a signal's slices make, as an SVG path in a box `width` by `height`: along
 * each slice's highest value, then back along its lowest, so a slice that held one
 * value is a line and a noisy one a ribbon. Values from `lo` to `hi` fill the height;
 * a flat signal is drawn across the middle.
 */
export function bandPath(
  points: readonly { min: number; max: number }[],
  width: number,
  height: number,
): string {
  if (points.length === 0) return "";
  let lo = Number.POSITIVE_INFINITY;
  let hi = Number.NEGATIVE_INFINITY;
  for (const point of points) {
    lo = Math.min(lo, point.min);
    hi = Math.max(hi, point.max);
  }
  const span = hi - lo;
  const y = (value: number) =>
    span === 0 ? height / 2 : height - ((value - lo) / span) * height;
  const x = (index: number) =>
    points.length === 1 ? width / 2 : (index / (points.length - 1)) * width;
  const round = (value: number) => Math.round(value * 100) / 100;
  const top = points.map(
    (point, index) => `${round(x(index))},${round(y(point.max))}`,
  );
  const bottom = points
    .map((point, index) => `${round(x(index))},${round(y(point.min))}`)
    .reverse();
  return `M${top.join("L")}L${bottom.join("L")}Z`;
}
