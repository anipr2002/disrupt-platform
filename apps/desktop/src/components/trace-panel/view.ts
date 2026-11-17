/**
 * Where the plot is looking in time, and how gestures change that.
 *
 * Plain arithmetic with no canvas and no events, so every rule about panning and
 * zooming can be tested on its own. Spans are ordinary numbers of nanoseconds (a day
 * fits with room to spare); absolute times are bigints, because nanoseconds since
 * 1970 do not fit in a number exactly.
 */

/** Where the plot is looking. */
export interface View {
  /** Length of the window in nanoseconds. */
  spanNs: number;
  /** End of the window, or null to follow the newest data. */
  endNs: bigint | null;
}

/** What is on screen now, which a gesture needs to know to move away from it. */
export interface Shown {
  /** End of the window currently drawn. */
  endNs: bigint;
  /** The oldest and newest stored samples, or null when that is not known. */
  extent: { oldestNs: bigint; newestNs: bigint } | null;
}

/** Shortest window: 100 microseconds. */
export const MIN_SPAN_NS = 100_000;

/** Longest window: one day. */
export const MAX_SPAN_NS = 24 * 3600e9;

/** Share of the window that must stay over stored data when panning into the past. */
const KEEP_IN_VIEW = 0.1;

/** Holds a span within its limits, as the whole number the engine requires. */
const clampSpan = (spanNs: number) =>
  Math.round(Math.min(MAX_SPAN_NS, Math.max(MIN_SPAN_NS, spanNs)));

/** Keeps the end of a window where there is data to look at. */
function clampEnd(endNs: bigint, spanNs: number, extent: Shown["extent"]) {
  if (!extent) return endNs;
  const earliest = extent.oldestNs + BigInt(Math.round(spanNs * KEEP_IN_VIEW));
  // The window excludes its end, so one past the newest sample still shows it.
  const latest = extent.newestNs + BigInt(1);
  const notTooEarly = endNs < earliest ? earliest : endNs;
  return notTooEarly > latest ? latest : notTooEarly;
}

/**
 * Moves the view by `fraction` of its width. A positive fraction is a drag to the
 * right, which brings earlier data into view. Moving back from the live edge stops
 * following; trying to move past it changes nothing.
 */
export function pan(view: View, fraction: number, shown: Shown): View {
  if (view.endNs === null && fraction <= 0) return view;
  const from = view.endNs ?? shown.endNs;
  const moved = from - BigInt(Math.round(fraction * view.spanNs));
  return {
    spanNs: view.spanNs,
    endNs: clampEnd(moved, view.spanNs, shown.extent),
  };
}

/**
 * Multiplies the span by `factor` (below 1 zooms in), keeping the time at `anchor`
 * where it is. `anchor` is a position across the plot, 0 at the left and 1 at the
 * right. A view that is following stays following, anchored at the newest data.
 */
export function zoom(
  view: View,
  factor: number,
  anchor: number,
  shown: Shown,
): View {
  const spanNs = clampSpan(view.spanNs * factor);
  if (view.endNs === null) return { spanNs, endNs: null };
  const anchorNs = view.endNs - BigInt(Math.round(view.spanNs * (1 - anchor)));
  const endNs = anchorNs + BigInt(Math.round(spanNs * (1 - anchor)));
  return { spanNs, endNs: clampEnd(endNs, spanNs, shown.extent) };
}

/** Goes back to following the newest data. */
export function follow(view: View): View {
  return { spanNs: view.spanNs, endNs: null };
}

/** Room left each side of a stretch gone to, as a share of its length. */
const ROOM_BESIDE = 0.25;

/**
 * The view that shows the whole of `t0Ns`..`t1Ns` with a little room each side, as
 * when going to an episode. It does not follow new data, and does not run past the
 * newest sample when that is known, so nothing blank is left waiting to fill in.
 */
export function around(t0Ns: bigint, t1Ns: bigint, shown: Shown | null): View {
  const length = Number(t1Ns - t0Ns);
  const spanNs = clampSpan(length * (1 + 2 * ROOM_BESIDE));
  const endNs = t1Ns + BigInt(Math.round((spanNs - length) / 2));
  const newest = shown?.extent ? shown.extent.newestNs + BigInt(1) : null;
  return {
    spanNs,
    endNs: newest !== null && endNs > newest && newest >= t1Ns ? newest : endNs,
  };
}

