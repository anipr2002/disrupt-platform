/**
 * Draws the map on a canvas: tiles, then each topic's GeoJSON, history and latest fix,
 * then a scale bar. Histories and shapes are paths built once per answer in the space
 * the processor sent them in (pixels from a region's corner at a whole zoom) and drawn
 * through a transform, so a pan or a zoom between answers costs one stroke each.
 */

import type { LatestFix, Shape, ShapeStyle } from "./answer";
import {
  lengthText,
  metresPerPixel,
  project,
  roundLength,
  type TileId,
  toScreen,
  unproject,
  type View,
  visibleTiles,
  worldPixels,
} from "./mercator";
import type { Layer, TileStore } from "./tiles";

/** Geometry as the processor sent it: pixels from `origin` at zoom `zoom`. */
export interface Geometry {
  zoom: number;
  origin: [number, number];
  /** Points of the history sent, breaks included. */
  count: number;
  history: Path2D | null;
  /** Each fix as a dot, when every fix in the region was sent and they are few. */
  dots: Path2D | null;
  shapes: { shape: Shape; path: Path2D | null; points: Float32Array | null }[];
}

/** One topic as drawn. */
export interface DrawnTopic {
  colour: string;
  geometry: Geometry | null;
  latest: LatestFix | null;
  history: boolean;
}

export interface Frame {
  width: number;
  height: number;
  ratio: number;
  view: View;
  tiles: { store: TileStore; layer: Layer; deepest: number } | null;
  topics: readonly DrawnTopic[];
  font: string;
}

/** The colour of the map where no tile is drawn: zinc-100. */
const EMPTY = "#f4f4f5";
/** How many levels up a coarser tile is looked for while one loads. */
const PARENT_LEVELS = 6;
/** Histories of more points than this are drawn without their pale edge. */
const MOST_EDGED = 20_000;
/** Dots are drawn for each fix only when a topic sends at most this many. */
export const MOST_DOTS = 4000;

function withAlpha(colour: string, alpha: number): string {
  const hex = colour.replace("#", "");
  if (!/^[0-9a-f]{6}/i.test(hex)) return colour;
  const value = Number.parseInt(hex.slice(0, 6), 16);
  return `rgba(${(value >> 16) & 255}, ${(value >> 8) & 255}, ${value & 255}, ${alpha})`;
}

/** The paths of a history sent as x, y pairs. */
export function historyPaths(
  points: Float32Array,
  total: number,
): { history: Path2D | null; dots: Path2D | null } {
  const count = points.length / 2;
  if (count === 0) return { history: null, dots: null };
  const history = new Path2D();
  // A NaN pair breaks the line: where it came back over what it drew before.
  let starting = true;
  for (let i = 0; i < points.length; i += 2) {
    const x = points[i];
    const y = points[i + 1];
    if (Number.isNaN(x)) {
      starting = true;
    } else if (starting) {
      history.moveTo(x, y);
      starting = false;
    } else {
      history.lineTo(x, y);
    }
  }
  // A lone fix still shows as a dot of its line.
  if (count === 1) history.lineTo(points[0] + 0.01, points[1]);
  let dots: Path2D | null = null;
  if (count === total && count <= MOST_DOTS) {
    dots = new Path2D();
    for (let i = 0; i < points.length; i += 2) {
      dots.moveTo(points[i] + 1, points[i + 1]);
      dots.arc(points[i], points[i + 1], 1, 0, Math.PI * 2);
    }
  }
  return { history, dots };
}

/** A shape's path, in the space it was sent in; none for points, drawn one by one. */
export function shapePath(shape: Shape): Path2D | null {
  if (shape.kind === "points") return null;
  const path = new Path2D();
  for (const ring of shape.rings) {
    if (ring.length < 2) continue;
    path.moveTo(ring[0], ring[1]);
    for (let i = 2; i < ring.length; i += 2) path.lineTo(ring[i], ring[i + 1]);
    if (shape.kind === "polygon") path.closePath();
  }
  return path;
}

/**
 * Draws the tiles under `frame`, coarser ones enlarged where a tile has not come yet;
 * gives back the tiles it would draw, for the panel to ask for.
 */
