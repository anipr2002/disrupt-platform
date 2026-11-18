/**
 * Rules for tuning a motor's control loop: reading typed gains, the words for a step's
 * measures, which runs are kept to compare, and the scales of the chart they are laid
 * over each other on. Kept free of React so they can be tested.
 */

import type { Gains, MachineSampling, StepRun } from "@/lib/datalink/client";
import { SERIES_COLORS } from "./palette";

/** Whether Disrupt's sampler on the machine reads `motor`. */
export function isSampled(
  sampling: MachineSampling | null,
  motor: string,
): boolean {
  return sampling?.components.includes(motor) ?? false;
}

/**
 * How the tuned motor's position reaches this app, which decides how finely a step
 * can be measured: sampled on the machine and timed there, or read by this app and
 * timed here.
 */
export function readingWords(
  sampling: MachineSampling | null,
  motor: string,
): string {
  if (sampling && isSampled(sampling, motor)) {
    const rate = sampling.rateHz.toLocaleString("en-US");
    return `Sampled on the machine ${rate} times a second, and timed there.`;
  }
  return "Read by this app 50 times a second, and timed here, which blurs a rise faster than about 0.1 s.";
}

/** How many runs are kept to compare, newest first. */
export const RUNS_KEPT = 4;

/** A step run with the gains it was run with, and its colour on the chart. */
export interface Run {
  /** Counts up from 1 across the session, so a run keeps its number. */
  number: number;
  gains: Gains;
  run: StepRun;
  /** Fixed when the run is made, so it keeps its colour as others come and go. */
  color: string;
}

/** `runs` with a new run in front, keeping the newest `RUNS_KEPT`. */
export function withRun(
  runs: readonly Run[],
  gains: Gains,
  run: StepRun,
): Run[] {
  const number = (runs[0]?.number ?? 0) + 1;
  const color = SERIES_COLORS[(number - 1) % SERIES_COLORS.length];
  return [{ number, gains, run, color }, ...runs].slice(0, RUNS_KEPT);
}

/** A gain as typed, or null when it is not a number of zero or more. */
export function parseGain(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const value = Number(trimmed);
  return Number.isFinite(value) && value >= 0 ? value : null;
}

/** Gains as typed, or null when any is not a gain. */
export function parseGains(text: {
  p: string;
  i: string;
  d: string;
}): Gains | null {
  const p = parseGain(text.p);
  const i = parseGain(text.i);
  const d = parseGain(text.d);
  return p === null || i === null || d === null ? null : { p, i, d };
}

export function sameGains(a: Gains, b: Gains): boolean {
  return a.p === b.p && a.i === b.i && a.d === b.d;
}

/** A gain as it was typed or read, without a trail of float digits. */
export function gainText(value: number): string {
  return String(Number(value.toPrecision(6)));
}

/** The minus sign people read, not a hyphen. */
const MINUS = "−";

function signed(value: number, digits: number): string {
  const text = Math.abs(value).toFixed(digits);
  return value < 0 && Number(text) !== 0 ? `${MINUS}${text}` : text;
}

/** A step's measures as read off the panel, in the units their headings give. */
export interface MeasureTexts {
  /** Milliseconds. */
  rise: string;
  /** Percent of the target. */
  overshoot: string;
  /** Milliseconds. */
  settling: string;
  /** Revolutions a minute. */
  steadyError: string;
}

/**
 * The numbers for a run's measures: whole milliseconds, overshoot to a tenth of a
 * percent, steady error to a hundredth of a revolution a minute. A measure that does
 * not exist is a dash: it never rose to 90 % or never settled.
 */
export function measureTexts(run: StepRun): MeasureTexts {
  return {
    rise: run.riseMs === null ? "–" : String(Math.round(run.riseMs)),
    overshoot: (run.overshoot * 100).toFixed(1),
    settling:
      run.settlingMs === null ? "–" : String(Math.round(run.settlingMs)),
    steadyError: run.steadyError === null ? "–" : signed(run.steadyError, 2),
  };
}

/** Where a chart's data maps onto its drawing, in drawing units. */
export interface Scales {
  x: (ms: number) => number;
  y: (rpm: number) => number;
  /** The ends of each axis, in milliseconds and revolutions a minute. */
  ms: [number, number];
  rpm: [number, number];
}

/**
 * Scales for laying `runs` over each other in a `width` by `height` drawing: time
 * from the earliest speed to the latest, speed from zero (or the lowest speed) to a
 * tenth past the highest of the speeds and targets.
 */
export function chartScales(
  runs: readonly StepRun[],
  width: number,
  height: number,
): Scales {
  const speeds = runs.flatMap((r) => r.speeds);
  const times = speeds.map(([ms]) => ms);
  const values = [
    ...speeds.map(([, rpm]) => rpm),
    ...runs.map((r) => r.target),
  ];
  const t0 = times.length > 0 ? Math.min(...times) : 0;
  const t1 = times.length > 0 ? Math.max(...times) : 1;
  const low = Math.min(0, ...values);
  const high = Math.max(0, ...values);
  const span = high - low || 1;
  const rpm: [number, number] = [low, high + span * 0.1];
  const ms: [number, number] = [t0, t1 > t0 ? t1 : t0 + 1];
  return {
    ms,
    rpm,
    x: (t) => ((t - ms[0]) / (ms[1] - ms[0])) * width,
    y: (v) => height - ((v - rpm[0]) / (rpm[1] - rpm[0])) * height,
  };
}

/** An SVG path through `speeds` on `scales`, to a hundredth of a unit. */
export function pathOf(
  speeds: readonly [number, number][],
  scales: Scales,
): string {
  return speeds
    .map(
      ([ms, rpm], i) =>
        `${i === 0 ? "M" : "L"}${scales.x(ms).toFixed(2)} ${scales.y(rpm).toFixed(2)}`,
    )
    .join(" ");
}
