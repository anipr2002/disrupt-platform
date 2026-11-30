/**
 * Plot's settings as Foxglove writes them, and what follows from them for drawing: the
 * series shown, their colours and labels, and the value range fixed by hand. Free of
 * React and the canvas.
 */

import type { View } from "@/components/trace-panel/view";
import type { Frame } from "@/lib/datalink/frame";
import { SERIES_COLORS } from "@/lib/workbench/palette";

/** One series of a plot, as Foxglove's layouts write it. */
export interface PlotPath {
  /** A message path reaching one number, such as `/odom.pose.pose.position.x`. */
  value: string;
  enabled: boolean;
  /** `receiveTime` or `headerStamp`; this app plots by when each message was logged. */
  timestampMethod?: string;
  label?: string;
  /** `#rrggbb`; the app's series colour in its place when left out. */
  color?: string;
  /** Foxglove's own id for the row, kept as written. */
  id?: string;
  showLine?: boolean;
  lineSize?: number;
}

/** Foxglove's Plot settings, under its names. */
export interface PlotConfig {
  paths: PlotPath[];
  title?: string;
  /** The value at the bottom, fixed; empty or left out to fit what is in view. */
  minYValue?: number | string;
  /** The value at the top, fixed; empty or left out to fit what is in view. */
  maxYValue?: number | string;
  showXAxisLabels: boolean;
  showYAxisLabels: boolean;
  showLegend: boolean;
  /** `floating`, `top` or `left`. */
  legendDisplay: string;
  showPlotValuesInLegend: boolean;
  /** Pans and zooms with the other plots that have this set. */
  isSynced: boolean;
  /** `timestamp`; `index` and the custom x axes are kept but not drawn yet. */
  xAxisVal: string;
  /**
   * Seconds shown, ending at the moment shown. Left out, a recording is shown whole and
   * a live source everything since it connected, as Foxglove shows them.
   */
  followingViewWidth?: number;
  sidebarDimension?: number;
}

/** Foxglove's defaults for a new Plot. */
export const DEFAULT_PLOT: PlotConfig = {
  paths: [],
  minYValue: "",
  maxYValue: "",
  showXAxisLabels: true,
  showYAxisLabels: true,
  showLegend: true,
  legendDisplay: "floating",
  showPlotValuesInLegend: false,
  isSynced: true,
  xAxisVal: "timestamp",
  sidebarDimension: 240,
};

/** A new series' row: an empty path, shown, by receive time. */
export const NEW_PATH: PlotPath = {
  value: "",
  enabled: true,
  timestampMethod: "receiveTime",
};

/** One series as drawn. */
export interface Shown {
  /** The path, trimmed, as Plot's processor is asked for it. */
  path: string;
  /** What the legend calls it. */
  label: string;
  /** `#rrggbb`. */
  color: string;
}

const HEX = /^#[0-9a-f]{6}(?:[0-9a-f]{2})?$/i;

/** The colour of row `index` of the series: its own, else the app's in turn. */
export function colorOf(path: PlotPath, index: number): string {
  if (typeof path.color === "string" && HEX.test(path.color))
    return path.color.slice(0, 7);
  return SERIES_COLORS[index % SERIES_COLORS.length];
}

/** The series drawn: each one enabled with a path, in order, each path once. */
export function shownSeries(config: PlotConfig): Shown[] {
  const seen = new Set<string>();
  const out: Shown[] = [];
  (Array.isArray(config.paths) ? config.paths : []).forEach((row, index) => {
    if (!row || typeof row !== "object") return;
    const path = typeof row.value === "string" ? row.value.trim() : "";
    if (path === "" || row.enabled === false || seen.has(path)) return;
    seen.add(path);
    const label =
      typeof row.label === "string" && row.label.trim() !== ""
        ? row.label.trim()
        : path;
    out.push({ path, label, color: colorOf(row, index) });
  });
  return out;
}

/** A bound of the value axis as Foxglove keeps it: a number, or empty for none. */
export function boundOf(value: unknown): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value === "string" && value.trim() !== "") {
    const number = Number(value);
    return Number.isFinite(number) ? number : null;
  }
  return null;
}

/**
 * The value range fixed by hand, or null to fit what is in view. With one bound set,
 * the other is taken from what is in view, `inView`.
 */
export function fixedRange(
  config: PlotConfig,
  inView: { lo: number; hi: number } | null,
): { lo: number; hi: number } | null {
  const lo = boundOf(config.minYValue);
  const hi = boundOf(config.maxYValue);
  if (lo === null && hi === null) return null;
  const low = lo ?? inView?.lo ?? 0;
  const high = hi ?? inView?.hi ?? low + 1;
  return high > low ? { lo: low, hi: high } : { lo: low, hi: low + 1 };
}

/** The smallest and largest value a frame holds in view, or null for none. */
export function extentOf(
  frame: Frame | null,
): { lo: number; hi: number } | null {
  let lo = Number.POSITIVE_INFINITY;
  let hi = Number.NEGATIVE_INFINITY;
  for (const series of frame?.series ?? []) {
    const pairs = series.pairs;
    if (series.form === "buckets") {
      for (let i = 0; i < pairs.length; i++) {
        const v = pairs[i];
        if (Number.isFinite(v)) {
          if (v < lo) lo = v;
          if (v > hi) hi = v;
        }
      }
    } else {
      for (let i = 0; i + 1 < pairs.length; i += 2) {
        const x = pairs[i];
        const v = pairs[i + 1];
        if (x >= 0 && x <= 1 && Number.isFinite(v)) {
          if (v < lo) lo = v;
          if (v > hi) hi = v;
        }
      }
    }
  }
  return lo <= hi ? { lo, hi } : null;
}

