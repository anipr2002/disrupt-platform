/**
 * The rules of the transform gizmo: how a drag along one of its arrows moves a frame,
 * how a drag round one of its rings turns it, how both snap, and the pose proposed in
 * the end, in the world and in the frame's parent. Everything here is plain numbers,
 * with no three.js, page or pointer, so it can be tested on its own;
 * `components/scene/gizmo.ts` draws the handles and turns the pointer into rays.
 *
 * Nothing is saved. A drag only proposes a pose, which whoever attached the gizmo
 * reads and decides what to do with: the later "move mode" plans an arm's move to it,
 * and "build mode" writes it into the machine's configuration.
 */

import { relativeTo } from "./inspect";
import {
  aboutAxis,
  multiply,
  type Placement,
  rotate,
  type Vector,
} from "./pose";

/** Move along an axis, or turn about one. */
export type GizmoMode = "translate" | "rotate";
/** Whether the handles line up with the world's axes or the frame's own. */
export type GizmoSpace = "world" | "local";
/** Which axis a handle is for. */
export type Axis = 0 | 1 | 2;

/** How far a snapped move or turn goes at a time. */
export interface Snap {
  millimetres: number;
  degrees: number;
}

/** The steps snapping takes unless asked otherwise: a centimetre and 15°. */
export const DEFAULT_SNAP: Snap = { millimetres: 10, degrees: 15 };

/** A line from `origin` in `direction`, as the pointer casts into the scene. */
export interface Ray {
  origin: Vector;
  direction: Vector;
}

const UNIT: readonly Vector[] = [
  [1, 0, 0],
  [0, 1, 0],
  [0, 0, 1],
];

/** Below this, two directions count as parallel and a drag along them means nothing. */
const PARALLEL = 1e-6;

const dot = (a: Vector, b: Vector) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const sub = (a: Vector, b: Vector): Vector => [
  a[0] - b[0],
  a[1] - b[1],
  a[2] - b[2],
];
const cross = (a: Vector, b: Vector): Vector => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
];
const unit = (v: Vector): Vector => {
  const l = Math.hypot(v[0], v[1], v[2]);
  return l === 0 ? v : [v[0] / l, v[1] / l, v[2] / l];
};

/** The direction of `axis` for a frame at `at`, in the world. */
export function axisDirection(
  at: Placement,
  axis: Axis,
  space: GizmoSpace,
): Vector {
  return space === "world" ? UNIT[axis] : rotate(at.rotation, UNIT[axis]);
}

/**
 * How far along the line through `origin` in the unit direction `axis` the point
 * nearest `ray` is, or null when the ray runs along the line and no point is nearest.
 */
export function alongAxis(
  ray: Ray,
  origin: Vector,
  axis: Vector,
): number | null {
  const d = unit(ray.direction);
  const w = sub(origin, ray.origin);
  const b = dot(axis, d);
  const denominator = 1 - b * b;
  if (denominator < PARALLEL) return null;
  return (b * dot(d, w) - dot(axis, w)) / denominator;
}

/**
 * The angle, in degrees, at which `ray` crosses the plane through `origin` square to
 * the unit `axis`, measured round the axis; null when the ray runs along the plane.
 */
export function angleAbout(
  ray: Ray,
  origin: Vector,
  axis: Vector,
): number | null {
  const d = unit(ray.direction);
  const across = dot(d, axis);
  if (Math.abs(across) < PARALLEL) return null;
  const t = dot(sub(origin, ray.origin), axis) / across;
  const hit = sub(
    [
      ray.origin[0] + d[0] * t,
      ray.origin[1] + d[1] * t,
      ray.origin[2] + d[2] * t,
    ],
    origin,
  );
  // Any two directions square to the axis and to each other measure the angle.
  const helper: Vector = Math.abs(axis[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0];
  const u = unit(cross(axis, helper));
  const v = cross(axis, u);
  return (Math.atan2(dot(hit, v), dot(hit, u)) * 180) / Math.PI;
}

/** `value` to the nearest whole number of `step`s. */
export function snapTo(value: number, step: number): number {
  if (step <= 0) return value;
  const snapped = Math.round(value / step) * step;
  // No negative zero, which would be written with a minus sign.
  return snapped === 0 ? 0 : snapped;
}

/** An angle in degrees, wrapped into (−180, 180]. */
export function wrapDegrees(degrees: number): number {
  let d = degrees % 360;
  if (d > 180) d -= 360;
  if (d <= -180) d += 360;
  return d;
}

/** A drag begun on one handle of the gizmo. */
export interface Drag {
  mode: GizmoMode;
  axis: Axis;
  space: GizmoSpace;
  /** Where the frame was when the drag began. */
  start: Placement;
  /** The handle's axis in the world. */
  direction: Vector;
  /** Where along the axis, or at what angle round it, the pointer began. */
  from: number;
}

/**
 * Begins dragging `axis`'s handle of a gizmo on a frame at `at`, with the pointer's
 * ray `ray`, or gives null when the handle cannot be dragged from where the eye is:
 * looking straight along an arrow, or edge-on at a ring.
 */
export function beginDrag(
  at: Placement,
  mode: GizmoMode,
  axis: Axis,
  space: GizmoSpace,
  ray: Ray,
): Drag | null {
  const direction = axisDirection(at, axis, space);
  const origin: Vector = [at.x, at.y, at.z];
  const from =
    mode === "translate"
      ? alongAxis(ray, origin, direction)
      : angleAbout(ray, origin, direction);
  if (from === null) return null;
  return { mode, axis, space, start: at, direction, from };
}

/**
 * Where the frame would be with the pointer now on `ray`. A move goes along the
 * handle's axis; snapped in the world, the frame lands on whole steps of that axis's
 * coordinate, and in its own frame it moves by whole steps. A turn goes about the
 * handle's axis through the frame's origin, by whole steps of degrees when snapped.
 * Where the ray says nothing (along the arrow, edge-on to the ring), the frame stays
 * where the drag began.
 */
export function dragTo(drag: Drag, ray: Ray, snap: Snap | null): Placement {
  const { start, direction } = drag;
  const origin: Vector = [start.x, start.y, start.z];
  if (drag.mode === "translate") {
    const now = alongAxis(ray, origin, direction);
    if (now === null) return start;
    let by = now - drag.from;
    if (snap) {
      if (drag.space === "world") {
        const coordinate = origin[drag.axis];
        by = snapTo(coordinate + by, snap.millimetres) - coordinate;
      } else {
        by = snapTo(by, snap.millimetres);
      }
    }
    return {
      x: start.x + direction[0] * by,
      y: start.y + direction[1] * by,
      z: start.z + direction[2] * by,
      rotation: start.rotation,
    };
  }
  const now = angleAbout(ray, origin, direction);
  if (now === null) return start;
  let by = wrapDegrees(now - drag.from);
  if (snap) by = snapTo(by, snap.degrees);
  return {
    ...start,
    rotation: multiply(aboutAxis(direction, by), start.rotation),
  };
}

/** A pose the gizmo proposes for a frame: nothing is saved or moved by it. */
export interface Proposal {
  /** What the gizmo is on, by its id in the World tree. */
  id: string;
  /** Where it would be in the world. */
  world: Placement;
  /** And in its parent's frame, as a configuration gives a frame's place. */
  inParent: Placement;
}

/** The proposal for `id` at `world`, hanging from a frame at `parentWorld`. */
export function propose(
  id: string,
  world: Placement,
  parentWorld: Placement,
): Proposal {
  return { id, world, inParent: relativeTo(parentWorld, world) };
}
