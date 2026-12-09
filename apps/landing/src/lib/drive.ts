/**
 * A real drive, from Foxglove's Argoverse 2 example recording, as the page's pictures
 * of the app draw it: the files `scripts/argo/extract.py` writes, read; where the car
 * was at any moment; and a camera that follows it, projecting the map onto a canvas.
 * Kept apart from React and the canvas so each rule can be checked without a browser.
 */

/** What `drive.json` holds. */
export interface DriveInfo {
  file: string;
  bytes: number;
  /** Seconds from the first message to the last. */
  duration: number;
  messages: number;
  categories: string[];
  /** The car through the drive: [seconds, x, y, yaw] in the map, from its start. */
  ego: [number, number, number, number][];
  /**
   * The car's transforms as recorded (`tf`, `map` to `base_link`), one every tenth of a
   * second: [seconds, x, y, z, qx, qy, qz, qw].
   */
  tf: [number, number, number, number, number, number, number, number][];
  /** Lane lines of the semantic map near the drive, as [x, y] points. */
  lanes: [number, number][][];
  topics: {
    topic: string;
    schema: string;
    count: number;
    hz: number;
    /** Messages in each of the recording's equal stretches, for a timeline track. */
    bins: number[];
  }[];
  /** When each camera's pictures were taken, in seconds from the start. */
  camera_times: Record<string, number[]>;
  /** Some messages as they were recorded, for Raw Messages. */
  samples: Record<string, unknown>;
}

/** One lidar sweep, in the map. */
export interface Sweep {
  t: number;
  x: Float32Array;
  y: Float32Array;
  /** Height above the car's origin, which is about 0.4 m above the road. */
  z: Float32Array;
}

/** One annotated object. */
export interface Box {
  x: number;
  y: number;
  z: number;
  yaw: number;
  length: number;
  width: number;
  height: number;
  category: number;
}

export interface BoxFrame {
  t: number;
  boxes: Box[];
}

export interface Pose {
  x: number;
  y: number;
  yaw: number;
}

/** The road under the car, in the car's frame (its origin is at the rear axle). */
export const GROUND = -0.4;

function magic(view: DataView, word: string): void {
  const found = String.fromCharCode(
    view.getUint8(0),
    view.getUint8(1),
    view.getUint8(2),
    view.getUint8(3),
  );
  if (found !== word) throw new Error(`expected ${word}, found ${found}`);
}

/** Reads `lidar.bin`: `ALD1`, sweeps and points per sweep, then each sweep. */
export function parseLidar(buffer: ArrayBuffer): Sweep[] {
  const view = new DataView(buffer);
  magic(view, "ALD1");
  const count = view.getUint16(4, true);
  const points = view.getUint16(6, true);
  const sweeps: Sweep[] = [];
  let at = 8;
  for (let s = 0; s < count; s++) {
    const t = view.getFloat32(at, true);
    at += 4;
    const x = new Float32Array(points);
    const y = new Float32Array(points);
    const z = new Float32Array(points);
    for (let i = 0; i < points; i++) {
      x[i] = view.getInt16(at, true) / 100;
      y[i] = view.getInt16(at + 2, true) / 100;
      z[i] = view.getUint8(at + 4) / 10 - 3;
      at += 5;
    }
    sweeps.push({ t, x, y, z });
  }
  return sweeps;
}

/** Reads `boxes.bin`: `ABX1`, frames, then each frame's time and boxes. */
export function parseBoxes(buffer: ArrayBuffer): BoxFrame[] {
  const view = new DataView(buffer);
  magic(view, "ABX1");
  const count = view.getUint16(4, true);
  const frames: BoxFrame[] = [];
  let at = 6;
  for (let f = 0; f < count; f++) {
    const t = view.getFloat32(at, true);
    const n = view.getUint16(at + 4, true);
    at += 6;
    const boxes: Box[] = [];
    for (let i = 0; i < n; i++) {
      boxes.push({
        x: view.getInt16(at, true) / 100,
        y: view.getInt16(at + 2, true) / 100,
        z: view.getInt16(at + 4, true) / 100,
        yaw: view.getInt16(at + 6, true) / 10000,
        length: view.getUint8(at + 8) / 10,
        width: view.getUint8(at + 9) / 10,
        height: view.getUint8(at + 10) / 10,
        category: view.getUint8(at + 11),
      });
      at += 12;
    }
    frames.push({ t, boxes });
  }
  return frames;
}

