/**
 * Checks on a machine's configuration before it is saved. viam-server checks the rest
 * when it applies it, and says what it thinks in its log.
 */

/** What is wrong with `text` as a configuration, or null when it can be saved. */
export function configProblem(text: string): string | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    // Engines start their messages with their own "JSON Parse error:" or the like.
    const reason = (
      error instanceof Error ? error.message : String(error)
    ).replace(/^JSON(\.parse)?[^:]*:\s*/i, "");
    return `Not JSON: ${reason}`;
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return "A configuration is a JSON object, in { }";
  }
  return null;
}

/** Whether a key press is the shortcut for saving: ⌘S on a Mac, Ctrl+S elsewhere. */
export function isSaveKey(
  press: {
    key: string;
    metaKey: boolean;
    ctrlKey: boolean;
    altKey: boolean;
    shiftKey: boolean;
  },
  mac: boolean,
): boolean {
  if (press.key.toLowerCase() !== "s" || press.altKey || press.shiftKey) {
    return false;
  }
  return mac
    ? press.metaKey && !press.ctrlKey
    : press.ctrlKey && !press.metaKey;
}
