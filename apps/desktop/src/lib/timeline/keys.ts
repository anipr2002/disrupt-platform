/**
 * The timeline's keys: Command-J on a Mac and Control-J elsewhere shows or hides it,
 * as editors show and hide their bottom panel; with the tracks in focus, = and - zoom
 * in and out around the playhead and 0 shows everything. None of these means anything
 * in Foxglove, whose playback keys the bar keeps.
 */

import type { KeyPress } from "../workbench/signal-list-toggle";

/** Whether a key press shows or hides the timeline. */
export function isTimelineKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "j") return false;
  if (press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

/** What a key pressed on the tracks does to the zoom, or null for none. */
export function zoomKey(press: KeyPress): "in" | "out" | "all" | null {
  if (press.metaKey || press.ctrlKey || press.altKey) return null;
  switch (press.key) {
    case "=":
    case "+":
      return "in";
    case "-":
    case "_":
      return "out";
    case "0":
      return "all";
    default:
      return null;
  }
}
