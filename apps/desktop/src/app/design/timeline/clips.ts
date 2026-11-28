/**
 * Splits a topic's messages into clips, as a video editor splits footage: a clip is
 * a stretch with no gap in it, and a gap is where the topic went quiet for much
 * longer than its usual period. A gap is a dropout, which is often the answer the
 * person is looking for, so the rule must put it in the right place to the
 * millisecond.
 */

/** A stretch of a topic's messages with no gap in it. */
export interface Clip {
  /** Index of its first message. */
  first: number;
  /** Index of its last message. */
  last: number;
  /** Time of its first message. */
  startMs: number;
  /** Time of its last message. */
  endMs: number;
}

/** A stretch of time, such as one with no connection. */
export interface Stretch {
  startMs: number;
  endMs: number;
}

/** How many usual periods of quiet make a gap. */
export const GAP_FACTOR = 5;

/**
 * The topic's usual time between messages: the median, so a few long silences do not
 * move it. NaN with fewer than two messages.
 */
export function usualPeriod(times: ArrayLike<number>): number {
  if (times.length < 2) return Number.NaN;
  const steps = new Float64Array(times.length - 1);
  for (let i = 1; i < times.length; i++) steps[i - 1] = times[i] - times[i - 1];
  steps.sort();
  const middle = steps.length >> 1;
  return steps.length % 2 === 1
    ? steps[middle]
    : (steps[middle - 1] + steps[middle]) / 2;
}

export interface SplitOptions {
  /** Usual periods of quiet that make a gap. */
  factor?: number;
  /** Shortest quiet that counts as a gap, for topics that are irregular by nature. */
  minGapMs?: number;
  /**
   * Stretches the app knows nothing arrived in, such as while it had no connection.
   * A clip ends at one even when the topic is too irregular for its quiet to count.
   */
  breaks?: Stretch[];
}

/**
 * The clips in `times`, which must be in order. A new clip starts after any wait
 * longer than both `factor` usual periods and `minGapMs`, and after any wait that
 * spans one of `breaks`.
 */
export function splitIntoClips(
  times: ArrayLike<number>,
  options: SplitOptions = {},
): Clip[] {
  if (times.length === 0) return [];
  const { factor = GAP_FACTOR, minGapMs = 0, breaks = [] } = options;
  const period = usualPeriod(times);
  const longest = Number.isNaN(period)
    ? Number.POSITIVE_INFINITY
    : Math.max(factor * period, minGapMs);

  const clips: Clip[] = [];
  let first = 0;
  for (let i = 1; i <= times.length; i++) {
    const ends =
      i === times.length ||
      times[i] - times[i - 1] > longest ||
      breaks.some((b) => times[i - 1] < b.endMs && times[i] > b.startMs);
    if (!ends) continue;
    clips.push({
      first,
      last: i - 1,
      startMs: times[first],
      endMs: times[i - 1],
    });
    first = i;
  }
  return clips;
}

/** The gaps between consecutive clips. */
export function gapsBetween(clips: Clip[]): Stretch[] {
  const gaps: Stretch[] = [];
  for (let i = 1; i < clips.length; i++) {
    gaps.push({ startMs: clips[i - 1].endMs, endMs: clips[i].startMs });
  }
  return gaps;
}

/** Whether two stretches share any time. */
export function overlaps(a: Stretch, b: Stretch): boolean {
  return a.startMs < b.endMs && b.startMs < a.endMs;
}
