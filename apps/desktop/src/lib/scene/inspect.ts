/**
 * What the Scene's inspector and its measure tool say: a pose in the world or in the
 * frame something hangs from, a shape's size, and the distance between two things,
 * each in exact figures. Kept free of three.js and React so the rules can be tested.
 */

import {
  type FrameSystem,
  type PlacedScene,
  type Shape,
  WORLD,
} from "./frame-system";
import {
  compose,
  invert,
  ORIGIN,
  type Placement,
  rotate,
  type Vector,
} from "./pose";
import { fixed } from "./pose-text";
import { geometryIds, parseId } from "./world-tree";

/** Which frame the inspector and the measure tool give numbers in. */
export type Readout = "world" | "parent";

/** Where `world` is, as seen from the frame placed at `frame` in the world. */
export function relativeTo(frame: Placement, world: Placement): Placement {
  return compose(invert(frame), world);
}

/**
 * The pose to show for something at `world`, hanging from a frame at `parent`: the
 * world pose itself, or the same as seen from the parent. A thing hanging from the
 * world, or from nothing known, is the same either way.
 */
export function poseIn(
  readout: Readout,
  world: Placement,
  parent: Placement | null,
): Placement {
  return readout === "world" || parent === null
    ? world
    : relativeTo(parent, world);
}

/** A length in millimetres, with no more places than it has, up to two. */
export function length(millimetres: number): string {
  return fixed(millimetres, 2).replace(/\.?0+$/, "");
}

/** A shape's size in words and exact figures, in millimetres. */
export function shapeSize(shape: Shape): string {
  switch (shape.kind) {
    case "box":
      return `${length(shape.x)} × ${length(shape.y)} × ${length(shape.z)} mm`;
    case "sphere":
      return `radius ${length(shape.radius)} mm`;
    case "capsule":
      return `radius ${length(shape.radius)} mm, ${length(shape.length)} mm long`;
    case "mesh":
      return "a mesh, not drawn";
    case "points":
      return "points";
  }
}

/** The distance between two things and how far apart they are along each axis. */
export interface Measured {
  /** Straight-line distance, in millimetres. */
  distance: number;
  /** From the first to the second along x, y and z of the frame measured in. */
  along: Vector;
}

/**
 * How far `b` is from `a`: the straight line between their origins, and its length
 * along each axis of the world, or of `a`'s own frame when `readout` is "parent",
 * since that is the frame the first thing picked gives.
 */
export function measure(
  a: Placement,
  b: Placement,
  readout: Readout,
): Measured {
  const d: Vector = [b.x - a.x, b.y - a.y, b.z - a.z];
  const along =
    readout === "world"
      ? d
      : rotate(invert({ ...ORIGIN, rotation: a.rotation }).rotation, d);
  return { distance: Math.hypot(d[0], d[1], d[2]), along };
}

/** One row of a measurement, as the measure tool shows it. */
export interface MeasureRow {
  name: string;
  value: string;
}

/** A measurement as rows: the distance, then along x, y and z. */
export function measureRows(measured: Measured): MeasureRow[] {
  return [
    { name: "distance", value: fixed(measured.distance, 2) },
    { name: "Δx", value: fixed(measured.along[0], 2) },
    { name: "Δy", value: fixed(measured.along[1], 2) },
    { name: "Δz", value: fixed(measured.along[2], 2) },
  ];
}

/** What a layer says of one thing it shows, enough to place it. */
export interface EntryInfo {
  name: string;
  kind: string;
  parent?: string | null;
  shape?: Shape | null;
  world: () => Placement | null;
}

/** Where something in the World tree is at a moment, and what hangs it there. */
export interface Located {
  name: string;
  /** A word for what it is. */
  kind: string;
  world: Placement;
  /** The frame it hangs from, by name, or null for the world itself. */
  parent: string | null;
  /** Where that frame is, or null when it is not known. */
  parentWorld: Placement | null;
  shape: Shape | null;
  /** Set when a joint's position is not known at this moment, so it is drawn at zero. */
  unknown: boolean;
}

/**
 * Where the thing with the tree's `id` is in `placed`: a frame, one of a frame's
 * shapes, or a thing a layer shows, found by `entry`. A frame's pose in its parent is
 * from its parent frame, as a configuration gives it; a shape of an arm's link is from
 * the arm's base, where its links hang from. Null for an id with no one place, such as
 * a layer's own row, or for one not placed now.
 */
export function locate(
  id: string,
  system: FrameSystem | null,
  placed: PlacedScene,
  entry: (layer: string, id: string) => EntryInfo | null,
): Located | null {
  const named = parseId(id);
  if (!named) return null;
  const frameWorld = (name: string): Placement | null =>
    name === WORLD
      ? ORIGIN
      : (placed.frames.find((f) => f.name === name)?.world ?? null);
  switch (named.kind) {
    case "frame": {
      if (named.frame === WORLD) {
        return {
          name: WORLD,
          kind: "",
          world: ORIGIN,
          parent: null,
          parentWorld: null,
          shape: null,
          unknown: false,
        };
      }
      const frame = placed.frames.find((f) => f.name === named.frame);
      if (!frame) return null;
      const own = placed.geometries.find(
        (g) => g.frame === frame.name && g.link === null,
      );
      return {
        name: frame.name,
        kind: own ? own.shape.kind : "frame",
        world: frame.world,
        parent: frame.parent,
        parentWorld: frameWorld(frame.parent),
        shape: own?.shape ?? null,
        unknown: frame.unknown,
      };
    }
    case "shape": {
      const ids = geometryIds(placed.geometries);
      const index = ids.indexOf(id);
      if (index < 0) return null;
      const g = placed.geometries[index];
      const frame = placed.frames.find((f) => f.name === g.frame);
      const config = system?.frames.find((f) => f.name === g.frame);
      const parentWorld =
        g.link === null
          ? (frame?.world ?? null)
          : config
            ? (() => {
                const above = frameWorld(config.parent);
                return above ? compose(above, config.offset) : null;
              })()
            : null;
      return {
        name: g.label || g.link || g.shape.kind,
        kind: g.shape.kind,
        world: g.world,
        parent: g.frame,
        parentWorld,
        shape: g.shape,
        unknown: frame?.unknown ?? false,
      };
    }
    case "entry": {
      const info = entry(named.layer, named.entry);
      const world = info?.world() ?? null;
      if (!info || !world) return null;
      const parent = info.parent ?? WORLD;
      return {
        name: info.name,
        kind: info.kind,
        world,
        parent,
        parentWorld: frameWorld(parent),
        shape: info.shape ?? null,
        unknown: false,
      };
    }
    case "layer":
    case "group":
      return null;
  }
}
