/**
 * The factory floor: a panel for every robot this app knows, so trouble anywhere on the
 * floor is seen at a glance. Built from the home screen's rows (`machineRows`), so it
 * knows exactly what the home screen knows: the machine connected to, the machines
 * remembered and made, and whether anything answers at each address. Kept free of React
 * so the rules can be tested.
 */

import type { MachineRow } from "./home";

/** Where a robot on the floor stands. */
export type FloorState =
  /** The engine is connected to it. */
  | "connected"
  /** The engine is reaching for it, or for it again. */
  | "connecting"
  /** Something answers at its address. */
  | "up"
  /** Nothing answers at its address. */
  | "silent"
  /** Known to be down. */
  | "down"
  /** Not asked, or not answered yet: run from a file this app is not running now. */
  | "unknown";

export interface FloorPanel {
  /** The row's id, so a panel can be opened as its row on the home screen is. */
  id: string;
  title: string;
  /** The names of its components when last seen. */
  components: string[];
  state: FloorState;
  /** A line saying what is wrong, as a warning; null when nothing is. */
  warning: string | null;
  /** Made up, standing in for a robot the app does not reach yet. */
  sample: boolean;
}

/** What each state is called on its panel. */
export const FLOOR_STATE_WORDS: Record<FloorState, string> = {
  connected: "Connected",
  connecting: "Connecting…",
  up: "Up",
  silent: "Not answering",
  down: "Down",
  unknown: "Not running",
};

/**
 * A made-up robot that is down, so the floor shows what a warning looks like before
 * the app reaches more than one machine at once. Remove it once it does.
 */
export const SAMPLE_DOWN: FloorPanel = {
  id: "sample:welder-2",
  title: "welder-2",
  components: ["arm", "torch", "camera"],
  state: "down",
  warning: "welder-2 is down",
  sample: true,
};

/** Trouble first, then what is live, then the rest, so the eye lands on what is wrong. */
const ORDER: Record<FloorState, number> = {
  down: 0,
  connecting: 1,
  connected: 2,
  up: 3,
  silent: 4,
  unknown: 5,
};

function stateOf(row: MachineRow): FloorState {
  if (row.state === "connected") return "connected";
  if (row.state !== null) return "connecting";
  if (row.up === true) return "up";
  if (row.up === false) return "silent";
  return "unknown";
}

/**
 * The floor's panels: one per row of the home screen but the demo, which is no robot,
 * and the samples. A warning goes on the panel of a machine connected to that viam-server
 * says has parts failing (`failing`, in words, such as "2 failing"), and of one that
 * is lost. Within a state, panels keep the home screen's order.
 */
export function floorPanels(
  rows: readonly MachineRow[],
  {
    failing = null,
    samples = [SAMPLE_DOWN],
  }: {
    /** The connected machine's failing parts, in words; null when none are. */
    failing?: string | null;
    samples?: readonly FloorPanel[];
  } = {},
): FloorPanel[] {
  const panels = rows
    .filter((row) => row.reach !== "demo")
    .map((row): FloorPanel => {
      const state = stateOf(row);
      const warning =
        row.state === "reconnecting"
          ? `${row.title} is lost, reconnecting`
          : state === "connected" && failing
            ? `${row.title} has ${failing}`
            : null;
      return {
        id: row.id,
        title: row.title,
        components: row.components,
        state,
        warning,
        sample: false,
      };
    });
  return [...samples, ...panels]
    .map((panel, index) => ({ panel, index }))
    .sort(
      (a, b) =>
        ORDER[a.panel.state] - ORDER[b.panel.state] || a.index - b.index,
    )
    .map(({ panel }) => panel);
}

/** How many panels carry a warning, in words for under the title; null when none do. */
export function warningWords(panels: readonly FloorPanel[]): string | null {
  const count = panels.filter((panel) => panel.warning !== null).length;
  if (count === 0) return null;
  return count === 1 ? "1 warning" : `${count} warnings`;
}