/** Sets the span, keeping the right edge where it is. */
export function withSpan(view: View, spanNs: number): View {
  return { spanNs: clampSpan(spanNs), endNs: view.endNs };
}

/**
 * The zoom factor for one wheel movement. Down zooms out, up zooms in, and the same
 * distance back undoes it. A trackpad pinch arrives as small wheel movements and is
 * given more weight. One movement never more than doubles or halves the span.
 */
export function wheelZoom(deltaY: number, pinch: boolean): number {
  const factor = Math.exp(deltaY * (pinch ? 0.01 : 0.0015));
  return Math.min(2, Math.max(0.5, factor));
}

/** Something the user asked the view to do. */
export type Gesture =
  | { kind: "pan"; fraction: number }
  | { kind: "zoom"; factor: number; anchor: number }
  | { kind: "follow" };

/**
 * What a wheel event means, or null if it should be left to scroll the page.
 * `cursorX` is how far across the plot the cursor is and `width` how wide the plot
 * is, in the same units.
 *
 * - A trackpad pinch zooms around the cursor. It arrives as a wheel event with the
 *   control key set.
 * - Scrolling with control or command held zooms too, for a mouse.
 * - A sideways swipe pans.
 * - A plain up-or-down scroll is not ours: it scrolls the list of plots.
 */
export function wheelGesture(
  event: { deltaX: number; deltaY: number; ctrlKey: boolean; metaKey: boolean },
  cursorX: number,
  width: number,
): Gesture | null {
  if (event.ctrlKey || event.metaKey) {
    return {
      kind: "zoom",
      factor: wheelZoom(event.deltaY, event.ctrlKey),
      anchor: cursorX / width,
    };
  }
  if (Math.abs(event.deltaX) > Math.abs(event.deltaY)) {
    // Swiping right asks for what is to the right: later times.
    return { kind: "pan", fraction: -event.deltaX / width };
  }
  return null;
}

/** What a key press means, or null for a key the plot has no use for. */
export function keyGesture(key: string): Gesture | null {
  switch (key) {
    case "ArrowLeft":
      return { kind: "pan", fraction: 0.1 };
    case "ArrowRight":
      return { kind: "pan", fraction: -0.1 };
    case "+":
    case "=":
      return { kind: "zoom", factor: 0.8, anchor: 0.5 };
    case "-":
      return { kind: "zoom", factor: 1.25, anchor: 0.5 };
    case "End":
    case "l":
      return { kind: "follow" };
    default:
      return null;
  }
}

/** The view after `gesture`. */
export function apply(view: View, gesture: Gesture, shown: Shown): View {
  switch (gesture.kind) {
    case "pan":
      return pan(view, gesture.fraction, shown);
    case "zoom":
      return zoom(view, gesture.factor, gesture.anchor, shown);
    case "follow":
      return follow(view);
  }
}

const UNITS: [number, string][] = [
  [3600e9, "h"],
  [60e9, "min"],
  [1e9, "s"],
  [1e6, "ms"],
  [1e3, "µs"],
  [1, "ns"],
];

/** A span in the largest unit that keeps it at least 1, to three significant digits. */
export function formatSpan(spanNs: number): string {
  const [size, unit] =
    UNITS.find(([size]) => spanNs >= size) ?? UNITS[UNITS.length - 1];
  return `${Number((spanNs / size).toPrecision(3))} ${unit}`;
}

/**
 * Decides when to ask the engine for a frame.
 *
 * One request is in flight at a time, so the engine is never asked for a frame that
 * could not be shown. While following, every reply is followed by another request,
 * because new data keeps arriving. A paused view is asked for once: its data does not
 * change, so asking again would be wasted work.
 */
export class FramePacer {
  private inFlight = false;
  private asked: string | null = null;
  private given: string | null = null;

  /**
   * True if a request for the view identified by `key` should be sent now. The
   * caller must then send it and call `replied` when the answer arrives. If it never
   * does, nothing more is asked for, which is what a broken connection calls for.
   */
  shouldRequest(key: string, following: boolean): boolean {
    if (this.inFlight) return false;
    if (!following && key === this.given) return false;
    this.inFlight = true;
    this.asked = key;
    return true;
  }

  replied(): void {
    this.inFlight = false;
    this.given = this.asked;
  }
}
