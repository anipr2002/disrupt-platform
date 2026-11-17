/**
 * What the home screen lists: every machine this app knows, the one it is connected
 * to first, then the demo. Kept free of React so the rules can be tested.
 */

import type { MachineState, MachineStatus } from "@/lib/datalink/client";
import { componentsOf } from "./machine";
import { type RecentMachine, recentId, seenWhen } from "./recent-machines";

/** The demo's id among the rows; no address or file path can be empty. */
export const DEMO_ID = "";

export interface MachineRow {
  /** The machine's `recentId`, or `DEMO_ID`. */
  id: string;
  /** What it is called: its address, or the file this app runs it from. */
  title: string;
  /** How it is reached. */
  reach: "address" | "config" | "demo";
  /** The names of its components when last seen. */
  components: string[];
  /** Whether an API key is involved. */
  keyed: boolean;
  /** When it was last connected, in words; null when unknown or it is open now. */
  when: string | null;
  /** Where the engine's connection to it stands; null when it is not the one open. */
  state: Exclude<MachineState, "idle"> | null;
  /** What is in the way, for the open one: why it cannot be reached, or the key. */
  problem: string | null;
  /**
   * Whether anything answers at its address now, for a machine reached by address
   * and not open; null when not asked or not known yet.
   */
  up: boolean | null;
}

const DEMO_ROW: MachineRow = {
  id: DEMO_ID,
  title: "Demo signals",
  reach: "demo",
  components: [],
  keyed: false,
  when: null,
  state: null,
  problem: null,
  up: null,
};

/** Why the open machine is not connected, in words, if anything is in the way. */
function trouble(status: MachineStatus): string | null {
  if (status.keyProblem === "needed") return "Needs an API key";
  if (status.keyProblem === "refused") return "Refused the API key";
  if (status.state === "connected") return null;
  return status.problem;
}

/**
 * The rows of the home screen at time `now`. The machine the engine is connected to
 * or reaching comes first, with where that stands, even before it has ever been
 * reached and remembered; then the rest, newest first; then the demo.
 */
export function machineRows(
  recent: readonly RecentMachine[],
  status: MachineStatus | null,
  now: number,
  /** Whether each address answered when last asked. */
  answered: ReadonlyMap<string, boolean> = new Map(),
): MachineRow[] {
  const state = status?.state === "idle" ? null : (status?.state ?? null);
  const active = state ? status : null;
  const openId = active ? (active.run?.config ?? active.address) : null;

  const rows: MachineRow[] = recent.map((machine) => ({
    id: recentId(machine),
    title: recentId(machine),
    reach: machine.config ? "config" : "address",
    components: machine.components,
    keyed: machine.keyId !== null,
    when: seenWhen(machine.seenAt, now),
    state: null,
    problem: null,
    up: machine.config ? null : (answered.get(machine.address) ?? null),
  }));

  if (active && state && openId) {
    const known = rows.find((row) => row.id === openId);
    const live = componentsOf(active.resources).map((c) => c.name);
    const open: MachineRow = {
      id: openId,
      title: openId,
      reach: active.run ? "config" : "address",
      components: live.length > 0 ? live : (known?.components ?? []),
      keyed: active.keyId !== null || (known?.keyed ?? false),
      when: null,
      state,
      problem: trouble(active),
      up: null,
    };
    return [open, ...rows.filter((row) => row.id !== openId), DEMO_ROW];
  }
  return [...rows, DEMO_ROW];
}

/** Where a row's connection stands, in words. */
export const STATE_WORDS: Record<Exclude<MachineState, "idle">, string> = {
  connecting: "Connecting…",
  connected: "Connected",
  reconnecting: "Lost, reconnecting…",
};

/**
 * The rows that match what is typed in the address field, by name or by a
 * component's name, so typing narrows the list. The machine open now always stays,
 * so where its connection stands is never hidden; the demo stays until something is
 * typed that it does not match.
 */
export function matchRows(
  rows: readonly MachineRow[],
  typed: string,
): MachineRow[] {
  const wanted = typed.trim().toLowerCase();
  if (wanted === "") return [...rows];
  return rows.filter(
    (row) =>
      row.state !== null ||
      row.title.toLowerCase().includes(wanted) ||
      row.components.some((name) => name.toLowerCase().includes(wanted)),
  );
}

/**
 * The addresses to ask whether anything answers at: machines reached by address and
 * not open. One this app runs from a file is up only while it runs it, and the open
 * one says where it stands already.
 */
export function probeTargets(rows: readonly MachineRow[]): string[] {
  return rows
    .filter((row) => row.reach === "address" && row.state === null)
    .map((row) => row.id);
}
