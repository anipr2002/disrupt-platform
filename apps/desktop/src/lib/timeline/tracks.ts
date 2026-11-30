/**
 * The rules of the timeline's tracks, with no canvas and no requests, so each can be
 * tested on its own: what to ask the engine for, how its counts land on the pixels
 * shown while the view moves between answers, where a track's clips and gaps are, and
 * how tall its density is drawn.
 *
 * Times on the timeline are milliseconds from an origin (the recording's start, or the
 * first moment a live source was seen), as plain numbers: a day is 8.64e7 ms, which a
 * double holds to well under a microsecond. Absolute times are bigint nanoseconds.
 */

import type { Range, View } from "./view";

/** Milliseconds from `origin` to `ns`. */
export function msOf(ns: bigint, origin: bigint): number {
  return Number(ns - origin) / 1e6;
}

/** The time `ms` from `origin`, to the nanosecond. */
export function nsOf(ms: number, origin: bigint): bigint {
  return origin + BigInt(Math.round(ms * 1e6));
}

/** The most columns one question may ask for (`MOST_COLUMNS` in the processor). */
export const MOST_COLUMNS = 8192;

/** A stretch asked about, in columns of equal time. */
export interface Asked {
  startMs: number;
  endMs: number;
  columns: number;
}

/**
 * What to ask for to draw `view` across `width` pixels: the view and as much again on
 * each side, one column a pixel, so panning by up to a view's width and zooming by up
 * to half again draw from the same answer while the next is fetched.
 */
export function askFor(view: View, width: number): Asked {
  const columnsPerView = Math.max(1, Math.round(width));
  const sides = Math.max(
    0,
    Math.min(1, (MOST_COLUMNS / columnsPerView - 1) / 2),
  );
  const pad = view.spanMs * sides;
  return {
    startMs: view.startMs - pad,
    endMs: view.startMs + view.spanMs + pad,
    columns: Math.max(
      1,
      Math.min(MOST_COLUMNS, Math.round(columnsPerView * (1 + 2 * sides))),
    ),
  };
}

/**
 * Whether an answer for `asked` still draws `view` well across `width` pixels: the
 * view lies within it, and its columns are neither more than twice nor less than half
 * as fine as the pixels.
 */
export function stillGood(asked: Asked, view: View, width: number): boolean {
  const end = view.startMs + view.spanMs;
  if (view.startMs < asked.startMs - 1e-9 || end > asked.endMs + 1e-9)
    return false;
  const perColumn = (asked.endMs - asked.startMs) / asked.columns;
  const perPixel = view.spanMs / Math.max(1, width);
  const ratio = perColumn / perPixel;
  return ratio >= 0.5 && ratio <= 2;
}

/** Running totals of `counts`: `sums[i]` is the count of columns before `i`. */
export function runningTotals(counts: ArrayLike<number>): Float64Array {
  const sums = new Float64Array(counts.length + 1);
  for (let i = 0; i < counts.length; i++) sums[i + 1] = sums[i] + counts[i];
  return sums;
}

/**
 * The messages in each of `width` pixel columns of `view`, from counts over `asked`:
 * whole columns of the answer, or a share of one where a pixel cuts it (as if its
 * messages were spread evenly across it). A pixel outside what was asked is `NaN`:
 * not known, so not drawn.
 */
export function perPixel(
  sums: Float64Array,
  asked: Asked,
  view: View,
  width: number,
): Float32Array {
  const columns = sums.length - 1;
  const out = new Float32Array(Math.max(0, Math.ceil(width)));
  const perColumn = (asked.endMs - asked.startMs) / columns;
  const at = (ms: number) => {
    const place = (ms - asked.startMs) / perColumn;
    const whole = Math.floor(place);
    if (whole < 0) return 0;
    if (whole >= columns) return sums[columns];
    return sums[whole] + (sums[whole + 1] - sums[whole]) * (place - whole);
  };
  const msPerPx = view.spanMs / width;
  let before = at(view.startMs);
  for (let x = 0; x < out.length; x++) {
    const t0 = view.startMs + x * msPerPx;
    const t1 = t0 + msPerPx;
    const after = at(t1);
    out[x] =
      t1 <= asked.startMs || t0 >= asked.endMs ? Number.NaN : after - before;
    before = after;
  }
  return out;
}

/**
 * Messages a second at each pixel, averaged over `windowPx` pixels around it, from
 * messages per pixel: a topic's rate as it changes, smooth enough to read at a glance.
 * Pixels not known stay `NaN`.
 */
export function rates(
  pixels: Float32Array,
  msPerPx: number,
  windowPx: number,
): Float32Array {
  const n = pixels.length;
  const half = Math.max(0, Math.floor(windowPx / 2));
  const sums = new Float64Array(n + 1);
  const known = new Float64Array(n + 1);
  for (let i = 0; i < n; i++) {
    const v = pixels[i];
    const ok = Number.isNaN(v) ? 0 : 1;
    sums[i + 1] = sums[i] + (ok ? v : 0);
    known[i + 1] = known[i] + ok;
  }
  const out = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    if (Number.isNaN(pixels[i])) {
      out[i] = Number.NaN;
      continue;
    }
    const a = Math.max(0, i - half);
    const b = Math.min(n, i + half + 1);
    const seen = known[b] - known[a];
    out[i] = (sums[b] - sums[a]) / (seen * msPerPx) / 1e-3;
  }
  return out;
}

