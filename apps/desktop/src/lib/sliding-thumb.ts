/**
 * Rules for the thumb that slides to the chosen option of a segmented control or a
 * row of tabs: which option is chosen, where it sits inside its row, and how the
 * thumb gets there. Kept free of React and the DOM's layout so they can be tested.
 */

import type { Input } from "@/lib/last-input";

/**
 * The chosen option of a row, however the row marks it: a radio's label holding a
 * checked input, a button standing for a radio, a tab, or a pressed button.
 */
export const CHOSEN =
  '[aria-checked="true"], [aria-selected="true"], [aria-pressed="true"], label:has(> input:checked)';

/**
 * What the thumb is drawn as: a raised pill, a quiet grey pill, an indigo-tinted pill
 * (a tool or a motor picked), or a line under a tab.
 */
export type ThumbLook = "raised" | "soft" | "tint" | "line";

/** Where the thumb sits inside its row, in pixels from the row's padding edge. */
export interface ThumbBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The part of an element its place inside its row is read from. */
export interface Placed {
  offsetLeft: number;
  offsetTop: number;
  offsetWidth: number;
  offsetHeight: number;
  offsetParent: Placed | null | unknown;
}

/**
 * Where `option` sits inside `row`, which must be positioned. Read from offsets, not
 * from on-screen boxes, so an option still giving under a press (`PRESS` scales it)
 * is measured at its true size, and a row that scrolls sideways needs no correction.
 * Null when `row` is not among the option's offset parents.
 */
export function boxWithin(option: Placed, row: unknown): ThumbBox | null {
  let x = 0;
  let y = 0;
  let node: Placed | null = option;
  while (node && node !== row) {
    x += node.offsetLeft;
    y += node.offsetTop;
    node = (node.offsetParent as Placed | null) ?? null;
  }
  if (node !== row) return null;
  return { x, y, width: option.offsetWidth, height: option.offsetHeight };
}

/** How thick the line under a tab is. */
export const LINE_PX = 2;

/**
 * The thumb's box for an option's box: the option itself for a pill; for a line, a
 * strip along its bottom, `inset` pixels in from each side so it sits under the words.
 */
export function thumbBox(
  option: ThumbBox,
  look: ThumbLook,
  inset = 0,
): ThumbBox {
  if (look !== "line") return option;
  return {
    x: option.x + inset,
    y: option.y + option.height - LINE_PX,
    width: Math.max(0, option.width - 2 * inset),
    height: LINE_PX,
  };
}

/** A spring with no bounce that settles within the house's 200 ms. */
export const SLIDE = {
  type: "spring",
  visualDuration: 0.18,
  bounce: 0,
} as const;

/** No motion at all: the thumb is simply placed. */
export const PLACE = { duration: 0 } as const;

/**
 * How the thumb reaches the option chosen. It slides after a click, and is placed at
 * once on its first paint, when only the row's size changed, after a key press
 * (AGENTS.md: nothing animates in response to a key) and for someone who asks for
 * less motion. A row that resizes while the thumb slides (the chosen label turning
 * bold widens it) keeps the slide going to the new place rather than cutting it short.
 */
export function thumbTransition({
  chosenChanged,
  shownBefore,
  sliding = false,
  input,
  reducedMotion,
}: {
  chosenChanged: boolean;
  shownBefore: boolean;
  /** Whether a slide is still under way. */
  sliding?: boolean;
  input: Input;
  reducedMotion: boolean;
}): typeof SLIDE | typeof PLACE {
  if (!chosenChanged && sliding && !reducedMotion) return SLIDE;
  if (!chosenChanged || !shownBefore) return PLACE;
  if (input === "keyboard" || reducedMotion) return PLACE;
  return SLIDE;
}
