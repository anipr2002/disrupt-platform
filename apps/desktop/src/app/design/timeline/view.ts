/**
 * Where the timeline is looking, and how the pointer and the wheel move it.
 *
 * Times are milliseconds from the start of the session, as plain numbers: a day is
 * 8.64e7 ms, which a double holds exactly to well under a microsecond. Positions are
 * CSS pixels across the track area, 0 at its left edge. No canvas and no events here,
 * so each rule can be tested on its own.
 */

/** The stretch of time the tracks show. */
export interface View {
  startMs: number;
  spanMs: number;
}

/** How far the view may go: the session with a little room either side, and the closest zoom. */
export interface Limits {
  minMs: number;
  maxMs: number;
  /** Narrowest view. Must leave a 10 ms step a few pixels wide. */
  minSpanMs: number;
}

/** How far the pointer must move before a press becomes a drag. */
export const DRAG_THRESHOLD_PX = 4;

/** Where `tMs` falls across a track `width` pixels wide. */
export function xAt(view: View, width: number, tMs: number): number {
  return ((tMs - view.startMs) / view.spanMs) * width;
}

/** The time at `x` pixels across a track `width` pixels wide. */
export function timeAt(view: View, width: number, x: number): number {
  return view.startMs + (x / width) * view.spanMs;
}

/** How much time one pixel covers. */
export function msPerPixel(view: View, width: number): number {
  return view.spanMs / width;
}

/** The view moved and narrowed as little as needed to sit within `limits`. */
export function clampView(view: View, limits: Limits): View {
  const widest = limits.maxMs - limits.minMs;
  const spanMs = Math.min(widest, Math.max(limits.minSpanMs, view.spanMs));
  const startMs = Math.min(
    limits.maxMs - spanMs,
    Math.max(limits.minMs, view.startMs),
  );
  return { startMs, spanMs };
}

/**
 * Multiplies the span by `factor` (below 1 zooms in), keeping the time at `anchor`
 * where it is on screen. `anchor` is a share of the width: 0 at the left edge, 1 at
 * the right. Near the ends of the session the view is held inside its limits, which
 * may move the anchor.
 */
export function zoomAround(
  view: View,
  factor: number,
  anchor: number,
  limits: Limits,
): View {
  const anchorMs = view.startMs + anchor * view.spanMs;
  const widest = limits.maxMs - limits.minMs;
  const spanMs = Math.min(
    widest,
    Math.max(limits.minSpanMs, view.spanMs * factor),
  );
  return clampView({ startMs: anchorMs - anchor * spanMs, spanMs }, limits);
}

/** Moves the view later by `deltaMs` (earlier when negative). */
export function panBy(view: View, deltaMs: number, limits: Limits): View {
  return clampView(
    { startMs: view.startMs + deltaMs, spanMs: view.spanMs },
    limits,
  );
}

/** Share of the width left before the playhead when the view turns a page. */
const PAGE_LEAD = 0.1;

/**
 * The view that shows `tMs`. A time already in view changes nothing. Past the right
 * edge, the view turns a page forward so the time sits near the left; before the
 * left edge, it turns back so the time sits near the right. It jumps rather than
 * slides, since stepping by key must not animate.
 */
export function reveal(view: View, tMs: number, limits: Limits): View {
  const endMs = view.startMs + view.spanMs;
  if (tMs >= view.startMs && tMs <= endMs) return view;
  const startMs =
    tMs > endMs
      ? tMs - PAGE_LEAD * view.spanMs
      : tMs - (1 - PAGE_LEAD) * view.spanMs;
  return clampView({ startMs, spanMs: view.spanMs }, limits);
}

/** The view of the whole session. */
export function fitAll(limits: Limits): View {
  return { startMs: limits.minMs, spanMs: limits.maxMs - limits.minMs };
}

/** What a wheel movement over the tracks asks for. */
export type WheelGesture =
  | { kind: "zoom"; factor: number; anchor: number }
  | { kind: "pan"; fraction: number };

/**
 * What a wheel event over the tracks means, or null when it should scroll the list
 * of tracks instead. As on the plots: a pinch (which arrives with the control key
 * set) or a scroll with Command or Control held zooms around the pointer; a sideways
 * swipe pans; a plain scroll up or down is left to the list.
 */
export function wheelGesture(
  event: { deltaX: number; deltaY: number; ctrlKey: boolean; metaKey: boolean },
  x: number,
  width: number,
): WheelGesture | null {
  if (event.ctrlKey || event.metaKey) {
    const weight = event.ctrlKey ? 0.01 : 0.0015;
    const factor = Math.min(2, Math.max(0.5, Math.exp(event.deltaY * weight)));
    return { kind: "zoom", factor, anchor: x / width };
  }
  if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
    // A swipe to the right asks for what lies to the right: later times.
    return { kind: "pan", fraction: event.deltaX / width };
  }
  return null;
}

/** A stretch of time with its ends in order. */
export interface Range {
  startMs: number;
  endMs: number;
}

/** The range between two times, whichever way it was dragged. */
export function orderedRange(aMs: number, bMs: number): Range {
  return aMs <= bMs
    ? { startMs: aMs, endMs: bMs }
    : { startMs: bMs, endMs: aMs };
}