/** The window before a live plot knows what the engine holds: ten seconds. */
export const DEFAULT_WINDOW_NS = 10e9;

/** The narrowest a live plot shown whole gets, while it holds less than this. */
export const MIN_LIVE_SPAN_NS = 1e9;

/** `followingViewWidth` in seconds when the layout gives a usable one. */
function followingWidth(config: PlotConfig): number | null {
  const seconds = config.followingViewWidth;
  return typeof seconds === "number" && Number.isFinite(seconds) && seconds > 0
    ? seconds
    : null;
}

/** The span of time shown, in nanoseconds, from `followingViewWidth` in seconds. */
export function windowOf(config: PlotConfig): number {
  const seconds = followingWidth(config);
  return seconds === null ? DEFAULT_WINDOW_NS : Math.round(seconds * 1e9);
}

/** The moment a plot is drawn at, as `PanelMoment` gives it. */
export interface PlotMoment {
  live: boolean;
  /** The moment shown: a recording's cursor, or the newest while live. */
  nowNs: bigint | null;
  /** A recording's first and last moments; null while live or not yet known. */
  range: { startNs: bigint; endNs: bigint } | null;
  /**
   * The oldest and newest samples the engine holds for the plot's series, as the last
   * frame said; null before one came or while it holds none.
   */
  held?: { oldestNs: bigint; newestNs: bigint } | null;
}

/** The stretch of time a plot draws: `spanNs` up to `t1Ns`, or up to the newest. */
export interface PlotWindow {
  spanNs: number;
  /** The end, excluded; null to end at the newest data. */
  t1Ns: bigint | null;
  /** True when it is a recording shown whole, so the cursor moves across it. */
  whole: boolean;
  /** True when it is a live source shown from the oldest sample held to the newest. */
  all: boolean;
}

/**
 * The stretch of time a plot draws, as Foxglove's Plot chooses it. Moved by hand, it is
 * where it was moved. Otherwise, with `followingViewWidth` set, that many seconds up to
 * the moment shown; without it a recording is shown from its first moment to its last
 * and a live source from its first sample to its newest (Foxglove 1.87's
 * `PlotCoordinator`, `#getXResetBounds`). Live, that is everything the engine still
 * holds, which is everything since connecting until a series fills what it keeps.
 */
export function plotWindow(
  view: View,
  config: PlotConfig,
  moment: PlotMoment,
): PlotWindow {
  if (view.endNs !== null)
    return { spanNs: view.spanNs, t1Ns: view.endNs, whole: false, all: false };
  if (moment.live) {
    const held = moment.held;
    if (followingWidth(config) === null && held) {
      // The window excludes its end, so it runs one past the newest to show it.
      const heldNs = Number(held.newestNs - held.oldestNs) + 1;
      if (heldNs > 0)
        return {
          spanNs: Math.max(MIN_LIVE_SPAN_NS, heldNs),
          t1Ns: null,
          whole: false,
          all: true,
        };
    }
    return { spanNs: view.spanNs, t1Ns: null, whole: false, all: false };
  }
  const range = moment.range;
  if (
    followingWidth(config) === null &&
    range &&
    range.endNs >= range.startNs
  ) {
    // The window excludes its end, so it runs one past the last moment to show it.
    const t1Ns = range.endNs + 1n;
    return {
      spanNs: Number(t1Ns - range.startNs),
      t1Ns,
      whole: true,
      all: false,
    };
  }
  return { spanNs: view.spanNs, t1Ns: moment.nowNs, whole: false, all: false };
}

/**
 * The oldest sample a live plot has seen the engine hold for its series, `firstNs`,
 * and the oldest it holds now, `oldestNs`, for series `key`. The engine keeps a fixed
 * number of samples per series and says nothing when it drops one, so a plot tells by
 * the oldest moving on.
 */
export interface Kept {
  key: string;
  firstNs: bigint;
  oldestNs: bigint;
}

/** What is kept after a frame for series `key` that holds `extent`. */
export function keptAfter(
  kept: Kept | null,
  key: string,
  extent: { oldestNs: bigint; newestNs: bigint } | null,
): Kept | null {
  const same = kept !== null && kept.key === key ? kept : null;
  if (!extent) return same;
  if (!same)
    return { key, firstNs: extent.oldestNs, oldestNs: extent.oldestNs };
  return { ...same, oldestNs: extent.oldestNs };
}

/** The moment before which samples were dropped, or null while none were. */
export function goneBefore(kept: Kept | null): bigint | null {
  return kept && kept.oldestNs > kept.firstNs ? kept.oldestNs : null;
}

/** What a row of the series list is called in the settings. */
export function rowTitle(item: unknown, index: number): string {
  const row = (item ?? {}) as Partial<PlotPath>;
  if (typeof row.label === "string" && row.label.trim() !== "")
    return row.label;
  if (typeof row.value === "string" && row.value.trim() !== "")
    return row.value;
  return `Series ${index + 1}`;
}
