/**
 * The arithmetic of the Map card: where along its track the robot is, what latitude
 * and longitude a point of the drawing stands for, and how long a scale bar to draw.
 * Kept apart from React and SVG so each rule can be checked without a browser.
 */

/** A point of the drawing, in its pixels. */
export type Point = readonly [number, number];

/**
 * The point `share` of the way along the polyline through `points` (0 its first point,
 * 1 its last), measured by length, so the robot moves at one speed along it.
 */
export function along(points: readonly Point[], share: number): Point {
  const first = points[0];
  if (!first) return [0, 0];
  const lengths: number[] = [];
  let total = 0;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1] ?? first;
    const b = points[i] ?? first;
    const length = Math.hypot(b[0] - a[0], b[1] - a[1]);
    lengths.push(length);
    total += length;
  }
  if (total === 0) return first;
  let left = Math.min(1, Math.max(0, share)) * total;
  for (let i = 0; i < lengths.length; i++) {
    const length = lengths[i] ?? 0;
    const a = points[i] ?? first;
    const b = points[i + 1] ?? a;
    if (left <= length || i === lengths.length - 1) {
      const f = length ? Math.min(1, left / length) : 0;
      return [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
    }
    left -= length;
  }
  return points[points.length - 1] ?? first;
}

/** Metres in a degree of latitude, near enough for a street map. */
const METRES_PER_DEGREE = 111_320;

/**
 * The latitude and longitude of a point `east` and `north` metres from `origin`
 * ([latitude, longitude] in degrees), on a sphere, which is exact enough across a
 * street.
 */
export function offset(
  origin: readonly [number, number],
  east: number,
  north: number,
): [number, number] {
  const [lat, lon] = origin;
  return [
    lat + north / METRES_PER_DEGREE,
    lon + east / (METRES_PER_DEGREE * Math.cos((lat * Math.PI) / 180)),
  ];
}

/** The lengths a scale bar may stand for, in metres: 1, 2 and 5 at each power of ten. */
function niceLengths(): number[] {
  const out: number[] = [];
  for (let power = -1; power <= 6; power++) {
    for (const step of [1, 2, 5]) out.push(step * 10 ** power);
  }
  return out;
}

/**
 * The longest round length a scale bar can stand for in at most `most` pixels, at
 * `metresPerPixel`, and how many pixels long it is drawn.
 */
export function scaleBar(
  metresPerPixel: number,
  most: number,
): { metres: number; pixels: number } {
  let best = { metres: 0, pixels: 0 };
  if (metresPerPixel <= 0 || most <= 0) return best;
  for (const metres of niceLengths()) {
    const pixels = metres / metresPerPixel;
    if (pixels <= most) best = { metres, pixels };
  }
  return best;
}

/** A scale bar's length as the map writes it: metres below a kilometre. */
export function distanceText(metres: number): string {
  return metres >= 1000 ? `${metres / 1000} km` : `${metres} m`;
}
