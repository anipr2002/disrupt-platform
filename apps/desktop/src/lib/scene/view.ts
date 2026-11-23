/**
 * Where the scene is looked at from, and how the keyboard and pointer move that. Kept
 * free of three.js and the page so the rules can be tested; the renderer only places
 * its camera where these say.
 *
 * The view orbits a point it looks at. The world's z axis is up, as in viam, and
 * every length is in millimetres.
 */

import type { PlacedScene } from "./frame-system";
import type { Vector } from "./pose";

export interface Orbit {
  /** The point looked at. */
  target: Vector;
  /** How far the eye is from it, in millimetres. */
  distance: number;
  /** Degrees about the world's z axis, from the x axis towards y. */
  azimuth: number;
  /** Degrees above the ground; negative looks up from below. */
  elevation: number;
}

/** The nearest and furthest the eye may be from what it looks at. */
export const NEAREST = 20;
export const FURTHEST = 200_000;
/** Kept short of straight up and down, where the view would spin about itself. */
const STEEPEST = 89;

/** How far one press of an arrow key turns the view, in degrees. */
export const TURN_STEP = 15;
/** How far one press of an arrow key with Shift moves it, as a share of the distance. */
export const PAN_STEP = 0.1;
/** How much one press of plus or minus brings the eye closer or further. */
export const ZOOM_STEP = 1.25;

/** A box around everything placed, or null when nothing is. */
export interface Bounds {
  min: Vector;
  max: Vector;
}

/** How a scene with nothing in it is looked at: a metre around the origin. */
const EMPTY: Bounds = { min: [-500, -500, 0], max: [500, 500, 500] };

/**
 * A box around every frame's origin and every shape's centre, grown by each shape's
 * size, so everything fits when the view is reset.
 */
export function boundsOf(scene: PlacedScene): Bounds | null {
  const points: Array<{ at: Vector; reach: number }> = [
    ...scene.frames.map((f) => ({
      at: [f.world.x, f.world.y, f.world.z] as Vector,
      reach: 0,
    })),
    ...scene.geometries.map((g) => ({
      at: [g.world.x, g.world.y, g.world.z] as Vector,
      reach: reachOf(g.shape),
    })),
  ];
  if (points.length === 0) return null;
  const min: [number, number, number] = [Infinity, Infinity, Infinity];
  const max: [number, number, number] = [-Infinity, -Infinity, -Infinity];
  for (const { at, reach } of points) {
    for (let i = 0; i < 3; i++) {
      min[i] = Math.min(min[i], at[i] - reach);
      max[i] = Math.max(max[i], at[i] + reach);
    }
  }
  return { min, max };
}

/**
 * Bounds that still hold every frame of `scene`, grown from `bounds` when a frame has
 * left them, as a rover driving away does, or null when every frame is still inside.
 * They grow by a quarter of their size beyond what is needed, so a rover creeping
 * along is fitted again now and then rather than at every step.
 */
export function grownToHold(
  bounds: Bounds | null,
  scene: PlacedScene,
): Bounds | null {
  if (!bounds) return null;
  const outside = scene.frames.filter((f) => {
    const at = [f.world.x, f.world.y, f.world.z];
    return at.some((v, i) => v < bounds.min[i] || v > bounds.max[i]);
  });
  if (outside.length === 0) return null;
  const min: [number, number, number] = [...bounds.min];
  const max: [number, number, number] = [...bounds.max];
  for (const f of outside) {
    const at = [f.world.x, f.world.y, f.world.z];
    for (let i = 0; i < 3; i++) {
      min[i] = Math.min(min[i], at[i]);
      max[i] = Math.max(max[i], at[i]);
    }
  }
  for (let i = 0; i < 3; i++) {
    const room = (max[i] - min[i]) / 8;
    min[i] -= room;
    max[i] += room;
  }
  return { min, max };
}

