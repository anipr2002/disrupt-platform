/**
 * Web Mercator, as map tiles are drawn, and the map's view: where it is centred in the
 * world's unit square (x east from longitude −180°, y south from latitude 85.0511°) and
 * at what zoom, fractional while a wheel or pinch zooms. At zoom `z` the world is
 * `256 × 2^z` pixels across. The processor projects the same way
 * (`crates/live/src/processor/map.rs`).
 */

/** A tile's side in pixels at its own zoom. */
export const TILE = 256;
/** The latitude Web Mercator stops at, north and south. */
export const MOST_LATITUDE = 85.05112877980659;
/** The Earth's radius Web Mercator takes, in metres. */
const RADIUS_M = 6378137;
/** The closest the map zooms, Foxglove's limit. */
export const DEEPEST_ZOOM = 24;
/** The farthest the map zooms out. */
export const WIDEST_ZOOM = 1;

/** Where the map is centred, in the unit square, and its zoom. */
export interface View {
  x: number;
  y: number;
  zoom: number;
}

/** The world's width in pixels at `zoom`. */
export const worldPixels = (zoom: number): number => TILE * 2 ** zoom;

/** Where `lat`, `lon` (degrees) is in the unit square. */
export function project(lat: number, lon: number): [number, number] {
  const clamped = Math.max(-MOST_LATITUDE, Math.min(MOST_LATITUDE, lat));
  const phi = (clamped * Math.PI) / 180;
  const x = (lon + 180) / 360;
  const y = (1 - Math.log(Math.tan(phi) + 1 / Math.cos(phi)) / Math.PI) / 2;
  return [x, y];
}

/** The latitude and longitude, in degrees, of a point of the unit square. */
export function unproject(x: number, y: number): { lat: number; lon: number } {
  const lon = x * 360 - 180;
  const lat = (Math.atan(Math.sinh(Math.PI * (1 - 2 * y))) * 180) / Math.PI;
  return { lat, lon };
}

/** How many metres one pixel spans at latitude `lat` and `zoom`. */
export function metresPerPixel(lat: number, zoom: number): number {
  return (
    (Math.cos((lat * Math.PI) / 180) * 2 * Math.PI * RADIUS_M) /
    worldPixels(zoom)
  );
}

/** `view` kept within the world: zoom within bounds, latitude within Mercator's. */
export function clampView(view: View): View {
  const zoom = Math.max(WIDEST_ZOOM, Math.min(DEEPEST_ZOOM, view.zoom));
  const x = view.x - Math.floor(view.x);
  const y = Math.max(0, Math.min(1, view.y));
  return { x, y, zoom };
}

/** The view moved by `dx`, `dy` screen pixels, as when the map is dragged. */
export function panBy(view: View, dx: number, dy: number): View {
  const world = worldPixels(view.zoom);
  return clampView({ ...view, x: view.x - dx / world, y: view.y - dy / world });
}

/**
 * The view zoomed by `dz` levels about the screen point `px`, `py` of a map `width` ×
 * `height`, so the place under the pointer stays under it.
 */
export function zoomAbout(
  view: View,
  dz: number,
  px: number,
  py: number,
  width: number,
  height: number,
): View {
  const zoom = Math.max(WIDEST_ZOOM, Math.min(DEEPEST_ZOOM, view.zoom + dz));
  const before = worldPixels(view.zoom);
  const after = worldPixels(zoom);
  const ox = px - width / 2;
  const oy = py - height / 2;
  const wx = view.x + ox / before;
  const wy = view.y + oy / before;
  return clampView({ x: wx - ox / after, y: wy - oy / after, zoom });
}

/** Where a point of the unit square is on a map `width` × `height` showing `view`. */
export function toScreen(
  view: View,
  width: number,
  height: number,
  x: number,
  y: number,
): [number, number] {
  const world = worldPixels(view.zoom);
  return [(x - view.x) * world + width / 2, (y - view.y) * world + height / 2];
}

/** The point of the unit square under screen point `px`, `py`. */
export function fromScreen(
  view: View,
  width: number,
  height: number,
  px: number,
  py: number,
): [number, number] {
  const world = worldPixels(view.zoom);
  return [
    view.x + (px - width / 2) / world,
    view.y + (py - height / 2) / world,
  ];
}

/**
 * The view that shows `bounds` (`[x0, y0, x1, y1]` in the unit square) whole on a map
 * `width` × `height`, with `margin` pixels around it, zoomed in no further than
 * `deepest`.
 */
