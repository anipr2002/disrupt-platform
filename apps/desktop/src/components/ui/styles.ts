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

/**
 * The floating list every dropdown opens: a menu, a select, a combobox. It grows from
 * its trigger in 150 ms and shrinks back faster; opened from the keyboard
 * (`data-instant`, set by Base UI or by the component) or for someone who asks for
 * less motion, it appears at once. It never grows past the room the window has left
 * (`--available-height`), and scrolls inside instead.
 */
export const DROPDOWN_POPUP = `max-h-[min(24rem,var(--available-height))] min-w-(--anchor-width) overflow-y-auto overscroll-contain rounded-2xl bg-white p-1 text-[13px] tracking-tight text-zinc-700 outline-none origin-(--transform-origin) transition-[opacity,scale] duration-150 ease-[cubic-bezier(0.23,1,0.32,1)] data-ending-style:scale-95 data-ending-style:opacity-0 data-ending-style:duration-100 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

/**
 * One row of a dropdown. The row the pointer or the arrows are on is shaded; the one
 * chosen is indigo and ticked (a menu's radio row adds `data-checked:text-indigo-600`);
 * the rest are grey. A row ticked among several, as a checkbox, keeps grey words.
 */
export const DROPDOWN_ITEM =
  "relative flex min-h-8 cursor-default items-center gap-2 rounded-xl px-2.5 py-1.5 outline-none select-none data-highlighted:bg-zinc-100 data-highlighted:text-zinc-900 data-disabled:pointer-events-none data-disabled:opacity-40 data-selected:text-indigo-600";

/** A quiet heading over a group of rows. */
export const DROPDOWN_LABEL =
  "px-2.5 pt-2 pb-1 text-[12px] text-zinc-400 select-none";

/** A hairline between groups of rows. */
export const DROPDOWN_SEPARATOR = "mx-2.5 my-1 h-px bg-zinc-100";
