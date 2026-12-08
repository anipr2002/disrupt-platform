/**
 * An event's start and end, changed as Foxglove's editor changes them: Start time, End
 * time and Duration linked, so changing the start moves the event and keeps its length,
 * changing the end or the length moves only the end. And dragged on the timeline's
 * events row: either end, or the whole of it, snapping to the playhead and to other
 * events' ends as Foxglove's does. No page here.
 */

import { type ElapsedShape, elapsedText } from "../live/playback-time";

/** An event's stretch, in nanoseconds since the epoch. */
export interface Stretch {
  startNs: bigint;
  endNs: bigint;
}

const MS = 1_000_000n;

/**
 * A time into a recording as the playback bar writes it, `12.345`, `4:12.345` or
 * `1:23:45.678`, with or without ` s`, in nanoseconds; null when it is not one. More
 * than three decimals are kept, to the nanosecond.
 */
export function parseElapsed(text: string): bigint | null {
  const found = /^(?:(\d+):)?(?:(\d+):)?(\d+)(?:\.(\d{1,9}))?(?:\s*s)?$/.exec(
    text.trim(),
  );
  if (!found) return null;
  const [, first, second, secondsText, fraction = ""] = found;
  const hours = second === undefined ? 0n : BigInt(first ?? 0);
  const minutes =
    second === undefined ? BigInt(first ?? 0) : BigInt(second ?? 0);
  const seconds = BigInt(secondsText);
  // A minute or second past 59 in a written time is a slip, not a time.
  if (
    (first !== undefined && seconds > 59n) ||
    (second !== undefined && minutes > 59n)
  )
    return null;
  const nanos = BigInt(fraction.padEnd(9, "0"));
  return ((hours * 60n + minutes) * 60n + seconds) * 1_000_000_000n + nanos;
}

/** A stretch's start, end and length as written, into the recording from `originNs`. */
export function stretchWords(
  stretch: Stretch,
  originNs: bigint,
  shape: ElapsedShape,
): { start: string; end: string; duration: string } {
  return {
    start: elapsedText(stretch.startNs - originNs, shape),
    end: elapsedText(stretch.endNs - originNs, shape),
    duration: elapsedText(stretch.endNs - stretch.startNs, "s"),
  };
}

/** Which of an event's times was typed. */
export type TimeField = "start" | "end" | "duration";

/**
 * The stretch once `field` is typed as `text`, within the recording from `originNs` to
 * `lastNs`; or why it cannot be. The start moves the whole event, keeping its length;
 * the end and the length move only its end.
 */
export function typedTime(
  stretch: Stretch,
  field: TimeField,
  text: string,
  originNs: bigint,
  lastNs: bigint,
): Stretch | { problem: string } {
  const typed = parseElapsed(text);
  if (typed === null)
    return {
      problem:
        field === "duration"
          ? "A length is seconds, such as 2.500"
          : "A time is written as the playback bar writes it, such as 12.345 or 1:02.345",
    };
  const length = stretch.endNs - stretch.startNs;
  let next: Stretch;
  if (field === "start")
    next = { startNs: originNs + typed, endNs: originNs + typed + length };
  else if (field === "end")
    next = { startNs: stretch.startNs, endNs: originNs + typed };
  else next = { startNs: stretch.startNs, endNs: stretch.startNs + typed };
  if (next.endNs < next.startNs)
    return { problem: "An event cannot end before it starts" };
  if (next.startNs < originNs || next.endNs > lastNs)
    return { problem: "An event stays within the recording" };
  return next;
}

/** What a drag on the events row holds: one end, or the whole event. */
export type EventGrip = "start" | "end" | "move";

/**
 * The stretch dragged by `deltaNs` from where it was, by `grip`, kept within the
 * recording; an end dragged past the other stops at it, a moment.
 */
export function dragged(
  was: Stretch,
  grip: EventGrip,
  deltaNs: bigint,
  firstNs: bigint,
  lastNs: bigint,
): Stretch {
  const clamp = (ns: bigint) =>
    ns < firstNs ? firstNs : ns > lastNs ? lastNs : ns;
  if (grip === "start") {
    const start = clamp(was.startNs + deltaNs);
    return { startNs: start > was.endNs ? was.endNs : start, endNs: was.endNs };
  }
  if (grip === "end") {
    const end = clamp(was.endNs + deltaNs);
    return {
      startNs: was.startNs,
      endNs: end < was.startNs ? was.startNs : end,
    };
  }
  const length = was.endNs - was.startNs;
  let start = was.startNs + deltaNs;
  if (start < firstNs) start = firstNs;
  if (start + length > lastNs) start = lastNs - length;
  return { startNs: start, endNs: start + length };
}

/** The nearest of `targets` within `reachNs` of `ns`, or `ns` itself. */
export function snapped(
  ns: bigint,
  targets: readonly bigint[],
  reachNs: bigint,
): bigint {
  let best = ns;
  let bestGap = reachNs + 1n;
  for (const target of targets) {
    const gap = target > ns ? target - ns : ns - target;
    if (gap <= reachNs && gap < bestGap) {
      best = target;
      bestGap = gap;
    }
  }
  return best;
}

/**
 * A dragged stretch with the part held snapped to the nearest target: the end held,
 * or for a moved event whichever of its ends lands nearer one, keeping its length.
 */
export function snappedStretch(
  stretch: Stretch,
  grip: EventGrip,
  targets: readonly bigint[],
  reachNs: bigint,
): Stretch {
  if (grip === "start") {
    const start = snapped(stretch.startNs, targets, reachNs);
    return {
      startNs: start > stretch.endNs ? stretch.endNs : start,
      endNs: stretch.endNs,
    };
  }
  if (grip === "end") {
    const end = snapped(stretch.endNs, targets, reachNs);
    return {
      startNs: stretch.startNs,
      endNs: end < stretch.startNs ? stretch.startNs : end,
    };
  }
  const start = snapped(stretch.startNs, targets, reachNs);
  const end = snapped(stretch.endNs, targets, reachNs);
  const byStart = start - stretch.startNs;
  const byEnd = end - stretch.endNs;
  const abs = (n: bigint) => (n < 0n ? -n : n);
  const shift =
    byStart === 0n
      ? byEnd
      : byEnd === 0n
        ? byStart
        : abs(byStart) <= abs(byEnd)
          ? byStart
          : byEnd;
  return { startNs: stretch.startNs + shift, endNs: stretch.endNs + shift };
}

/** Rounds `ns` to the whole millisecond from `originNs`, as a dragged end lands. */
export function toMillisecond(ns: bigint, originNs: bigint): bigint {
  const into = ns - originNs;
  const half = into < 0n ? -MS / 2n : MS / 2n;
  return originNs + ((into + half) / MS) * MS;
}
