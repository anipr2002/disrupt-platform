/**
 * The rules of the 2D Plot: Foxglove's settings read, the axes' ranges, zooming and
 * panning, each series' look and the point under the pointer. Free of the canvas so it
 * can be tested; `two-dimensional-plot-panel.tsx` only draws.
 *
 * What it draws comes from the `two_d_plot` processor
 * (`crates/live/src/processor/two_d_plot.rs`): the latest message at one path, in
 * Foxglove's shape for the panel (`lines`, `points`, `polygons`, a title and axis labels).
 */

import { SERIES_COLORS } from "@/lib/workbench/palette";

/**
 * The panel's settings, as Foxglove keeps them. The limits were text fields in older
 * versions of Foxglove and numbers in later ones, so either is read.
 */
export interface TwoDimensionalPlotConfig {
  path: { value: string };
  minXVal?: number | string;
  maxXVal?: number | string;
  minYVal?: number | string;
  maxYVal?: number | string;
  pointRadiusOverride?: number | string;
}

export const DEFAULT_CONFIG: TwoDimensionalPlotConfig = { path: { value: "" } };

/** One series, as the processor sends it. */
export interface Series {
  kind: "line" | "points" | "polygon";
  label: string | null;
  order: number | null;
  backgroundColor: string | null;
  borderColor: string | null;
  pointBackgroundColor: string | null;
  pointBorderColor: string | null;
  pointStyle: string | null;
  borderWidth: number | null;
  pointBorderWidth: number | null;
  pointRadius: number | null;
  lineTension: number | null;
  borderDash: number[];
  /** x and y of each point in turn. */
  xy: number[];
}

/** What the panel draws from one message. */
export interface Plot2D {
  title: string | null;
  xAxisLabel: string | null;
  yAxisLabel: string | null;
  gridColor: string | null;
  /** In the order they are drawn: the last is on top. */
  series: Series[];
  /** How many points the message had. */
  points: number;
  /** Whether some were left out, past the processor's most. */
  cut: boolean;
}

/** The processor's answer. */
export interface Plot2DAnswer {
  seq: string;
  unchanged?: boolean;
  found?: boolean;
  problem?: string | null;
  log_time_ns?: string | null;
  plot?: Plot2D | null;
}

/** A rectangle of the plot's own coordinates. */
export interface Bounds {
  xMin: number;
  xMax: number;
  yMin: number;
  yMax: number;
}

/** The path the panel reads, trimmed; empty when none is chosen. */
export function pathOf(config: TwoDimensionalPlotConfig): string {
  const value = (config.path as { value?: unknown } | undefined)?.value;
  return typeof value === "string" ? value.trim() : "";
}

