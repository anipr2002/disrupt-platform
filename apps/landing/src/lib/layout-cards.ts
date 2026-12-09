/**
 * The made-up data the layout cards draw: a rover battery's cells, sagging together
 * while its motors pull hard, and the fields a message path completes to. Kept apart
 * from React so each rule can be checked without a browser.
 */

/** The volts a battery's cells read: the top and foot of the plot drawn from them. */
export const CELL_RANGE = { min: 3.82, max: 4.1 } as const;

/**
 * `count` readings of cell `cell` of six, evenly spaced through the drive: each starts a
 * little apart from the others, falls slowly as the charge goes, and sags under load
 * for a stretch near the end before it recovers, as in the rover's recording.
 */
export function cellVoltages(cell: number, count: number): number[] {
  const start = 4.085 - cell * 0.011;
  return Array.from({ length: count }, (_, i) => {
    const f = count > 1 ? i / (count - 1) : 0;
    const fall = 0.05 * f;
    const ripple = 0.0025 * Math.sin(i * 0.9 + cell * 1.3);
    const sag = f >= 0.7 && f < 0.8 ? 0.13 + cell * 0.004 : 0;
    return start - fall - sag + ripple;
  });
}

/** A field a path completes to, with its type as the schema gives it. */
export interface Completion {
  field: string;
  type: string;
}

/**
 * The fields offered once `typed` reaches a message: those whose name starts with what
 * follows the last dot. Nothing is offered before the first dot.
 */
export function completeField(
  typed: string,
  fields: readonly Completion[],
): Completion[] {
  const dot = typed.lastIndexOf(".");
  if (dot < 0) return [];
  const start = typed.slice(dot + 1);
  return fields.filter((f) => f.field.startsWith(start));
}

/**
 * Where a slider's knob sits along its track: `value` of `0..max`, held to the track's
 * ends, from the track's `left` across its `width`.
 */
export function knobAt(
  value: number,
  max: number,
  track: { left: number; width: number },
): number {
  const share = max > 0 ? Math.min(1, Math.max(0, value / max)) : 0;
  return track.left + share * track.width;
}

/**
 * How many of a layout's panels have opened `step` steps into reading it: none on the
 * first step, one more on each after, never more than there are.
 */
export function panelsOpened(step: number, panels: number): number {
  return Math.min(panels, Math.max(0, step));
}
