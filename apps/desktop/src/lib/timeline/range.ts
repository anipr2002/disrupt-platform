/**
 * A range: a stretch of a recording chosen on the timeline, by dragging along the ruler
 * or with I and O at the playhead, as an editor sets in and out points. It is drawn on
 * every track and on the playback bar with its exact start, end and length; playback is
 * held to it (the engine's `range_ns`); it can be zoomed to, copied as times, and marked
 * as an event.
 *
 * Kept in nanoseconds since the epoch, as the engine's times are, so it means the same
 * whatever the timeline's origin. No canvas and no events here.
 */

import { elapsedText } from "../live/playback-time";
import { type Limits, type Range, timeAt, type View, xAt } from "./view";

/** A stretch of a recording, its start before its end. */
export interface RangeNs {
  fromNs: bigint;
  toNs: bigint;
}

/** How near an edge of the range, in pixels, a press on the ruler takes hold of it. */
export const EDGE_PX = 5;

/** A range's share of the view either side of it when zoomed to. */
const ZOOM_ROOM = 0.05;

/**
 * The range between two times, whichever way it was dragged, kept within the recording,
 * or null when it has no length.
 */
export function rangeBetween(
  aNs: bigint,
  bNs: bigint,
  startNs: bigint,
  endNs: bigint,
): RangeNs | null {
  const within = (t: bigint) => (t < startNs ? startNs : t > endNs ? endNs : t);
  const from = within(aNs < bNs ? aNs : bNs);
  const to = within(aNs < bNs ? bNs : aNs);
  return from < to ? { fromNs: from, toNs: to } : null;
}

/**
 * The range with its start at `atNs`, as I sets an in point: its end kept when it comes
 * after, otherwise the recording's end.
 */
export function startingAt(
  range: RangeNs | null,
  atNs: bigint,
  startNs: bigint,
  endNs: bigint,
): RangeNs | null {
  const to = range && range.toNs > atNs ? range.toNs : endNs;
  return rangeBetween(atNs, to, startNs, endNs);
}

/**
 * The range with its end at `atNs`, as O sets an out point: its start kept when it comes
 * before, otherwise the recording's start.
 */
export function endingAt(
  range: RangeNs | null,
  atNs: bigint,
  startNs: bigint,
  endNs: bigint,
): RangeNs | null {
  const from = range && range.fromNs < atNs ? range.fromNs : startNs;
  return rangeBetween(from, atNs, startNs, endNs);
}

/** A time in ms from `origin`, rounded to the whole millisecond, as a dragged end lands. */
export function nsAtMs(ms: number, origin: bigint): bigint {
  return origin + BigInt(Math.round(ms)) * 1_000_000n;
}

/** The range in ms from `origin`, as the canvas draws it. */
export function rangeMs(range: RangeNs, origin: bigint): Range {
  return {
    startMs: Number(range.fromNs - origin) / 1e6,
    endMs: Number(range.toNs - origin) / 1e6,
  };
}

/** Which end of the range a pointer `x` pixels across the ruler holds, or null. */
export function edgeAt(
  range: Range,
  view: View,
  width: number,
  x: number,
): "from" | "to" | null {
  const from = Math.abs(xAt(view, width, range.startMs) - x);
  const to = Math.abs(xAt(view, width, range.endMs) - x);
  if (Math.min(from, to) > EDGE_PX) return null;
  return from <= to ? "from" : "to";
}

/** The time `x` pixels across, for the end being dragged, in ms from the origin. */
export function draggedMs(view: View, width: number, x: number): number {
  return Math.round(timeAt(view, width, x));
}

/** The view that shows the range whole, with a little room either side. */
export function viewOfRange(range: Range, limits: Limits): View {
  const length = Math.max(limits.minSpanMs, range.endMs - range.startMs);
  const spanMs = Math.min(
    limits.maxMs - limits.minMs,
    length * (1 + 2 * ZOOM_ROOM),
  );
  const middle = (range.startMs + range.endMs) / 2;
  const startMs = Math.min(
    limits.maxMs - spanMs,
    Math.max(limits.minMs, middle - spanMs / 2),
  );
  return { startMs, spanMs };
}

/** What the playback bar says of a range: its start, end and length, as it writes times. */
export function rangeWords(
  range: RangeNs,
  startNs: bigint,
  shape: "s" | "m" | "h",
): { from: string; to: string; length: string } {
  return {
    from: elapsedText(range.fromNs - startNs, shape),
    to: elapsedText(range.toNs - startNs, shape),
    length: elapsedText(range.toNs - range.fromNs, shape),
  };
}

/** `ns` as seconds since the epoch, to the nanosecond. */
export function secondsText(ns: bigint): string {
  const negative = ns < 0n;
  const whole = negative ? -ns : ns;
  const fraction = (whole % 1_000_000_000n).toString().padStart(9, "0");
  return `${negative ? "-" : ""}${whole / 1_000_000_000n}.${fraction}`;
}

/**
 * A range copied as times: its start and end in seconds since the epoch, to the
 * nanosecond, as `mcap filter --start-secs` and ROS tools take them.
 */
export function rangeCopy(range: RangeNs): string {
  return `${secondsText(range.fromNs)} ${secondsText(range.toNs)}`;
}
