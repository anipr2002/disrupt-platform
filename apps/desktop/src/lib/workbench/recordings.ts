/**
 * Rules for showing recordings: what each is called, how long and how big it is, and
 * the clock beside a recording being made. Kept free of React so they can be tested.
 */

import type { RecordingFile } from "@/lib/datalink/client";

const NS_PER_S = 1_000_000_000n;

/**
 * How long a recording ran, exactly to the second: `42 s`, `4 min 05 s`,
 * `1 h 02 min 09 s`.
 */
export function durationText(ns: bigint): string {
  const total = ns < 0n ? 0n : ns / NS_PER_S;
  const h = total / 3600n;
  const min = (total % 3600n) / 60n;
  const s = total % 60n;
  const two = (n: bigint) => n.toString().padStart(2, "0");
  if (h > 0n) return `${h} h ${two(min)} min ${two(s)} s`;
  if (min > 0n) return `${min} min ${two(s)} s`;
  return `${s} s`;
}

/** A file's size in decimal units, to three figures: `512 B`, `48.2 MB`, `1.30 GB`. */
export function sizeText(bytes: number): string {
  const units = ["B", "kB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  if (unit === 0) return `${Math.round(value)} B`;
  const figures = value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(figures)} ${units[unit]}`;
}

/**
 * Time since a recording started, as a clock that always shows hours: `0:00:42`,
 * `1:02:03`. Always the same width for ten hours, so it never moves what is beside it.
 */
export function elapsedText(startedNs: bigint, nowMs: number): string {
  const nowNs = BigInt(Math.floor(nowMs)) * 1_000_000n;
  const total = nowNs > startedNs ? (nowNs - startedNs) / NS_PER_S : 0n;
  const h = total / 3600n;
  const min = (total % 3600n) / 60n;
  const s = total % 60n;
  const two = (n: bigint) => n.toString().padStart(2, "0");
  return `${h}:${two(min)}:${two(s)}`;
}

/** A moment as people read it here: `17 Nov, 14:05:09`, on this computer's clock. */
export function whenText(ns: bigint, timeZone?: string): string {
  return momentText(new Date(Number(ns / 1_000_000n)), true, timeZone);
}

/**
 * `17 Nov, 14:05`, with `:09` when `seconds`. Put together from its parts, because
 * browsers word the whole differently (WebKit says `17 Nov at 14:05`).
 */
function momentText(date: Date, seconds: boolean, timeZone?: string): string {
  const parts = new Intl.DateTimeFormat("en-GB", {
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
    second: seconds ? "2-digit" : undefined,
    hourCycle: "h23",
    timeZone,
  }).formatToParts(date);
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((p) => p.type === type)?.value ?? "";
  const clock = seconds
    ? `${part("hour")}:${part("minute")}:${part("second")}`
    : `${part("hour")}:${part("minute")}`;
  return `${part("day")} ${part("month")}, ${clock}`;
}

/**
 * What a recording is called in a list: the name the operator gave a kept one, or
 * when it started for one made on its own, whose file name is only that time.
 */
export function recordingTitle(file: RecordingFile, timeZone?: string): string {
  if (file.kept || file.t0Ns === null) return file.name;
  return whenText(file.t0Ns, timeZone);
}

/** The line under a recording's title: how long, how big, and which machine. */
export function recordingDetail(file: RecordingFile): string {
  // Its size means little until it is finished: most of it is still in memory.
  if (file.writing) return "Recording now";
  const parts: string[] = [];
  if (file.t0Ns !== null && file.t1Ns !== null) {
    parts.push(durationText(file.t1Ns - file.t0Ns));
  }
  parts.push(sizeText(file.bytes));
  if (file.machine) parts.push(file.machine);
  return parts.join(" · ");
}

/** Whether a recording can be opened to play back now. */
export function canPlay(file: RecordingFile): boolean {
  return !file.writing && file.problem === null;
}

/** The name a recording started by hand gets unless the operator types one. */
export function defaultRecordingName(nowMs: number, timeZone?: string): string {
  return `Recording ${momentText(new Date(nowMs), false, timeZone)}`;
}

/** Recordings that began on one day, as the Recordings page lists them. */
export interface RecordingDay {
  /** `Today`, `Yesterday`, `29 Nov`, or `29 Nov 2025` in another year. */
  label: string;
  files: RecordingFile[];
  /** How many there are and how much room they take: `3 recordings · 238 MB`. */
  summary: string;
}

/** The day `date` falls on, on this computer's clock, as `YYYY-MM-DD`. */
function dayKey(date: Date, timeZone?: string): string {
  return new Intl.DateTimeFormat("en-CA", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    timeZone,
  }).format(date);
}

/**
 * `files`, newest first as the engine lists them, in a group for each day they began
 * on, in the order the days first appear. One being written, or with no time, goes
 * with the first day listed, or in a group of its own when it comes first.
 */
export function recordingDays(
  files: readonly RecordingFile[],
  nowMs: number,
  timeZone?: string,
): RecordingDay[] {
  const now = new Date(nowMs);
  const today = dayKey(now, timeZone);
  const yesterday = dayKey(new Date(nowMs - 86_400_000), timeZone);
  const year = new Intl.DateTimeFormat("en-GB", { year: "numeric", timeZone });
  const groups: { key: string; label: string; files: RecordingFile[] }[] = [];
  for (const file of files) {
    let key: string;
    let label: string;
    if (file.t0Ns === null) {
      key = groups[0]?.key ?? "now";
      label = groups[0]?.label ?? "Now";
    } else {
      const date = new Date(Number(file.t0Ns / 1_000_000n));
      key = dayKey(date, timeZone);
      if (key === today) label = "Today";
      else if (key === yesterday) label = "Yesterday";
      else {
        label = new Intl.DateTimeFormat("en-GB", {
          day: "numeric",
          month: "short",
          timeZone,
        }).format(date);
        if (year.format(date) !== year.format(now))
          label = `${label} ${year.format(date)}`;
      }
    }
    const group = groups.find((g) => g.key === key);
    if (group) group.files.push(file);
    else groups.push({ key, label, files: [file] });
  }
  return groups.map(({ label, files: day }) => ({
    label,
    files: day,
    summary: `${day.length} recording${day.length === 1 ? "" : "s"} · ${sizeText(
      day.reduce((sum, f) => sum + f.bytes, 0),
    )}`,
  }));
}

/**
 * What a recording is called under its day: the name the operator gave a kept one,
 * or the time it started, `11:25:41`, for one made on its own.
 */
export function recordingTimeTitle(
  file: RecordingFile,
  timeZone?: string,
): string {
  if (file.kept || file.t0Ns === null) return file.name;
  const parts = new Intl.DateTimeFormat("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
    timeZone,
  }).formatToParts(new Date(Number(file.t0Ns / 1_000_000n)));
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((p) => p.type === type)?.value ?? "";
  return `${part("hour")}:${part("minute")}:${part("second")}`;
}
