/**
 * Rules for showing the machine connection: which signals belong on screen, what the
 * status line says, and when Stop appears. Kept free of React so they can be tested.
 */

import type {
  MachineResource,
  MachineStatus,
  SignalInfo,
  Stopped,
} from "@/lib/datalink/client";
import type { KeyPress } from "./signal-list-toggle";

/** The source of signals made up inside the app: the demo robot. */
export const DEMO_SOURCE = "";

/** viam-server's port when its configuration names none. */
const DEFAULT_PORT = "8080";

/** Kinds of component that can move, and so can be stopped. */
const MOVES = new Set(["arm", "base", "gantry", "gripper", "motor", "servo"]);

/** The source whose signals are on screen: the machine, once one is asked for. */
export function viewedSource(status: MachineStatus | null): string {
  if (!status || status.state === "idle") return DEMO_SOURCE;
  return status.address ?? DEMO_SOURCE;
}

/** The signals that came from `source`. */
export function signalsFrom(
  signals: readonly SignalInfo[],
  source: string,
): SignalInfo[] {
  return signals.filter((signal) => signal.source === source);
}

/**
 * Where the arrangement of plots for `source` is kept. The demo keeps the key it has
 * always had, so an arrangement saved before machines existed is not lost.
 */
export function layoutKeyFor(source: string): string {
  return source === DEMO_SOURCE
    ? "disrupt.layout.v1"
    : `disrupt.layout.v1:${source}`;
}

/**
 * An address as viam-server expects it: `host:port`, with the port it listens on by
 * default added when none is given.
 */
export function normalizeAddress(typed: string): string {
  const address = typed
    .trim()
    .replace(/^[a-z]+:\/\//i, "")
    .replace(/\/+$/, "");
  if (address === "") return "";
  // A bracketed IPv6 address carries its own colons; only a colon after the bracket
  // starts a port.
  const host = address.startsWith("[")
    ? address.slice(0, address.indexOf("]") + 1)
    : address;
  const hasPort = address.length > host.length || /:\d+$/.test(address);
  return hasPort ? address : `${address}:${DEFAULT_PORT}`;
}

/**
 * Whether what was typed where an address goes is a configuration file for this app
 * to run instead: a path, or a name ending in `.json`.
 */
export function isConfigPath(typed: string): boolean {
  const text = typed.trim();
  return /^(\/|~\/|\.{1,2}\/)/.test(text) || /\.json$/i.test(text);
}

/** What reaching what was typed means: running a file, connecting, or nothing yet. */
export type Reach =
  | { kind: "run"; config: string }
  | { kind: "connect"; address: string }
  | { kind: "nothing" };

/** How to reach what was typed where an address goes. */
export function reachFor(typed: string): Reach {
  if (isConfigPath(typed)) return { kind: "run", config: typed.trim() };
  const address = normalizeAddress(typed);
  return address === "" ? { kind: "nothing" } : { kind: "connect", address };
}

/** What is said when the address field is empty and a machine is asked for. */
export const NO_ADDRESS = "Type the machine's address, like 192.168.1.42:8080";

/** What the machine popover says about a machine this app ran, when it says anything. */
export function runWords(status: MachineStatus | null): string | null {
  const run = status?.run;
  if (!run) return null;
  return run.running
    ? `Run by Disrupt from ${run.config}`
    : `viam-server stopped (${run.exit ?? "no reason given"}). Its log says why.`;
}

/** The kind of a resource in words: `rdk:component:movement_sensor` → `movement sensor`. */
export function kindOf(api: string): string {
  return (api.split(":").at(-1) ?? api).replaceAll("_", " ");
}

/** The machine's components, leaving out services such as motion planning. */
export function componentsOf(
  resources: readonly MachineResource[],
): MachineResource[] {
  return resources.filter((r) => r.api.includes(":component:"));
}

/** Whether anything on the machine can move, so Stop must be one action away. */
export function canMove(resources: readonly MachineResource[]): boolean {
  return componentsOf(resources).some((r) => MOVES.has(kindOf(r.api)));
}

/**
 * Whether Stop must be on screen: while connected to something that can move, and
 * while such a machine is lost and being reconnected, since it may still be moving and
 * the person needs to hear that it cannot be reached.
 */
export function stopOffered(status: MachineStatus | null): boolean {
  if (status?.state !== "connected" && status?.state !== "reconnecting") {
    return false;
  }
  return canMove(status.resources);
}

/** What the status line says: a name, and when needed, what is happening to it. */
export function describeMachine(status: MachineStatus | null): {
  title: string;
  detail: string | null;
} {
  if (!status || status.state === "idle" || !status.address) {
    return { title: "Demo signals", detail: null };
  }
  const title = status.address;
  switch (status.state) {
    case "connecting":
      return { title, detail: "Connecting…" };
    case "reconnecting":
      return { title, detail: "Lost, reconnecting…" };
    default:
      return { title, detail: null };
  }
}

/**
 * What a stop left undone, in words, or null when it did everything: each motion
 * service that did not say it had ended its teleop, with why, since its teleop may
 * still move an arm at the next pose it is sent.
 */
export function stopProblem(stopped: Stopped): string | null {
  const problems = stopped.teleop.filter((t) => t.problem !== null);
  if (problems.length === 0) return null;
  return `Teleop not ended on ${problems
    .map((t) => `${t.service}: ${t.problem}`)
    .join("; ")}`;
}

/**
 * Whether a key press is the shortcut for Stop: Command-period on a Mac, the
 * long-standing "cancel" there, and Control-period elsewhere.
 */
export function isStopKey(press: KeyPress, mac: boolean): boolean {
  if (press.key !== "." || press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

/**
 * What the machine popover shows:
 * - `key`: the machine wants an API key or refused one, or a key was just given and
 *   is being tried, so the fields stay put instead of flickering away and back;
 * - `connect`: nothing is connected, or the person asked to switch machines;
 * - `machine`: the machine being connected to, and what is on it.
 */
export type MenuView = "connect" | "key" | "machine";

export function menuView(
  status: MachineStatus | null,
  { switching, tryingKey }: { switching: boolean; tryingKey: boolean },
): MenuView {
  if (!status || status.state === "idle") return "connect";
  if (status.keyProblem) return "key";
  if (tryingKey && status.state === "connecting" && status.problem === null) {
    return "key";
  }
  return switching ? "connect" : "machine";
}

/** What the key fields say about why they are there. */
export function keyProblemWords(status: MachineStatus | null): string {
  return status?.keyProblem === "refused"
    ? "Refused that API key. Check that the ID and the key belong together."
    : "Needs an API key to connect.";
}

/** What a machine offers beyond its plots and controls: a log, and a configuration. */
export interface MachineFiles {
  /** Its log can be read. */
  log: boolean;
  /** Its configuration can be read. */
  config: boolean;
  /** Why the configuration may not be changed here, when it may not. */
  editProblem: string | null;
}

const NO_FILES: MachineFiles = { log: false, config: false, editProblem: null };

/**
 * What `status`'s machine offers: everything when this app runs it; what Disrupt's
 * access service on it serves otherwise; nothing without either.
 */
export function machineFiles(status: MachineStatus | null): MachineFiles {
  if (status?.run) return { log: true, config: true, editProblem: null };
  const access = status && status.state !== "idle" ? status.access : null;
  if (!access) return NO_FILES;
  return {
    log: access.logFile !== null && access.logProblem === null,
    config: access.configFile !== null && access.configProblem === null,
    editProblem: access.editable
      ? null
      : (access.editProblem ??
        "The access service on this machine does not change its configuration"),
  };
}
