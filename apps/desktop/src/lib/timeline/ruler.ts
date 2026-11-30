/**
 * Where the ruler puts its ticks and what its labels say. Labels are times of day on
 * round steps that change with the zoom: hours and minutes far out, seconds closer,
 * milliseconds closest. Small ticks divide the space between two labels evenly.
 */

/** A labelled tick. */
export interface Tick {
  /** Pixels across the track area. */
  x: number;
  label: string;
}

/** Steps between labels that read naturally, in milliseconds. */
const STEPS = [
  1, 2, 5, 10, 20, 50, 100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000,
  30_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000, 3_600_000,
];

const pad = (value: number, width: number) =>
  String(value).padStart(width, "0");

/** A time of day written as finely as a step of `stepMs` needs. */
export function tickLabel(msOfDay: number, stepMs: number): string {
  const day = 86_400_000;
  const ms = ((Math.round(msOfDay) % day) + day) % day;
  const hours = Math.floor(ms / 3_600_000);
  const minutes = Math.floor(ms / 60_000) % 60;
  let text = `${pad(hours, 2)}:${pad(minutes, 2)}`;
  if (stepMs < 60_000) text += `:${pad(Math.floor(ms / 1000) % 60, 2)}`;
  if (stepMs < 1_000) text += `.${pad(ms % 1000, 3)}`;
  return text;
}

/** How many small ticks each step between labels is split into. */
function parts(stepMs: number): number {
  const leading = stepMs / 10 ** Math.floor(Math.log10(stepMs));
  return leading === 2 ? 4 : leading === 1.5 || leading === 3 ? 3 : 5;
}

/**
 * The ruler's ticks for a view starting `startMs` (from the session's start) and
 * `spanMs` long, across `width` pixels. `dayOffsetMs` is the time of day at the
 * session's start. Labels are at least `spacing` pixels apart.
 */
export function rulerTicks(
  startMs: number,
  spanMs: number,
  width: number,
  dayOffsetMs: number,
  spacing = 110,
): { stepMs: number; major: Tick[]; minor: number[] } {
  const msPerPx = spanMs / width;
  const stepMs =
    STEPS.find((step) => step / msPerPx >= spacing) ?? STEPS[STEPS.length - 1];
  const minorMs = stepMs / parts(stepMs);
  const xOf = (msOfDay: number) => (msOfDay - dayOffsetMs - startMs) / msPerPx;

  const from = dayOffsetMs + startMs;
  const to = from + spanMs;
  const major: Tick[] = [];
  for (let t = Math.ceil(from / stepMs) * stepMs; t <= to; t += stepMs) {
    major.push({ x: xOf(t), label: tickLabel(t, stepMs) });
  }
  const minor: number[] = [];
  for (let k = Math.ceil(from / minorMs); k * minorMs <= to; k++) {
    minor.push(xOf(k * minorMs));
  }
  return { stepMs, major, minor };
}
