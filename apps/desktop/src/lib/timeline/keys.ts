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

/**
 * Which end of a range a key sets at the playhead, as an editor's I and O set its in and
 * out points; neither means anything in Foxglove. Only with no other key held.
 */
export function rangeEndKey(press: KeyPress): "from" | "to" | null {
  if (press.metaKey || press.ctrlKey || press.altKey || press.shiftKey)
    return null;
  switch (press.key) {
    case "i":
    case "I":
      return "from";
    case "o":
    case "O":
      return "to";
    default:
      return null;
  }
}

/**
 * What a key pressed on the tracks does with the range: Z zooms to it, Command-C (Control
 * elsewhere) copies its times, Escape lets it go.
 */
export function rangeKey(
  press: KeyPress,
  mac: boolean,
): "zoom" | "copy" | "clear" | null {
  const command = mac ? press.metaKey : press.ctrlKey;
  const other = mac ? press.ctrlKey : press.metaKey;
  if (press.altKey || press.shiftKey || other) return null;
  const key = press.key.toLowerCase();
  if (command) return key === "c" ? "copy" : null;
  if (key === "z") return "zoom";
  if (press.key === "Escape") return "clear";
  return null;
}

/**
 * Whether a key press marks an event, as Foxglove's Command-E does: over the range when
 * there is one, at the playhead when not. Control-E off a Mac.
 */
export function isEventKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "e") return false;
  if (press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

/**
 * Whether a key press exports the range to a new MCAP file: Shift-Command-E (Shift-Control
 * off a Mac), beside Command-E for an event over it, as editors put Export on Shift and a
 * letter; Foxglove gives it no meaning.
 */
export function isExportKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "e") return false;
  if (press.altKey || !press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}