/** The last of `times` (in order) at or before `t`; 0 before the first. */
export function indexAt(times: ArrayLike<number>, t: number): number {
  let lo = 0;
  let hi = times.length - 1;
  if (hi < 0 || t <= (times[0] ?? 0)) return 0;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if ((times[mid] ?? 0) <= t) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** The shortest turn from `a` to `b`, in radians. */
export function turn(a: number, b: number): number {
  return Math.atan2(Math.sin(b - a), Math.cos(b - a));
}

/** Where the car was at `t`, between the samples either side. */
export function poseAt(ego: DriveInfo["ego"], t: number): Pose {
  const times = ego.map((e) => e[0]);
  const i = indexAt(times, t);
  const a = ego[i];
  const b = ego[Math.min(i + 1, ego.length - 1)];
  if (!a || !b) return { x: 0, y: 0, yaw: 0 };
  const span = b[0] - a[0];
  const k = span > 0 ? Math.min(1, Math.max(0, (t - a[0]) / span)) : 0;
  return {
    x: a[1] + (b[1] - a[1]) * k,
    y: a[2] + (b[2] - a[2]) * k,
    yaw: a[3] + turn(a[3], b[3]) * k,
  };
}

/**
 * The rate of change of samples [t, v], as the app's `@derivative` gives it: one point
 * between each pair, none over no time.
 */
export function derivative(samples: [number, number][]): [number, number][] {
  const out: [number, number][] = [];
  for (let i = 1; i < samples.length; i++) {
    const a = samples[i - 1];
    const b = samples[i];
    if (!a || !b) continue;
    const dt = b[0] - a[0];
    if (dt > 0) out.push([b[0], (b[1] - a[1]) / dt]);
  }
  return out;
}

/** A camera looking from `eye` at `target`, z up, over a canvas of `width` × `height`. */
export interface Camera {
  eye: [number, number, number];
  right: [number, number, number];
  up: [number, number, number];
  forward: [number, number, number];
  focal: number;
  cx: number;
  cy: number;
}

function normal(v: [number, number, number]): [number, number, number] {
  const n = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / n, v[1] / n, v[2] / n];
}

function cross(
  a: [number, number, number],
  b: [number, number, number],
): [number, number, number] {
  return [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ];
}

export function lookAt(
  eye: [number, number, number],
  target: [number, number, number],
  width: number,
  height: number,
  fov = 0.9,
): Camera {
  const forward = normal([
    target[0] - eye[0],
    target[1] - eye[1],
    target[2] - eye[2],
  ]);
  const right = normal(cross(forward, [0, 0, 1]));
  const up = cross(right, forward);
  return {
    eye,
    right,
    up,
    forward,
    focal: height / 2 / Math.tan(fov / 2),
    cx: width / 2,
    cy: height / 2,
  };
}

/**
 * The camera of the 3D panel's follow mode: behind the car and above it, turned a
 * little off its axis so the scene reads in depth, looking ahead of it.
 */
export function chase(
  pose: Pose,
  width: number,
  height: number,
  {
    back = 17,
    rise = 9.5,
    ahead = 18,
    swing = 0.42,
    fov = 1,
  }: {
    back?: number;
    rise?: number;
    ahead?: number;
    swing?: number;
    fov?: number;
  } = {},
): Camera {
  const from = pose.yaw + Math.PI + swing;
  return lookAt(
    [
      pose.x + Math.cos(from) * back,
      pose.y + Math.sin(from) * back,
      GROUND + rise,
    ],
    [
      pose.x + Math.cos(pose.yaw) * ahead,
      pose.y + Math.sin(pose.yaw) * ahead,
      GROUND,
    ],
    width,
    height,
    fov,
  );
}

/**
 * Where a point of the map falls on the canvas, and how far it is in front of the
 * camera; `null` behind it.
 */
export function project(
  camera: Camera,
  x: number,
  y: number,
  z: number,
): [number, number, number] | null {
  const dx = x - camera.eye[0];
  const dy = y - camera.eye[1];
  const dz = z - camera.eye[2];
  const depth =
    dx * camera.forward[0] + dy * camera.forward[1] + dz * camera.forward[2];
  if (depth < 0.5) return null;
  const sx = dx * camera.right[0] + dy * camera.right[1] + dz * camera.right[2];
  const sy = dx * camera.up[0] + dy * camera.up[1] + dz * camera.up[2];
  return [
    camera.cx + (camera.focal * sx) / depth,
    camera.cy - (camera.focal * sy) / depth,
    depth,
  ];
}

/** A box's eight corners in the map: the four of its base, then the four of its top. */
export function corners(box: Box): [number, number, number][] {
  const c = Math.cos(box.yaw);
  const s = Math.sin(box.yaw);
  const l = box.length / 2;
  const w = box.width / 2;
  const bottom = box.z - box.height / 2;
  const top = box.z + box.height / 2;
  const base = [
    [l, w],
    [-l, w],
    [-l, -w],
    [l, -w],
  ].map(([a = 0, b = 0]) => [box.x + c * a - s * b, box.y + s * a + c * b]);
  return [
    ...base.map(([x = 0, y = 0]) => [x, y, bottom] as [number, number, number]),
    ...base.map(([x = 0, y = 0]) => [x, y, top] as [number, number, number]),
  ];
}