export function fitView(
  bounds: readonly [number, number, number, number],
  width: number,
  height: number,
  margin: number,
  deepest: number,
): View {
  const [x0, y0, x1, y1] = bounds;
  const spanX = Math.max(x1 - x0, 1e-12);
  const spanY = Math.max(y1 - y0, 1e-12);
  const room = Math.min(
    Math.max(1, width - 2 * margin) / (spanX * TILE),
    Math.max(1, height - 2 * margin) / (spanY * TILE),
  );
  const zoom = Math.min(deepest, Math.log2(room));
  return clampView({ x: (x0 + x1) / 2, y: (y0 + y1) / 2, zoom });
}

/** One tile. */
export interface TileId {
  z: number;
  x: number;
  y: number;
}

/**
 * The tiles of zoom `tz` that cover a map `width` × `height` showing `view`, nearest
 * the centre first, each with where its top-left corner falls on screen. Columns wrap
 * around the world; rows stop at its edges.
 */
export function visibleTiles(
  view: View,
  width: number,
  height: number,
  tz: number,
): { tile: TileId; left: number; top: number; size: number }[] {
  const size = TILE * 2 ** (view.zoom - tz);
  const world = worldPixels(view.zoom);
  const left = view.x * world - width / 2;
  const top = view.y * world - height / 2;
  const count = 2 ** tz;
  const out: { tile: TileId; left: number; top: number; size: number }[] = [];
  const firstX = Math.floor(left / size);
  // A map whose edge falls on a tile's edge shows none of the tile beyond it.
  const lastX = Math.ceil((left + width) / size) - 1;
  const firstY = Math.max(0, Math.floor(top / size));
  const lastY = Math.min(count - 1, Math.ceil((top + height) / size) - 1);
  for (let ty = firstY; ty <= lastY; ty++) {
    for (let tx = firstX; tx <= lastX; tx++) {
      out.push({
        tile: { z: tz, x: ((tx % count) + count) % count, y: ty },
        left: tx * size - left,
        top: ty * size - top,
        size,
      });
    }
  }
  const cx = width / 2;
  const cy = height / 2;
  out.sort(
    (a, b) =>
      Math.hypot(a.left + a.size / 2 - cx, a.top + a.size / 2 - cy) -
      Math.hypot(b.left + b.size / 2 - cx, b.top + b.size / 2 - cy),
  );
  return out;
}

/**
 * The region of the world, in pixels at the whole zoom `gz`, that the panel asks its
 * processor to draw for a map `width` × `height` showing `view`: what is shown and half
 * as much again on every side, snapped to whole tiles so a small pan asks for the same
 * region. Its first two numbers are its top-left corner, the origin of the points sent.
 */
export function regionFor(
  view: View,
  width: number,
  height: number,
  gz: number,
): [number, number, number, number] {
  const scale = 2 ** (gz - view.zoom);
  const world = worldPixels(gz);
  const cx = view.x * world;
  const cy = view.y * world;
  const halfW = (width * scale) / 2;
  const halfH = (height * scale) / 2;
  const snap = (v: number, up: boolean) =>
    (up ? Math.ceil(v / TILE) : Math.floor(v / TILE)) * TILE;
  return [
    snap(cx - halfW * 2, false),
    snap(cy - halfH * 2, false),
    snap(cx + halfW * 2, true),
    snap(cy + halfH * 2, true),
  ];
}

/** Whether `region` (pixels at `gz`) holds all a map `width` × `height` shows of `view`. */
export function regionHolds(
  region: readonly [number, number, number, number],
  view: View,
  width: number,
  height: number,
  gz: number,
): boolean {
  const scale = 2 ** (gz - view.zoom);
  const world = worldPixels(gz);
  const cx = view.x * world;
  const cy = view.y * world;
  const halfW = (width * scale) / 2;
  const halfH = (height * scale) / 2;
  return (
    cx - halfW >= region[0] &&
    cy - halfH >= region[1] &&
    cx + halfW <= region[2] &&
    cy + halfH <= region[3]
  );
}

/** A round length in metres for a scale bar about `most` metres long at most. */
export function roundLength(most: number): number {
  if (!(most > 0)) return 0;
  const power = 10 ** Math.floor(Math.log10(most));
  const leading = most / power;
  const step = leading >= 5 ? 5 : leading >= 2 ? 2 : 1;
  return step * power;
}

/** A length for the scale bar, in metres or kilometres. */
export function lengthText(metres: number): string {
  return metres >= 1000 ? `${metres / 1000} km` : `${metres} m`;
}
