/**
 * How the timeline writes times and amounts. Every number keeps its count of
 * characters as it changes, so in the mono face nothing beside it moves.
 */

const pad = (value: number, width: number) =>
  String(value).padStart(width, "0");

/** A time of day to the millisecond, from milliseconds since midnight: `14:02:31.204`. */
export function clock(msOfDay: number): string {
  const day = 86_400_000;
  const ms = ((Math.round(msOfDay) % day) + day) % day;
  const hours = Math.floor(ms / 3_600_000);
  const minutes = Math.floor(ms / 60_000) % 60;
  const seconds = Math.floor(ms / 1000) % 60;
  return `${pad(hours, 2)}:${pad(minutes, 2)}:${pad(seconds, 2)}.${pad(ms % 1000, 3)}`;
}

/** How far into a recording, to the millisecond: `0:31.204`, `12:05.000`. */
export function elapsed(ms: number): string {
  const whole = Math.max(0, Math.round(ms));
  const minutes = Math.floor(whole / 60_000);
  const seconds = Math.floor(whole / 1000) % 60;
  return `${minutes}:${pad(seconds, 2)}.${pad(whole % 1000, 3)}`;
}

/** A length of time in seconds to the millisecond: `2.340 s`. */
export function seconds(ms: number): string {
  return `${(Math.round(ms) / 1000).toFixed(3)} s`;
}

/** An offset in seconds with its sign always shown: `+1.500 s`, `-0.250 s`. */
export function offset(ms: number): string {
  const rounded = Math.round(ms);
  return `${rounded < 0 ? "-" : "+"}${seconds(Math.abs(rounded))}`;
}

/** A playback speed: `1×`, `0.5×`, `0.01×`. */
export function speed(rate: number): string {
  return `${rate}×`;
}

/**
 * A reading, written to `decimals` places and padded at the front to `width`
 * characters, so its digits stay put as it changes.
 */
export function reading(
  value: number,
  decimals: number,
  width: number,
): string {
  // Rounding can leave "-0.00", which reads as a value below zero.
  const text = value.toFixed(decimals).replace(/^-(0\.?0*)$/, "$1");
  return text.padStart(width, " ");
}
