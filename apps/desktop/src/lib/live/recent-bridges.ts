/**
 * The ROS bridges connected to before, newest first, so one can be reached again from
 * the home screen with a click, as machines are; and how each is listed there.
 */

import { seenWhen } from "@/lib/workbench/recent-machines";
import type { BridgeState, BridgeStatus } from "./bridge";

/** The address the home screen offers for a bridge: foxglove_bridge's own default. */
export const DEFAULT_BRIDGE = "ws://localhost:8765";

/** Where the list is kept between runs. */
export const RECENT_BRIDGES_KEY = "disrupt.bridges.v1";

/** How many bridges are remembered; the oldest is let go beyond it. */
export const MOST_BRIDGES = 12;

export interface RecentBridge {
  /** As reached: `ws://host:port`. */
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

/** What the bridge connected now leaves to remember, once it is connected. */
export function seenBridge(
  status: BridgeStatus,
  now: number,
): RecentBridge | null {
  if (status.state !== "connected" || status.url === null) return null;
  return {
    url: status.url,
    seenAt: now,
    rosDistro: status.server?.rosDistro ?? null,
    topics: status.topics,
  };
}

/** A bridge's address as listed: `localhost:8765`, without the `ws://`. */
export function bridgeTitle(url: string): string {
  return url.replace(/^ws:\/\//, "");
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

function detailOf(rosDistro: string | null, topics: number): string {
  const what = rosDistro ? `ROS bridge, ${rosDistro}` : "ROS bridge";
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
    url: bridge.url,
    title: bridgeTitle(bridge.url),
    detail: detailOf(bridge.rosDistro, bridge.topics),
    state: null,
    problem: null,
    when: seenWhen(bridge.seenAt, now),
  }));
  if (!status || status.state === "idle" || status.url === null) return rows;
  const known = recent.find((bridge) => bridge.url === status.url);
  const open: BridgeRow = {
    url: status.url,
    title: bridgeTitle(status.url),
    detail: detailOf(
      status.server?.rosDistro ?? known?.rosDistro ?? null,
      status.topics > 0 ? status.topics : (known?.topics ?? 0),
    ),
    state: status.state,
    problem: status.state === "connected" ? null : status.problem,
    when: null,
  };
  return [open, ...rows.filter((row) => row.url !== status.url)];
}
