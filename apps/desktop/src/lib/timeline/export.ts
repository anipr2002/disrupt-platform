/**
 * Exporting a range: the stretch chosen on the timeline written by the engine to a new
 * MCAP file, with every topic or those chosen (`disrupt_live::export`). Trimming a
 * recording is the same: a copy holding only the range. Here are the rules the export
 * popover follows: where the copy is suggested to go, which topics are asked for, and
 * how the engine's progress reads. No React and no canvas here.
 */

import { elapsedText } from "../live/playback-time";
import type { RangeNs } from "./range";

/** How the export under way, or the last one, stands, as the engine says. */
export type ExportState =
  | { state: "idle" }
  | {
      state: "writing";
      path: string;
      /** How far through the range, from 0 to 1. */
      done: number;
      messages: number;
      bytes: number;
    }
  | {
      state: "done";
      path: string;
      messages: number;
      bytes: number;
      fileBytes: number;
      topics: number;
      /** The latched topics whose latest message from before the range came along. */
      latched: string[];
      events: number;
      tookMs: number;
    }
  | { state: "failed"; path: string; problem: string }
  | { state: "cancelled"; path: string };

/** The engine's `export` object, as it travels. */
export interface WireExport {
  state: string;
  path?: string;
  done?: number;
  messages?: number;
  bytes?: number;
  file_bytes?: number;
  topics?: number;
  latched?: string[];
  events?: number;
  took_ms?: number;
  problem?: string;
}

/** An export's state from the engine's reply. */
export function readExport(wire: WireExport): ExportState {
  const path = wire.path ?? "";
  switch (wire.state) {
    case "writing":
      return {
        state: "writing",
        path,
        done: wire.done ?? 0,
        messages: wire.messages ?? 0,
        bytes: wire.bytes ?? 0,
      };
    case "done":
      return {
        state: "done",
        path,
        messages: wire.messages ?? 0,
        bytes: wire.bytes ?? 0,
        fileBytes: wire.file_bytes ?? 0,
        topics: wire.topics ?? 0,
        latched: wire.latched ?? [],
        events: wire.events ?? 0,
        tookMs: wire.took_ms ?? 0,
      };
    case "failed":
      return { state: "failed", path, problem: wire.problem ?? "" };
    case "cancelled":
      return { state: "cancelled", path };
    default:
      return { state: "idle" };
  }
}

/** What the engine says when the file is there and replacing it was not asked for. */
const EXISTS = "already exists: choose another name, or replace it";

/** Whether an export failed only because a file is at its destination. */
export function failedOnExisting(state: ExportState): boolean {
  return state.state === "failed" && state.problem.endsWith(EXISTS);
}

/** The file's name and the folder it is in, of a path or a URL. */
function partsOf(path: string): { folder: string | null; name: string } {
  const url = /^[a-z][a-z0-9+.-]*:\/\//i.test(path);
  const clean = url ? path.split(/[?#]/)[0] : path;
  const cut = clean.lastIndexOf("/");
  const name = decodeURIComponent(clean.slice(cut + 1)) || "recording";
  // A recording read over HTTP has no folder on this computer to put its copy beside.
  return { folder: url || cut < 0 ? null : clean.slice(0, cut), name };
}

/**
 * Where the copy of `range` of the recording at `paths` is suggested to go: beside the
 * first file, named after it and the range's ends in seconds from the recording's start
 * (`run.mcap` → `run-12.500-20.000.mcap`), so copies of different stretches never take
 * one name. A recording read by URL has no folder here, so only the name is given.
 */
export function exportPath(
  paths: readonly string[],
  range: RangeNs,
  startNs: bigint,
): string {
  const { folder, name } = partsOf(paths[0] ?? "");
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const from = elapsedText(range.fromNs - startNs, "s");
  const to = elapsedText(range.toNs - startNs, "s");
  const file = `${stem}-${from}-${to}.mcap`;
  return folder === null ? file : `${folder}/${file}`;
}

/** Whether `path` is a whole path, folder and all, as the engine needs. */
export function isWholePath(path: string): boolean {
  return path.trim().startsWith("/");
}

/**
 * The topics an export can hold: the recording's own, in order, without those of a
 * recording compared with it (behind `//B`), which a copy of the first never holds.
 */
export function exportableTopics(
  topics: readonly { topic: string }[],
): string[] {
  return [
    ...new Set(
      topics.map((t) => t.topic).filter((topic) => !topic.startsWith("//")),
    ),
  ].sort();
}

/** The topics to ask for: `null` for every one, which the engine takes as all. */
export function topicsToAsk(
  every: readonly string[],
  chosen: ReadonlySet<string>,
): string[] | null {
  const asked = every.filter((topic) => chosen.has(topic));
  return asked.length === every.length ? null : asked;
}

/** A count with thousands marked, as the app writes counts: `12,345`. */
export function countText(count: number): string {
  return Math.round(count).toLocaleString("en-US");
}

/** A size as a number and its unit, in decimal units as file browsers show them. */
export function sizeText(bytes: number): [string, string] {
  const units = ["B", "kB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return [unit === 0 ? `${value}` : value.toFixed(1), units[unit]];
}

/** How long something took, as a number and its unit: `840 ms`, `2.15 s`. */
export function tookText(ms: number): [string, string] {
  return ms < 1000
    ? [`${Math.max(0, Math.round(ms))}`, "ms"]
    : [(ms / 1000).toFixed(2), "s"];
}

/** How far through, as a whole percentage, never 100 until it is done. */
export function percentText(done: number, finished: boolean): string {
  if (finished) return "100";
  return `${Math.min(99, Math.max(0, Math.floor(done * 100)))}`;
}