/** How far a shape reaches from its centre in any direction, at most. */
function reachOf(shape: PlacedScene["geometries"][number]["shape"]): number {
  switch (shape.kind) {
    case "box":
      return Math.hypot(shape.x, shape.y, shape.z) / 2;
    case "sphere":
      return shape.radius;
    case "capsule":
      return Math.max(shape.length / 2, shape.radius);
    default:
      return 0;
  }
}

/**
 * The view that shows all of `bounds` from in front, a little to the side and above,
 * as a person standing at the bench would see the robot. `aspect` is width over
 * height and `fov` the vertical field of view in degrees.
 */
export function fitOrbit(bounds: Bounds | null, aspect = 1, fov = 40): Orbit {
  const box = bounds ?? EMPTY;
  const target: Vector = [
    (box.min[0] + box.max[0]) / 2,
    (box.min[1] + box.max[1]) / 2,
    (box.min[2] + box.max[2]) / 2,
  ];
  const radius = Math.max(
    Math.hypot(
      box.max[0] - box.min[0],
      box.max[1] - box.min[1],
      box.max[2] - box.min[2],
    ) / 2,
    100,
  );
  // The narrower of the two fields of view decides how far back the eye must be.
  const vertical = (fov * Math.PI) / 360;
  const horizontal = Math.atan(Math.tan(vertical) * aspect);
  const half = Math.min(vertical, horizontal);
  // A sphere around the box is larger than what is in it, so a little closer than
  // the sphere needs still shows everything.
  const distance = clampDistance((radius / Math.sin(half)) * 0.85);
  return { target, distance, azimuth: -60, elevation: 25 };
}

function clampDistance(distance: number): number {
  return Math.min(Math.max(distance, NEAREST), FURTHEST);
}

/** Where the eye is for `orbit`. */
export function eyeOf(orbit: Orbit): Vector {
  const az = (orbit.azimuth * Math.PI) / 180;
  const el = (orbit.elevation * Math.PI) / 180;
  return [
    orbit.target[0] + orbit.distance * Math.cos(el) * Math.cos(az),
    orbit.target[1] + orbit.distance * Math.cos(el) * Math.sin(az),
    orbit.target[2] + orbit.distance * Math.sin(el),
  ];
}

/** The view turned `azimuth` degrees about the target and tipped `elevation` degrees. */
export function turned(
  orbit: Orbit,
  azimuth: number,
  elevation: number,
): Orbit {
  let az = (orbit.azimuth + azimuth) % 360;
  if (az > 180) az -= 360;
  if (az <= -180) az += 360;
  return {
    ...orbit,
    azimuth: az,
    elevation: Math.min(
      Math.max(orbit.elevation + elevation, -STEEPEST),
      STEEPEST,
    ),
  };
}

/**
 * The view moved sideways by `right` and up by `up`, each a share of the distance to
 * the target, across the screen as it is seen now.
 */
export function panned(orbit: Orbit, right: number, up: number): Orbit {
  const az = (orbit.azimuth * Math.PI) / 180;
  const el = (orbit.elevation * Math.PI) / 180;
  // The screen's right and up, in the world.
  const rightAxis: Vector = [-Math.sin(az), Math.cos(az), 0];
  const upAxis: Vector = [
    -Math.sin(el) * Math.cos(az),
    -Math.sin(el) * Math.sin(az),
    Math.cos(el),
  ];
  const r = right * orbit.distance;
  const u = up * orbit.distance;
  return {
    ...orbit,
    target: [
      orbit.target[0] + rightAxis[0] * r + upAxis[0] * u,
      orbit.target[1] + rightAxis[1] * r + upAxis[1] * u,
      orbit.target[2] + rightAxis[2] * r + upAxis[2] * u,
    ],
  };
}

/** The eye brought closer by `factor` (above 1) or taken further (below 1). */
export function zoomed(orbit: Orbit, factor: number): Orbit {
  return { ...orbit, distance: clampDistance(orbit.distance / factor) };
}

