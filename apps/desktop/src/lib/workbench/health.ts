/**
 * What viam-server says about each part of the machine, as the screens show it: what
 * has failed and why, and where each change falls on the timeline. Kept free of React
 * so the rules can be tested.
 *
 * A part that failed is left out of the machine's resources by viam-server, so these
 * are the only place it shows.
 */

import type {
  HealthChange,
  MachineHealth,
  ModuleHealth,
  PartHealth,
} from "@/lib/datalink/client";
import { kindOf } from "./machine";

/** The components and services that failed, components first. */
export function failingParts(health: MachineHealth | null): PartHealth[] {
  const failed = (health?.parts ?? []).filter((p) => p.state === "unhealthy");
  const component = (p: PartHealth) => p.api.includes(":component:");
  return [...failed.filter(component), ...failed.filter((p) => !component(p))];
}

/** The components that failed: what Control and Configure list them beside. */
export function failingComponents(health: MachineHealth | null): PartHealth[] {
  return failingParts(health).filter((p) => p.api.includes(":component:"));
}

/** The modules that failed to start, or exited and are not running again. */
export function failingModules(health: MachineHealth | null): ModuleHealth[] {
  return (health?.modules ?? []).filter((m) => m.state === "unhealthy");
}

/** How many parts and modules have failed. */
export function failingCount(health: MachineHealth | null): number {
  return failingParts(health).length + failingModules(health).length;
}

/** `2 failing`, or null when nothing has. */
export function failingWords(count: number): string | null {
  return count === 0 ? null : `${count.toLocaleString("en-US")} failing`;
}

/** How the component or service `api`/`name` stands, if viam-server has said. */
export function healthOf(
  health: MachineHealth | null,
  api: string,
  name: string,
): PartHealth | null {
  return health?.parts.find((p) => p.api === api && p.name === name) ?? null;
}

/**
 * A part's state in words when it is worth saying: failed, or not built yet. A part
 * that is ready says nothing.
 */
export function partStateWords(part: Pick<PartHealth, "state">): string | null {
  switch (part.state) {
    case "unhealthy":
      return "Failed";
    case "configuring":
    case "unconfigured":
      return "Starting";
    case "removing":
      return "Being removed";
    case "ready":
      return null;
  }
}

/** How often a module has been started again, or null for never. */
export function restartWords(restarts: number): string | null {
  if (restarts === 0) return null;
  const times = restarts === 1 ? "once" : `${restarts} times`;
  return `Restarted ${times} since connecting`;
}

/** The modules this app has seen started again since connecting. */
export function restartedModules(health: MachineHealth | null): ModuleHealth[] {
  return (health?.modules ?? []).filter(
    (m) => m.restarts > 0 && m.state !== "unhealthy",
  );
}

/**
 * The time of day by this computer's reckoning of the machine's clock, to the second:
 * `14:02:31`. Exact rather than "3 minutes ago", since the machine's clock may not
 * agree with this one.
 */
export function sinceWords(sinceMs: number | null): string | null {
  if (sinceMs === null) return null;
  const at = new Date(sinceMs);
  const two = (n: number) => String(n).padStart(2, "0");
  return `since ${two(at.getHours())}:${two(at.getMinutes())}:${two(at.getSeconds())}`;
}

/** What a failing part is, in a word: its kind, or "module". */
export function whatItIs(failing: PartHealth | ModuleHealth): string {
  return "api" in failing ? kindOf(failing.api) : "module";
}

/** One change, in words: `motor1 failed: …`, `module disrupt restarted`. */
export function changeWords(change: HealthChange): string {
  const who = change.api === null ? `Module ${change.name}` : `${change.name}`;
  if (change.change === "failed") {
    return change.error ? `${who} failed: ${change.error}` : `${who} failed`;
  }
  return `${who} ${change.change}`;
}

/** Where a change falls across the window shown, and whether it was a failure. */
export interface HealthMark {
  tNs: bigint;
  fraction: number;
  failed: boolean;
  words: string;
}

/** Where each change inside `t0Ns`..`t1Ns` falls across the window. */
export function healthMarks(
  changes: readonly HealthChange[],
  t0Ns: bigint,
  t1Ns: bigint,
): HealthMark[] {
  const span = Number(t1Ns - t0Ns);
  if (span <= 0) return [];
  return changes
    .filter((change) => change.tNs >= t0Ns && change.tNs <= t1Ns)
    .map((change) => ({
      tNs: change.tNs,
      fraction: Number(change.tNs - t0Ns) / span,
      failed: change.change === "failed",
      words: changeWords(change),
    }));
}
