/**
 * The command palette: everything the app can reach by typing. Which items there are
 * for the app's state, how typing narrows and orders them, and what each one does.
 * Kept free of React so the rules can be tested; the component only draws them.
 */

import type { MachineStatus, SignalInfo } from "@/lib/datalink/client";
import { controllableOf } from "./controls";
import { addPlot, type Layout, toggleSignal } from "./layout";
import { canMove, kindOf } from "./machine";
import { MAX_SIGNALS_PER_PLOT } from "./palette";
import { type RecentMachine, recentId } from "./recent-machines";
import { searchSignals } from "./search";
import type { KeyPress } from "./signal-list-toggle";

/** What running an item does. */
export type Command =
  | { kind: "control"; component: string }
  | { kind: "plot"; signal: string }
  /** Connects to a machine used before, or runs it again from its configuration. */
  | { kind: "connect"; to: string }
  /** Opens the machine popover, at the place to type an address. */
  | { kind: "open-machine"; switching: boolean }
  | { kind: "disconnect" }
  | { kind: "run-again"; config: string }
  | { kind: "edit-config" }
  | { kind: "agents" }
  | { kind: "toggle-list" }
  | { kind: "toggle-controls" }
  | { kind: "add-plot" }
  | { kind: "recordings" }
  | { kind: "back-to-live" }
  | { kind: "stop" };

/** The kinds of item, in the order they are listed before anything is typed. */
export type Group = "actions" | "components" | "machines" | "signals";

export const GROUP_TITLES: Record<Group, string> = {
  actions: "Actions",
  components: "Components",
  machines: "Recent machines",
  signals: "Signals",
};

export interface PaletteItem {
  /** Unique among the items. */
  id: string;
  group: Group;
  /** What happens, as a verb: "Control", "Plot", "Add a plot". */
  verb: string;
  /** What it happens to, when anything: a component's or a signal's name. */
  subject: string | null;
  /** A quiet word or two at the end of the row: a component's kind, a unit. */
  detail: string | null;
  /** The item's own shortcut, as it reads on this computer: "⌘B". */
  shortcut: string | null;
  /** Words that find the item without being shown. */
  keywords: string | null;
  command: Command;
}

/** What the palette needs to know about the app to offer the right items. */
export interface PaletteState {
  status: MachineStatus | null;
  recent: readonly RecentMachine[];
  /** The signals on screen: the connected machine's, or the demo's. */
  signals: readonly SignalInfo[];
  layout: Layout | null;
  listShown: boolean;
  controlShown: boolean;
  /** Whether the control panel can be opened: connected, with a component. */
  drivable: boolean;
  /** Whether recordings are kept, so there is a list of them to open. */
  recordings: boolean;
  /**
   * Whether a recording is being played back. The machine is then out of reach of
   * the palette, except for Stop.
   */
  playing: boolean;
  mac: boolean;
}

/** The most items listed once something is typed: the rest are a few letters away. */
export const MOST_SHOWN = 50;

/**
 * Whether a key press opens or closes the palette: ⌘K on a Mac and Ctrl+K elsewhere,
 * as in most editors and launchers. Ctrl+K on a Mac is left to text fields, which use
 * it to delete to the end of the line.
 */
