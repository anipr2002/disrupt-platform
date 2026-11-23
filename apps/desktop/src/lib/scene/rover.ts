/**
 * Where a rover is: a base whose frame is moved by something on the machine that says
 * where it has driven (`Frame.placed_by`), such as wheeled odometry, a GPS or a SLAM
 * service. The engine turns what that source says into three signals, which the app
 * reads and records like any other, so a rover is placed live, at any moment the plots
 * show and in a recording played back by the same rules:
 *
 * - `<source>/pose/x` and `<source>/pose/y`: millimetres from where it started, in the
 *   frame the base started in: for odometry, the base's own start, facing +y; for a
 *   GPS, east and north of its first fix.
 * - `<source>/pose/theta`: degrees turned anticlockwise about z from facing +y, when
 *   the source says which way it faces.
 *
 * The base's configured frame is where it started. A source mounted on the base (its
 * frame hangs from the base's) says where it is, not where the base's origin is, so its
 * mounting is taken off.
 */

import type { Frame, FrameSystem, InputValue } from "./frame-system";
import {
  aboutAxis,
  compose,
  invert,
  NO_TURN,
  ORIGIN,
  type Placement,
  type Vector,
} from "./pose";

/** The signals a source's pose is read from. */
export interface PoseSignals {
  x: string;
  y: string;
  theta: string;
}

/** The engine's signals that hold where `source` says it has driven. */
export function poseSignals(source: string): PoseSignals {
  return {
    x: `${source}/pose/x`,
    y: `${source}/pose/y`,
    theta: `${source}/pose/theta`,
  };
}

/**
 * Where the source has driven from where it started, as a placement: millimetres
 * along x and y and a turn about z. Null while either of x and y is not known; a
 * heading not known is taken as no turn, since a GPS alone gives none.
 */
export function drivenPlacement(
  x: number | null,
  y: number | null,
  theta: number | null,
): Placement | null {
  if (x === null || y === null || !Number.isFinite(x) || !Number.isFinite(y))
    return null;
  const turn =
    theta === null || !Number.isFinite(theta)
      ? NO_TURN
      : aboutAxis([0, 0, 1], theta);
  return { x, y, z: 0, rotation: turn };
}

/** What `source` says at the moment `input` reads, as a placement. */
export function drivenAt(input: InputValue, source: string): Placement | null {
  const signals = poseSignals(source);
  return drivenPlacement(
    input(signals.x),
    input(signals.y),
    input(signals.theta),
  );
}

/**
 * Where `source`'s frame sits on `base`: the offsets from the base's origin down to the
 * source's, when the source's frame hangs from the base's, directly or through other
 * frames. Otherwise, as for a source with no frame or a SLAM service, the source is
 * taken to say where the base's origin is.
 */
export function mountOf(
  system: FrameSystem,
  base: string,
  source: string,
): Placement {
  const byName = new Map(system.frames.map((frame) => [frame.name, frame]));
  const chain: Frame[] = [];
  let at = byName.get(source);
  const seen = new Set<string>();
  while (at && at.name !== base && !seen.has(at.name)) {
    seen.add(at.name);
    chain.push(at);
    at = byName.get(at.parent);
  }
  if (!at || at.name !== base || chain.length === 0) return ORIGIN;
  return chain.reduceRight<Placement>(
    (outer, frame) => compose(outer, frame.offset),
    ORIGIN,
  );
}

/**
 * Where the base's origin is relative to where it started, for `driven`, where its
 * source says it is, and the source's `mount` on the base.
 */
export function baseMotion(driven: Placement, mount: Placement): Placement {
  return mount === ORIGIN ? driven : compose(driven, invert(mount));
}

/** One point of a source's path, as the engine gives it: x, y and heading, or gaps. */
export interface PathSample {
  tNs: bigint;
  /** x, y and theta, in that order; NaN for one not known then. */
  values: readonly number[];
}

/**
 * The path a base drove, in the world: each point of its source's path placed as the
 * base's origin would be at that moment, from where it started (`origin`, its
 * configured frame in the world) with the source's `mount` taken off. A gap in the
 * path breaks the line, so a rover lost and found again is not drawn as having driven
 * straight between.
 */
export function trailOf(
  path: readonly PathSample[],
  origin: Placement,
  mount: Placement,
): Vector[][] {
  const lines: Vector[][] = [];
  let line: Vector[] = [];
  for (const sample of path) {
    const [x = Number.NaN, y = Number.NaN, theta = Number.NaN] = sample.values;
    const driven = drivenPlacement(x, y, Number.isNaN(theta) ? null : theta);
    if (!driven) {
      if (line.length > 1) lines.push(line);
      line = [];
      continue;
    }
    const at = compose(origin, baseMotion(driven, mount));
    line.push([at.x, at.y, at.z]);
  }
  if (line.length > 1) lines.push(line);
  return lines;
}

/** How long a trail is: the stretch of time before the moment shown that it covers. */
export const TRAIL_SECONDS = 60;
/** At most this many points make a trail, however long it is. */
export const TRAIL_POINTS = 600;
