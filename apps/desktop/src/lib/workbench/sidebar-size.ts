/**
 * Rules for collapsing the sidebar to its icons, kept free of React so they can be
 * tested; `Sidebar` only draws them.
 *
 * Until the person chooses, the window's width decides: names from 1280 px, icons
 * below it, so the data has the room. Once they collapse or expand it, that choice
 * holds at every width and across reloads.
 */

import type { KeyPress } from "./signal-list-toggle";

/** How the sidebar is shown: each place with its name, or only its icon. */
export type SidebarSize = "names" | "icons";

/** What the person chose, or null to let the window's width decide. */
export type SidebarChoice = SidebarSize | null;

/** Where the choice is kept in local storage. */
export const SIDEBAR_KEY = "disrupt.sidebar.v1";

/** The width from which the sidebar shows names when nobody has chosen: 80rem. */
export const WIDE_QUERY = "(min-width: 80rem)";

/** Reads the saved choice; anything else is no choice. */
export function parseSidebarChoice(saved: string | null): SidebarChoice {
  return saved === "names" || saved === "icons" ? saved : null;
}

/** How the sidebar is shown in a window `wide` or not. */
export function sidebarSize(choice: SidebarChoice, wide: boolean): SidebarSize {
  return choice ?? (wide ? "names" : "icons");
}

/** The choice that turns the sidebar from how it is shown now to the other way. */
export function toggledSidebar(
  choice: SidebarChoice,
  wide: boolean,
): SidebarSize {
  return sidebarSize(choice, wide) === "names" ? "icons" : "names";
}

/**
 * The sidebar's `data-sidebar`, which the `collapsed:` variant in `globals.css`
 * reads. With no choice it is `auto`, and the stylesheet decides by the window's
 * width, so the first paint is right before any script has run.
 */
export function sidebarAttribute(choice: SidebarChoice): SidebarSize | "auto" {
  return choice ?? "auto";
}

/**
 * Whether a key press collapses or expands the sidebar: "[" alone, the key Foxglove
 * gives its left sidebar. Alt is allowed, since some layouts type "[" with it; never
 * while typing (the caller checks the focus).
 */
export function isSidebarKey(press: KeyPress): boolean {
  return press.key === "[" && !press.metaKey && !press.ctrlKey;
}

/**
 * How a press on the collapse button moves the rail. A click with the pointer has a
 * click count (`detail`) of one or more, and the rail morphs; Enter or Space on the
 * focused button has none, and it changes at once, as everything does from the
 * keyboard.
 */
export function toggleMotion(detail: number): "slide" | "instant" {
  return detail > 0 ? "slide" : "instant";
}

/**
 * "2 failing" as its count, which stays when the sidebar is collapsed, and the words
 * after it, which go. Without a count, everything is the count.
 */
export function splitFailing(failing: string): {
  count: string;
  words: string;
} {
  const match = /^(\d+)(\D.*)$/.exec(failing);
  return match
    ? { count: match[1] ?? failing, words: match[2] ?? "" }
    : { count: failing, words: "" };
}
