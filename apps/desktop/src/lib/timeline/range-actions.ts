/**
 * What can be done with the range, in the order its menu lists them. One list for the
 * playback bar's menu (a recording) and the timeline's (a live source), so a new thing
 * to do with a range is added here once, with its id, words and shortcut, and given
 * what it does where the menu is drawn (`components/timeline/range-menu.tsx`).
 */

/** Each thing a range's menu can do. */
export type RangeActionId =
  | "zoom"
  | "copy"
  | "event"
  | "export"
  | "video"
  | "ask";

/** One line of the menu. */
export interface RangeAction {
  id: RangeActionId;
  label: string;
  /** The keys that do the same, as the menu shows them, or none. */
  shortcut?: string;
}

/** What the source open allows to be done with its range. */
export interface RangeAllows {
  /**
   * A recording, whose events are kept beside it and which can be exported, to a file
   * or as a video.
   */
  recording: boolean;
  /** Whether there is an assistant to ask, and a name to tell it the source by. */
  assistant: boolean;
}

/** The lines of the range's menu for a source that allows `allows`. */
export function rangeActions(allows: RangeAllows, mac: boolean): RangeAction[] {
  const actions: RangeAction[] = [
    { id: "zoom", label: "Zoom the tracks to it", shortcut: "Z" },
    {
      id: "copy",
      label: "Copy its start and end",
      shortcut: mac ? "⌘C" : "Ctrl+C",
    },
  ];
  if (allows.recording)
    actions.push(
      {
        id: "event",
        label: "Mark it as an event",
        shortcut: mac ? "⌘E" : "Ctrl+E",
      },
      {
        id: "export",
        label: "Export it to a new file",
        shortcut: mac ? "⇧⌘E" : "Ctrl+Shift+E",
      },
      // As the dashboard draws it; from the palette by keyboard.
      { id: "video", label: "Export it as a video" },
    );
  if (allows.assistant)
    actions.push({ id: "ask", label: "Ask the assistant about it" });
  return actions;
}
