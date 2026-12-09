/**
 * The rules behind the cards of "Run what Foxglove charges for": the requests that
 * open a recording on the platform, the clock on a move put to the person, and the
 * platform's list narrowed to one device.
 */

/** One request made to open a recording on the platform, as a browser's network tab lists it. */
export interface RangeRequest {
  /** What it reads. */
  what: string;
  /** Where in the file, in megabytes from its start. */
  from: number;
  to: number;
  /** Byte ranges it asks for at once (`multipart/byteranges`). */
  ranges: number;
  /** Megabytes it brought back. */
  megabytes: number;
  /** When it left and when its last byte came, in seconds from opening. */
  start: number;
  end: number;
}

/**
 * The requests that open a 1 GB MCAP on the platform: its summary from the end of the
 * file, which says where every chunk's message index is, then those indexes, a stretch
 * of the file to a request, several ranges at once.
 */
export const OPENING: readonly RangeRequest[] = [
  {
    what: "Summary",
    from: 999.69,
    to: 1000,
    ranges: 1,
    megabytes: 0.31,
    start: 0,
    end: 0.19,
  },
  {
    what: "Indexes",
    from: 0,
    to: 143,
    ranges: 31,
    megabytes: 0.18,
    start: 0.21,
    end: 0.44,
  },
  {
    what: "Indexes",
    from: 143,
    to: 286,
    ranges: 31,
    megabytes: 0.18,
    start: 0.23,
    end: 0.49,
  },
  {
    what: "Indexes",
    from: 286,
    to: 429,
    ranges: 31,
    megabytes: 0.18,
    start: 0.26,
    end: 0.55,
  },
  {
    what: "Indexes",
    from: 429,
    to: 572,
    ranges: 31,
    megabytes: 0.18,
    start: 0.3,
    end: 0.61,
  },
  {
    what: "Indexes",
    from: 572,
    to: 715,
    ranges: 31,
    megabytes: 0.18,
    start: 0.36,
    end: 0.67,
  },
  {
    what: "Indexes",
    from: 715,
    to: 858,
    ranges: 31,
    megabytes: 0.18,
    start: 0.41,
    end: 0.72,
  },
  {
    what: "Indexes",
    from: 858,
    to: 999.69,
    ranges: 30,
    megabytes: 0.18,
    start: 0.47,
    end: 0.77,
  },
];

/** Megabytes back once the first `done` requests of `requests` have come back. */
export function readAfter(
  done: number,
  requests: readonly RangeRequest[] = OPENING,
): number {
  const total = requests
    .slice(0, Math.max(0, done))
    .reduce((sum, request) => sum + request.megabytes, 0);
  return Math.round(total * 100) / 100;
}

/** Where `seconds` falls across a waterfall `width` wide that shows `span` seconds. */
export function waterfallAt(
  seconds: number,
  span: number,
  width: number,
): number {
  if (span <= 0) return 0;
  return (Math.min(span, Math.max(0, seconds)) / span) * width;
}

/** Seconds left as minutes and seconds, `m:ss`, never below 0:00. */
export function clock(seconds: number): string {
  const whole = Math.max(0, Math.ceil(seconds));
  const minutes = Math.floor(whole / 60);
  const rest = whole % 60;
  return `${minutes}:${String(rest).padStart(2, "0")}`;
}

/** Whether a recording of `device` is shown when `chosen` is picked (null: every one). */
export function shownFor(device: string, chosen: string | null): boolean {
  return chosen === null || chosen === device;
}
