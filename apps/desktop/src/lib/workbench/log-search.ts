/**
 * Rules for the Logs page: which levels can be asked for, what the count says, and
 * when the log must be asked for again. Kept free of React so they can be tested.
 */

import type { LogLevel } from "@/lib/datalink/client";

/** The least serious level a person can ask to see, from everything to only errors. */
export const LEVEL_CHOICES: readonly {
  level: LogLevel | null;
  label: string;
}[] = [
  { level: null, label: "All" },
  { level: "info", label: "Info" },
  { level: "warn", label: "Warnings" },
  { level: "error", label: "Errors" },
];

/** The whole log: from 1970 to the last nanosecond the engine's times can hold. */
export const WHOLE_LOG = {
  t0Ns: 0n,
  t1Ns: 9_223_372_036_854_775_807n,
} as const;

/** How many entries are listed at once, the newest that match. */
export const LISTED = 500;

/** What a person asked to see. */
export interface LogSearch {
  level: LogLevel | null;
  text: string;
}

/** Whether anything narrows the log, so the count speaks of matches. */
export function isNarrowed(search: LogSearch): boolean {
  return search.level !== null || search.text.trim() !== "";
}

/** What the engine is asked, from what a person asked to see. */
export function logQuery(search: LogSearch): {
  minLevel?: LogLevel;
  text?: string;
} {
  const text = search.text.trim();
  return {
    ...(search.level ? { minLevel: search.level } : {}),
    ...(text ? { text } : {}),
  };
}

/**
 * What the line above the entries says: how many there are, or match, and how many of
 * them are listed.
 */
export function searchCountWords(
  shown: number,
  total: number,
  narrowed: boolean,
): string {
  if (total === 0) return narrowed ? "Nothing matches" : "Nothing logged yet";
  const count = total.toLocaleString("en-US");
  const entries = narrowed
    ? `${count} ${total === 1 ? "entry matches" : "entries match"}`
    : `${count} ${total === 1 ? "entry" : "entries"}`;
  return shown < total
    ? `${entries}, the newest ${shown.toLocaleString("en-US")} listed`
    : entries;
}