export function paintTiles(
  context: CanvasRenderingContext2D,
  frame: Frame,
): { tiles: TileId[]; tileZoom: number } {
  const { width, height, ratio, view } = frame;
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  context.fillStyle = EMPTY;
  context.fillRect(0, 0, width, height);

  let tiles: TileId[] = [];
  let tileZoom = 0;
  if (frame.tiles) {
    const { store, layer, deepest } = frame.tiles;
    tileZoom = Math.max(0, Math.min(deepest, Math.round(view.zoom)));
    const shown = visibleTiles(view, width, height, tileZoom);
    tiles = shown.map((s) => s.tile);
    context.imageSmoothingEnabled = true;
    context.imageSmoothingQuality = "high";
    for (const { tile, left, top, size } of shown) {
      // Edges on whole device pixels, so tiles meet without seams.
      const x0 = Math.round(left * ratio) / ratio;
      const y0 = Math.round(top * ratio) / ratio;
      const x1 = Math.round((left + size) * ratio) / ratio;
      const y1 = Math.round((top + size) * ratio) / ratio;
      const bitmap = store.get(layer, tile);
      if (bitmap) {
        context.drawImage(bitmap, x0, y0, x1 - x0, y1 - y0);
        continue;
      }
      // A coarser tile, enlarged, until this one comes.
      for (let up = 1; up <= Math.min(PARENT_LEVELS, tile.z); up++) {
        const parent = store.get(layer, {
          z: tile.z - up,
          x: tile.x >> up,
          y: tile.y >> up,
        });
        if (!parent) continue;
        const part = parent.width / 2 ** up;
        const mask = (1 << up) - 1;
        context.drawImage(
          parent,
          (tile.x & mask) * part,
          (tile.y & mask) * part,
          part,
          part,
          x0,
          y0,
          x1 - x0,
          y1 - y0,
        );
        break;
      }
    }
  }
  return { tiles, tileZoom };
}

/** What the geometry layer is drawn for: a view of its own, larger than the panel's. */
export interface LayerFrame {
  width: number;
  height: number;
  ratio: number;
  view: View;
  topics: readonly DrawnTopic[];
}

/**
 * Draws every topic's GeoJSON and history onto a cleared layer. This is the costly part
 * (a browser may stroke a long path slowly), so the panel draws it into a canvas of its
 * own once per answer, settled zoom or change of settings, and pans by moving that.
 */
export function paintGeometry(
  context: CanvasRenderingContext2D,
  frame: LayerFrame,
): void {
  const { width, height, ratio, view } = frame;
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.clearRect(0, 0, context.canvas.width, context.canvas.height);
  const world = worldPixels(view.zoom);
  const left = view.x * world - width / 2;
  const top = view.y * world - height / 2;
  context.lineJoin = "round";
  context.lineCap = "round";

  // GeoJSON under the fixes.
  for (const topic of frame.topics) {
    const geometry = topic.geometry;
    if (!geometry || geometry.shapes.length === 0) continue;
    const k = 2 ** (view.zoom - geometry.zoom);
    const ox = geometry.origin[0] * k - left;
    const oy = geometry.origin[1] * k - top;
    for (const { shape, path, points } of geometry.shapes) {
      const style: ShapeStyle = shape.style ?? {};
      const colour = style.color ?? topic.colour;
      const opacity = style.opacity ?? 1;
      if (shape.kind === "points" && points) {
        context.setTransform(ratio, 0, 0, ratio, 0, 0);
        context.fillStyle = withAlpha(colour, opacity);
        context.strokeStyle = "white";
        context.lineWidth = 1.5;
        context.beginPath();
        for (let i = 0; i < points.length; i += 2) {
          const x = points[i] * k + ox;
          const y = points[i + 1] * k + oy;
          context.moveTo(x + 4, y);
          context.arc(x, y, 4, 0, Math.PI * 2);
        }
        context.fill();
        context.stroke();
        continue;
      }
      if (!path) continue;
      context.setTransform(ratio * k, 0, 0, ratio * k, ratio * ox, ratio * oy);
      if (shape.kind === "polygon") {
        context.fillStyle = withAlpha(
          style.fillColor ?? colour,
          style.fillOpacity ?? 0.2,
        );
        context.fill(path, "evenodd");
      }
      context.strokeStyle = withAlpha(colour, opacity);
      context.lineWidth = (style.weight ?? 2) / k;
      context.stroke(path);
    }
  }

  // Histories, with bevelled joins and square ends: as round ones at two pixels wide, and
  // much quicker for a browser to stroke over a long line.
  context.lineJoin = "bevel";
  context.lineCap = "butt";
  for (const topic of frame.topics) {
    const geometry = topic.geometry;
    if (!topic.history || !geometry?.history) continue;
    const k = 2 ** (view.zoom - geometry.zoom);
    const ox = geometry.origin[0] * k - left;
    const oy = geometry.origin[1] * k - top;
    context.setTransform(ratio * k, 0, 0, ratio * k, ratio * ox, ratio * oy);
    // A pale edge makes a line read on any tile; a dense history is a band without one.
    if (geometry.count <= MOST_EDGED) {
      context.strokeStyle = "rgba(255, 255, 255, 0.85)";
      context.lineWidth = 4 / k;
      context.stroke(geometry.history);
    }
    context.strokeStyle = topic.colour;
    context.lineWidth = 2 / k;
    context.stroke(geometry.history);
    if (geometry.dots && k >= 0.5) {
      context.fillStyle = topic.colour;
      context.save();
      // Dots keep their size in pixels whatever the zoom since the answer.
      context.setTransform(ratio * k, 0, 0, ratio * k, ratio * ox, ratio * oy);
      context.lineWidth = 3 / k;
      context.strokeStyle = topic.colour;
      context.stroke(geometry.dots);
      context.restore();
    }
  }
}

