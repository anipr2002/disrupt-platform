/**
 * Times as the playback bar shows them: how far into a recording, in the shape its
 * length needs (`12.345 s`, `4:12.345`, `1:23:45.678`), and the clock time a moment
 * was logged at, when its log times are clock times at all.
 */

const MS = 1_000_000n;

/** Log times before 2000 are not clock times: a simulation's, or time since boot. */
const CLOCK_FROM_NS = 946_684_800n * 1_000_000_000n;

/** Seconds, minutes or hours: the shape a recording of this length is told in. */
export type ElapsedShape = "s" | "m" | "h";

/** The shape for a recording `lengthNs` long. */
export function elapsedShape(lengthNs: bigint): ElapsedShape {
  const s = lengthNs / 1_000_000_000n;
  return s >= 3600n ? "h" : s >= 60n ? "m" : "s";
}

/** `ns` into a recording, to the millisecond, in `shape`; without a unit. */
export function elapsedText(ns: bigint, shape: ElapsedShape): string {
  const ms = (ns < 0n ? 0n : ns) / MS;
  const part = (ms % 1000n).toString().padStart(3, "0");
  const allSeconds = ms / 1000n;
  if (shape === "s") return `${allSeconds}.${part}`;
  const seconds = (allSeconds % 60n).toString().padStart(2, "0");
  if (shape === "m") return `${allSeconds / 60n}:${seconds}.${part}`;
  const minutes = ((allSeconds / 60n) % 60n).toString().padStart(2, "0");
  return `${allSeconds / 3600n}:${minutes}:${seconds}.${part}`;
}

/** Whether a log time is a clock time worth showing as one. */
export function isClockTime(ns: bigint): boolean {
  return ns >= CLOCK_FROM_NS;
}

const two = (n: number) => n.toString().padStart(2, "0");

/** The local day of a log time: `2026-11-30`. */
export function dayText(ns: bigint): string {
  const date = new Date(Number(ns / MS));
  return `${date.getFullYear()}-${two(date.getMonth() + 1)}-${two(date.getDate())}`;
}

/** The local time of day of a log time, to the millisecond: `13:14:00.358`. */
export function clockText(ns: bigint): string {
  const ms = ns / MS;
  const date = new Date(Number(ms));
  const part = (((ms % 1000n) + 1000n) % 1000n).toString().padStart(3, "0");
  return `${two(date.getHours())}:${two(date.getMinutes())}:${two(date.getSeconds())}.${part}`;
}
