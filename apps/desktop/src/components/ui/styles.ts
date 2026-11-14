/**
 * Looks shared by every control, so the whole app answers a press, shows focus and
 * draws its edges the same way.
 */

/** A pressed control gives slightly under the pointer. People who ask for less motion get none. */
export const PRESS =
  "transition-transform duration-150 ease-out active:scale-[0.96] motion-reduce:transition-none motion-reduce:active:scale-100";

/**
 * A number someone reads: a measurement or a value under the pointer. Set in the mono
 * face so digits line up down a column and a changing value keeps its width. Mono
 * glyphs are already spaced for reading, so the house's tight tracking is undone.
 */
export const NUMBER = "font-mono tracking-normal";

/** The ring that shows where the keyboard is. */
export const FOCUS =
  "outline-none focus-visible:ring-2 focus-visible:ring-indigo-300";

/**
 * An edge drawn as a shadow instead of a border: a hairline with a little depth under
 * it. Unlike a border it takes no space and sits well on any surface.
 */
export const HAIRLINE =
  "shadow-[0_0_0_1px_rgba(0,0,0,0.07),0_1px_2px_rgba(0,0,0,0.04)]";

/** A surface that floats above the page, such as a popover. */
export const FLOATING =
  "shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_4px_12px_rgba(0,0,0,0.06),0_16px_40px_rgba(0,0,0,0.08)]";

/**
 * A small square button holding one icon.
 *
 * It looks 28 pixels across, but takes presses from 40 pixels of height and a little
 * beyond its sides, stopping halfway to its neighbour so two buttons never claim the
 * same spot.
 */
export const ICON_BUTTON = `relative grid size-7 place-items-center rounded-lg text-zinc-400 after:absolute after:-inset-x-0.5 after:-inset-y-1.5 hover:bg-zinc-100 hover:text-zinc-700 disabled:pointer-events-none disabled:opacity-30 ${PRESS} ${FOCUS}`;

/** A pill-shaped button with words on it, 28 pixels tall with a 40 pixel press area. */
export const PILL_BUTTON = `relative flex h-7 shrink-0 items-center rounded-full text-[13px] whitespace-nowrap after:absolute after:inset-x-0 after:-inset-y-1.5 ${PRESS} ${FOCUS}`;
