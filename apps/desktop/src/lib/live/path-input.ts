/**
 * The rules of the field a message path is typed into for a plot: what a suggestion
 * does to the text, and what each key does while suggestions are shown. The checking
 * and the suggestions themselves come from Rust (`bridge_path`); kept free of React so
 * these rules can be tested.
 */

import { MOST_SIGNALS } from "@/lib/dashboard/layout";
import type { Suggestion } from "./bridge";

/** `text` with `suggestion` put in place of the part from `replace[0]` to `replace[1]`. */
export function applySuggestion(
  text: string,
  replace: readonly [number, number],
  suggestion: Suggestion,
): { text: string; cursor: number } {
  const start = Math.max(0, Math.min(replace[0], text.length));
  const end = Math.max(start, Math.min(replace[1], text.length));
  const next = text.slice(0, start) + suggestion.text + text.slice(end);
  return { text: next, cursor: start + suggestion.text.length };
}

/** What a key does in the field while `count` suggestions are shown. */
export type KeyAction =
  | { kind: "move"; to: number }
  | { kind: "take" }
  | { kind: "close" }
  | { kind: "none" };

/**
 * Arrows move through the suggestions, round at either end; Tab takes the one
 * highlighted, as does Enter while one is highlighted (otherwise Enter adds the path);
 * Escape puts the suggestions away.
 */
export function keyAction(
  key: string,
  shown: boolean,
  count: number,
  highlighted: number,
): KeyAction {
  if (!shown || count === 0) return { kind: "none" };
  switch (key) {
    case "ArrowDown":
      return { kind: "move", to: (highlighted + 1 + count) % count };
    case "ArrowUp":
      return {
        kind: "move",
        to: highlighted < 0 ? count - 1 : (highlighted - 1 + count) % count,
      };
    case "Tab":
      return { kind: "take" };
    case "Enter":
      return highlighted >= 0 ? { kind: "take" } : { kind: "none" };
    case "Escape":
      return { kind: "close" };
    default:
      return { kind: "none" };
  }
}

/** `paths` with `path` added at the end, once, and no more than a plot shows. */
export function addPath(paths: readonly string[], path: string): string[] {
  const trimmed = path.trim();
  if (trimmed === "" || paths.includes(trimmed)) return [...paths];
  return [...paths, trimmed].slice(0, MOST_SIGNALS);
}

/** The problem's part of the text, to underline, when it is not empty. */
export function problemSpan(
  text: string,
  problem: { start: number; end: number } | null,
): { before: string; at: string; after: string } | null {
  if (!problem) return null;
  const start = Math.min(problem.start, text.length);
  const end = Math.min(Math.max(problem.end, start), text.length);
  if (end === start) return null;
  return {
    before: text.slice(0, start),
    at: text.slice(start, end),
    after: text.slice(end),
  };
}
