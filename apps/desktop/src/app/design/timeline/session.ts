/**
 * The made-up data the mock-up shows: a rover's run down a warehouse aisle to pick up
 * a tote, recorded through foxglove_bridge, and a second run of the same route to
 * compare it with. Every number is generated from the time alone, so the page looks
 * the same on every load.
 *
 * The run has the things the timeline exists to show: the front camera stops for
 * 2.3 s, the arm stalls with an effort spike, the app holds the bridge back for
 * 0.84 s and the connection drops for 2.75 s.
 */

import type { LogLevel } from "@/lib/datalink/client";
import { type Clip, type Stretch, splitIntoClips } from "./clips";
import type { RowSpec, TrackKind } from "./rows";

/** Log levels in the order the log track stores them. */
export const LEVELS: LogLevel[] = ["debug", "info", "warn", "error"];

/** What a track holds, and how to draw it. */
export interface TrackData {
  kind: TrackKind;
  /** Time of each message, in milliseconds from the start of its recording, in order. */
  times: Float64Array;
  /** The field's value in each message, for a numeric track. */
  values?: Float32Array;
  /** Index into `LEVELS` of each entry, for the log. */
  levels?: Uint8Array;
  /** Each log entry's node and text. */
  entries?: { node: string; text: string }[];
  clips: Clip[];
  /** Index into the palette. */
  slot?: number;
  unit?: string;
  decimals?: number;
  /** The values the track's height spans, the same for both recordings. */
  lo?: number;
  hi?: number;
  /** Messages a second the topic is published at. */
  rateHz?: number;
  camera?: "front" | "wrist";
}

/** One row of the timeline: a track, or a header over some. */
export interface MockRow extends RowSpec {
  /** The full name: a topic, a recording's file, a namespace. */
  name: string;
  /** The name as shown, without the group's namespace in front. */
  label: string;
  /** What else to say: the field, the message type. */
  detail: string;
  data?: TrackData;
}

/** A named span of time, as a person or a program marked it. */
export interface MockEvent {
  name: string;
  startMs: number;
  endMs: number;
  /** Index into the palette, one per kind of event. */
  slot: number;
}

/** A stretch the app knows something about: where it held the bridge back, or had no connection. */
export interface ConnectionStretch extends Stretch {
  kind: "held-back" | "disconnected";
}

export interface Recording {
  id: "a" | "b";
  file: string;
  /** Where its time 0 falls, in milliseconds since midnight. */
  startOfDayMs: number;
  durationMs: number;
  stretches: ConnectionStretch[];
  events: MockEvent[];
  /**
   * How far ahead the first run's clock is of this one's on the same stretch of the
   * route: what this run shows at its own time t, the first showed at t + leadMs.
   * Only the made-up pictures use it.
   */
  leadMs: number;
}

export interface Session {
  a: Recording;
  b: Recording;
  rows: MockRow[];
  /** The offset the second recording starts slid by, which lines its runs up with the first's. */
  offsetMs: number;
}

/** A repeatable number in [0, 1) for `n`, so the data is the same on every load. */
export function noise(n: number): number {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
}

/** A value between keyframes `[time, value]`, eased so the motion has no corners. */
function eased(keys: [number, number][], t: number): number {
  if (t <= keys[0][0]) return keys[0][1];
  for (let i = 1; i < keys.length; i++) {
    const [t1, v1] = keys[i];
    if (t <= t1) {
      const [t0, v0] = keys[i - 1];
      const u = (t - t0) / (t1 - t0);
      return v0 + (v1 - v0) * u * u * (3 - 2 * u);
    }
  }
  return keys[keys.length - 1][1];
}

/** The rover's forward speed in m/s over the first run's time. */
const SPEED: [number, number][] = [
  [0, 0],
  [1_500, 0],
  [2_200, -0.15],
  [5_500, -0.15],
  [6_000, 0],
  [8_000, 0],
  [9_000, 0.8],
  [22_500, 0.8],
  [23_500, 0.3],
  [29_000, 0.3],
  [29_500, 0],
  [58_500, 0],
  [59_500, 0.4],
  [66_500, 0.4],
  [67_500, 0.7],
  [85_000, 0.7],
  [86_000, 0.1],
  [89_000, 0.1],
  [89_500, 0],
];

