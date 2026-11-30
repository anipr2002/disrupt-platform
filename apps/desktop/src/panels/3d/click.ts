/**
 * The 3D panel's click tools, as Foxglove's: measuring the distance between two points
 * on the ground, and publishing a clicked point, a pose or a pose estimate. Points are
 * picked where the pointer's ray meets the display frame's ground (its z = 0), as
 * Foxglove picks them, and published in the display frame. Free of three.js and React.
 */

/** Three numbers: x, y, z. */
export type Vec3 = [number, number, number];
/** A place: x, y, z, then the turn qx, qy, qz, qw. */
export type Pose7 = [number, number, number, number, number, number, number];

/** What a click publishes, as Foxglove's `publish.type`. */
export type PublishType = "point" | "pose" | "pose_estimate";

/** The panel's `publish` settings, under Foxglove's names. */
export interface PublishConfig {
  type: PublishType;
  poseTopic: string;
  pointTopic: string;
  poseEstimateTopic: string;
  poseEstimateXDeviation: number;
  poseEstimateYDeviation: number;
  poseEstimateThetaDeviation: number;
}

/** Foxglove's defaults (`DEFAULT_PUBLISH_SETTINGS`). */
export const DEFAULT_PUBLISH: PublishConfig = {
  type: "point",
  poseTopic: "/move_base_simple/goal",
  pointTopic: "/clicked_point",
  poseEstimateTopic: "/initialpose",
  poseEstimateXDeviation: 0.5,
  poseEstimateYDeviation: 0.5,
  poseEstimateThetaDeviation: 0.26179939,
};

/** The publish settings, Foxglove's defaults where a layout leaves one out. */
export function publishOf(publish: unknown): PublishConfig {
  const given = (
    publish && typeof publish === "object" ? publish : {}
  ) as Partial<Record<keyof PublishConfig, unknown>>;
  const text = (v: unknown, fallback: string) =>
    typeof v === "string" && v.trim() !== "" ? v.trim() : fallback;
  const number = (v: unknown, fallback: number) =>
    typeof v === "number" && Number.isFinite(v) ? v : fallback;
  const type =
    given.type === "pose" ||
    given.type === "pose_estimate" ||
    given.type === "point"
      ? given.type
      : DEFAULT_PUBLISH.type;
  return {
    type,
    poseTopic: text(given.poseTopic, DEFAULT_PUBLISH.poseTopic),
    pointTopic: text(given.pointTopic, DEFAULT_PUBLISH.pointTopic),
    poseEstimateTopic: text(
      given.poseEstimateTopic,
      DEFAULT_PUBLISH.poseEstimateTopic,
    ),
    poseEstimateXDeviation: number(
      given.poseEstimateXDeviation,
      DEFAULT_PUBLISH.poseEstimateXDeviation,
    ),
    poseEstimateYDeviation: number(
      given.poseEstimateYDeviation,
      DEFAULT_PUBLISH.poseEstimateYDeviation,
    ),
    poseEstimateThetaDeviation: number(
      given.poseEstimateThetaDeviation,
      DEFAULT_PUBLISH.poseEstimateThetaDeviation,
    ),
  };
}

/** Rotates `v` by the unit quaternion `q`. */
function rotate(q: readonly number[], v: Vec3): Vec3 {
  const [qx, qy, qz, qw] = q;
  const [x, y, z] = v;
  // t = 2 q × v; v' = v + w t + q × t
  const tx = 2 * (qy * z - qz * y);
  const ty = 2 * (qz * x - qx * z);
  const tz = 2 * (qx * y - qy * x);
  return [
    x + qw * tx + (qy * tz - qz * ty),
    y + qw * ty + (qz * tx - qx * tz),
    z + qw * tz + (qx * ty - qy * tx),
  ];
}

/**
 * Where a ray from `origin` along `direction`, both in the fixed frame, meets the ground
 * of the display frame placed at `display` in the fixed frame: in the display frame's
 * own coordinates, z 0. Null when the ray runs along the ground or away from it.
 */
export function groundPoint(
  origin: Vec3,
  direction: Vec3,
  display: Pose7,
): Vec3 | null {
  const inverse = [-display[3], -display[4], -display[5], display[6]];
  const o = rotate(inverse, [
    origin[0] - display[0],
    origin[1] - display[1],
    origin[2] - display[2],
  ]);
  const d = rotate(inverse, direction);
  if (Math.abs(d[2]) < 1e-12) return null;
  const t = -o[2] / d[2];
  if (t <= 0) return null;
  return [o[0] + t * d[0], o[1] + t * d[1], 0];
}