/** A limit or radius from the settings, a number or numeric text; null when unset. */
export function numberOf(value: unknown): number | null {
  if (typeof value === "number") return Number.isFinite(value) ? value : null;
  if (typeof value !== "string" || value.trim() === "") return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

/** The smallest rectangle holding every point; null with none. */
export function dataBounds(series: readonly Series[]): Bounds | null {
  let xMin = Number.POSITIVE_INFINITY;
  let xMax = Number.NEGATIVE_INFINITY;
  let yMin = Number.POSITIVE_INFINITY;
  let yMax = Number.NEGATIVE_INFINITY;
  for (const one of series) {
    const { xy } = one;
    for (let i = 0; i + 1 < xy.length; i += 2) {
      const x = xy[i];
      const y = xy[i + 1];
      if (x < xMin) xMin = x;
      if (x > xMax) xMax = x;
      if (y < yMin) yMin = y;
      if (y > yMax) yMax = y;
    }
  }
  return xMin <= xMax ? { xMin, xMax, yMin, yMax } : null;
}

/** `lo` to `hi` with a little room either side, or around a single value. */
function padded(lo: number, hi: number): [number, number] {
  if (hi > lo) {
    const room = (hi - lo) * 0.05;
    return [lo - room, hi + room];
  }
  const room = lo === 0 ? 1 : Math.abs(lo) * 0.1;
  return [lo - room, hi + room];
}

/**
 * The axes' ranges: each limit set in the settings, else the data's with a little room,
 * else 0 to 1. A minimum set past the maximum swaps them, so the plot is never empty
 * for a typing slip.
 */
export function axesOf(
  config: TwoDimensionalPlotConfig,
  data: Bounds | null,
): Bounds {
  const [dxLo, dxHi] = data ? padded(data.xMin, data.xMax) : [0, 1];
  const [dyLo, dyHi] = data ? padded(data.yMin, data.yMax) : [0, 1];
  const axis = (
    min: number | null,
    max: number | null,
    lo: number,
    hi: number,
  ): [number, number] => {
    let a = min ?? lo;
    let b = max ?? hi;
    if (min !== null && max === null && b <= a) b = a + (hi - lo || 1);
    if (max !== null && min === null && a >= b) a = b - (hi - lo || 1);
    if (a > b) [a, b] = [b, a];
    if (a === b) return padded(a, b);
    return [a, b];
  };
  const [xMin, xMax] = axis(
    numberOf(config.minXVal),
    numberOf(config.maxXVal),
    dxLo,
    dxHi,
  );
  const [yMin, yMax] = axis(
    numberOf(config.minYVal),
    numberOf(config.maxYVal),
    dyLo,
    dyHi,
  );
  return { xMin, xMax, yMin, yMax };
}

/**
 * `view` zoomed by `factor` (above 1 nearer) around the point `at`, which stays under
 * the pointer.
 */
export function zoomed(
  view: Bounds,
  at: { x: number; y: number },
  factor: number,
): Bounds {
  const scale = 1 / factor;
  return {
    xMin: at.x - (at.x - view.xMin) * scale,
    xMax: at.x + (view.xMax - at.x) * scale,
    yMin: at.y - (at.y - view.yMin) * scale,
    yMax: at.y + (view.yMax - at.y) * scale,
  };
}

/** `view` moved by `dx` and `dy` of its own coordinates. */
export function panned(view: Bounds, dx: number, dy: number): Bounds {
  return {
    xMin: view.xMin + dx,
    xMax: view.xMax + dx,
    yMin: view.yMin + dy,
    yMax: view.yMax + dy,
  };
}

/** Where on the plot's area, `width` by `height` pixels, a point of `view` is drawn. */
export function toScreen(
  view: Bounds,
  width: number,
  height: number,
  x: number,
  y: number,
): [number, number] {
  return [
    ((x - view.xMin) / (view.xMax - view.xMin)) * width,
    height - ((y - view.yMin) / (view.yMax - view.yMin)) * height,
  ];
}

/** The point of `view` drawn at pixel `px`, `py` of the plot's area. */
export function fromScreen(
  view: Bounds,
  width: number,
  height: number,
  px: number,
  py: number,
): { x: number; y: number } {
  return {
    x: view.xMin + (px / width) * (view.xMax - view.xMin),
    y: view.yMin + ((height - py) / height) * (view.yMax - view.yMin),
  };
}

/** A series' colours: its own, else the palette's by its place among the series. */
export interface Look {
  stroke: string;
  fill: string;
  pointFill: string;
  pointStroke: string;
  width: number;
  radius: number;
  dash: number[];
  shape: "circle" | "rect" | "cross" | "crossRot" | "triangle";
}

const SHAPES = new Set(["circle", "rect", "cross", "crossRot", "triangle"]);

/**
 * How a series is drawn. Without colours of its own it takes the palette's in turn,
 * a polygon filled with its colour faint. Points are drawn on a points series at
 * radius 3 unless it says otherwise, on a line only at a radius it gives, never on a
 * polygon; the setting `pointRadiusOverride` sets every series' radius.
 */
export function lookOf(
  series: Series,
  index: number,
  pointRadiusOverride: number | null,
): Look {
  const own = SERIES_COLORS[index % SERIES_COLORS.length];
  const stroke = series.borderColor ?? own;
  const fill =
    series.backgroundColor ??
    (series.kind === "polygon" ? `${own}33` : (series.borderColor ?? own));
  const radius =
    series.kind === "polygon"
      ? 0
      : (pointRadiusOverride ??
        series.pointRadius ??
        (series.kind === "points" ? 3 : 0));
  const shape =
    series.pointStyle && SHAPES.has(series.pointStyle)
      ? (series.pointStyle as Look["shape"])
      : "circle";
  return {
    stroke,
    fill,
    pointFill: series.pointBackgroundColor ?? series.backgroundColor ?? stroke,
    pointStroke: series.pointBorderColor ?? stroke,
    width: Math.max(
      0,
      series.borderWidth ?? (series.kind === "points" ? 0 : 2),
    ),
    radius: Math.max(0, radius),
    dash: series.borderDash.filter((n) => n >= 0),
    shape,
  };
}

/** The point nearest the pointer within `within` pixels. */
export interface Nearest {
  series: number;
  x: number;
  y: number;
}

/**
 * The point of any series drawn nearest pixel `px`, `py`, if one is within `within`
 * pixels; the later series wins a tie, as it is drawn on top.
 */
export function nearestPoint(
  series: readonly Series[],
  view: Bounds,
  width: number,
  height: number,
  px: number,
  py: number,
  within: number,
): Nearest | null {
  let best: Nearest | null = null;
  let bestDistance = within * within;
  series.forEach((one, index) => {
    const { xy } = one;
    for (let i = 0; i + 1 < xy.length; i += 2) {
      const [sx, sy] = toScreen(view, width, height, xy[i], xy[i + 1]);
      const distance = (sx - px) ** 2 + (sy - py) ** 2;
      if (distance <= bestDistance) {
        bestDistance = distance;
        best = { series: index, x: xy[i], y: xy[i + 1] };
      }
    }
  });
  return best;
}

/** The legend: each labelled series once, with its colour. */
export function legendOf(
  series: readonly Series[],
  pointRadiusOverride: number | null,
): { label: string; colour: string }[] {
  const seen = new Set<string>();
  const rows: { label: string; colour: string }[] = [];
  series.forEach((one, index) => {
    if (!one.label || seen.has(one.label)) return;
    seen.add(one.label);
    rows.push({
      label: one.label,
      colour: lookOf(one, index, pointRadiusOverride).stroke,
    });
  });
  return rows;
}