export const speedAt = (t: number) => eased(SPEED, t);

/** Turns, as rates of yaw in rad/s: where, how fast and how long. */
const TURNS: [number, number, number][] = [
  [7_000, 0.9, 500],
  [23_800, -0.8, 300],
  [59_000, 0.5, 350],
  [66_800, -0.6, 400],
  [87_000, 0.7, 450],
];

export function turnAt(t: number): number {
  let rate = 0;
  for (const [at, peak, width] of TURNS) {
    rate += peak * Math.exp(-(((t - at) / width) ** 2));
  }
  return rate;
}

/** The arm's joint 2 effort in N·m: light while driving, cycling while it picks, with a stall. */
function effortAt(t: number, stallPeak: number): number {
  let effort = 2 + 0.6 * Math.sin(t / 900);
  if (t > 45_000 && t < 58_500) {
    const into = t - 45_000;
    effort = 9 + 6 * Math.sin((2 * Math.PI * into) / 2_400);
    effort += (stallPeak - 15) * Math.exp(-(((t - 52_300) / 140) ** 2));
  } else if (t >= 58_500 && t < 89_500) {
    effort = 6 + 0.8 * Math.sin(t / 700);
  }
  return effort;
}

/** Lookup tables of distance travelled and heading, every 10 ms of the first run's time. */
const TABLE_STEP = 10;
const TABLE_FROM = -2_000;
const TABLE_TO = 92_000;
const distanceTable = new Float32Array((TABLE_TO - TABLE_FROM) / TABLE_STEP);
const headingTable = new Float32Array(distanceTable.length);
for (let i = 1; i < distanceTable.length; i++) {
  const t = TABLE_FROM + i * TABLE_STEP;
  distanceTable[i] = distanceTable[i - 1] + (speedAt(t) * TABLE_STEP) / 1000;
  headingTable[i] = headingTable[i - 1] + (turnAt(t) * TABLE_STEP) / 1000;
}

const tableIndex = (t: number) =>
  Math.min(
    distanceTable.length - 1,
    Math.max(0, Math.round((t - TABLE_FROM) / TABLE_STEP)),
  );

/** Metres travelled by the first run's time `t`. */
export const distanceAt = (t: number) => distanceTable[tableIndex(t)];

/** Radians turned by the first run's time `t`. */
export const headingAt = (t: number) => headingTable[tableIndex(t)];

/** How far open the gripper is at the first run's time `t`, 0 shut to 1 open. */
export function gripAt(t: number): number {
  if (t < 46_000) return 1;
  if (t < 50_000) return 1 - (t - 46_000) / 4_000;
  return 0;
}

/** How far the tote has been lifted at the first run's time `t`, 0 to 1. */
export function liftAt(t: number): number {
  if (t < 50_500) return 0;
  if (t < 56_000) return Math.min(1, (t - 50_500) / 5_500);
  return 1;
}

interface TickOptions {
  /** Stretches with no messages at all. */
  holes?: Stretch[];
  /** Stretches where only a share of messages got through. */
  thin?: { stretch: Stretch; keep: number }[];
  seed: number;
}

/** Message times at `hz`, a little irregular, as a real publisher's are. */
function ticks(
  hz: number,
  fromMs: number,
  toMs: number,
  { holes = [], thin = [], seed }: TickOptions,
): Float64Array {
  const period = 1000 / hz;
  const out: number[] = [];
  let n = 0;
  for (let t = fromMs + noise(seed) * period; t < toMs; n++) {
    const inHole = holes.some((h) => t >= h.startMs && t < h.endMs);
    const thinned = thin.find(
      (s) => t >= s.stretch.startMs && t < s.stretch.endMs,
    );
    const kept = !thinned || noise(seed * 7 + n) < thinned.keep;
    if (!inHole && kept) out.push(Math.round(t * 1000) / 1000);
    t += period * (1 + 0.24 * (noise(seed * 13 + n) - 0.5));
  }
  return Float64Array.from(out);
}

const sampled = (times: Float64Array, f: (t: number, i: number) => number) =>
  Float32Array.from(times, (t, i) => f(t, i));

/** The first run's stretches: where the app held the bridge back, and where the link dropped. */
const HELD_BACK: Stretch = { startMs: 41_200, endMs: 42_040 };
const DISCONNECTED: Stretch = { startMs: 63_400, endMs: 66_150 };