export function isPaletteKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "k") return false;
  if (press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

/** How a shortcut with the platform's command key reads: "⌘B" or "Ctrl+B". */
export function shortcutWords(key: string, mac: boolean): string {
  return mac ? `⌘${key}` : `Ctrl+${key}`;
}

const action = (
  id: string,
  verb: string,
  command: Command,
  more: Partial<PaletteItem> = {},
): PaletteItem => ({
  id: `action:${id}`,
  group: "actions",
  verb,
  subject: null,
  detail: null,
  shortcut: null,
  keywords: null,
  command,
  ...more,
});

/** Every item the palette offers for `state`, grouped and in the order listed. */
export function paletteItems(state: PaletteState): PaletteItem[] {
  const { status, layout, mac } = state;
  const machineState = status?.state ?? "idle";
  const idle = machineState === "idle";
  const run = status?.run ?? null;
  const items: PaletteItem[] = [];

  if (layout)
    items.push(action("add-plot", "Add a plot", { kind: "add-plot" }));
  items.push(
    action(
      "toggle-list",
      state.listShown ? "Hide signal list" : "Show signal list",
      { kind: "toggle-list" },
      { shortcut: shortcutWords("B", mac) },
    ),
  );
  if (state.drivable) {
    items.push(
      action(
        "toggle-controls",
        state.controlShown ? "Hide controls" : "Show controls",
        { kind: "toggle-controls" },
      ),
    );
  }
  items.push(
    action(
      "agents",
      "Open agent access",
      { kind: "agents" },
      { keywords: "agents rules allow ask refuse mcp" },
    ),
  );
  if (state.playing) {
    items.push(
      action(
        "back-to-live",
        "Back to live",
        { kind: "back-to-live" },
        { keywords: "recording playback stop playing" },
      ),
    );
  } else if (state.recordings) {
    items.push(
      action(
        "recordings",
        "Open recordings",
        { kind: "recordings" },
        { keywords: "record replay playback keep mcap" },
      ),
    );
  }
  if (run && !state.playing) {
    items.push(
      action(
        "edit-config",
        "Edit configuration",
        { kind: "edit-config" },
        { keywords: "config json" },
      ),
    );
    if (!run.running) {
      items.push(
        action(
          "run-again",
          "Run again",
          { kind: "run-again", config: run.config },
          { subject: run.config, keywords: "viam-server restart" },
        ),
      );
    }
  }
  if (!state.playing) {
    items.push(
      idle
        ? action(
            "connect",
            "Connect to a machine…",
            { kind: "open-machine", switching: false },
            { keywords: "address viam-server" },
          )
        : action(
            "switch",
            "Switch machine…",
            { kind: "open-machine", switching: true },
            { keywords: "connect address" },
          ),
    );
  }
  if (!idle && !state.playing) {
    items.push(
      action(
        "disconnect",
        // Letting go of a machine this app started stops it.
        run ? "Shut down" : "Disconnect",
        { kind: "disconnect" },
        { subject: status?.address ?? null },
      ),
    );
  }
  if (machineState === "connected" && status && canMove(status.resources)) {
    items.push(
      action(
        "stop",
        "Stop everything that can move",
        { kind: "stop" },
        { shortcut: shortcutWords(".", mac) },
      ),
    );
  }

  if (state.drivable && status) {
    for (const component of controllableOf(status.resources)) {
      items.push({
        id: `component:${component.name}`,
        group: "components",
        verb: "Control",
        subject: component.name,
        detail: kindOf(component.api),
        shortcut: null,
        keywords: null,
        command: { kind: "control", component: component.name },
      });
    }
  }

  const current = run?.config ?? status?.address ?? null;
  for (const machine of state.playing ? [] : state.recent) {
    const id = recentId(machine);
    if (id === current) continue;
    items.push({
      id: `machine:${id}`,
      group: "machines",
      verb: machine.config ? "Run" : idle ? "Connect to" : "Switch to",
      subject: id,
      detail:
        machine.components.length > 0 ? machine.components.join(", ") : null,
      shortcut: null,
      keywords: null,
      command: { kind: "connect", to: id },
    });
  }

  if (layout) {
    const active = layout.plots.find((plot) => plot.id === layout.active);
    const shown = new Set(active?.signals.map((signal) => signal.name));
    const room =
      active !== undefined && active.signals.length < MAX_SIGNALS_PER_PLOT;
    for (const signal of state.signals) {
      const plotted = shown.has(signal.name);
      items.push({
        id: `signal:${signal.name}`,
        group: "signals",
        verb: plotted ? "Remove" : "Plot",
        subject: signal.name,
        detail: plotted || room ? signal.unit || null : "on a new plot",
        shortcut: null,
        keywords: null,
        command: { kind: "plot", signal: signal.name },
      });
    }
  }
  return items;
}

/**
 * The text typing is matched against. The name comes first: how early a match starts
 * counts towards its rank, so a verb in front would rank "Plot motor1/position" above
 * "Control motor1" only because "Plot" is shorter. The verb still matches.
 */
export function haystack(item: PaletteItem): string {
  return [item.subject, item.detail, item.verb, item.keywords]
    .filter((part) => part !== null && part !== "")
    .join(" ");
}

/** A run of items under one title; untitled once something is typed. */
export interface Section {
  group: Group | null;
  items: PaletteItem[];
}

const LISTED_UNTYPED: Group[] = ["actions", "components", "machines"];

/**
 * What the palette lists for `query`.
 *
 * With nothing typed: the actions, then the components, then the machines used
 * before, under their titles. Signals wait to be typed for; a machine can have
 * thousands. Once something is typed: one list of everything that matches, best
 * first, at most `MOST_SHOWN` long.
 */
export function arrange(
  items: readonly PaletteItem[],
  query: string,
): Section[] {
  if (query.trim() === "") {
    return LISTED_UNTYPED.map((group) => ({
      group,
      items: items.filter((item) => item.group === group),
    })).filter((section) => section.items.length > 0);
  }
  const found = searchSignals(items.map(haystack), query)
    .slice(0, MOST_SHOWN)
    .map((index) => items[index]);
  return found.length > 0 ? [{ group: null, items: found }] : [];
}

/**
 * The row highlighted after a key press, moving through `count` rows and wrapping at
 * either end; null for a key that does not move it.
 */
export function moveHighlight(
  at: number,
  count: number,
  key: string,
): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowDown":
      return (at + 1) % count;
    case "ArrowUp":
      return (at - 1 + count) % count;
    default:
      return null;
  }
}

