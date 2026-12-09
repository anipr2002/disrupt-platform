/**
 * Made-up signals for the pictures of the app: smooth, never quite repeating, and the
 * same on every visit, so the page shows a robot's data without one connected.
 */

/** A value of signal `seed` at `t` seconds, between about -1 and 1. */
export function wave(seed: number, t: number): number {
  const a = 0.9 + 0.35 * Math.sin(seed * 1.7);
  const b = 2.3 + 0.6 * Math.cos(seed * 2.9);
  return (
    0.62 * Math.sin(t * a + seed) +
    0.26 * Math.sin(t * b + seed * 3.1) +
    0.12 * Math.sin(t * 7.3 + seed * 5.7)
  );
}

/** Where a series is drawn: its box in pixels, and the values at its top and foot. */
export interface PlotBox {
  width: number;
  height: number;
  min: number;
  max: number;
}

/**
 * An SVG path through `values` spread evenly across the box, the first at its left
 * edge and the last at its right. Values outside the range are drawn at its edge.
 */
export function linePath(values: readonly number[], box: PlotBox): string {
  if (values.length === 0) return "";
  const span = box.max - box.min || 1;
  const step = values.length > 1 ? box.width / (values.length - 1) : 0;
  return values
    .map((value, i) => {
      const clamped = Math.min(box.max, Math.max(box.min, value));
      const x = i * step;
      const y = box.height - ((clamped - box.min) / span) * box.height;
      return `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${y.toFixed(1)}`;
    })
    .join("");
}

/** `count` samples of signal `seed`, the last at `t`, `dt` seconds apart. */
export function window(
  seed: number,
  t: number,
  count: number,
  dt: number,
  scale = 1,
): number[] {
  return Array.from(
    { length: count },
    (_, i) => scale * wave(seed, t - (count - 1 - i) * dt),
  );
}
