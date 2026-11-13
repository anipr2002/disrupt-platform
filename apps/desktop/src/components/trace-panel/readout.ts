/**
 * Rules for reading numbers off the plots: which stretch of time is under the
 * pointer, and how readings from the engine are written.
 *
 * Readings come from the engine's stored samples at full precision (see
 * `DataLink.read`), not from the `f32` values a frame carries for drawing.
 */

import type { Reading } from "@/lib/datalink/client";

/** The time a fraction of the way across the window `[t0Ns, t1Ns)`. */
export function timeAt(t0Ns: bigint, t1Ns: bigint, fraction: number): bigint {
  // A window's length in nanoseconds fits a double exactly for over a hundred days.
  return t0Ns + BigInt(Math.round(Number(t1Ns - t0Ns) * fraction));
}

/** How far across the window `[t0Ns, t1Ns)` a time is: 0 at its start, 1 at its end. */
export function fractionAt(t0Ns: bigint, t1Ns: bigint, tNs: bigint): number {
  return Number(tNs - t0Ns) / Number(t1Ns - t0Ns);
}

/**
 * The stretch of time drawn in one column of pixels, both ends included, when the
 * window is `columns` pixels wide. Neighbouring columns meet with no time between
 * them, the same way the engine divides a window into buckets.
 */
export function columnAt(
  t0Ns: bigint,
  t1Ns: bigint,
  columns: number,
  fraction: number,
): { t0Ns: bigint; t1Ns: bigint } {
  const column = Math.min(
    Math.max(Math.floor(fraction * columns), 0),
    columns - 1,
  );
  const span = t1Ns - t0Ns;
  const count = BigInt(columns);
  const start = t0Ns + (span * BigInt(column)) / count;
  const end = t0Ns + (span * BigInt(column + 1)) / count - BigInt(1);
  return { t0Ns: start, t1Ns: end < start ? start : end };
}

const PLAIN = new Intl.NumberFormat("en-US", {
  minimumSignificantDigits: 6,
  maximumSignificantDigits: 6,
});
const SIGNED = new Intl.NumberFormat("en-US", {
  minimumSignificantDigits: 6,
  maximumSignificantDigits: 6,
  signDisplay: "exceptZero",
});
const SCIENTIFIC = new Intl.NumberFormat("en-US", {
  notation: "scientific",
  minimumSignificantDigits: 6,
  maximumSignificantDigits: 6,
});
const COUNT = new Intl.NumberFormat("en-US");

/**
 * A value to six significant figures. Always six, so a column of readings keeps its
 * width and says how precise it is; very large and very small values get an exponent.
 */
export function formatNumber(value: number, signed = false): string {
  const size = Math.abs(value);
  if (size >= 1e7 || (size > 0 && size < 1e-4)) {
    return (signed && value > 0 ? "+" : "") + SCIENTIFIC.format(value);
  }
  return (signed ? SIGNED : PLAIN).format(value);
}

/** A length of time, in the largest unit that keeps it at one or more. */
export function formatDuration(ns: bigint): string {
  const size = ns < BigInt(0) ? -ns : ns;
  const units: [number, string][] = [
    [1e9, "s"],
    [1e6, "ms"],
    [1e3, "µs"],
  ];
  for (const [unit, name] of units) {
    if (size >= BigInt(unit)) {
      return `${formatNumber(Number(ns) / unit)} ${name}`;
    }
  }
  return `${ns} ns`;
}

/** What stands between the two ends of a range in a reading. */
export const RANGE_WORD = " to ";

/** A sample's value, or "gap" where nothing was measured. */
function sampleText(sample: Reading["atEnd"]): string {
  if (!sample) return "";
  return Number.isNaN(sample.value) ? "gap" : formatNumber(sample.value);
}

/**
 * What a signal reads in one column of pixels, given a reading of that column.
 *
 * Where the column holds several different values, a single number would hide the
 * rest, so it gives their range. Otherwise it gives the newest value at or before the
 * column's end, which also holds the last value across a column with no samples.
 */
export function describeAt(reading: Reading): string {
  const summary = reading.summary;
  if (summary && summary.count > 1 && summary.min !== summary.max) {
    return `${formatNumber(summary.min)}${RANGE_WORD}${formatNumber(summary.max)}`;
  }
  return sampleText(reading.atEnd);
}

/** One signal's line in a measurement, every part written out. */
export interface MeasuredRow {
  start: string;
  end: string;
  /** End minus start, with its sign. */
  change: string;
  min: string;
  max: string;
  mean: string;
  /** How many samples were taken from start to end, gaps not counted. */
  count: string;
  /** Which way the value went from start to end, or null when that is unknown. */
  direction: "up" | "down" | "flat" | null;
}

/** Writes out what one signal did between the two ends of a measurement. */
export function measure(reading: Reading): MeasuredRow {
  const { atStart, atEnd, summary } = reading;
  const delta =
    atStart && atEnd && !Number.isNaN(atStart.value + atEnd.value)
      ? atEnd.value - atStart.value
      : null;
  const change = delta === null ? "" : formatNumber(delta, true);
  return {
    start: sampleText(atStart),
    end: sampleText(atEnd),
    change,
    min: summary ? formatNumber(summary.min) : "",
    max: summary ? formatNumber(summary.max) : "",
    mean: summary ? formatNumber(summary.mean) : "",
    count: COUNT.format(summary?.count ?? 0),
    direction:
      delta === null ? null : delta > 0 ? "up" : delta < 0 ? "down" : "flat",
  };
}

/**
 * The sample count every signal shares, or null when they differ or one is not read
 * yet. Signals sampled together have the same count, and saying it once is quieter
 * than repeating it under each.
 */
export function sharedCount(rows: (MeasuredRow | null)[]): string | null {
  const first = rows[0];
  if (!first) return null;
  return rows.every((row) => row?.count === first.count) ? first.count : null;
}

/**
 * Characters kept for each number in a legend reading: the longest that six
 * significant figures make, which is a value just above 0.0001 (`-0.000123457`).
 * Values cross zero all the time, so those are common, not rare. Only exponents of
 * three digits (`1.23457E-100`) are longer.
 */
const READING_ROOM = 12;

/** Where a legend reading goes, and how much room it keeps. */
export interface PlacedReading {
  /** The value, or the low end of a range. */
  low: string;
  /** The high end of a range, or null for a single value. */
  high: string | null;
  /** Characters each number's slot holds. */
  width: number;
}

/**
 * Lays a reading out in slots of a fixed size, so the legend does not move as values
 * change.
 *
 * Numbers are in a mono face, so every character is the same width already; what
 * changes is how many there are (a minus sign, digits before the point, a range in
 * place of one value). So both numbers of a range always have a slot, even while a
 * single value is shown, and each slot holds `READING_ROOM` characters, or the
 * longest number this reading has shown (`widest`) if that was longer. It only ever
 * widens, for values rarer than the room allows.
 */
export function placeReading(text: string, widest: number): PlacedReading {
  const at = text.indexOf(RANGE_WORD);
  const low = at < 0 ? text : text.slice(0, at);
  const high = at < 0 ? null : text.slice(at + RANGE_WORD.length);
  return {
    low,
    high,
    width: Math.max(READING_ROOM, widest, low.length, high?.length ?? 0),
  };
}
