import type { Rect } from "@/lib/dashboard/layout";

/** How long panels take to slide to their new places. */
export const SLIDE_MS = 150;
/** A strong ease-out: most of the way at once, settling gently. */
const EASE_OUT = "cubic-bezier(0.23, 1, 0.32, 1)";

/** Slides started here, by element, so a new one can stop the last. */
const running = new WeakMap<Element, Animation[]>();

/** Whether the person asked for less motion. */
export function reducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

function start(element: HTMLElement, made: Animation[]) {
  for (const old of running.get(element) ?? []) old.cancel();
  running.set(element, made);
}

const moved = (from: Rect, to: Rect) =>
  Math.abs(from.x - to.x) >= 1 ||
  Math.abs(from.y - to.y) >= 1 ||
  Math.abs(from.width - to.width) >= 1 ||
  Math.abs(from.height - to.height) >= 1;

/**
 * Slides an element already laid out at `to` from where it was, `from`, by a transform
 * alone (FLIP): it is drawn at its old place and size and eases into its new one. Its
 * size is set at once, so a canvas inside is resized once and drawn at its new size,
 * then stretched for the slide's few frames, never cleared mid-way.
 */
export function slideBox(element: HTMLElement, from: Rect, to: Rect) {
  if (!moved(from, to)) return;
  const sx = to.width > 0 ? from.width / to.width : 1;
  const sy = to.height > 0 ? from.height / to.height : 1;
  start(element, [
    element.animate(
      [
        {
          transformOrigin: "0 0",
          transform: `translate(${from.x - to.x}px, ${from.y - to.y}px) scale(${sx}, ${sy})`,
        },
        { transformOrigin: "0 0", transform: "none" },
      ],
      { duration: SLIDE_MS, easing: EASE_OUT },
    ),
  ]);
}

/**
 * Slides a stack's tab bar from its old place, without stretching its words: it moves,
 * and when it grows it is uncovered from its old width to its new one, so it never
 * hangs over its neighbour on the way.
 */
export function slideBar(element: HTMLElement, from: Rect, to: Rect) {
  if (!moved(from, to)) return;
  const translate = `translate(${from.x - to.x}px, ${from.y - to.y}px)`;
  const hidden = Math.max(to.width - from.width, 0);
  start(element, [
    element.animate(
      [
        { transform: translate, clipPath: `inset(0 ${hidden}px 0 0)` },
        { transform: "none", clipPath: "inset(0 0 0 0)" },
      ],
      { duration: SLIDE_MS, easing: EASE_OUT },
    ),
  ]);
}

/** Fades in something that was not there before the change, such as a new panel. */
export function fadeIn(element: HTMLElement) {
  start(element, [
    element.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: SLIDE_MS,
      easing: "ease-out",
    }),
  ]);
}
