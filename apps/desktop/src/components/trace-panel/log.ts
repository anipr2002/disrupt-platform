/**
 * Rules for showing a machine's log beside the plots: where each entry falls on the
 * time axis, and how its fields and the count read. Kept free of React to be tested.
 */

import type { LogEntry, LogLevel } from "@/lib/datalink/client";

/** One entry's mark on the strip above the log, as a share of the window's width. */
export interface LogMark {
  fraction: number;
  level: LogLevel;
}

/** Where each entry inside `t0Ns`..`t1Ns` falls across the window. */
export function logMarks(
  entries: readonly LogEntry[],
  t0Ns: bigint,
  t1Ns: bigint,
): LogMark[] {
  const span = Number(t1Ns - t0Ns);
  if (span <= 0) return [];
  return entries
    .filter((entry) => entry.tNs >= t0Ns && entry.tNs <= t1Ns)
    .map((entry) => ({
      fraction: Number(entry.tNs - t0Ns) / span,
      level: entry.level,
    }));
}

/**
 * viam-server's structured fields on one line, `key=value`, with text unquoted and
 * anything nested left as JSON. Text that is not a JSON object is shown as it is.
 */
export function fieldsLine(fields: string | null): string {
  if (!fields) return "";
  let parsed: unknown;
  try {
    parsed = JSON.parse(fields);
  } catch {
    return fields;
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return fields;
  }
  return Object.entries(parsed)
    .map(
      ([key, value]) =>
        `${key}=${typeof value === "string" ? value : JSON.stringify(value)}`,
    )
    .join(" ");
}

/** How many entries the stretch on screen holds, and how many of them are listed. */
export function countWords(shown: number, total: number): string {
  if (total === 0) return "Nothing logged in this stretch";
  const entries = `${total.toLocaleString("en-US")} ${total === 1 ? "entry" : "entries"}`;
  return shown < total
    ? `${entries}, the newest ${shown.toLocaleString("en-US")} listed`
    : entries;
}
