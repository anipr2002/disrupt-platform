/**
 * How a bridge's topics and problems are listed: finding topics as the person types,
 * how a rate is written, how many problems of each level there are, and when a problem
 * happened. Kept free of React so the rules can be tested.
 */

import { searchSignals } from "@/lib/workbench/search";
import { AUDIO_SCHEMAS } from "@/panels/audio/audio";
import { schemaIn } from "@/panels/describe";
import { IMAGE_SCHEMAS } from "@/panels/image/image";
import { VIDEO_SCHEMAS } from "@/panels/image/video";
import type { BridgeProblem, BridgeTopic, ProblemLevel } from "./bridge";

/** What a heavy topic carries, as its tooltip names it. */
export type HeavyKind =
  | "Pictures"
  | "Video"
  | "Point clouds"
  | "Grids"
  | "Meshes"
  | "Audio";

/**
 * The schemas whose messages are bulk (Foxglove's that carry `bytes` of a picture,
 * video, cloud, grid or sound, and their ROS counterparts), by what they carry. Each
 * is a picture or a cloud at a camera's or a lidar's rate: tens of MB a second for one
 * raw camera, where a pose or a number is a few KB.
 */
const HEAVY: readonly (readonly [HeavyKind, readonly string[]])[] = [
  ["Pictures", [...IMAGE_SCHEMAS, "stereo_msgs/DisparityImage"]],
  ["Video", [...VIDEO_SCHEMAS, "ffmpeg_image_transport_msgs/FFMPEGPacket"]],
  [
    "Point clouds",
    [
      "sensor_msgs/PointCloud2",
      "sensor_msgs/PointCloud",
      "foxglove.PointCloud",
      "foxglove_msgs/PointCloud",
      "foxglove.CompressedPointCloud",
      "foxglove_msgs/CompressedPointCloud",
    ],
  ],
  [
    "Grids",
    [
      "nav_msgs/OccupancyGrid",
      "map_msgs/OccupancyGridUpdate",
      "grid_map_msgs/GridMap",
      "foxglove.Grid",
      "foxglove_msgs/Grid",
      "foxglove.VoxelGrid",
      "foxglove_msgs/VoxelGrid",
    ],
  ],
  ["Meshes", ["shape_msgs/Mesh", "mesh_msgs/MeshGeometryStamped"]],
  [
    "Audio",
    [
      ...AUDIO_SCHEMAS,
      "audio_common_msgs/AudioData",
      "audio_common_msgs/AudioDataStamped",
    ],
  ],
];

/**
 * What a topic of `schema` carries when it is too heavy to take only to know its rate,
 * or null for a light one. Taking every camera and cloud of a bridge to count them
 * starved video shown on the same bridge (`docs/learnings.md`, 2026-12-01).
 */
export function heavyKind(schema: string): HeavyKind | null {
  for (const [kind, schemas] of HEAVY) {
    if (schemaIn(schema, schemas)) return kind;
  }
  return null;
}

/**
 * The topics the list takes while it is open, so each one's rate is known: those it
 * can read, except heavy ones. A heavy topic's rate is known only while a panel takes
 * it, and then costs nothing more.
 */
export function listTakes(topics: readonly BridgeTopic[]): string[] {
  return topics
    .filter((t) => !t.problem && heavyKind(t.schema) === null)
    .map((t) => t.topic)
    .sort();
}

/**
 * The topics matching `query` by name or schema, best first, found by uFuzzy; with
 * nothing typed, every topic by name.
 */
export function findTopics(
  topics: readonly BridgeTopic[],
  query: string,
): BridgeTopic[] {
  const names = topics.map((topic) => `${topic.topic} ${topic.schema}`);
  return searchSignals(names, query).map((index) => topics[index]);
}

/**
 * A topic's rate as listed: messages a second to one decimal while subscribed and
 * arriving; `—` when not subscribed, so not known; `none yet` before the first
 * message, and `< 0.2 Hz` when fewer than two came in the last five seconds.
 */
export function rateText(topic: BridgeTopic): string {
  if (!topic.subscribed) return "—";
  if (topic.rateHz !== null) return `${topic.rateHz.toFixed(1)} Hz`;
  return topic.messages === 0 ? "none yet" : "< 0.2 Hz";
}

/**
 * The figure at the end of a topic's row. A live source's rate only once it is known
 * and only while connected, so a row never shows a dash for "not asked yet" or an old
 * rate for a lost source; `—` for a heavy topic no panel takes, whose rate the list
 * does not take ([`listTakes`]); a recording's message count, known at once from its
 * summary.
 */
