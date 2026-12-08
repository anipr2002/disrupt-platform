/**
 * Every keyboard shortcut the app has, grouped by where it works, for the sheet "?"
 * opens. Kept beside the code that handles each key: when a key changes there, it
 * changes here.
 */

import type { KeyPress } from "./signal-list-toggle";

export interface Shortcut {
  /** The keys, each as it reads on this computer: `["⌘", "K"]`. */
  keys: string[];
  /** What it does, as a verb. */
  does: string;
}

export interface ShortcutGroup {
  title: string;
  shortcuts: Shortcut[];
}

/**
 * The shortcuts for this computer: ⌘ on a Mac, Ctrl elsewhere. Those of the pages only
 * a Viam machine has (Configure and the Scene's build mode) only while those pages are
 * shown (`viamPagesShown`).
 */
export function shortcutGroups(
  mac: boolean,
  viamPages = false,
): ShortcutGroup[] {
  const cmd = mac ? "⌘" : "Ctrl";
  const shift = mac ? "⇧" : "Shift";
  const alt = mac ? "⌥" : "Alt";
  const ctrl = mac ? "⌃" : "Ctrl";
  const groups: ShortcutGroup[] = [
    {
      title: "Everywhere",
      shortcuts: [
        { keys: [cmd, "."], does: "Stop everything that can move" },
        { keys: [cmd, "K"], does: "Search or run anything" },
        { keys: ["?"], does: "Show these shortcuts" },
        { keys: [ctrl, "`"], does: "Show or hide the shell on the machine" },
        { keys: [cmd, "I"], does: "Show or hide the assistant" },
        { keys: ["["], does: "Collapse or expand the sidebar" },
      ],
    },
    {
      title: "Dashboards",
      shortcuts: [
        { keys: [cmd, "B"], does: "Show or hide the topics or signals" },
        { keys: [","], does: "Settings of the panel the keyboard is in" },
        { keys: ["Esc"], does: "Close the settings" },
        {
          keys: [shift, cmd, "↩"],
          does: "Fill the page with the panel, or restore it",
        },
        { keys: [alt, "←↑→↓"], does: "Go to the panel that way" },
        { keys: [alt, shift, "←↑→↓"], does: "Move the panel that way" },
        { keys: [cmd, "Z"], does: "Undo a change to the dashboard" },
        { keys: [shift, cmd, "Z"], does: "Redo it" },
      ],
    },
    {
      title: "Machines",
      shortcuts: [
        {
          keys: [cmd, "S"],
          does: "Save the configuration, or the Scene's build changes",
        },
      ],
    },
    {
      title: "Recordings",
      shortcuts: [
        { keys: ["Space"], does: "Play or pause" },
        { keys: ["←", "→"], does: "Step back or on 100 ms" },
        { keys: [shift, "←→"], does: "Step 10 ms" },
        { keys: [alt, "←→"], does: "Step 500 ms" },
        { keys: [shift, "↑↓"], does: "Faster or slower" },
        { keys: ["Home"], does: "Go to the start" },
        { keys: ["End"], does: "Go to the end, or follow live" },
      ],
    },
    {
      title: "Timeline",
      shortcuts: [
        { keys: [cmd, "J"], does: "Show or hide the timeline" },
        { keys: ["=", "-"], does: "Zoom the tracks in or out" },
        { keys: ["0"], does: "Show the whole time on the tracks" },
        { keys: [cmd, "Scroll"], does: "Zoom the tracks around the pointer" },
        { keys: ["I", "O"], does: "Start or end a range at the playhead" },
        { keys: ["Z"], does: "Zoom the tracks to the range" },
        { keys: [cmd, "C"], does: "Copy the range's start and end" },
        { keys: ["Esc"], does: "Let the range go" },
        {
          keys: [cmd, "E"],
          does: "Mark an event over the range, or at the playhead",
        },
        {
          keys: [shift, cmd, "E"],
          does: "Export the range to a new MCAP file",
        },
      ],
    },
    {
      title: "3D panel",
      shortcuts: [
        { keys: ["M"], does: "Measure between two points on the ground" },
        { keys: ["P"], does: "Publish a clicked point or pose" },
        { keys: ["Esc"], does: "Stop measuring or publishing" },
      ],
    },
    {
      title: "User Scripts panel",
      shortcuts: [{ keys: [cmd, "S"], does: "Save the script and run it" }],
    },
  ];
  return viamPages
    ? groups
    : groups.filter((group) => group.title !== "Machines");
}

/**
 * Whether a key press opens the sheet: "?" alone, as in most web apps, never while
 * typing (the caller checks the focus).
 */
export function isShortcutsKey(press: KeyPress): boolean {
  return press.key === "?" && !press.metaKey && !press.ctrlKey && !press.altKey;
}
