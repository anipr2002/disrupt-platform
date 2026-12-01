/**
 * Whether the person last used the keyboard or the pointer, for motion that should
 * play after a click and never after a key press (AGENTS.md, "Keyboard first").
 *
 * A label that changes because of a key (a shortcut, Enter on a focused button, typing
 * into the field beside it) changes at once; the same change after a click morphs.
 * Kept for the whole window rather than per control, since the change often lands
 * later than the press that caused it: "Saving" turns back into "Save" when the
 * engine answers, and should do so the way the press began.
 */

/** The two ways a person reaches the app. */
export type Input = "keyboard" | "pointer";

let last: Input = "pointer";
let watchers = 0;
let unwatch: (() => void) | null = null;

/** Which the person used last. The pointer until a key is pressed. */
export function lastInput(): Input {
  return last;
}

/** Records `kind` as the last input. */
export function noteInput(kind: Input): void {
  last = kind;
}

/**
 * Follows key and pointer presses on `target` (the window) until the returned function
 * is called. Every caller shares one pair of listeners, removed with the last caller.
 * They listen in the capture phase, so a control that stops a press from bubbling
 * still counts.
 */
export function watchInput(target: EventTarget): () => void {
  if (watchers === 0) {
    const key = () => noteInput("keyboard");
    const pointer = () => noteInput("pointer");
    // An options object, not `true`: Node's EventTarget, which the unit tests use,
    // does not remove a listener added with the boolean form.
    const capture = { capture: true };
    target.addEventListener("keydown", key, capture);
    target.addEventListener("pointerdown", pointer, capture);
    unwatch = () => {
      target.removeEventListener("keydown", key, capture);
      target.removeEventListener("pointerdown", pointer, capture);
    };
  }
  watchers += 1;
  let done = false;
  return () => {
    if (done) return;
    done = true;
    watchers -= 1;
    if (watchers === 0) {
      unwatch?.();
      unwatch = null;
    }
  };
}
