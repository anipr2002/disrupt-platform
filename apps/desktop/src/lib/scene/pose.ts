/**
 * Placements in space: millimetres and turns, composed and inverted, and turns written
 * as viam writes them. Kept free of three.js so the rules can be tested in Node and
 * the numbers people read come from the same code as what is drawn.
 */

/** A turn, as a unit quaternion. */
export interface Rotation {
  w: number;
  x: number;
  y: number;
  z: number;
}

/** Where something sits relative to a frame: millimetres along each axis, and a turn. */
export interface Placement {
  x: number;
  y: number;
  z: number;
  rotation: Rotation;
}

export type Vector = readonly [number, number, number];

export const NO_TURN: Rotation = { w: 1, x: 0, y: 0, z: 0 };
export const ORIGIN: Placement = { x: 0, y: 0, z: 0, rotation: NO_TURN };

/** `a` followed by `b`, which turns about the axes `a` left. */
export function multiply(a: Rotation, b: Rotation): Rotation {
  return {
    w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
    x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
    y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
    z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
  };
}

/** `v` turned by `q`. */
export function rotate(q: Rotation, v: Vector): Vector {
  // v + 2w(u × v) + 2u × (u × v), with u the quaternion's vector part.
  const [vx, vy, vz] = v;
  const tx = 2 * (q.y * vz - q.z * vy);
  const ty = 2 * (q.z * vx - q.x * vz);
  const tz = 2 * (q.x * vy - q.y * vx);
  return [
    vx + q.w * tx + (q.y * tz - q.z * ty),
    vy + q.w * ty + (q.z * tx - q.x * tz),
    vz + q.w * tz + (q.x * ty - q.y * tx),
  ];
}

/**
 * Where `inner`, placed relative to the frame `outer` describes, is relative to the
 * frame `outer` is placed in.
 */
export function compose(outer: Placement, inner: Placement): Placement {
  const [x, y, z] = rotate(outer.rotation, [inner.x, inner.y, inner.z]);
  return {
    x: outer.x + x,
    y: outer.y + y,
    z: outer.z + z,
    rotation: multiply(outer.rotation, inner.rotation),
  };
}

/** The placement that undoes `p`. */
export function invert(p: Placement): Placement {
  const rotation = {
    w: p.rotation.w,
    x: -p.rotation.x,
    y: -p.rotation.y,
    z: -p.rotation.z,
  };
  const [x, y, z] = rotate(rotation, [-p.x, -p.y, -p.z]);
  return { x, y, z, rotation };
}

/** A turn of `degrees` about `axis`; an axis of no length turns nothing. */
export function aboutAxis(axis: Vector, degrees: number): Rotation {
  const length = Math.hypot(axis[0], axis[1], axis[2]);
  if (length === 0) return NO_TURN;
  const half = (degrees * Math.PI) / 360;
  const s = Math.sin(half) / length;
  return { w: Math.cos(half), x: axis[0] * s, y: axis[1] * s, z: axis[2] * s };
}

/** A move of `millimetres` along `axis`, with no turn. */
export function along(axis: Vector, millimetres: number): Placement {
  const length = Math.hypot(axis[0], axis[1], axis[2]);
  if (length === 0) return ORIGIN;
  const k = millimetres / length;
  return { x: axis[0] * k, y: axis[1] * k, z: axis[2] * k, rotation: NO_TURN };
}

/** Straight-line distance between two placements' origins, in millimetres. */
export function distance(a: Placement, b: Placement): number {
  return Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
}

/**
 * A turn as viam writes it: the direction the frame's z axis points (`oX`, `oY`, `oZ`,
 * of unit length) and `theta` degrees turned about it.
 */
export interface OrientationVector {
  oX: number;
  oY: number;
  oZ: number;
  theta: number;
}

/** How close to straight up or down viam treats a direction as pointing there. */
const NEAR_THE_POLE = 1e-4;

/**
 * The turn an orientation vector describes, as viam reads one: about z by the
 * direction's longitude, then about y by its latitude, then about z by `theta`.
 */
export function fromOrientationVector(ov: OrientationVector): Rotation {
  const length = Math.hypot(ov.oX, ov.oY, ov.oZ);
  const [x, y, z] =
    length === 0 ? [0, 0, 1] : [ov.oX / length, ov.oY / length, ov.oZ / length];
  const lat = Math.acos(Math.min(Math.max(z, -1), 1));
  const lon = 1 - Math.abs(z) > NEAR_THE_POLE ? Math.atan2(y, x) : 0;
  return multiply(
    multiply(
      aboutAxis([0, 0, 1], radToDeg(lon)),
      aboutAxis([0, 1, 0], radToDeg(lat)),
    ),
    aboutAxis([0, 0, 1], ov.theta),
  );
}

/** `q` as viam writes a turn, so the numbers match what viam-server says. */
export function orientationVector(q: Rotation): OrientationVector {
  const [oX, oY, oZ] = rotate(q, [0, 0, 1]);
  const lat = Math.acos(Math.min(Math.max(oZ, -1), 1));
  const lon = 1 - Math.abs(oZ) > NEAR_THE_POLE ? Math.atan2(oY, oX) : 0;
  // What is left once the direction is undone is a turn about z by theta.
  const undo = multiply(
    aboutAxis([0, 1, 0], -radToDeg(lat)),
    aboutAxis([0, 0, 1], -radToDeg(lon)),
  );
  const rest = multiply(undo, q);
  let theta = radToDeg(2 * Math.atan2(rest.z, rest.w));
  if (theta > 180) theta -= 360;
  if (theta <= -180) theta += 360;
  return { oX, oY, oZ, theta };
}

function radToDeg(radians: number): number {
  return (radians * 180) / Math.PI;
}