/** Where the front camera stopped sending pictures in the first run. */
export const FRONT_DROPOUT: Stretch = { startMs: 24_800, endMs: 27_100 };

/** Where the app held the bridge back in the first run. */
export const HELD_BACK_STRETCH = HELD_BACK;

/** Where the first run had no connection. */
export const DISCONNECTED_STRETCH = DISCONNECTED;

/** How the second run's own time maps onto the first's when lined up. */
const B_LEAD_MS = 1_500;

const LOG_A: [number, LogLevel, string, string][] = [
  [1_520, "info", "dock", "Undocking"],
  [8_040, "info", "nav2", "Goal accepted: aisle 4, bay 12"],
  [23_480, "info", "nav2", "Goal reached in 15.4 s"],
  [24_610, "warn", "front_camera", "Frame 180 ms late"],
  [24_850, "error", "front_camera", "No frames for 500 ms, restarting driver"],
  [27_180, "info", "front_camera", "Streaming again at 30 fps"],
  [29_520, "info", "arm", "Moving to pre-grasp"],
  [41_230, "warn", "foxglove_bridge", "Send buffer full, dropping messages"],
  [45_020, "info", "arm", "Picking tote 14"],
  [52_180, "warn", "joint_2", "Effort 31.8 N·m above the 30 N·m limit"],
  [52_340, "error", "joint_2", "Stalled, holding position"],
  [53_610, "info", "joint_2", "Moving again"],
  [58_520, "info", "arm", "Tote secured"],
  [63_100, "warn", "wifi", "Signal at -79 dBm"],
  [67_040, "info", "nav2", "Returning to dock"],
  [89_510, "info", "dock", "Docked, charging"],
];

/** A log track: the entries above, and a debug line from the planner every 1.7 s or so. */
function logTrack(
  entries: [number, LogLevel, string, string][],
  durationMs: number,
  holes: Stretch[],
  seed: number,
): TrackData {
  const all = [...entries];
  for (
    let t = 600, n = 0;
    t < durationMs;
    t += 1_500 + noise(seed + n) * 400, n++
  ) {
    all.push([Math.round(t), "debug", "nav2", "Controller tick"]);
  }
  const kept = all
    .filter(([t]) => !holes.some((h) => t >= h.startMs && t < h.endMs))
    .sort((x, y) => x[0] - y[0]);
  const times = Float64Array.from(kept, ([t]) => t);
  return {
    kind: "log",
    times,
    levels: Uint8Array.from(kept, ([, level]) => LEVELS.indexOf(level)),
    entries: kept.map(([, , node, text]) => ({ node, text })),
    // The log is irregular by nature: only a known break or a long silence ends a clip.
    clips: splitIntoClips(times, { minGapMs: 8_000, breaks: holes }),
  };
}

function track(data: Omit<TrackData, "clips">, breaks: Stretch[]): TrackData {
  return { ...data, clips: splitIntoClips(data.times, { breaks }) };
}