/**
 * The layout with `name` plotted, or taken out of the plot being edited if it is
 * there already. A signal with no room in that plot, or no plot to go to, gets a new
 * plot with the id `newPlotId`.
 */
export function plotSignal(
  layout: Layout,
  name: string,
  newPlotId: string,
): Layout {
  const active = layout.plots.find((plot) => plot.id === layout.active);
  const fits =
    active !== undefined &&
    (active.signals.some((signal) => signal.name === name) ||
      active.signals.length < MAX_SIGNALS_PER_PLOT);
  return fits
    ? toggleSignal(layout, name, newPlotId)
    : toggleSignal(addPlot(layout, newPlotId), name, newPlotId);
}

/** What the app does for each command. The workbench provides them. */
export interface Handlers {
  control: (component: string) => void;
  changeLayout: (edit: (layout: Layout) => Layout) => void;
  /**
   * Connects to a machine used before, by its `recentId`, or runs one from its
   * configuration file, showing how that goes in the machine popover.
   */
  connect: (to: string) => void;
  openMachine: (switching: boolean) => void;
  disconnect: () => void;
  editConfig: () => void;
  openAgents: () => void;
  openRecordings: () => void;
  backToLive: () => void;
  toggleList: () => void;
  toggleControls: () => void;
  stop: () => void;
  /** A fresh id for a plot. */
  newId: () => string;
}

export function runCommand(command: Command, on: Handlers): void {
  switch (command.kind) {
    case "control":
      on.control(command.component);
      break;
    case "plot": {
      const id = on.newId();
      on.changeLayout((layout) => plotSignal(layout, command.signal, id));
      break;
    }
    case "connect":
      on.connect(command.to);
      break;
    case "open-machine":
      on.openMachine(command.switching);
      break;
    case "disconnect":
      on.disconnect();
      break;
    case "run-again":
      on.connect(command.config);
      break;
    case "edit-config":
      on.editConfig();
      break;
    case "agents":
      on.openAgents();
      break;
    case "recordings":
      on.openRecordings();
      break;
    case "back-to-live":
      on.backToLive();
      break;
    case "toggle-list":
      on.toggleList();
      break;
    case "toggle-controls":
      on.toggleControls();
      break;
    case "add-plot": {
      const id = on.newId();
      on.changeLayout((layout) => addPlot(layout, id));
      break;
    }
    case "stop":
      on.stop();
      break;
  }
}
