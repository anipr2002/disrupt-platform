/**
 * The sources opened before (ROS bridges, rosbridges, recordings), newest first, so one
 * can be opened again from the home screen with a click, as machines are; and how each
 * is listed there.
 */

import { seenWhen } from "@/lib/workbench/recent-machines";
import type { BridgeState, BridgeStatus, SourceKind } from "./bridge";

/** The address the home screen offers for a bridge: foxglove_bridge's own default. */
export const DEFAULT_BRIDGE = "ws://localhost:8765";

/** The address the home screen offers for rosbridge: its own default. */
export const DEFAULT_ROSBRIDGE = "ws://localhost:9090";

/** Where the list is kept between runs. */
export const RECENT_BRIDGES_KEY = "disrupt.bridges.v1";

/** How many bridges are remembered; the oldest is let go beyond it. */
export const MOST_BRIDGES = 12;

export interface RecentBridge {
  /** What kind of source; a list kept before files could be opened holds bridges. */
  kind: SourceKind;
  /** As reached, `ws://host:port`; for files, their paths, one per line. */
  url: string;
  /** When it was last connected, in milliseconds since 1970. */
  seenAt: number;
  /** The ROS distribution it said it runs, when it said. */
  rosDistro: string | null;
  /** How many topics it offered when last connected. */
  topics: number;
}

/** Puts `bridge` first, dropping an older entry for it and the oldest beyond the limit. */
export function rememberBridge(
  list: readonly RecentBridge[],
  bridge: RecentBridge,
): RecentBridge[] {
  return [bridge, ...list.filter((other) => other.url !== bridge.url)].slice(
    0,
    MOST_BRIDGES,
  );
}

/** Takes the bridge at `url` off the list. */
export function forgetBridge(
  list: readonly RecentBridge[],
  url: string,
): RecentBridge[] {
  return list.filter((bridge) => bridge.url !== url);
}

/** Reads the saved list, keeping only well-formed entries. */
export function parseRecentBridges(saved: string | null): RecentBridge[] {
  if (!saved) return [];
  let raw: unknown;
  try {
    raw = JSON.parse(saved);
  } catch {
    return [];
  }
  if (!Array.isArray(raw)) return [];
  return raw
    .filter(
      (entry): entry is Record<string, unknown> =>
        typeof entry === "object" &&
        entry !== null &&
        typeof entry.url === "string" &&
        entry.url !== "",
    )
    .map((entry) => ({
      kind:
        entry.kind === "rosbridge" || entry.kind === "files"
          ? (entry.kind as SourceKind)
          : ("foxglove" as SourceKind),
      url: entry.url as string,
      seenAt: typeof entry.seenAt === "number" ? entry.seenAt : 0,
      rosDistro: typeof entry.rosDistro === "string" ? entry.rosDistro : null,
      topics: typeof entry.topics === "number" ? entry.topics : 0,
    }))
    .slice(0, MOST_BRIDGES);
}

export function serializeRecentBridges(list: readonly RecentBridge[]): string {
  return JSON.stringify(list);
}

/** Where a source is reached again: its address, or its files one per line. */
export function sourceKey(status: BridgeStatus): string | null {
  if (status.kind === "files") return status.paths.join("\n") || null;
  return status.url;
}

/** What the source open now leaves to remember, once it is connected. */
export function seenBridge(
  status: BridgeStatus,
  now: number,
): RecentBridge | null {
  const url = sourceKey(status);
  if (status.state !== "connected" || url === null || status.kind === null)
    return null;
  return {
    kind: status.kind,
    url,
    seenAt: now,
    rosDistro: status.server?.rosDistro ?? null,
    topics: status.topics,
  };
}

