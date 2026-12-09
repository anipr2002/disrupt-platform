/**
 * The made-up readings the sources' cards show: a topic's rate as a live list shows
 * it, a log time to the nanosecond, and a rover's wheel speed in two runs compared.
 * Kept apart from React so each rule can be checked without a browser.
 */

import { wave } from "./signals";

/** A topic's rate as the topic list shows it: steady, never quite the nominal figure. */
export function topicRate(nominal: number, seed: number, t: number): string {
  const jitter = 1 + 0.006 * wave(seed + 11, t * 0.8);
  return (nominal * jitter).toFixed(1);
}

/**
 * A log time `t` seconds after `start` (whole seconds and nanoseconds), written as
 * seconds and nine digits of nanoseconds, as Raw Messages and the playback bar show it.
 */
export function logStamp(
  start: { sec: number; nsec: number },
  t: number,
): string {
  const total = start.nsec + Math.round(Math.max(0, t) * 1e9);
  const sec = start.sec + Math.floor(total / 1e9);
  const nsec = total % 1e9;
  return `${sec}.${String(nsec).padStart(9, "0")}`;
}

/** Where a run's motor driver limits the wheels, in seconds from its start. */
export const LIMITED = { from: 6.2, to: 7.9 } as const;

/**
 * A rover's left wheel speed in m/s, `t` seconds into a run: cruising about 2.45 with
 * a little ripple, held under 1 while its motor driver limits it. `lead` moves the
 * limit earlier, as in a second run that met it sooner.
 */
export function wheelSpeed(t: number, lead = 0): number {
  const from = LIMITED.from - lead;
  const to = LIMITED.to - lead;
  const cruise = 2.45 + 0.07 * wave(lead ? 9 : 4, t * 1.3);
  if (t < from || t > to) return cruise;
  return 0.86 + 0.02 * wave(2, t * 4);
}

/** `count` samples of `f` from `from` to `to` seconds, both ends included. */
export function sample(
  f: (t: number) => number,
  from: number,
  to: number,
  count: number,
): [number, number][] {
  const step = count > 1 ? (to - from) / (count - 1) : 0;
  return Array.from({ length: Math.max(0, count) }, (_, i) => {
    const t = from + i * step;
    return [t, f(t)];
  });
}

/** A number in [0, 1) that is the same for the same two inputs, on every visit. */
function scatter(a: number, b: number): number {
  const x = Math.sin(a * 12.9898 + b * 78.233) * 43758.5453;
  return x - Math.floor(x);
}

/**
 * How long ago, in seconds, each message of a topic sent at `rate` Hz arrived, for the
 * messages of the last `window` seconds at time `t`. Each arrives near its turn, early
 * or late by up to a tenth of its period, so a steady topic reads as steady but not
 * as a metronome. A message keeps its time, so the strip it is drawn on slides.
 */
export function arrivals(
  rate: number,
  seed: number,
  t: number,
  window: number,
): number[] {
  if (rate <= 0 || window <= 0) return [];
  const period = 1 / rate;
  const first = Math.floor((t - window) * rate) - 1;
  const last = Math.ceil(t * rate) + 1;
  const ages: number[] = [];
  for (let k = first; k <= last; k++) {
    const at = k * period + (scatter(k, seed) - 0.5) * 0.2 * period;
    const age = t - at;
    if (age >= 0 && age < window) ages.push(age);
  }
  return ages;
}

/**
 * The first `count` bytes of a made-up message on `topic`, as rosbridge's `cbor-raw`
 * hands them over: CDR's little-endian encapsulation header, then the fields, with the
 * zeros of small integers and padding that real messages are full of.
 */
export function messageBytes(topic: string, count: number): number[] {
  let seed = 0;
  for (const char of topic) seed = (seed * 31 + char.charCodeAt(0)) % 9973;
  const header = [0, 1, 0, 0];
  return Array.from({ length: Math.max(0, count) }, (_, i) => {
    if (i < header.length) return header[i] ?? 0;
    const r = scatter(i, seed);
    return r < 0.38 ? 0 : Math.floor(scatter(seed, i) * 256);
  });
}

/** A byte as two lowercase hex digits, as a hex dump writes it. */
export function hex(byte: number): string {
  return byte.toString(16).padStart(2, "0");
}

/**
 * The places of a number that rolls into view: each digit's position in a column of
 * 0 to 9, and every other character (a point, a comma) left as it is. Until `shown`,
 * every digit sits at 0, ready to roll.
 */
export function rollTo(
  text: string,
  shown = true,
): { char: string; digit: number | null }[] {
  return Array.from(text, (char) =>
    /\d/.test(char)
      ? { char, digit: shown ? Number(char) : 0 }
      : { char, digit: null },
  );
}

/** How far the bridge the start card shows has got: not started, on its way, listening. */
export type StartPhase = "idle" | "starting" | "running";

/** The way the start card's pointer presses, as the engine names it once pressed. */
export const STARTED_WAY = "Docker, ROS 2 Jazzy beside talker";

/** Where a bridge started from the app listens: loopback, so no network sees it. */
export const STARTED_URL = "ws://localhost:8765";

/**
 * The one line under "Start foxglove_bridge yourself", as the app's `launchSummary`
 * says it: every place that could start one while nothing runs, then how the one
 * started is getting on.
 */
export function startSummary(phase: StartPhase): string {
  switch (phase) {
    case "idle":
      return "ROS 2 Jazzy here · 1 ROS container in Docker, OrbStack · a new container on pi@robot.local";
    case "starting":
      return `Starting on ${STARTED_WAY}`;
    case "running":
      return `Runs on ${STARTED_WAY}, at ${STARTED_URL}`;
  }
}

/**
 * The pressed way's button and the words under it, as the app's `wayLine` says them
 * for foxglove_bridge.
 */
export function startLine(phase: StartPhase): {
  action: "Start" | "Stop";
  words: string | null;
} {
  switch (phase) {
    case "idle":
      return { action: "Start", words: null };
    case "starting":
      return { action: "Stop", words: "Starting foxglove_bridge" };
    case "running":
      return {
        action: "Stop",
        words: `Runs at ${STARTED_URL}. It stops when Disrupt quits.`,
      };
  }
}