export function rowFigure(
  topic: BridgeTopic,
  files: boolean,
  connected: boolean,
): string {
  if (files) return topic.messages.toLocaleString("en-US");
  if (!connected) return "";
  if (!topic.subscribed) return heavyKind(topic.schema) === null ? "" : "—";
  if (topic.rateHz !== null) return `${topic.rateHz.toFixed(1)} Hz`;
  return topic.messages === 0 ? "none yet" : "< 0.2 Hz";
}

/** Why a rate is not shown, for its tooltip; a recording's count, what it counts. */
export function rateTitle(topic: BridgeTopic, files = false): string {
  if (topic.problem) return `Cannot be read: ${topic.problem}`;
  if (files)
    return `${topic.messages.toLocaleString("en-US")} messages in the recording`;
  if (!topic.subscribed) {
    const heavy = heavyKind(topic.schema);
    if (heavy !== null)
      return `Rate not taken: ${heavy.toLowerCase()} are taken only while a panel shows them, so the list leaves the bridge's bandwidth to the panels`;
    return "Not subscribed: taken while a panel shows it or this list is open";
  }
  return `${topic.messages} messages received`;
}

/** How many problems there are of each level. */
export function problemCounts(
  problems: readonly BridgeProblem[],
): Record<ProblemLevel, number> {
  const counts: Record<ProblemLevel, number> = {
    error: 0,
    warning: 0,
    info: 0,
  };
  for (const problem of problems) counts[problem.level] += 1;
  return counts;
}

/** A level as the Problems list names it, as the log names its levels. */
export const LEVEL_WORDS: Record<ProblemLevel, string> = {
  error: "Error",
  warning: "Warning",
  info: "Info",
};

const pad = (n: number, width = 2) => String(n).padStart(width, "0");

/** A moment on this computer's clock, to the millisecond: `14:05:09.123`. */
export function clockText(ns: bigint, utcOffsetMinutes: number): string {
  const ms = Number(ns / 1_000_000n) + utcOffsetMinutes * 60_000;
  const day = ((ms % 86_400_000) + 86_400_000) % 86_400_000;
  const hours = Math.floor(day / 3_600_000);
  const minutes = Math.floor((day % 3_600_000) / 60_000);
  const seconds = Math.floor((day % 60_000) / 1000);
  return `${pad(hours)}:${pad(minutes)}:${pad(seconds)}.${pad(day % 1000, 3)}`;
}

/** How long a stretch lasted, to a tenth of a second: `3.0 s`. */
export function lastedText(fromNs: bigint, untilNs: bigint): string {
  const tenths = Number((untilNs - fromNs) / 100_000_000n);
  return `${(Math.max(0, tenths) / 10).toFixed(1)} s`;
}

/** When a problem happened, in words: a moment, a stretch, or one still going on. */
export function problemWhen(
  problem: BridgeProblem,
  utcOffsetMinutes: number,
): string | null {
  if (problem.fromNs === null) return null;
  const from = clockText(problem.fromNs, utcOffsetMinutes);
  if (problem.kind === "lost" && problem.untilNs === null) {
    return `since ${from}`;
  }
  if (problem.untilNs === null) return from;
  return `${from}, for ${lastedText(problem.fromNs, problem.untilNs)}`;
}

const MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];

/** When a bridge was last asked: the day, unless it is today, and the time. */
export interface Checked {
  /** `28 Nov 2026`, or null for today. */
  day: string | null;
  /** `14:05:09`. */
  time: string;
}

/**
 * When a bridge was last asked how many messages it keeps, on this computer's clock:
 * the time to the second, and the day when it was not today. Read as `Checked today at
 * 14:05:09` or `Checked on 28 Nov 2026 at 14:05:09` ([`checkedText`]).
 */
export function checked(
  checkedNs: bigint,
  nowNs: bigint,
  utcOffsetMinutes: number,
): Checked {
  const local = (ns: bigint) =>
    new Date(Number(ns / 1_000_000n) + utcOffsetMinutes * 60_000);
  const at = local(checkedNs);
  const now = local(nowNs);
  const time = `${pad(at.getUTCHours())}:${pad(at.getUTCMinutes())}:${pad(at.getUTCSeconds())}`;
  const sameDay =
    at.getUTCFullYear() === now.getUTCFullYear() &&
    at.getUTCMonth() === now.getUTCMonth() &&
    at.getUTCDate() === now.getUTCDate();
  if (sameDay) return { day: null, time };
  return {
    day: `${at.getUTCDate()} ${MONTHS[at.getUTCMonth()]} ${at.getUTCFullYear()}`,
    time,
  };
}

/** [`checked`] as one line of words. */
export function checkedText(when: Checked): string {
  return when.day === null
    ? `Checked today at ${when.time}`
    : `Checked on ${when.day} at ${when.time}`;
}

/** What the button that asks a bridge again says: again, or for the first time. */
export function checkLabel(checkedNs: bigint | null): string {
  return checkedNs === null ? "Check this bridge" : "Check again";
}
