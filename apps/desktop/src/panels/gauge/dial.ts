/**
 * The rules of Gauge, free of React: Foxglove's settings, its colour maps, and where on
 * the dial a value falls.
 */

/** Foxglove's settings for its Gauge panel. */
export interface GaugeConfig {
  path: string;
  minValue: number;
  maxValue: number;
  colorMap: "red-yellow-green" | "rainbow" | "turbo";
  colorMode: "colormap" | "gradient";
  gradient: [string, string];
  reverse: boolean;
}

/** The dial's sweep, in degrees, from its lowest value to its highest. */
export const SWEEP = 240;

/** Each colour map as stops from its low end to its high end. */
export const COLOR_MAPS: Record<GaugeConfig["colorMap"], readonly string[]> = {
  "red-yellow-green": ["#ef4444", "#facc15", "#22c55e"],
  rainbow: [
    "#6e40aa",
    "#4c6edb",
    "#24aad8",
    "#1ac7c2",
    "#52f667",
    "#aff05b",
    "#e2b72f",
    "#ff7847",
    "#fe4b83",
  ],
  turbo: [
    "#30123b",
    "#4145ab",
    "#4675ed",
    "#39a2fc",
    "#1bcfd4",
    "#24eca6",
    "#61fc6c",
    "#a4fc3b",
    "#d1e834",
    "#f3c63a",
    "#fe9b2d",
    "#f36315",
    "#d93806",
    "#b11901",
    "#7a0402",
  ],
};

/** The colours from the dial's low end to its high end, as the settings say. */
export function stopsOf(config: GaugeConfig): string[] {
  const stops =
    config.colorMode === "gradient"
      ? [...config.gradient]
      : [...(COLOR_MAPS[config.colorMap] ?? COLOR_MAPS["red-yellow-green"])];
  return config.reverse ? stops.reverse() : stops;
}

/** How far along the dial `value` is, from 0 to 1, held at the ends. */
export function fractionOf(value: number, min: number, max: number): number {
  if (!Number.isFinite(value) || max === min) return value > max ? 1 : 0;
  const fraction = (value - min) / (max - min);
  return Math.min(1, Math.max(0, fraction));
}

/** The point at `angle` degrees (0 up, clockwise) on a circle about (cx, cy). */
export function pointAt(
  cx: number,
  cy: number,
  radius: number,
  angle: number,
): [number, number] {
  const radians = (angle * Math.PI) / 180;
  return [cx + radius * Math.sin(radians), cy - radius * Math.cos(radians)];
}

/** An SVG arc from `from` to `to` degrees (0 up, clockwise). */
export function arcPath(
  cx: number,
  cy: number,
  radius: number,
  from: number,
  to: number,
): string {
  const [x0, y0] = pointAt(cx, cy, radius, from);
  const [x1, y1] = pointAt(cx, cy, radius, to);
  const large = to - from > 180 ? 1 : 0;
  return `M ${x0} ${y0} A ${radius} ${radius} 0 ${large} 1 ${x1} ${y1}`;
}

/** A number as the dial says it: to a precision that fits its range. */
export function dialNumber(value: number, min: number, max: number): string {
  if (!Number.isFinite(value)) return String(value);
  const span = Math.abs(max - min) || Math.abs(value) || 1;
  const digits = Math.max(0, Math.min(6, 3 - Math.floor(Math.log10(span))));
  return value.toFixed(digits);
}
