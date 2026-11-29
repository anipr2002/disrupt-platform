/**
 * The rules of the Log panel, free of React: the log message types it reads, its levels
 * on Foxglove's one scale, and the question its processor (`log` in
 * `crates/live/src/processor/log.rs`) is asked.
 */

import type { LogLevel } from "@/lib/datalink/client";

/** The types Foxglove's Log panel reads, in both ROS and Foxglove's own. */
export const LOG_SCHEMAS = [
  "rcl_interfaces/msg/Log",
  "rcl_interfaces/Log",
  "rosgraph_msgs/Log",
  "rosgraph_msgs/msg/Log",
  "foxglove.Log",
  "foxglove_msgs/Log",
  "foxglove_msgs/msg/Log",
] as const;

/** Foxglove's levels: 1 debug, 2 info, 3 warn, 4 error, 5 fatal. */
export const LEVELS = [
  { value: 1, label: "Debug" },
  { value: 2, label: "Info" },
  { value: 3, label: "Warn" },
  { value: 4, label: "Error" },
  { value: 5, label: "Fatal" },
] as const;

/** A level's name, as the badge says it. */
export function levelWords(level: number): string {
  return LEVELS.find((l) => l.value === level)?.label ?? "Unknown";
}

/** The app's look for a level: fatal looks as an error does, with its own name. */
export function levelLook(level: number): LogLevel {
  if (level >= 4) return "error";
  if (level === 3) return "warn";
  if (level === 2) return "info";
  return "debug";
}

/** One row, as the processor sends it. */
export interface LogRow {
  seq: string;
  stamp_ns: string;
  level: number;
  name: string;
  msg: string;
  file: string;
  function: string;
  line: number;
}

/** The processor's answer. */
export interface LogAnswer {
  seq: string;
  unchanged?: boolean;
  total: number;
  start: number;
  rows: LogRow[];
  names: { name: string; count: number }[];
  kept: number;
  dropped: number;
}

/** Foxglove's settings for its Log panel. */
export interface RosOutConfig {
  searchTerms: string[];
  minLogLevel: number;
  topicToRender: string;
  /** Nodes by name; one with `visible: false` is hidden. */
  nameFilter?: Record<string, { visible?: boolean }>;
}

/** The nodes hidden by the settings. */
export function hiddenNames(config: RosOutConfig): string[] {
  return Object.entries(config.nameFilter ?? {})
    .filter(([, filter]) => filter.visible === false)
    .map(([name]) => name)
    .sort();
}

/** Search terms from what was typed: split at commas, trimmed, the empty left out. */
export function termsOf(typed: string): string[] {
  return typed
    .split(",")
    .map((term) => term.trim())
    .filter((term) => term !== "");
}

/** `file:line` and the function, where the message said them. */
export function whereFrom(row: LogRow): string {
  const at = row.file ? `${row.file}${row.line ? `:${row.line}` : ""}` : "";
  return [at, row.function].filter((part) => part !== "").join(" in ");
}