/** A track's gap, in milliseconds from the origin. */
export interface GapMs {
  startMs: number;
  endMs: number;
}

/**
 * Where a track has messages without a gap: from its first message to its last, cut at
 * each gap. Gaps may come in any order and may overlap.
 */
export function clipsOf(
  firstMs: number,
  lastMs: number,
  gaps: GapMs[],
): Range[] {
  if (!(lastMs >= firstMs)) return [];
  const sorted = [...gaps].sort((a, b) => a.startMs - b.startMs);
  const clips: Range[] = [];
  let from = firstMs;
  for (const gap of sorted) {
    if (gap.startMs >= lastMs) continue;
    if (gap.startMs > from) clips.push({ startMs: from, endMs: gap.startMs });
    from = Math.max(from, gap.endMs);
  }
  if (lastMs >= from) clips.push({ startMs: from, endMs: lastMs });
  return clips;
}

/**
 * A track's usual rate, in messages a second: its messages over the time it had any,
 * less the time it was quiet. `null` when it has fewer than two messages.
 */
export function usualRate(
  count: number,
  firstMs: number,
  lastMs: number,
  gaps: GapMs[],
): number | null {
  if (count < 2 || !(lastMs > firstMs)) return null;
  const active = clipsOf(firstMs, lastMs, gaps).reduce(
    (sum, clip) => sum + (clip.endMs - clip.startMs),
    0,
  );
  return active > 0 ? (count - 1) / (active / 1000) : null;
}

/**
 * How a track's messages are drawn at this zoom: each one as a tick, once the usual
 * gap between two is at least `tickPx` pixels wide (closer, ticks blur into a barcode
 * that says less than the rate does), else as its rate over time.
 */
export function drawAs(
  rateHz: number | null,
  msPerPx: number,
  tickPx = 8,
): "ticks" | "rate" {
  if (rateHz === null || rateHz <= 0) return "ticks";
  const periodPx = 1000 / rateHz / msPerPx;
  return periodPx >= tickPx ? "ticks" : "rate";
}

/**
 * How many pixels a rate is averaged over: sixteen usual periods, and at least three.
 * A window holds a whole number of messages give or take one, so fewer periods make a
 * steady topic's rate ripple by one part in that many.
 */
export function rateWindow(rateHz: number | null, msPerPx: number): number {
  if (rateHz === null || rateHz <= 0) return 3;
  return Math.max(3, Math.round((16 * 1000) / rateHz / msPerPx));
}

/**
 * `pixels` with every pixel outside `clips` made unknown, so a rate averaged near a
 * track's first or last message, or a gap, is not pulled down by the quiet beside it.
 */
export function onlyInside(
  pixels: Float32Array,
  clips: Range[],
  view: View,
  width: number,
): Float32Array {
  const out = new Float32Array(pixels.length).fill(Number.NaN);
  const msPerPx = view.spanMs / width;
  for (const clip of clips) {
    const from = Math.max(
      0,
      Math.floor((clip.startMs - view.startMs) / msPerPx),
    );
    const to = Math.min(
      pixels.length,
      Math.ceil((clip.endMs - view.startMs) / msPerPx),
    );
    for (let x = from; x < to; x++) out[x] = pixels[x];
  }
  return out;
}

/**
 * How tall a rate is drawn, as a share of the track's height: full a little over its
 * usual rate, so thinning shows as a dip and a burst as a peak at the top.
 */
export function heightOf(rateHz: number, usualHz: number): number {
  if (!(usualHz > 0) || !(rateHz > 0)) return 0;
  return Math.min(1, rateHz / (usualHz * 1.15));
}

/**
 * The most severe log level in each of `width` pixel columns of `view`, from levels per
 * column over `asked`: the highest of the columns a pixel touches, 0 where it said
 * nothing or nothing was asked.
 */
export function levelsPerPixel(
  levels: ArrayLike<number>,
  asked: Asked,
  view: View,
  width: number,
): Uint8Array {
  const out = new Uint8Array(Math.max(0, Math.ceil(width)));
  const columns = levels.length;
  if (columns === 0) return out;
  const perColumn = (asked.endMs - asked.startMs) / columns;
  const msPerPx = view.spanMs / width;
  for (let x = 0; x < out.length; x++) {
    const t0 = view.startMs + x * msPerPx;
    const first = Math.max(0, Math.floor((t0 - asked.startMs) / perColumn));
    const last = Math.min(
      columns - 1,
      Math.ceil((t0 + msPerPx - asked.startMs) / perColumn) - 1,
    );
    let most = 0;
    for (let c = first; c <= last; c++) if (levels[c] > most) most = levels[c];
    out[x] = most;
  }
  return out;
}