/** What a key does to the view. */
export type ViewKey =
  | { kind: "turn"; azimuth: number; elevation: number }
  | { kind: "pan"; right: number; up: number }
  | { kind: "zoom"; factor: number }
  | { kind: "reset" };

/**
 * What `key` does to the view, or null for a key it leaves alone. Arrows turn the
 * view, with Shift they move it, plus and minus come closer and go further, and 0 or
 * Home shows everything again. Keys held with Command, Control or Alt are left alone,
 * for the app's own shortcuts.
 */
export function viewKey(event: {
  key: string;
  shiftKey: boolean;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}): ViewKey | null {
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  const arrow: Record<string, [number, number]> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, 1],
    ArrowDown: [0, -1],
  };
  const direction = arrow[event.key];
  if (direction) {
    const [x, y] = direction;
    // Left turns the scene the way the arrow points: the eye goes the other way.
    return event.shiftKey
      ? { kind: "pan", right: x * PAN_STEP, up: y * PAN_STEP }
      : { kind: "turn", azimuth: -x * TURN_STEP, elevation: -y * TURN_STEP };
  }
  if (event.key === "+" || event.key === "=")
    return { kind: "zoom", factor: ZOOM_STEP };
  if (event.key === "-" || event.key === "_")
    return { kind: "zoom", factor: 1 / ZOOM_STEP };
  if (event.key === "0" || event.key === "Home") return { kind: "reset" };
  return null;
}

/** `orbit` after `key`; a reset goes to `home`. */
export function applyKey(orbit: Orbit, key: ViewKey, home: Orbit): Orbit {
  switch (key.kind) {
    case "turn":
      return turned(orbit, key.azimuth, key.elevation);
    case "pan":
      return panned(orbit, key.right, key.up);
    case "zoom":
      return zoomed(orbit, key.factor);
    case "reset":
      return home;
  }
}

/**
 * The view that shows all of `bounds` as `fitOrbit` does, but from where the eye
 * looks now, so going to something selected does not swing the view round.
 */
export function fitFrom(
  orbit: Orbit,
  bounds: Bounds | null,
  aspect = 1,
  fov = 40,
): Orbit {
  const fitted = fitOrbit(bounds, aspect, fov);
  return { ...fitted, azimuth: orbit.azimuth, elevation: orbit.elevation };
}

/** A box `reach` millimetres each way round the point `at`. */
export function boundsAround(at: Vector, reach: number): Bounds {
  return {
    min: [at[0] - reach, at[1] - reach, at[2] - reach],
    max: [at[0] + reach, at[1] + reach, at[2] + reach],
  };
}

/**
 * Where the world's x, y and z axes point on screen for `orbit`, each as right and up
 * of a unit length seen straight on, for the small axes in the view's corner.
 */
export function screenAxes(orbit: Orbit): Array<[number, number]> {
  const az = (orbit.azimuth * Math.PI) / 180;
  const el = (orbit.elevation * Math.PI) / 180;
  const right: Vector = [-Math.sin(az), Math.cos(az), 0];
  const up: Vector = [
    -Math.sin(el) * Math.cos(az),
    -Math.sin(el) * Math.sin(az),
    Math.cos(el),
  ];
  return [0, 1, 2].map((axis) => [right[axis], up[axis]]);
}

/** Where to look from to see along an axis: from the front, from the side, from above. */
export type Along = "front" | "side" | "top";

/**
 * `orbit` turned to look from the front (from −y towards +y, x to the right), from
 * the side (from +x), or from above, keeping what it looks at and how far away.
 */
export function lookFrom(orbit: Orbit, along: Along): Orbit {
  switch (along) {
    case "front":
      return { ...orbit, azimuth: -90, elevation: 0 };
    case "side":
      return { ...orbit, azimuth: 0, elevation: 0 };
    case "top":
      return { ...orbit, azimuth: -90, elevation: STEEPEST };
  }
}
