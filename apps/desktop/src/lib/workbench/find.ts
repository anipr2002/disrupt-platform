import type { Alert, Episode, Found, Wanted } from "@/lib/datalink/client";

/**
 * The rules of finding where a signal crossed a value in the recordings: reading the
 * value typed, and saying in words what was looked for and what came back.
 */

/** A stretch of a recording to open it at: an episode, or one a search found. */
export interface PlayFrom {
  t0Ns: bigint;
  t1Ns: bigint;
  /** The episode it is, when it is one. */
  episode?: Episode;
  /** The signal a search found it in, to make sure it is plotted. */
  signal?: string;
}

/** What the find row holds, kept while the operator plays a recording and comes back. */
export interface FindState {
  /** The signal picked, or empty before one is. */
  signal: string;
  side: Wanted["side"];
  /** The value as typed. */
  value: string;
  /** The last search, with what it looked for. */
  result: { wanted: Wanted; unit: string; found: Found } | null;
}

export const NOTHING_SOUGHT: FindState = {
  signal: "",
  side: "above",
  value: "",
  result: null,
};

const NUMBER = /^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i;

/** The number typed, or null when what was typed is not one. */
export function parseValue(text: string): number | null {
  const trimmed = text.trim();
  if (!NUMBER.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

/** What was looked for: `above 2 A`. */
export function wantedText(wanted: Wanted, unit: string): string {
  return `${wanted.side} ${wanted.value}${unit ? ` ${unit}` : ""}`;
}

/** How many stretches a search found, counting those past the limit of each recording. */
export function stretchCount(found: Found): number {
  return found.recordings.reduce(
    (count, recording) => count + recording.stretches.length + recording.more,
    0,
  );
}

function recordingsWords(count: number): string {
  return count === 1 ? "1 recording" : `${count} recordings`;
}

/**
 * What a search came to, in a sentence: how many stretches in how many recordings,
 * out of how many hold the signal; or that it never went there; or that nothing holds
 * the signal.
 */
export function foundSummary(
  wanted: Wanted,
  unit: string,
  found: Found,
): string {
  if (found.searched === 0) {
    return `No finished recording holds ${wanted.signal}.`;
  }
  const count = stretchCount(found);
  if (count === 0) {
    return `Never ${wantedText(wanted, unit)} in the ${recordingsWords(found.searched)} searched.`;
  }
  const stretches = count === 1 ? "1 stretch" : `${count} stretches`;
  return `${stretches} in ${recordingsWords(found.recordings.length)}, of ${found.searched} searched.`;
}

/**
 * What was not searched, or null when everything was: the recording being made, which
 * is searched once it ends, and any that could not be read.
 */
export function unreadText(found: Found): string | null {
  const said = [
    found.writing > 0
      ? "The recording being made now is searched once it ends."
      : null,
    found.unread > 0
      ? `${recordingsWords(found.unread)} could not be read.`
      : null,
  ].filter((words) => words !== null);
  return said.length === 0 ? null : said.join(" ");
}

/** The word before a stretch's furthest sample: the highest above, the lowest below. */
export function extremeWord(side: Wanted["side"]): string {
  return side === "above" ? "peak" : "lowest";
}

/** A signal to pick in the find row, and its unit. */
export interface FindSignal {
  name: string;
  unit: string;
}

/**
 * The signals to pick from: those the recordings hold and those the machine
 * connected has, each once, by name. A signal in both keeps the machine's unit.
 */
export function findSignals(
  recorded: readonly FindSignal[],
  live: readonly FindSignal[],
): FindSignal[] {
  const units = new Map<string, string>();
  for (const signal of recorded) units.set(signal.name, signal.unit);
  for (const signal of live) units.set(signal.name, signal.unit);
  return [...units]
    .map(([name, unit]) => ({ name, unit }))
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

/** What an alert watches for: `motor1/current above 2 A`. */
export function alertText(alert: Wanted, unit: string): string {
  return `${alert.signal} ${wantedText(alert, unit)}`;
}

/** Since when an alert's signal has been past its value, or null when it is not. */
export function trippedText(alert: Alert, timeZone?: string): string | null {
  if (alert.sinceNs === null) return null;
  const parts = new Intl.DateTimeFormat("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
    timeZone,
  }).formatToParts(new Date(Number(alert.sinceNs / 1_000_000n)));
  const part = (type: Intl.DateTimeFormatPartTypes) =>
    parts.find((p) => p.type === type)?.value ?? "";
  return `Past it since ${part("hour")}:${part("minute")}:${part("second")}`;
}

/** What changes in the alerts that the screen shows; equal keys need no new render. */
export function alertsKey(alerts: readonly Alert[]): string {
  return alerts
    .map((alert) => `${alert.alert}:${alert.sinceNs ?? ""}`)
    .join(",");
}
