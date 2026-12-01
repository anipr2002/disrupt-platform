/**
 * What the home screen lists: every machine this app knows, the one it is connected
 * to first, then the demo. Kept free of React so the rules can be tested.
 */

import type {
  MachineState,
  MachineStatus,
  MadeMachine,
} from "@/lib/datalink/client";
import { componentsOf } from "./machine";
import { type RecentMachine, recentId, seenWhen } from "./recent-machines";

/** The demo's id among the rows; no address or file path can be empty. */
export const DEMO_ID = "";

export interface MachineRow {
  /** The machine's `recentId`, or `DEMO_ID`. */
  id: string;
  /**
   * What it is called: its name, for a machine this app made; else its address, or
   * the file this app runs it from.
   */
  title: string;
  /**
   * How it is reached: at an address; run from a file somewhere on this computer; run
   * from a file this app made, which it can delete; or the demo.
   */
  reach: "address" | "config" | "made" | "demo";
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
 * reached and remembered; then the rest, newest first; then the machines this app
 * made that have never been opened, by name; then the demo.
 */
export function machineRows(
  recent: readonly RecentMachine[],
  status: MachineStatus | null,
  now: number,
  /** Whether each address answered when last asked. */
  answered: ReadonlyMap<string, boolean> = new Map(),
  /** The machines this app made, by name. */
  made: readonly MadeMachine[] = [],
): MachineRow[] {
  const state = status?.state === "idle" ? null : (status?.state ?? null);
  const active = state ? status : null;
  const openId = active ? (active.run?.config ?? active.address) : null;
  const madeAt = new Map(made.map((machine) => [machine.config, machine]));

  const remembered: MachineRow[] = recent.map((machine) => {
    const own = machine.config ? madeAt.get(machine.config) : undefined;
    return {
      id: recentId(machine),
      title: own?.name ?? recentId(machine),
      reach: own ? "made" : machine.config ? "config" : "address",
      // What its file says now, for one this app made: it starts from that next.
      components: own?.components ?? machine.components,
      keyed: machine.keyId !== null,
      when: seenWhen(machine.seenAt, now),
      state: null,
      problem: own?.problem ?? null,
      up: machine.config ? null : (answered.get(machine.address) ?? null),
    };
  });
  const known = new Set(remembered.map((row) => row.id));
  const rows: MachineRow[] = [
    ...remembered,
    ...made
      .filter((machine) => !known.has(machine.config))
      .map(
        (machine): MachineRow => ({
          id: machine.config,
          title: machine.name,
          reach: "made",
          components: machine.components,
          keyed: false,
          when: null,
          state: null,
          problem: machine.problem,
          up: null,
        }),
      ),
  ];

  if (active && state && openId) {
    const known = rows.find((row) => row.id === openId);
    const live = componentsOf(active.resources).map((c) => c.name);
    const own = madeAt.get(openId);
    const open: MachineRow = {
      id: openId,
      title: own?.name ?? openId,
      reach: own ? "made" : active.run ? "config" : "address",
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

/**
 * A name for a new machine that none of `taken` has, ignoring case, as the file system
 * does on macOS: `machine-1`, else `machine-2`, and so on.
 */
export function nextMachineName(taken: readonly string[]): string {
  const names = new Set(taken.map((name) => name.toLowerCase()));
  let n = 1;
  while (names.has(`machine-${n}`)) n += 1;
  return `machine-${n}`;
}

/**
 * A configuration file's path in two parts, its folder and its name, so a row can
 * shorten the folder and keep the name whole: a long folder cut from the end would
 * hide the one part that tells two files apart.
 */
export function pathParts(path: string): { folder: string; name: string } {
  const at = path.lastIndexOf("/");
  if (at < 0) return { folder: "", name: path };
  return { folder: path.slice(0, at + 1), name: path.slice(at + 1) };
}
