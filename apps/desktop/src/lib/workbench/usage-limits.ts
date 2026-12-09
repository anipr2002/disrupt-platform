/**
 * Rules for showing how much of their plans the coding agents on this computer have
 * left: the share left, when it comes back, and how far through its window the clock
 * is. Kept free of React so they can be tested.
 */

import type { CodingAgent, UsageWindow } from "@/lib/datalink/client";

/** How often the Agents page asks again while it is shown. The engine keeps a read 30 s. */
export const USAGE_REFRESH_MS = 60_000;

/** What each agent is called. */
export const AGENT_NAMES: Record<CodingAgent, string> = {
  claude: "Claude Code",
  codex: "Codex",
};

/** A plan as the agents name it (`team`, `max`, `plus`), as it reads: `Team`. */
export function planWords(plan: string | null): string | null {
  const trimmed = plan?.trim();
  if (!trimmed) return null;
  return trimmed[0].toUpperCase() + trimmed.slice(1);
}

/**
 * The whole percentage left of a window `usedPercent` used, rounded down, so a window
 * nearly spent never reads as having more than it has.
 */
export function percentLeft(usedPercent: number): number {
  if (!Number.isFinite(usedPercent)) return 0;
  const left = 100 - Math.min(100, Math.max(0, usedPercent));
  // A share such as 57.99999 left is 58 in all but floating point.
  return Math.floor(left + 1e-9);
}

/**
 * The share of a window's time still to run at `nowMs`, from 0 to 1, or null when the
 * agent did not say when it resets or how long it is. Beside the share of usage left,
 * it says whether the usage will outlast the window.
 */
export function timeLeftFraction(
  window: Pick<UsageWindow, "resetsMs" | "lengthMs">,
  nowMs: number,
): number | null {
  const { resetsMs, lengthMs } = window;
  if (resetsMs === null || lengthMs === null || lengthMs <= 0) return null;
  return Math.min(1, Math.max(0, (resetsMs - nowMs) / lengthMs));
}

const MINUTE_MS = 60_000;
const HOUR_MS = 60 * MINUTE_MS;
const DAY_MS = 24 * HOUR_MS;

/**
 * How long until `resetsMs`, to the minute, at `nowMs`: `1d 3h`, `2h 11m`, `45m`;
 * `now` once it has passed. A part-minute counts as a whole one, so nothing reads `0m`.
 */
export function resetsIn(resetsMs: number, nowMs: number): string {
  const left = resetsMs - nowMs;
  if (left <= 0) return "now";
  const minutes = Math.ceil(left / MINUTE_MS);
  const days = Math.floor((minutes * MINUTE_MS) / DAY_MS);
  const hours = Math.floor(((minutes * MINUTE_MS) % DAY_MS) / HOUR_MS);
  const rest = minutes % 60;
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${rest}m`;
  return `${rest}m`;
}

/** The time `resetsMs` falls at, in this computer's time zone, for its tooltip. */
export function resetsAt(resetsMs: number): string {
  return new Date(resetsMs).toLocaleString(undefined, {
    weekday: "short",
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/**
 * Whether a window's usage will last until it resets: `spent` when none is left,
 * `short` when less of the usage is left than of the time (at the rate so far it runs
 * out first), `enough` otherwise, and when the agent did not say how long the window is.
 */
export type Pace = "enough" | "short" | "spent";

export function pace(left: number, timeLeft: number | null): Pace {
  if (left <= 0) return "spent";
  if (timeLeft !== null && left / 100 < timeLeft) return "short";
  return "enough";
}

/** The clock time `atMs` was read at, as this computer's clock reads it: `14:02`. */
export function readAt(atMs: number): string {
  return new Date(atMs).toLocaleTimeString(undefined, {
    hour: "2-digit",
    minute: "2-digit",
  });
}