/** A bridge's address as listed: `localhost:8765`, without the `ws://`. */
export function bridgeTitle(url: string): string {
  return url.replace(/^ws:\/\//, "");
}

/**
 * A file's name, without its folders; of a URL, without its query or fragment (a data
 * platform's link carries where its message indexes are in its fragment) and
 * percent-decoded.
 */
function fileName(path: string): string {
  if (/^https?:\/\//i.test(path)) {
    const bare = path.replace(/[?#].*$/, "");
    const name = fileName(bare.replace(/^https?:\/\/[^/]*/i, ""));
    try {
      return decodeURIComponent(name) || bare;
    } catch {
      return name || bare;
    }
  }
  const trimmed = path.replace(/[/\\]+$/, "");
  return (
    trimmed.slice(
      Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\")) + 1,
    ) || path
  );
}

/** A source as listed: a bridge's address, or the names of its files. */
export function sourceTitle(kind: SourceKind | null, key: string): string {
  if (kind !== "files") return bridgeTitle(key);
  const paths = key.split("\n").filter(Boolean);
  if (paths.length === 0) return "Files";
  const first = fileName(paths[0] ?? "");
  return paths.length === 1 ? first : `${first} and ${paths.length - 1} more`;
}

/** Where a bridge's connection stands, in words. */
export const BRIDGE_STATE_WORDS: Record<
  Exclude<BridgeState, "idle">,
  string
> = {
  connecting: "Connecting…",
  connected: "Connected",
  reconnecting: "Lost, reconnecting…",
};

export interface BridgeRow {
  kind: SourceKind;
  url: string;
  title: string;
  /** What it is: a ROS bridge, its distribution and how many topics it had. */
  detail: string;
  /** Where its connection stands, for the one connected or being reached. */
  state: Exclude<BridgeState, "idle"> | null;
  problem: string | null;
  /** When it was last connected, in words. */
  when: string | null;
}

const KIND_WORDS: Record<SourceKind, string> = {
  foxglove: "ROS bridge",
  rosbridge: "rosbridge",
  files: "Recording",
};

function detailOf(
  kind: SourceKind,
  rosDistro: string | null,
  topics: number,
): string {
  const base = KIND_WORDS[kind];
  const what = rosDistro ? `${base}, ${rosDistro}` : base;
  if (topics <= 0) return what;
  return `${what}, ${topics} ${topics === 1 ? "topic" : "topics"}`;
}

/**
 * The bridges the home screen lists at `now`: the one connected or being reached
 * first, with where that stands, then the rest, newest first.
 */
export function bridgeRows(
  recent: readonly RecentBridge[],
  status: BridgeStatus | null,
  now: number,
): BridgeRow[] {
  const rows: BridgeRow[] = recent.map((bridge) => ({
    kind: bridge.kind,
    url: bridge.url,
    title: sourceTitle(bridge.kind, bridge.url),
    detail: detailOf(bridge.kind, bridge.rosDistro, bridge.topics),
    state: null,
    problem: null,
    when: seenWhen(bridge.seenAt, now),
  }));
  const key = status ? sourceKey(status) : null;
  if (
    !status ||
    status.state === "idle" ||
    key === null ||
    status.kind === null
  )
    return rows;
  const known = recent.find((bridge) => bridge.url === key);
  const open: BridgeRow = {
    kind: status.kind,
    url: key,
    title: sourceTitle(status.kind, key),
    detail: detailOf(
      status.kind,
      status.server?.rosDistro ?? known?.rosDistro ?? null,
      status.topics > 0 ? status.topics : (known?.topics ?? 0),
    ),
    state: status.state,
    problem: status.state === "connected" ? null : status.problem,
    when: null,
  };
  return [open, ...rows.filter((row) => row.url !== key)];
}

/** The ways onto the home screen: a recording, a ROS bridge, a viam-server. */
export type HomeWay = "files" | "bridge" | "viam";

/** Where the way last taken on the home screen is kept, to offer it first next time. */
export const HOME_WAY_KEY = "disrupt.home.way.v1";

/**
 * The way kept, or a ROS bridge when none was: most people come to the app from
 * Foxglove, with a bridge to reach. A viam-server is offered only while the pages of a
 * Viam machine are (`viamPagesShown`), so one kept from before is a bridge meanwhile.
 */
export function parseHomeWay(saved: string | null, viamShown = true): HomeWay {
  if (saved === "viam") return viamShown ? "viam" : "bridge";
  return saved === "files" ? "files" : "bridge";
}

/** The ways the home screen offers, in their order. */
export function homeWays(viamShown: boolean): HomeWay[] {
  return viamShown ? ["files", "bridge", "viam"] : ["files", "bridge"];
}

/** Keeps `way` as the one to offer first on the home screen. */
export function keepHomeWay(way: HomeWay): void {
  try {
    localStorage.setItem(HOME_WAY_KEY, way);
  } catch {
    // Not kept; offered again by default next time.
  }
}
