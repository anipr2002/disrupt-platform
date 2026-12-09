/**
 * What the panels' cards list, kept apart from React so each rule can be checked
 * without a browser.
 */

/** Foxglove's panels, each of which Disrupt draws, by the name Foxglove gives it. */
export const PANEL_NAMES = [
  "3D",
  "Image",
  "Plot",
  "Raw Messages",
  "Log",
  "Map",
  "Gauge",
  "Indicator",
  "Table",
  "State Transitions",
  "Diagnostics – Detail",
  "Diagnostics – Summary",
  "Teleop",
  "Audio",
  "Publish",
  "Service Call",
  "Parameters",
  "Variable Slider",
  "Transform Tree",
  "Topic Graph",
  "User Scripts",
  "2D Plot",
  "Markdown",
  "Data Source Info",
  "Playback Performance",
] as const;

/**
 * `items` dealt into `rows` rows in turn, the first to the first row, the second to
 * the second, and so on, so each row holds a mix and none runs much longer.
 */
export function dealRows<T>(items: readonly T[], rows: number): T[][] {
  const out: T[][] = Array.from({ length: Math.max(1, rows) }, () => []);
  items.forEach((item, i) => {
    out[i % out.length]?.push(item);
  });
  return out;
}

/** A line of an endless log: where it falls in the stream, and which lap it is on. */
export interface LogEntry<T> {
  /** Its place in the stream, counting from the first line of the first lap. */
  index: number;
  /** How many times the log has gone round before it. */
  lap: number;
  line: T;
}

/**
 * The `rows` lines of a log that goes round for ever, ending just before `end`: the
 * newest last. Line `index` is `lines[index % lines.length]` on lap
 * `floor(index / lines.length)`, so the stream runs on past the last line without a
 * break, and a window that reaches back before the first lap starts from line 0.
 */
export function logWindow<T>(
  lines: readonly T[],
  end: number,
  rows: number,
): LogEntry<T>[] {
  const n = lines.length;
  if (n === 0) return [];
  const out: LogEntry<T>[] = [];
  for (let index = Math.max(0, end - rows); index < end; index++) {
    const line = lines[index % n];
    if (line !== undefined)
      out.push({ index, lap: Math.floor(index / n), line });
  }
  return out;
}

/** Seconds from a clock reading such as `01:53:22.500`, or 0 when it is not one. */
export function clockSeconds(text: string): number {
  const [h, m, s] = text.split(":").map(Number);
  if (h === undefined || m === undefined || s === undefined) return 0;
  const total = h * 3600 + m * 60 + s;
  return Number.isFinite(total) ? total : 0;
}

/**
 * How long, in ms, the card waits before each line of `times` (seconds, in order)
 * arrives after the one before: the log's own gaps, `speed` times faster, held between
 * `min` and `max` so a burst still reads as two lines and a lull never stalls. The
 * first line's wait is from the last, `lap` seconds after the first, since the log goes
 * round.
 */
export function logPace(
  times: readonly number[],
  lap: number,
  { speed = 4, min = 450, max = 1600 } = {},
): number[] {
  return times.map((time, i) => {
    const before =
      i === 0 ? (times[times.length - 1] ?? 0) - lap : times[i - 1];
    const gap = (time - (before ?? time)) * 1000;
    return Math.round(Math.min(max, Math.max(min, gap / speed)));
  });
}

/** A field of a message tree: how deep it sits, its name, and whether it has a value. */
export interface TreeField {
  depth: number;
  key: string;
  leaf: boolean;
}

/**
 * How wide, in characters, the name column of each field is, so the values of
 * siblings start in one column: the longest name among the leaves that share a
 * parent. A field with no value of its own takes its name's width.
 */
export function keyColumns(fields: readonly TreeField[]): number[] {
  const widths = fields.map((field) => field.key.length);
  fields.forEach((field, i) => {
    if (!field.leaf) return;
    let widest = 0;
    for (let j = i; j >= 0; j--) {
      const other = fields[j];
      if (!other || other.depth < field.depth) break;
      if (other.depth === field.depth && other.leaf)
        widest = Math.max(widest, other.key.length);
    }
    for (let j = i + 1; j < fields.length; j++) {
      const other = fields[j];
      if (!other || other.depth < field.depth) break;
      if (other.depth === field.depth && other.leaf)
        widest = Math.max(widest, other.key.length);
    }
    widths[i] = widest;
  });
  return widths;
}
