/**
 * The rules of State Transitions, free of React and canvas: Foxglove's settings, the
 * question its processor (`state_transitions`) is asked, and each state's colour.
 */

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
