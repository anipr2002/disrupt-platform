/**
 * The thin strip of time along the bottom of the Scene page: the moment shown, and a
 * track across everything the engine holds of the machine or the recording, to scrub
 * through.
 *
 * It moves the same view in time as the timeline's plots (`View`: a span and an end,
 * or no end to follow live data), so going between the two pages keeps the moment.
 * The moment the scene shows is the view's end, as it is with the pointer off the
 * plots. Plain arithmetic, so it can be tested on its own.
 */

import type { View } from "@/components/trace-panel/view";

/** The oldest and newest samples the engine holds. */
export interface Extent {
  oldestNs: bigint;
  newestNs: bigint;
}

/** How far one press of an arrow moves the moment: a tenth of a second, a second with Shift. */
export const STEP_NS = 100_000_000n;
export const BIG_STEP_NS = 1_000_000_000n;

/** Where `tNs` lies across the track, 0 at the oldest sample and 1 at the newest. */
export function positionOf(tNs: bigint, extent: Extent): number {
  const length = Number(extent.newestNs - extent.oldestNs);
  if (length <= 0) return 1;
  const at = Number(tNs - extent.oldestNs) / length;
  return Math.min(Math.max(at, 0), 1);
}

/** The moment at `fraction` across the track. */
export function timeAtPosition(fraction: number, extent: Extent): bigint {
  const clamped = Math.min(Math.max(fraction, 0), 1);
  return (
    extent.oldestNs +
    BigInt(Math.round(Number(extent.newestNs - extent.oldestNs) * clamped))
  );
}

/** `tNs` kept within what the engine holds, so a moment always has data at it. */
export function clampMoment(tNs: bigint, extent: Extent | null): bigint {
  if (!extent) return tNs;
  if (tNs < extent.oldestNs) return extent.oldestNs;
  // The window excludes its end, so one past the newest sample still shows it.
  const latest = extent.newestNs + 1n;
  return tNs > latest ? latest : tNs;
}

/** The view showing `tNs`: the same span, ending there, no longer following. */
export function viewAt(view: View, tNs: bigint, extent: Extent | null): View {
  return { spanNs: view.spanNs, endNs: clampMoment(tNs, extent) };
}

/** What a key does on the strip. */
export type StripMove =
  | { kind: "by"; ns: bigint }
  | { kind: "oldest" }
  | { kind: "live" };

/**
 * What `key` does on the strip, or null for a key it leaves alone: left and right step
 * back and on a tenth of a second, a second with Shift; Home goes to the oldest
 * sample, End back to live data, or a recording's end.
 */
export function stripKey(key: string, shift: boolean): StripMove | null {
  const step = shift ? BIG_STEP_NS : STEP_NS;
  switch (key) {
    case "ArrowLeft":
      return { kind: "by", ns: -step };
    case "ArrowRight":
      return { kind: "by", ns: step };
    case "Home":
      return { kind: "oldest" };
    case "End":
      return { kind: "live" };
    default:
      return null;
  }
}

/**
 * The view after `move`, with `momentNs` the moment shown now. Stepping on past the
 * newest sample goes back to following it.
 */
export function moved(
  view: View,
  move: StripMove,
  momentNs: bigint | null,
  extent: Extent | null,
): View {
  switch (move.kind) {
    case "live":
      return { spanNs: view.spanNs, endNs: null };
    case "oldest":
      return extent ? viewAt(view, extent.oldestNs, extent) : view;
    case "by": {
      if (momentNs === null) return view;
      const to = momentNs + move.ns;
      if (move.ns > 0n && view.endNs === null) return view;
      if (move.ns > 0n && extent && to > extent.newestNs)
        return { spanNs: view.spanNs, endNs: null };
      return viewAt(view, to, extent);
    }
  }
}

/**
 * The view `elapsedNs` of playing later: the moment goes on at the speed of the clock,
 * and once it reaches the newest sample the view follows it again.
 */
export function played(
  view: View,
  elapsedNs: bigint,
  extent: Extent | null,
): View {
  if (view.endNs === null) return view;
  const to = view.endNs + elapsedNs;
  if (extent && to > extent.newestNs)
    return { spanNs: view.spanNs, endNs: null };
  return { spanNs: view.spanNs, endNs: to };
}

/** How long before the newest sample `momentNs` is, as the strip says it: "−12.40 s". */
export function behindText(momentNs: bigint, newestNs: bigint): string {
  const behind = Number(newestNs + 1n - momentNs) / 1e9;
  if (behind <= 0.005) return "0.00 s";
  return `−${behind.toFixed(2)} s`;
}
