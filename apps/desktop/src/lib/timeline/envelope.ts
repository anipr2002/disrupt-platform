/**
 * A value's envelope along a track: the least and greatest it was in each pixel column,
 * read from the engine's frame of its signal (as Plot draws it, rule 1 of
 * `docs/plan.md`), so its shape shows across the whole recording. Which value a track
 * shows: one chosen from its menu, else the first of its topic's paths a Plot on the
 * dashboard draws, in that Plot's colour.
 */

import type { FrameSeries } from "@/lib/datalink/frame";
import { topicOfPath } from "@/lib/live/panel-data";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { Asked } from "./tracks";
import type { View } from "./view";

/** A path a Plot on the dashboard draws, in its colour. */
export interface Plotted {
  path: string;
  color: string;
}

/** The value a track of `topic` shows, and its colour, or null for none. */
export function valueFor(
  topic: string,
  chosen: string | undefined,
  plotted: readonly Plotted[],
): Plotted | null {
  if (chosen) {
    const drawn = plotted.find((p) => p.path === chosen);
    return { path: chosen, color: drawn?.color ?? SERIES_COLORS[0] };
  }
  return plotted.find((p) => topicOfPath(p.path) === topic) ?? null;
}

/** The least and greatest value in each pixel column; `NaN` where nothing is known. */
export interface Envelope {
  min: Float32Array;
  max: Float32Array;
}

/**
 * `series`, a frame over `asked`, as the least and greatest value in each of `width`
 * pixel columns of `view`. Buckets a pixel touches are joined; between samples of a
 * thin signal (a frame of points), the line from one to the next is followed, so it
 * draws as a line rather than dots. An interruption the engine marks is left unknown.
 */
export function envelopeOf(
  series: FrameSeries,
  asked: Asked,
  view: View,
  width: number,
): Envelope {
  const n = Math.max(0, Math.ceil(width));
  const min = new Float32Array(n).fill(Number.NaN);
  const max = new Float32Array(n).fill(Number.NaN);
  const msPerPx = view.spanMs / width;
  const askedSpan = asked.endMs - asked.startMs;
  /** The pixel column the share `f` of the asked window falls in, unrounded. */
  const pixelAt = (f: number) =>
    (asked.startMs + f * askedSpan - view.startMs) / msPerPx;
  const widen = (x: number, lo: number, hi: number) => {
    if (x < 0 || x >= n) return;
    if (!(min[x] <= lo)) min[x] = lo;
    if (!(max[x] >= hi)) max[x] = hi;
  };
  const pairs = series.pairs;
  if (series.form === "buckets") {
    const buckets = pairs.length / 2;
    for (let b = 0; b < buckets; b++) {
      const lo = pairs[2 * b];
      const hi = pairs[2 * b + 1];
      if (!Number.isFinite(lo) || !Number.isFinite(hi)) continue;
      const x0 = Math.floor(pixelAt(b / buckets));
      const x1 = Math.max(x0, Math.ceil(pixelAt((b + 1) / buckets)) - 1);
      for (let x = Math.max(0, x0); x <= Math.min(n - 1, x1); x++)
        widen(x, lo, hi);
    }
    return { min, max };
  }
  for (let i = 0; i < pairs.length / 2; i++) {
    const v = pairs[2 * i + 1];
    if (Number.isNaN(v)) continue;
    const xa = pixelAt(pairs[2 * i]);
    widen(Math.floor(xa), v, v);
    const j = i + 1;
    if (j >= pairs.length / 2) break;
    const w = pairs[2 * j + 1];
    if (Number.isNaN(w)) continue;
    const xb = pixelAt(pairs[2 * j]);
    // The line between the two, through every pixel it crosses.
    const from = Math.max(0, Math.floor(xa));
    const to = Math.min(n - 1, Math.floor(xb));
    for (let x = from; x <= to; x++) {
      const t0 = Math.max(0, Math.min(1, (x - xa) / (xb - xa)));
      const t1 = Math.max(0, Math.min(1, (x + 1 - xa) / (xb - xa)));
      const a = v + (w - v) * t0;
      const b = v + (w - v) * t1;
      widen(x, Math.min(a, b), Math.max(a, b));
    }
  }
  return { min, max };
}

/** The least and greatest value of an envelope, or null when nothing is known. */
export function extentOfEnvelope(
  envelope: Envelope,
): { lo: number; hi: number } | null {
  let lo = Number.POSITIVE_INFINITY;
  let hi = Number.NEGATIVE_INFINITY;
  for (let x = 0; x < envelope.min.length; x++) {
    if (envelope.min[x] < lo) lo = envelope.min[x];
    if (envelope.max[x] > hi) hi = envelope.max[x];
  }
  return lo <= hi ? { lo, hi } : null;
}
