/**
 * Asking for a new dashboard variable from anywhere on the page, such as a message path
 * field offering `$name` for a variable not set yet: the dashboard shown opens its
 * Variables with the name filled in, for the person to give it a value. One dashboard
 * listens at a time.
 */

type Listener = (name: string) => void;

let listener: Listener | null = null;

/** Makes the dashboard shown open its Variables when asked; gives back how to stop. */
export function onVariableAsked(next: Listener): () => void {
  listener = next;
  return () => {
    if (listener === next) listener = null;
  };
}

/**
 * Opens the dashboard's Variables to add one named `name` (without its `$`; empty for
 * a name to type). False when no dashboard is shown to ask.
 */
export function askForVariable(name = ""): boolean {
  if (!listener) return false;
  listener(name.replace(/^\$/, ""));
  return true;
}
