/**
 * The rules of State Transitions, free of React and canvas: Foxglove's settings, the
 * question its processor (`state_transitions`) is asked, and each state's colour.
 */

import { type ComparedRecording, slotPath } from "@/lib/live/compare";
import { SERIES_COLORS } from "@/lib/workbench/palette";

/** One path, as Foxglove's settings keep it. */
export interface StatePath {
  value: string;
  label?: string;
  enabled?: boolean;
  timestampMethod?: "receiveTime" | "headerStamp";
}

/** Foxglove's settings for its State Transitions panel. */
export interface StateTransitionsConfig {
  paths: StatePath[];
  isSynced: boolean;
  /** The seconds shown, ending now. */
  xAxisRange?: number;
  showPoints?: boolean;
}

/** One path's runs, as the processor sends them. */
export interface PathRuns {
  path: string;
  problem: string | null;
  /** Each run's start and the state it is, oldest first. */
  runs: [string, string][];
  last_ns: string | null;
  cut: boolean;
}

export interface RunsAnswer {
  latest_ns: string | null;
  from_ns: string;
  to_ns: string;
  paths: PathRuns[];
}

/** The seconds shown when the settings do not say. */
export const DEFAULT_RANGE_S = 30;

/** The paths shown, in order. */
export function shownPaths(config: StateTransitionsConfig): StatePath[] {
  return config.paths.filter(
    (path) => path.enabled !== false && path.value.trim() !== "",
  );
}

/** One lane: a path as read, the name it is drawn with, and its recording when compared. */
export interface Lane extends StatePath {
  name: string;
  /** `A`, `B`, … when recordings are compared; none otherwise. */
  slot?: string;
}

/**
 * The lanes of the paths shown: one each, or, with recordings compared, one for each
 * path in each recording, the first's and then each other's under it, as Foxglove draws
 * the same path from every source.
 */
export function lanesOf(
  paths: readonly StatePath[],
  compared: readonly ComparedRecording[],
): Lane[] {
  return paths.flatMap((path) => {
    const name = path.label?.trim() || path.value.trim();
    if (compared.length === 0) return [{ ...path, name }];
    return [
      { ...path, name, slot: "A" },
      ...compared.map((other) => ({
        ...path,
        value: slotPath(path.value, other.prefix),
        name,
        slot: other.slot,
      })),
    ];
  });
}

/** The question for the paths shown. */
export function wirePaths(paths: readonly StatePath[]) {
  return paths.map((path) => ({
    value: path.value.trim(),
    timestamp: path.timestampMethod === "headerStamp" ? "header" : "receive",
  }));
}

/**
 * A state's colour: the same state is always the same colour, from the palette checked
 * for contrast and colour blindness, so a lane reads at a glance.
 */
export function stateColour(label: string): string {
  let hash = 0;
  for (let i = 0; i < label.length; i++) {
    hash = (hash * 31 + label.charCodeAt(i)) | 0;
  }
  return SERIES_COLORS[Math.abs(hash) % SERIES_COLORS.length];
}
