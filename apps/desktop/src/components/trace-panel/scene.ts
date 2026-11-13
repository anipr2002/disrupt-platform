/**
 * Where each plot sits on the canvas.
 *
 * Plots are ordinary page elements, so the browser lays them out and scrolls them. One
 * canvas sits behind them all, and each plot's data is drawn into the part of the
 * canvas behind that plot. This file is the arithmetic that connects the two: page
 * rectangles in CSS pixels to canvas rows in device pixels.
 */

/** Share of a plot's height its value range fills, leaving a margin above and below. */
export const LANE_FILL = 0.84;

/** A plot's body, in CSS pixels, measured from the top of the canvas. */
export interface Rect {
  top: number;
  height: number;
}

/** Rows of the canvas, in device pixels, counted from its top. */
export interface Rows {
  top: number;
  rows: number;
}

/**
 * Converts a page rectangle to canvas rows. Each edge is rounded on its own, so two
 * rectangles that touch on the page also touch, exactly, on the canvas.
 */
export function toDevice(rect: Rect, pixelRatio: number): Rows {
  const top = Math.round(rect.top * pixelRatio);
  const bottom = Math.round((rect.top + rect.height) * pixelRatio);
  return { top, rows: bottom - top };
}

/** The part of `lane` that is on a canvas `height` rows tall, or null if none is. */
export function clip(lane: Rows, height: number): Rows | null {
  const top = Math.max(0, lane.top);
  const bottom = Math.min(height, lane.top + lane.rows);
  return bottom > top ? { top, rows: bottom - top } : null;
}

/**
 * The signals shown by plots that are at least partly on screen, each listed once.
 * Only these need asking for: a plot scrolled out of view costs the engine nothing.
 */
export function signalsInView(
  plots: readonly { rect: Rect | null; signalIds: readonly number[] }[],
  viewHeight: number,
): number[] {
  const seen = new Set<number>();
  for (const { rect, signalIds } of plots) {
    if (!rect || rect.top >= viewHeight || rect.top + rect.height <= 0)
      continue;
    for (const id of signalIds) seen.add(id);
  }
  return [...seen];
}

/**
 * How far down a plot `value` is drawn, 0 at the top and 1 at the bottom, when the
 * plot shows values from `lo` to `hi`. The renderer's shader does the same sum, so
 * axis labels placed with this line up with the traces.
 */
export function valueFraction(value: number, lo: number, hi: number): number {
  if (hi <= lo) return 0.5;
  const fromMiddle = (value - (lo + hi) / 2) / ((hi - lo) / 2);
  return 0.5 - (fromMiddle * LANE_FILL) / 2;
}
