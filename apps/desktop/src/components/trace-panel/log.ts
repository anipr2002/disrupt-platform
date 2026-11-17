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

/** One of viam-server's structured fields, its value as text. */
export interface FieldPair {
  key: string;
  value: string;
}

/**
 * viam-server's structured fields, each with text unquoted and anything nested left as
 * JSON; null when they are not a JSON object, to be shown as they are.
 */
export function fieldPairs(fields: string | null): FieldPair[] | null {
  if (!fields) return [];
  let parsed: unknown;
  try {
    parsed = JSON.parse(fields);
  } catch {
    return null;
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return null;
  }
  return Object.entries(parsed).map(([key, value]) => ({
    key,
    value: typeof value === "string" ? value : JSON.stringify(value),
  }));
}

/**
 * viam-server's structured fields on one line, `key=value`, with text unquoted and
 * anything nested left as JSON. Text that is not a JSON object is shown as it is.
 */
export function fieldsLine(fields: string | null): string {
  const pairs = fieldPairs(fields);
  if (pairs === null) return fields ?? "";
  return pairs.map(({ key, value }) => `${key}=${value}`).join(" ");
}

/** A logger's name, split so the resource it is about can be shown on its own. */
export interface LoggerParts {
  /** The part of viam-server that wrote it, such as `rdk.resource_manager`. */
  scope: string;
  /** The kind of resource it is about, in words, if it is about one. */
  kind: string | null;
  /** The resource's name, if it is about one. */
  name: string | null;
  /**
   * The resource in full, as viam-server writes it in a logger and a `resource` field,
   * `rdk:component:motor/motor-1`: searching for it finds the entries about it.
   */
  id: string | null;
}

/**
 * Splits a logger such as `rdk.resource_manager.rdk:component:motor/motor-1` into the
 * part of viam-server that wrote it and the resource it is about.
 */
export function loggerParts(logger: string): LoggerParts {
  const found = /^(.*?)\.?([\w-]+:(?:component|service):([\w-]+))\/(.+)$/.exec(
    logger,
  );
  if (!found) return { scope: logger, kind: null, name: null, id: null };
  return {
    scope: found[1],
    kind: found[3].replaceAll("_", " "),
    name: found[4],
    id: `${found[2]}/${found[4]}`,
  };
}

/** The resource an entry is about, from its logger or else its `resource` field. */
export interface EntrySource extends LoggerParts {
  /** Whether it came from the `resource` field, which need not be shown again. */
  fromField: boolean;
}

/**
 * The resource an entry is about: named by its logger, as a resource's own entries
 * are, or by a `resource` field such as `rdk:component:motor/motor1`, as viam-server's
 * own entries about building one are. Otherwise only the part of viam-server that
 * wrote it.
 */
export function sourceOf(
  logger: string,
  pairs: readonly FieldPair[] | null,
): EntrySource {
  const own = loggerParts(logger);
  if (own.name !== null) return { ...own, fromField: false };
  const field = pairs?.find((pair) => pair.key === "resource")?.value;
  const named = field ? loggerParts(`.${field}`) : null;
  return named && named.name !== null
    ? {
        scope: logger,
        kind: named.kind,
        name: named.name,
        id: named.id,
        fromField: true,
      }
    : { ...own, fromField: false };
}

/** Each level of a log entry, in words. */
export const LEVEL_WORDS: Record<LogLevel, string> = {
  debug: "Debug",
  info: "Info",
  warn: "Warning",
  error: "Error",
};

/** How many entries the stretch on screen holds, and how many of them are listed. */
export function countWords(shown: number, total: number): string {
  if (total === 0) return "Nothing logged in this stretch";
  const entries = `${total.toLocaleString("en-US")} ${total === 1 ? "entry" : "entries"}`;
  return shown < total
    ? `${entries}, the newest ${shown.toLocaleString("en-US")} listed`
    : entries;
}