/** Google's polynomial fit of Turbo, at `x` from 0 to 1, as the app's 3D panel uses. */
export function turbo(x: number): [number, number, number] {
  const t = Math.min(1, Math.max(0, x));
  const r =
    0.13572138 +
    t *
      (4.6153926 +
        t *
          (-42.66032258 +
            t * (132.13108234 + t * (-152.94239396 + t * 59.28637943))));
  const g =
    0.09140261 +
    t *
      (2.19418839 +
        t *
          (4.84296658 +
            t * (-14.18503333 + t * (4.27729857 + t * 2.82956604))));
  const b =
    0.1066733 +
    t *
      (12.64194608 +
        t *
          (-60.58204836 +
            t * (110.36276771 + t * (-89.90310912 + t * 27.34824973))));
  return [
    Math.min(1, Math.max(0, r)),
    Math.min(1, Math.max(0, g)),
    Math.min(1, Math.max(0, b)),
  ];
}

/** `hh:mm:ss.mmm` of seconds, as the app writes a time in a recording. */
export function clock(seconds: number): string {
  const s = Math.max(0, seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rest = (s % 60).toFixed(3).padStart(6, "0");
  return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${rest}`;
}

/** The value of samples [t, v] at `t`, between the samples either side. */
export function sampleAt(samples: [number, number][], t: number): number {
  if (samples.length === 0) return 0;
  const i = indexAt(
    samples.map((s) => s[0]),
    t,
  );
  const a = samples[i];
  const b = samples[Math.min(i + 1, samples.length - 1)];
  if (!a || !b) return 0;
  const span = b[0] - a[0];
  const k = span > 0 ? Math.min(1, Math.max(0, (t - a[0]) / span)) : 0;
  return a[1] + (b[1] - a[1]) * k;
}

/**
 * The timeline's counts in `n` columns from the recording's finer ones, each column
 * the sum of the bins it covers.
 */
export function columns(bins: number[], n: number): number[] {
  const out = new Array<number>(n).fill(0);
  bins.forEach((count, i) => {
    const column = Math.min(n - 1, Math.floor((i * n) / bins.length));
    out[column] = (out[column] ?? 0) + count;
  });
  return out;
}

/**
 * Which pictures a filmstrip shows, as the timeline draws one: each at the track's
 * height and its own shape, as many as fit side by side, each the picture taken at
 * the middle of the stretch it stands over. Gives the picture's index and its left.
 */
export function filmstrip(
  times: number[],
  duration: number,
  width: number,
  height: number,
  aspect: number,
): { index: number; left: number }[] {
  const frame = height * aspect;
  const fit = Math.max(1, Math.floor(width / frame));
  const out: { index: number; left: number }[] = [];
  for (let k = 0; k < fit; k++) {
    const middle = ((k + 0.5) / fit) * duration;
    if (middle < (times[0] ?? 0)) continue;
    out.push({ index: indexAt(times, middle), left: (k / fit) * width });
  }
  return out;
}

/** An SVG path through points already in the drawing's pixels. */
export function linePathOf(points: [number, number][]): string {
  return points
    .map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`)
    .join("");
}

/**
 * A reading with its sign always written, so it keeps its width as it changes sign;
 * a value that rounds to zero is written `+0.000`.
 */
export function signed(v: number, digits = 3): string {
  const fixed = Math.abs(v).toFixed(digits);
  const zero = Number(fixed) === 0;
  return `${v < 0 && !zero ? "−" : "+"}${fixed}`;
}

/** What a recording's clock knows of the camera video it may follow. */
export interface VideoState {
  ready: boolean;
  paused: boolean;
  currentTime: number;
}

/**
 * Seconds into a recording of `length`: `stillAt` while nothing plays; the video's own
 * time once it plays, moved by `firstPicture` (the recording's time of the video's
 * first frame) so what is drawn stays on its picture; otherwise the page's `seconds`
 * since play began, at `speed`, round and round.
 */
export function recordingTime(
  {
    still,
    video,
    seconds,
    speed,
  }: {
    still: boolean;
    video: VideoState | null;
    seconds: number;
    speed: number;
  },
  length: number,
  firstPicture: number,
  stillAt: number,
): number {
  if (still) return stillAt;
  if (video?.ready && !video.paused) {
    return Math.min(length, video.currentTime + firstPicture);
  }
  return (seconds * speed) % length;
}
