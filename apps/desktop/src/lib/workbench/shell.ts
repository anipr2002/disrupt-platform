/**
 * A shell on the machine, through viam-server's own shell service: which services
 * offer one, the key that shows it, how its end is put, and how its terminal looks.
 * Kept free of React and of the terminal library so the rules can be tested.
 */

import type { MachineResource } from "@/lib/datalink/client";
import type { MachineFiles } from "./machine";
import type { KeyPress } from "./signal-list-toggle";

/** The kind of resource viam-server's shell service is. */
export const SHELL_API = "rdk:service:shell";

/** The machine's shell services, by name. */
export function shellServicesOf(
  resources: readonly MachineResource[],
): string[] {
  return resources
    .filter((r) => r.api === SHELL_API)
    .map((r) => r.name)
    .sort();
}

/**
 * Ctrl+` shows and hides the shell, on every platform, as it does in most editors.
 * Matched by the key's place on the keyboard, so it works whatever the layout.
 */
export function isShellKey(press: KeyPress & { code?: string }): boolean {
  return (
    (press.code === "Backquote" || press.key === "`") &&
    press.ctrlKey &&
    !press.metaKey &&
    !press.altKey &&
    !press.shiftKey
  );
}

/** How a shell ended, as a sentence. */
export function endedWords(ended: string): string {
  switch (ended) {
    case "the shell exited":
      return "The shell exited.";
    case "closed":
      return "The shell was ended.";
    case "lost the machine":
      return "Lost the machine, and the shell with it.";
    default:
      // viam-server's name is written as viam-server even at the start of a sentence.
      return ended.startsWith("viam-server")
        ? `${ended}.`
        : `${ended.charAt(0).toUpperCase()}${ended.slice(1)}.`;
  }
}

/** What Return does in a shell that has ended. */
export const AGAIN_WORDS = "Press Return for a new shell.";

/** What Return types. */
export const RETURN = "\r";

/**
 * The terminal's colours: the app's own on white, and for the colours programs ask
 * for, ones that read on white. "White" text is a mid grey, so it still shows. The
 * terminal also darkens any colour too faint to read against the page.
 */
export const TERMINAL_THEME = {
  background: "#ffffff",
  foreground: "#18181b",
  cursor: "#18181b",
  cursorAccent: "#ffffff",
  // Indigo marks what is selected.
  selectionBackground: "#e0e7ff",
  selectionInactiveBackground: "#f4f4f5",
  black: "#18181b",
  red: "#dc2626",
  green: "#15803d",
  yellow: "#a16207",
  blue: "#1d4ed8",
  magenta: "#a21caf",
  cyan: "#0e7490",
  white: "#71717a",
  brightBlack: "#71717a",
  brightRed: "#ef4444",
  brightGreen: "#16a34a",
  brightYellow: "#ca8a04",
  brightBlue: "#2563eb",
  brightMagenta: "#c026d3",
  brightCyan: "#0891b2",
  brightWhite: "#a1a1aa",
} as const;

/** The least contrast against the page the terminal lets any text have. */
export const LEAST_CONTRAST = 4.5;

/** Where the shell in the drawer stands. */
export type ShellState =
  | { kind: "starting" }
  | { kind: "running" }
  /** It ended, said as a sentence; Return starts another. */
  | { kind: "ended"; words: string }
  /** It could not be started, or the link to the engine failed, and why. */
  | { kind: "failed"; words: string };

/**
 * The line written into the terminal when its shell ends, in the grey of the
 * terminal's palette, below whatever the shell wrote last.
 */
export function endedLine(words: string): string {
  return `\r\n\x1b[90m${words} ${AGAIN_WORDS}\x1b[0m\r\n`;
}

/**
 * Why the shell service cannot be added to the configuration here, as a sentence, or
 * null when it can: the file of a machine this app runs, or one served by Disrupt's
 * access service that lets it be changed.
 */
export function addShellProblem(files: MachineFiles): string | null {
  if (!files.config) {
    return "This app changes the configuration only of a machine it runs, or of one running Disrupt's access service.";
  }
  if (files.editProblem === null) return null;
  const why = files.editProblem.replace(/\.$/, "");
  return `${why.charAt(0).toUpperCase()}${why.slice(1)}.`;
}
