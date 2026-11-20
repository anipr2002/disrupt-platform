/**
 * The Scene's tools and their keys, and what a click does with each: select, measure
 * between two things, or move and turn a frame with the gizmo. Kept free of the page
 * so the rules can be tested.
 */

import type { Along } from "./view";

/** What a click in the view or the World tree does. */
export type SceneTool = "select" | "measure" | "translate" | "rotate";

/** Each tool's key, as its tooltip says it. */
export const TOOL_KEYS: Record<SceneTool, string> = {
  select: "V",
  measure: "M",
  translate: "T",
  rotate: "R",
};

/** The key that turns build mode on and off, and the one that adds an obstacle in it. */
export const BUILD_KEY = "B";
export const OBSTACLE_KEY = "O";

/** The key that moves the selected arm (move mode), as its tooltip says it. */
export const MOVE_KEY = "E";

/** What a key does on the Scene page. */
export type SceneAction =
  | { kind: "tool"; tool: SceneTool }
  | { kind: "fit" }
  | { kind: "axes" }
  | { kind: "grid" }
  | { kind: "readout" }
  | { kind: "snap" }
  | { kind: "tree" }
  | { kind: "escape" }
  | { kind: "build" }
  | { kind: "obstacle" }
  | { kind: "delete" }
  | { kind: "save" }
  | { kind: "move" }
  | { kind: "enter" }
  | { kind: "look"; along: Along };

/**
 * What `event` does on the Scene page, or null for a key it leaves alone: a tool's
 * letter picks the tool, F fits the view, A and G show or hide the axes and the grid,
 * L gives numbers in the world or the parent, S snaps the gizmo, 1, 3 and 7 look from
 * the front, the side and above, Escape lets go of what is proposed, measured or
 * selected, in that order, and Command-B (Control-B off a Mac) shows or hides the
 * World tree. B turns build mode on and off, O adds an obstacle in it, Delete or
 * Backspace takes out the obstacle selected, and Command-S (Control-S) saves what
 * build mode changed. E moves the selected arm (move mode) and Enter plans its goal or
 * runs the plan. Other letters held with Command, Control or Alt are the app's.
 */
export function sceneKey(
  event: {
    key: string;
    shiftKey: boolean;
    altKey: boolean;
    ctrlKey: boolean;
    metaKey: boolean;
  },
  mac: boolean,
): SceneAction | null {
  const command = mac ? event.metaKey : event.ctrlKey;
  if (command && !event.altKey && event.key.toLowerCase() === "b")
    return { kind: "tree" };
  if (
    command &&
    !event.altKey &&
    !event.shiftKey &&
    event.key.toLowerCase() === "s"
  )
    return { kind: "save" };
  if (event.altKey || event.ctrlKey || event.metaKey) return null;
  if (event.key === "Escape") return { kind: "escape" };
  if (event.key === "Delete" || event.key === "Backspace")
    return { kind: "delete" };
  if (event.key === "Enter") return event.shiftKey ? null : { kind: "enter" };
  if (event.shiftKey) return null;
  switch (event.key.toLowerCase()) {
    case "v":
      return { kind: "tool", tool: "select" };
    case "m":
      return { kind: "tool", tool: "measure" };
    case "t":
      return { kind: "tool", tool: "translate" };
    case "r":
      return { kind: "tool", tool: "rotate" };
    case "f":
      return { kind: "fit" };
    case "a":
      return { kind: "axes" };
    case "g":
      return { kind: "grid" };
    case "l":
      return { kind: "readout" };
    case "s":
      return { kind: "snap" };
    case "b":
      return { kind: "build" };
    case "o":
      return { kind: "obstacle" };
    case "e":
      return { kind: "move" };
    case "1":
      return { kind: "look", along: "front" };
    case "3":
      return { kind: "look", along: "side" };
    case "7":
      return { kind: "look", along: "top" };
    default:
      return null;
  }
}

/** What is selected, and what is measured from and to, by the World tree's ids. */
export interface Picking {
  selected: string | null;
  /** Nothing, the first thing, or both. */
  measured: readonly string[];
}

export const NOTHING_PICKED: Picking = { selected: null, measured: [] };

/**
 * What is selected and measured after a click on `id` (null for empty space) with
 * `tool`. With the measure tool, or with Shift held, a click measures: the first
 * thing, then the second; a third starts again. Shift-clicking with something
 * selected measures from it. A plain click selects, and lets go of a measurement.
 */
export function picked(
  state: Picking,
  id: string | null,
  tool: SceneTool,
  add: boolean,
): Picking {
  if (tool === "measure" || add) {
    if (id === null) return state;
    const from =
      tool !== "measure" && state.measured.length === 0 && state.selected
        ? [state.selected]
        : state.measured.length === 2
          ? []
          : [...state.measured];
    if (from.length === 1 && from[0] === id) return { ...state, selected: id };
    const measured = [...from, id];
    // Shift with nothing selected yet selects, as a plain click does.
    if (tool !== "measure" && measured.length === 1)
      return { selected: id, measured: [] };
    return {
      selected: tool === "measure" ? id : (state.selected ?? id),
      measured,
    };
  }
  return { selected: id, measured: [] };
}
