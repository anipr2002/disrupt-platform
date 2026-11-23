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

/**
 * How close to straight up or down, as 1 − |oZ| of the unit direction, RDK measures
 * theta as if the longitude were zero (`orientationVectorPoleRadius`): within about
 * 0.81°.
 */
const POLE_RADIUS = 1e-4;

/**
 * Turns about z by `a`, then y by `b`, then z by `c`, in radians, written out as RDK
 * computes it (mathgl's `AnglesToQuat` in ZYZ order), so the numbers round alike.
 */
function zyz(a: number, b: number, c: number): Rotation {
  const [s0, c0] = [Math.sin(a / 2), Math.cos(a / 2)];
  const [s1, c1] = [Math.sin(b / 2), Math.cos(b / 2)];
  const [s2, c2] = [Math.sin(c / 2), Math.cos(c / 2)];
  return {
    w: c0 * c1 * c2 - s0 * c1 * s2,
    x: c0 * s1 * s2 - s0 * s1 * c2,
    y: c0 * s1 * c2 + s0 * s1 * s2,
    z: s0 * c1 * c2 + c0 * c1 * s2,
  };
}

/**
 * The turn of an orientation vector, `theta` in radians, exactly as RDK 1.16 reads one
 * (`OrientationVector.Quaternion`): about z by the direction's longitude, about y by
 * its latitude, then about z by theta. Within the pole radius theta is measured as if
 * the longitude were zero, so the last turn is by theta less the longitude pointing
 * up, or plus it pointing down. A direction of no length points straight up.
 */
export function fromOrientationVectorRadians(
  x: number,
  y: number,
  z: number,
  theta: number,
): Rotation {
  // As RDK normalizes, not `Math.hypot`, so a vector at the pole radius's edge falls
  // on the same side of it.
  const length = Math.sqrt(x * x + y * y + z * z);
  const [ox, oy, oz] =
    length === 0 ? [0, 0, 1] : [x / length, y / length, z / length];
  const lat = Math.acos(Math.min(Math.max(oz, -1), 1));
  const lon = Math.atan2(oy, ox);
  const pole = 1 - Math.abs(oz) <= POLE_RADIUS;
  const twist = pole ? (oz > 0 ? theta - lon : theta + lon) : theta;
  return zyz(lon, lat, twist);
}

/**
 * `q` as the orientation vector RDK 1.16 reads back as `q` (see
 * `fromOrientationVectorRadians`), theta in radians from −π to π: the direction z
 * points, and the twist about it, plus the longitude within the pole radius pointing
 * up, or less it pointing down, as RDK's `QuatToOV` writes it.
 */
export function toOrientationVectorRadians(q: Rotation): {
  x: number;
  y: number;
  z: number;
  th: number;
} {
  const [ox, oy, oz] = rotate(q, [0, 0, 1]);
  const lat = Math.acos(Math.min(Math.max(oz, -1), 1));
  const lon = ox === 0 && oy === 0 ? 0 : Math.atan2(oy, ox);
  const base = zyz(lon, lat, 0);
  const rest = multiply({ w: base.w, x: -base.x, y: -base.y, z: -base.z }, q);
  let theta = 2 * Math.atan2(rest.z, rest.w);
  if (1 - Math.abs(oz) <= POLE_RADIUS) theta += oz > 0 ? lon : -lon;
  return {
    x: ox,
    y: oy,
    z: oz,
    th: Math.atan2(Math.sin(theta), Math.cos(theta)),
  };
}

/** The turn an orientation vector describes, as viam-server reads one. */
export function fromOrientationVector(ov: OrientationVector): Rotation {
  return fromOrientationVectorRadians(
    ov.oX,
    ov.oY,
    ov.oZ,
    (ov.theta * Math.PI) / 180,
  );
}

/** `q` as viam writes a turn, so the numbers match what viam-server says. */
export function orientationVector(q: Rotation): OrientationVector {
  const { x, y, z, th } = toOrientationVectorRadians(q);
  return { oX: x, oY: y, oZ: z, theta: radToDeg(th) };
}

function radToDeg(radians: number): number {
  return (radians * 180) / Math.PI;
}
