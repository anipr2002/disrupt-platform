/**
 * Reduces a track's messages to what one column of pixels can show: a numeric
 * field's envelope, how many messages arrived, and which picture a filmstrip frame
 * holds. In the app the engine does this (rule 1: never more than the view can
 * show); here it runs on made-up data, by the same rules.
 */

/** The index of the first time in `times[lo..hi)` at or after `tMs`, or `hi` if none is. */
export function lowerBound(
  times: ArrayLike<number>,
  tMs: number,
  lo = 0,
  hi = times.length,
): number {
  let low = lo;
  let high = hi;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (times[middle] < tMs) low = middle + 1;
    else high = middle;
  }
  return low;
}

/**
 * Per column: the lowest and highest value, and the first and last, so a line can be
 * drawn on from one column to the next. Columns no message fell in hold NaN.
 */
export interface Envelope {
  min: Float32Array;
  max: Float32Array;
  first: Float32Array;
  last: Float32Array;
}

/** Which columns to fill: `columns` of `msPerColumn` each, the first starting at `startMs`. */
export interface Columns {
  startMs: number;
  msPerColumn: number;
  columns: number;
}

/**
 * The envelope of the messages `first..last` (inclusive) of a numeric field over
 * `cols`. Only messages inside the columns count.
 */
export function envelope(
  times: ArrayLike<number>,
  values: ArrayLike<number>,
  first: number,
  last: number,
  cols: Columns,
): Envelope {
  const { startMs, msPerColumn, columns } = cols;
  const out: Envelope = {
    min: new Float32Array(columns).fill(Number.NaN),
    max: new Float32Array(columns).fill(Number.NaN),
    first: new Float32Array(columns).fill(Number.NaN),
    last: new Float32Array(columns).fill(Number.NaN),
  };
  const endMs = startMs + msPerColumn * columns;
  for (
    let i = lowerBound(times, startMs, first, last + 1);
    i <= last && times[i] < endMs;
    i++
  ) {
    const column = Math.floor((times[i] - startMs) / msPerColumn);
    const value = values[i];
    if (Number.isNaN(out.min[column])) {
      out.min[column] = value;
      out.max[column] = value;
      out.first[column] = value;
    } else {
      out.min[column] = Math.min(out.min[column], value);
      out.max[column] = Math.max(out.max[column], value);
    }
    out.last[column] = value;
  }
  return out;
}

/** How many of the messages `first..last` (inclusive) fall in each column. */
export function density(
  times: ArrayLike<number>,
  first: number,
  last: number,
  cols: Columns,
): Uint32Array {
  const { startMs, msPerColumn, columns } = cols;
  const counts = new Uint32Array(columns);
  const endMs = startMs + msPerColumn * columns;
  for (
    let i = lowerBound(times, startMs, first, last + 1);
    i <= last && times[i] < endMs;
    i++
  ) {
    counts[Math.floor((times[i] - startMs) / msPerColumn)] += 1;
  }
  return counts;
}

/** The index of the last message at or before `tMs`, or -1 if none came that early. */
export function latestAt(times: ArrayLike<number>, tMs: number): number {
  let low = 0;
  let high = times.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (times[middle] <= tMs) low = middle + 1;
    else high = middle;
  }
  return low - 1;
}

/** How many messages arrived in the second up to and including `tMs`. */
export function rateAt(times: ArrayLike<number>, tMs: number): number {
  return latestAt(times, tMs) - latestAt(times, tMs - 1000);
}

/**
 * Where a clip's filmstrip frames start, for the part of it between `viewStartMs` and
 * `viewEndMs`. Frames sit end to end from the clip's first message, each
 * `msPerFrame` long, and each shows the picture at its start. Anchored at the clip's
 * start, so panning keeps every frame on the same picture and only zooming changes
 * them, as in a video editor.
 */
export function filmstrip(
  clipStartMs: number,
  clipEndMs: number,
  viewStartMs: number,
  viewEndMs: number,
  msPerFrame: number,
): number[] {
  const starts: number[] = [];
  const last = Math.min(clipEndMs, viewEndMs);
  let k = Math.max(0, Math.floor((viewStartMs - clipStartMs) / msPerFrame));
  for (
    let t = clipStartMs + k * msPerFrame;
    t <= last;
    t = clipStartMs + ++k * msPerFrame
  ) {
    starts.push(t);
  }
  return starts;
}

/** A stretch of messages, as `Clip` in clips.ts. */
interface Run {
  first: number;
  last: number;
  startMs: number;
  endMs: number;
}

/**
 * Messages a second at the middle of each column, counted over `windowMs` centred on
 * it, so a steady topic draws a steady line and a thinned stretch a dip. Near the
 * ends of `run` only the part of the window inside it counts, so a clip does not
 * seem to fade in and out.
 */
export function rateCurve(
  times: ArrayLike<number>,
  run: Run,
  cols: Columns,
  windowMs: number,
): Float32Array {
  const { startMs, msPerColumn, columns } = cols;
  const rates = new Float32Array(columns);
  const half = windowMs / 2;
  for (let c = 0; c < columns; c++) {
    const t = startMs + (c + 0.5) * msPerColumn;
    if (t < run.startMs || t > run.endMs) continue;
    const from = Math.max(run.startMs, t - half);
    const to = Math.min(run.endMs, t + half);
    const count =
      latestAt(times, to) +
      1 -
      lowerBound(times, from, run.first, run.last + 1);
    rates[c] = to > from ? (count * 1000) / (to - from) : 0;
  }
  return rates;
}
