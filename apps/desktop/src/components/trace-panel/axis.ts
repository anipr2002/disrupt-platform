/**
 * Chooses where the time axis puts its ticks and what they say.
 *
 * Plain arithmetic: the caller says what offset from UTC the viewer is at, so the
 * same input gives the same output on any computer.
 */

export interface Tick {
  /** Position across the plot, 0 at the left and below 1. */
  x: number;
  /** Time of day where the viewer is. */
  label: string;
}

const MICROSECOND = 1e3;
const MILLISECOND = 1e6;
const SECOND = 1e9;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** Gaps between ticks that read naturally, smallest first. */
const STEPS: number[] = [
  // 1, 2 and 5 at every size from a nanosecond up to half a second.
  ...Array.from({ length: 9 }, (_, power) =>
    [1, 2, 5].map((digit) => digit * 10 ** power),
  ).flat(),
  ...[1, 2, 5, 10, 15, 30].map((seconds) => seconds * SECOND),
  ...[1, 2, 5, 10, 15, 30].map((minutes) => minutes * MINUTE),
  ...[1, 2, 3, 6, 12].map((hours) => hours * HOUR),
  DAY,
];

const two = (value: bigint) => value.toString().padStart(2, "0");

/** The time of day `localNs` falls on, written as finely as `stepNs` needs. */
function timeOfDay(localNs: bigint, stepNs: number): string {
  const day = BigInt(DAY);
  const inDay = ((localNs % day) + day) % day;
  const hours = inDay / BigInt(HOUR);
  const minutes = (inDay / BigInt(MINUTE)) % BigInt(60);
  const seconds = (inDay / BigInt(SECOND)) % BigInt(60);
  const nanos = (inDay % BigInt(SECOND)).toString().padStart(9, "0");

  let text = `${two(hours)}:${two(minutes)}`;
  if (stepNs < MINUTE) text += `:${two(seconds)}`;
  if (stepNs < SECOND) {
    const digits = stepNs >= MILLISECOND ? 3 : stepNs >= MICROSECOND ? 6 : 9;
    text += `.${nanos.slice(0, digits)}`;
  }
  return text;
}

/**
 * The time of day at `tNs` where the viewer is, as finely as one pixel spanning
 * `resolutionNs` can place it, and never coarser than the millisecond.
 */
export function clockTime(
  tNs: bigint,
  resolutionNs: number,
  utcOffsetNs: number,
): string {
  const local = tNs + BigInt(Math.round(utcOffsetNs));
  return timeOfDay(local, Math.min(resolutionNs, MILLISECOND));
}

/**
 * At most `maxTicks` ticks for the window `[t0Ns, t1Ns)`, on round times of day.
 *
 * `utcOffsetNs` is how far ahead of UTC the viewer is. It decides both what the labels
 * say and where the ticks fall: someone five and a half hours ahead of UTC gets hour
 * ticks on their own whole hours.
 */
export function timeTicks(
  t0Ns: bigint,
  t1Ns: bigint,
  maxTicks: number,
  utcOffsetNs: number,
): Tick[] {
  const span = Number(t1Ns - t0Ns);
  if (span <= 0 || maxTicks < 1) return [];
  const stepNs =
    STEPS.find((step) => span / step <= maxTicks) ?? STEPS[STEPS.length - 1];

  const step = BigInt(stepNs);
  const offset = BigInt(Math.round(utcOffsetNs));
  // The first round local time at or after the start of the window.
  const firstLocal = ((t0Ns + offset + step - BigInt(1)) / step) * step;

  const ticks: Tick[] = [];
  for (let local = firstLocal; local - offset < t1Ns; local += step) {
    if (ticks.length === maxTicks) break;
    ticks.push({
      x: Number(local - offset - t0Ns) / span,
      label: timeOfDay(local, stepNs),
    });
  }
  return ticks;
}
