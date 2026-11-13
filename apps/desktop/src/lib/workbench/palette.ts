/**
 * The colours signals are drawn in.
 *
 * A fixed set of eight, in a fixed order. Both were checked with the charting skill's
 * palette validator against a white surface: every colour has at least 3:1 contrast,
 * and neighbours in the order stay distinguishable under the common forms of colour
 * blindness. Do not reorder or swap a colour without running that check again.
 *
 * A plot holds at most as many signals as there are colours. A ninth would have to
 * reuse one, and two signals in one plot must never share a colour.
 */
export const SERIES_COLORS = [
  "#6d74f2",
  "#e2701f",
  "#2390d8",
  "#bf8300",
  "#9b59d0",
  "#1fa565",
  "#dc54bb",
  "#e5484d",
] as const;

export const MAX_SIGNALS_PER_PLOT = SERIES_COLORS.length;

/** A `#rrggbb` colour as red, green and blue between 0 and 1, as WebGL wants it. */
export function rgb(hex: string): [number, number, number] {
  const value = Number.parseInt(hex.slice(1), 16);
  return [
    ((value >> 16) & 0xff) / 255,
    ((value >> 8) & 0xff) / 255,
    (value & 0xff) / 255,
  ];
}

/**
 * `hex` mixed with white: none of the way at 0, white at 1. For the paler shades of a
 * series colour, such as the deeper rows of a flame graph.
 */
export function towardsWhite(hex: string, share: number): string {
  const mix = rgb(hex).map((channel) =>
    Math.round((channel + (1 - channel) * share) * 255),
  );
  return `rgb(${mix.join(" ")})`;
}