/** A point in the display frame, placed in the fixed frame by `display`. */
export function inFixed(point: Vec3, display: Pose7): Vec3 {
  const r = rotate(display.slice(3), point);
  return [r[0] + display[0], r[1] + display[1], r[2] + display[2]];
}

/**
 * The turn that points x along the ground from `from` to `to`, as Foxglove's tool turns
 * a pose: the shortest turn from x to that direction. The identity where they meet.
 */
export function orientationAlong(
  from: Vec3,
  to: Vec3,
): [number, number, number, number] {
  const dx = to[0] - from[0];
  const dy = to[1] - from[1];
  const dz = to[2] - from[2];
  const length = Math.hypot(dx, dy, dz);
  if (length < 1e-12) return [0, 0, 0, 1];
  const [ux, uy, uz] = [dx / length, dy / length, dz / length];
  // From (1, 0, 0) to u: axis (1,0,0) × u, angle by the dot product, as three.js's
  // setFromUnitVectors.
  const r = ux + 1;
  // Straight back: half a turn about y, as three.js turns it.
  if (r < 1e-12) return [0, 1, 0, 0];
  const q = [0, -uz, uy, r];
  const n = Math.hypot(q[0], q[1], q[2], q[3]);
  return [q[0] / n, q[1] / n, q[2] / n, q[3] / n];
}

/** The straight distance between two points, and how far along each axis. */
export function measured(a: Vec3, b: Vec3) {
  const x = b[0] - a[0];
  const y = b[1] - a[1];
  const z = b[2] - a[2];
  return { distance: Math.hypot(x, y, z), x, y, z };
}

/** A time now, as a message carries it. */
export function stampOf(ms: number) {
  const sec = Math.floor(ms / 1000);
  return { sec, nsec: Math.round((ms - sec * 1000) * 1e6) };
}

/** The schema a message is published as: ROS 2's names where the source is ROS 2. */
export function schemaFor(
  type: "PointStamped" | "PoseStamped" | "PoseWithCovarianceStamped",
  topics: readonly { schemaName: string }[],
): string {
  const ros2 = topics.some((t) => t.schemaName.includes("/msg/"));
  return ros2 ? `geometry_msgs/msg/${type}` : `geometry_msgs/${type}`;
}

/** What one click publishes, on which topic, with its message. */
export interface Publication {
  topic: string;
  type: "PointStamped" | "PoseStamped" | "PoseWithCovarianceStamped";
  message: unknown;
}

/**
 * The message a finished click publishes, as Foxglove makes it: a point on the ground
 * (`z` 0), or a pose at the first point turned toward the second, in `frame` at `ms`.
 * A pose estimate carries Foxglove's covariance: the deviations squared at x, y and yaw.
 */
export function publication(
  publish: PublishConfig,
  frame: string,
  ms: number,
  first: Vec3,
  second: Vec3 | null,
): Publication {
  const header = { stamp: stampOf(ms), frame_id: frame };
  if (publish.type === "point") {
    return {
      topic: publish.pointTopic,
      type: "PointStamped",
      message: { header, point: { x: first[0], y: first[1], z: 0 } },
    };
  }
  const [qx, qy, qz, qw] = orientationAlong(first, second ?? first);
  const pose = {
    position: { x: first[0], y: first[1], z: first[2] },
    orientation: { x: qx, y: qy, z: qz, w: qw },
  };
  if (publish.type === "pose") {
    return {
      topic: publish.poseTopic,
      type: "PoseStamped",
      message: { header, pose },
    };
  }
  const covariance = new Array(36).fill(0);
  covariance[0] = publish.poseEstimateXDeviation ** 2;
  covariance[7] = publish.poseEstimateYDeviation ** 2;
  covariance[35] = publish.poseEstimateThetaDeviation ** 2;
  return {
    topic: publish.poseEstimateTopic,
    type: "PoseWithCovarianceStamped",
    message: { header, pose: { pose, covariance } },
  };
}

/** A tool of the 3D panel. */
export type ClickTool = "measure" | "publish";

/**
 * What a key does in the 3D panel: M measures, P publishes a click, Escape lets go of
 * the tool. Letters held with Command, Control or Alt are the app's.
 */
export function clickKey(event: {
  key: string;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
}): ClickTool | "escape" | null {
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  if (event.key === "Escape") return "escape";
  const key = event.key.toLowerCase();
  if (key === "m") return "measure";
  if (key === "p") return "publish";
  return null;
}

/** How many clicks a publish takes: a point one, a pose two. */
export const clicksFor = (type: PublishType): 1 | 2 =>
  type === "point" ? 1 : 2;
