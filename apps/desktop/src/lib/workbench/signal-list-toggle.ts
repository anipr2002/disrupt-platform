/**
 * Rules for hiding the signal list so the plots get the whole window.
 */

/** The parts of a key press that decide whether it toggles the list. */
export interface KeyPress {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/**
 * Whether a key press shows or hides the signal list: Command-B on a Mac and
 * Control-B elsewhere, the shortcut editors use for their side bar.
 *
 * Control-B on a Mac is left to text fields, which use it to move back a character.
 */
export function isToggleListKey(press: KeyPress, mac: boolean): boolean {
  if (press.key.toLowerCase() !== "b") return false;
  if (press.altKey || press.shiftKey) return false;
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}

const SHOWN = "shown";
const HIDDEN = "hidden";

/** Reads the saved choice. The list is shown unless it was deliberately hidden. */
export function parseListShown(saved: string | null): boolean {
  return saved !== HIDDEN;
}

export function serializeListShown(shown: boolean): string {
  return shown ? SHOWN : HIDDEN;
}