/** Draws each topic's latest fix with its covariance, and the scale bar, over the rest. */
export function paintOverlay(
  context: CanvasRenderingContext2D,
  frame: Frame,
): void {
  const { width, height, ratio, view } = frame;
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  for (const topic of frame.topics) {
    const latest = topic.latest;
    if (!latest) continue;
    const [px, py] = project(latest.lat, latest.lon);
    const [x, y] = toScreen(view, width, height, px, py);
    if (latest.ellipse) {
      const perPixel = metresPerPixel(latest.lat, view.zoom);
      const rx = latest.ellipse.major / perPixel;
      const ry = latest.ellipse.minor / perPixel;
      if (rx > 1 && Number.isFinite(rx) && Number.isFinite(ry)) {
        context.beginPath();
        context.ellipse(
          x,
          y,
          rx,
          Math.max(ry, 0.5),
          -latest.ellipse.angle,
          0,
          Math.PI * 2,
        );
        context.fillStyle = withAlpha(topic.colour, 0.12);
        context.fill();
        context.strokeStyle = withAlpha(topic.colour, 0.6);
        context.lineWidth = 1;
        context.stroke();
      }
    }
    context.beginPath();
    context.arc(x, y, 5, 0, Math.PI * 2);
    context.fillStyle = latest.noFix ? "white" : topic.colour;
    context.fill();
    context.lineWidth = 2;
    context.strokeStyle = latest.noFix ? topic.colour : "white";
    context.stroke();
  }

  paintScale(context, frame);
}

/** A scale bar at the bottom left, about a hundred pixels long, for the centre's latitude. */
function paintScale(context: CanvasRenderingContext2D, frame: Frame): void {
  const { view, height } = frame;
  const { lat } = unproject(view.x, view.y);
  const perPixel = metresPerPixel(lat, view.zoom);
  const metres = roundLength(100 * perPixel);
  if (!(metres > 0)) return;
  const length = metres / perPixel;
  const x = 12;
  const y = height - 12;
  context.setTransform(frame.ratio, 0, 0, frame.ratio, 0, 0);
  context.lineCap = "butt";
  context.beginPath();
  context.moveTo(x, y - 5);
  context.lineTo(x, y);
  context.lineTo(x + length, y);
  context.lineTo(x + length, y - 5);
  context.strokeStyle = "rgba(255, 255, 255, 0.9)";
  context.lineWidth = 4;
  context.stroke();
  context.strokeStyle = "#71717a";
  context.lineWidth = 1.5;
  context.stroke();
  context.font = frame.font;
  context.textBaseline = "bottom";
  const text = lengthText(metres);
  context.lineWidth = 3;
  context.strokeStyle = "rgba(255, 255, 255, 0.9)";
  context.strokeText(text, x + 4, y - 3);
  context.fillStyle = "#52525b";
  context.fillText(text, x + 4, y - 3);
}