/** Builds both recordings and the rows that show them. */
export function makeSession(): Session {
  const aEnd = 90_000;
  const lost = [DISCONNECTED];
  const thin = (keep: number) => [{ stretch: HELD_BACK, keep }];

  const a: Recording = {
    id: "a",
    file: "warehouse-run-14.mcap",
    startOfDayMs: (14 * 60 + 2) * 60_000,
    durationMs: aEnd,
    stretches: [
      { kind: "held-back", ...HELD_BACK },
      { kind: "disconnected", ...DISCONNECTED },
    ],
    leadMs: 0,
    events: [
      { name: "Undock", startMs: 1_500, endMs: 6_000, slot: 5 },
      { name: "Drive to aisle 4", startMs: 8_000, endMs: 23_500, slot: 2 },
      { name: "Pick tote 14", startMs: 45_000, endMs: 58_500, slot: 4 },
      { name: "Return to dock", startMs: 67_000, endMs: 89_500, slot: 5 },
    ],
  };

  const bEnd = 84_000;
  const b: Recording = {
    id: "b",
    file: "warehouse-run-15.mcap",
    startOfDayMs: (14 * 60 + 31) * 60_000 + 12_000,
    durationMs: bEnd,
    stretches: [],
    events: [],
    leadMs: B_LEAD_MS,
  };

  const front = ticks(30, 0, aEnd, {
    holes: [FRONT_DROPOUT, DISCONNECTED],
    thin: thin(0.12),
    seed: 1,
  });
  const wrist = ticks(10, 44_000, 81_000, {
    holes: lost,
    thin: thin(0.2),
    seed: 2,
  });
  const odom = ticks(50, 0, aEnd, { holes: lost, thin: thin(0.6), seed: 3 });
  const imu = ticks(100, 0, aEnd, { holes: lost, thin: thin(0.5), seed: 4 });
  const joints = ticks(100, 0, aEnd, { holes: lost, thin: thin(0.5), seed: 5 });
  const cmd = ticks(20, 0, aEnd, {
    holes: [{ startMs: 29_500, endMs: 33_200 }, DISCONNECTED],
    seed: 6,
  });
  const battery = ticks(1, 0, aEnd, { holes: lost, seed: 7 });
  const points = ticks(10, 0, aEnd, { holes: lost, thin: thin(0.3), seed: 8 });
  const tf = ticks(50, 0, aEnd, { holes: lost, thin: thin(0.2), seed: 9 });
  const diagnostics = ticks(1, 0, aEnd, { holes: lost, seed: 10 });

  const bFront = ticks(30, 0, bEnd, { seed: 21 });
  const bOdom = ticks(50, 0, bEnd, { seed: 23 });
  const bJoints = ticks(100, 0, bEnd, { seed: 25 });

  const SPEED_RANGE = { lo: -0.3, hi: 1.0 };
  const EFFORT_RANGE = { lo: -4, hi: 42 };

  const rows: MockRow[] = [
    {
      id: "a",
      kind: "recording",
      recording: "a",
      name: a.file,
      label: a.file,
      detail: "rover-02",
    },
    {
      id: "a:connection",
      kind: "connection",
      recording: "a",
      name: "Connection",
      label: "Connection",
      detail: "foxglove_bridge",
    },
    {
      id: "a:/camera",
      kind: "group",
      recording: "a",
      name: "/camera",
      label: "/camera",
      detail: "2 topics",
    },
    {
      id: "a:/camera/front/image_raw",
      kind: "camera",
      recording: "a",
      group: "a:/camera",
      name: "/camera/front/image_raw",
      label: "front/image_raw",
      detail: "Image",
      data: track(
        { kind: "camera", times: front, camera: "front", rateHz: 30 },
        lost,
      ),
    },
    {
      id: "a:/camera/wrist/compressed",
      kind: "camera",
      recording: "a",
      group: "a:/camera",
      name: "/camera/wrist/compressed",
      label: "wrist/compressed",
      detail: "CompressedImage",
      data: track(
        { kind: "camera", times: wrist, camera: "wrist", rateHz: 10 },
        lost,
      ),
    },
    {
      id: "a:/odom",
      kind: "numeric",
      recording: "a",
      name: "/odom",
      label: "/odom",
      detail: "twist.linear.x",
      data: track(
        {
          kind: "numeric",
          times: odom,
          values: sampled(
            odom,
            (t, i) => speedAt(t) + 0.03 * (noise(300 + i) - 0.5),
          ),
          slot: 1,
          unit: "m/s",
          decimals: 2,
          ...SPEED_RANGE,
          rateHz: 50,
        },
        lost,
      ),
    },
    {
      id: "a:/imu/data",
      kind: "numeric",
      recording: "a",
      name: "/imu/data",
      label: "/imu/data",
      detail: "angular_velocity.z",
      data: track(
        {
          kind: "numeric",
          times: imu,
          values: sampled(
            imu,
            (t, i) =>
              turnAt(t) +
              (0.05 + 0.2 * Math.abs(speedAt(t))) * (noise(400 + i) - 0.5),
          ),
          slot: 2,
          unit: "rad/s",
          decimals: 2,
          lo: -1.1,
          hi: 1.1,
          rateHz: 100,
        },
        lost,
      ),
    },
    {
      id: "a:/joint_states",
      kind: "numeric",
      recording: "a",
      name: "/joint_states",
      label: "/joint_states",
      detail: "effort[2]",
      data: track(
        {
          kind: "numeric",
          times: joints,
          values: sampled(
            joints,
            (t, i) => effortAt(t, 38.4) + 0.9 * (noise(500 + i) - 0.5),
          ),
          slot: 3,
          unit: "N·m",
          decimals: 1,
          ...EFFORT_RANGE,
          rateHz: 100,
        },
        lost,
      ),
    },
    {
      id: "a:/cmd_vel",
      kind: "numeric",
      recording: "a",
      name: "/cmd_vel",
      label: "/cmd_vel",
      detail: "linear.x",
      data: track(
        {
          kind: "numeric",
          times: cmd,
          values: sampled(
            cmd,
            (t) => Math.round(speedAt(t + 150) / 0.05) * 0.05,
          ),
          slot: 4,
          unit: "m/s",
          decimals: 2,
          ...SPEED_RANGE,
          rateHz: 20,
        },
        lost,
      ),
    },
    {
      id: "a:/battery_state",
      kind: "numeric",
      recording: "a",
      name: "/battery_state",
      label: "/battery_state",
      detail: "voltage",
      data: track(
        {
          kind: "numeric",
          times: battery,
          values: sampled(
            battery,
            (t, i) =>
              24.62 -
              (0.0055 * t) / 1000 -
              (t > 45_000 && t < 58_500 ? 0.12 : 0) +
              0.01 * (noise(600 + i) - 0.5),
          ),
          slot: 5,
          unit: "V",
          decimals: 2,
          lo: 23.95,
          hi: 24.7,
          rateHz: 1,
        },
        lost,
      ),
    },
    {
      id: "a:/rosout",
      kind: "log",
      recording: "a",
      name: "/rosout",
      label: "/rosout",
      detail: "Log",
      data: logTrack(LOG_A, aEnd, lost, 700),
    },
    {
      id: "a:events",
      kind: "events",
      recording: "a",
      name: "Events",
      label: "Events",
      detail: `${a.events.length} marked`,
    },
    {
      id: "a:/points",
      kind: "density",
      recording: "a",
      name: "/points",
      label: "/points",
      detail: "PointCloud2",
      data: track({ kind: "density", times: points, rateHz: 10 }, lost),
    },
    {
      id: "a:/tf",
      kind: "density",
      recording: "a",
      name: "/tf",
      label: "/tf",
      detail: "TFMessage",
      data: track({ kind: "density", times: tf, rateHz: 50 }, lost),
    },
    {
      id: "a:/diagnostics",
      kind: "density",
      recording: "a",
      name: "/diagnostics",
      label: "/diagnostics",
      detail: "DiagnosticArray",
      data: track({ kind: "density", times: diagnostics, rateHz: 1 }, lost),
    },
    {
      id: "b",
      kind: "recording",
      recording: "b",
      name: b.file,
      label: b.file,
      detail: "rover-02",
    },
    {
      id: "b:/camera/front/image_raw",
      kind: "camera",
      recording: "b",
      name: "/camera/front/image_raw",
      label: "/camera/front/image_raw",
      detail: "Image",
      data: track(
        { kind: "camera", times: bFront, camera: "front", rateHz: 30 },
        [],
      ),
    },
    {
      id: "b:/odom",
      kind: "numeric",
      recording: "b",
      name: "/odom",
      label: "/odom",
      detail: "twist.linear.x",
      data: track(
        {
          kind: "numeric",
          times: bOdom,
          values: sampled(
            bOdom,
            (t, i) =>
              0.97 * speedAt(t + B_LEAD_MS) + 0.03 * (noise(800 + i) - 0.5),
          ),
          slot: 1,
          unit: "m/s",
          decimals: 2,
          ...SPEED_RANGE,
          rateHz: 50,
        },
        [],
      ),
    },
    {
      id: "b:/joint_states",
      kind: "numeric",
      recording: "b",
      name: "/joint_states",
      label: "/joint_states",
      detail: "effort[2]",
      data: track(
        {
          kind: "numeric",
          times: bJoints,
          values: sampled(
            bJoints,
            (t, i) =>
              effortAt(t + B_LEAD_MS, 30.9) + 0.9 * (noise(900 + i) - 0.5),
          ),
          slot: 3,
          unit: "N·m",
          decimals: 1,
          ...EFFORT_RANGE,
          rateHz: 100,
        },
        [],
      ),
    },
  ];

  return { a, b, rows, offsetMs: B_LEAD_MS };
}
