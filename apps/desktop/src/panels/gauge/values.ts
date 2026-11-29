/**
 * The latest value at message paths, from the `values` processor
 * (`crates/live/src/processor/values.rs`), for Gauge, Indicator, Table and Publish's
 * template. A panel watches its paths; each newer message is told to it, ten times a
 * second at most, and nothing is asked while nothing changes.
 */

import { useEffect, useState } from "react";
import type { PanelData } from "../context";

/** One path's value, as the processor sends it. */
export interface PathValue {
  path: string;
  value: unknown;
  found: boolean;
  log_time_ns: string | null;
  problem: string | null;
}

interface ValuesAnswer {
  seq: string;
  unchanged?: boolean;
  values?: PathValue[];
}

/** A list the processor cut short: its first items and how long it was. */
export interface Cut {
  $cut: true;
  items: unknown[];
  length: number;
}

export function isCut(value: unknown): value is Cut {
  return (
    typeof value === "object" &&
    value !== null &&
    (value as { $cut?: unknown }).$cut === true
  );
}

/** The topic a message path reads: what comes before its first field or filter. */
export function topicOfPath(path: string): string {
  const trimmed = path.trimStart();
  const end = trimmed.search(/[^A-Za-z0-9_\-/]/);
  return end < 0 ? trimmed : trimmed.slice(0, end);
}

const LEAST_GAP_MS = 100;

/**
 * Calls `onValues` with each path's latest value whenever a newer message comes, and
 * `onProblem` when asking fails. Gives back how to stop.
 */
export function watchValues(
  data: PanelData,
  paths: readonly string[],
  most: number,
  onValues: (values: PathValue[]) => void,
  onProblem: (problem: string | null) => void,
): () => void {
  let alive = true;
  let after: string | undefined;
  (async () => {
    while (alive) {
      const asked = performance.now();
      try {
        const answer = await data.ask<ValuesAnswer>("values", {
          paths,
          most,
          after,
        });
        if (!alive) return;
        if (!(answer instanceof ArrayBuffer)) {
          onProblem(null);
          after = answer.seq;
          if (!answer.unchanged && answer.values) onValues(answer.values);
        }
      } catch (error) {
        if (!alive) return;
        onProblem(error instanceof Error ? error.message : String(error));
        after = undefined;
        await new Promise((r) => setTimeout(r, 1000));
      }
      const left = LEAST_GAP_MS - (performance.now() - asked);
      if (left > 0) await new Promise((r) => setTimeout(r, left));
    }
  })();
  return () => {
    alive = false;
  };
}

/**
 * The latest value at each of `paths`, wanting their topics while shown: `null` until
 * the first answer.
 */
export function useValues(
  data: PanelData,
  paths: readonly string[],
  most = 200,
): { values: PathValue[] | null; problem: string | null } {
  const [values, setValues] = useState<PathValue[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const key = JSON.stringify(paths.map((p) => p.trim()));
  useEffect(() => {
    const asked: string[] = JSON.parse(key);
    const shown = asked.filter((p) => p !== "");
    data.want([...new Set(shown.map(topicOfPath).filter((t) => t !== ""))]);
    setValues(null);
    if (shown.length === 0) return;
    return watchValues(data, shown, most, setValues, setProblem);
  }, [data, key, most]);
  return { values, problem };
}

/** A value as one line of text: numbers as they are, text as it is, the rest as JSON. */
export function valueText(value: unknown): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean")
    return String(value);
  if (isCut(value)) return `[${value.length} items]`;
  return JSON.stringify(value);
}

/** A value as a number, where it is one: a number, a boolean, or text of a number. */
export function valueNumber(value: unknown): number | null {
  if (typeof value === "number") return value;
  if (typeof value === "boolean") return value ? 1 : 0;
  if (typeof value === "string" && value.trim() !== "") {
    const number = Number(value);
    return Number.isNaN(number) && value !== "NaN" ? null : number;
  }
  return null;
}
