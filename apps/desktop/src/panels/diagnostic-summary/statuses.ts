/**
 * The rules of the Diagnostics panels, free of React: `diagnostic_msgs` levels, the
 * statuses the `diagnostics` processor sends, and asking for them twice a second.
 */

import { useEffect, useState } from "react";
import type { LogLevel } from "@/lib/datalink/client";
import type { PanelData } from "../context";

/** One status, as the processor sends it. */
export interface DiagnosticStatus {
  id: string;
  hardware_id: string;
  name: string;
  /** 0 OK, 1 warn, 2 error, 3 stale. */
  level: number;
  reported_level: number;
  message: string;
  values: [string, string][];
  last_ns: string;
  seen: number;
  stale: boolean;
}

export const DIAGNOSTIC_SCHEMAS = [
  "diagnostic_msgs/msg/DiagnosticArray",
  "diagnostic_msgs/DiagnosticArray",
] as const;

export const LEVELS = [
  { value: 0, label: "OK" },
  { value: 1, label: "Warn" },
  { value: 2, label: "Error" },
  { value: 3, label: "Stale" },
] as const;

export function levelWords(level: number): string {
  return LEVELS.find((l) => l.value === level)?.label ?? `Level ${level}`;
}

/**
 * The app's look for a level: an error red and a warning amber, the two that ask to be
 * read; OK a quiet blue and stale grey, so they step back.
 */
export function levelLook(level: number): LogLevel {
  if (level === 2) return "error";
  if (level === 1) return "warn";
  if (level === 0) return "info";
  return "debug";
}

const ASK_EVERY_MS = 500;

/** The statuses on `topic`, asked for twice a second while shown. */
export function useStatuses(
  data: PanelData,
  topic: string,
  secondsUntilStale: number,
): { statuses: DiagnosticStatus[] | null; problem: string | null } {
  const [statuses, setStatuses] = useState<DiagnosticStatus[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    data.want(topic ? [topic] : []);
    setStatuses(null);
    if (!topic) return;
    let alive = true;
    const staleNs = BigInt(Math.round(Math.max(0.1, secondsUntilStale) * 1e9));
    (async () => {
      while (alive) {
        try {
          const got = await data.ask<{ statuses: DiagnosticStatus[] }>(
            "diagnostics",
            { topic, stale_ns: staleNs.toString() },
          );
          if (!alive) return;
          if (!(got instanceof ArrayBuffer)) {
            setStatuses(got.statuses);
            setProblem(null);
          }
        } catch (error) {
          if (!alive) return;
          setProblem(error instanceof Error ? error.message : String(error));
        }
        await new Promise((r) => setTimeout(r, ASK_EVERY_MS));
      }
    })();
    return () => {
      alive = false;
    };
  }, [data, topic, secondsUntilStale]);
  return { statuses, problem };
}

/** A value as the detail shows it: a number to the precision asked, the rest as sent. */
export function shownValue(
  value: string,
  precision: number | undefined,
): string {
  if (precision === undefined) return value;
  const trimmed = value.trim();
  if (!/^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$/.test(trimmed)) return value;
  const number = Number(trimmed);
  return Number.isFinite(number) && trimmed.includes(".")
    ? number.toFixed(precision)
    : value;
}
