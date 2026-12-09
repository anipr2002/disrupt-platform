"use client";

import { clsx } from "clsx";
import { animate } from "motion";
import { useLayoutEffect, useRef } from "react";
import { lastInput, watchInput } from "@/lib/last-input";
import {
  boxWithin,
  CHOSEN,
  SLIDE,
  type ThumbLook,
  thumbBox,
  thumbTransition,
} from "@/lib/sliding-thumb";

const LOOKS: Record<ThumbLook, string> = {
  raised:
    "rounded-full bg-white shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.06)]",
  soft: "rounded-full bg-zinc-100",
  tint: "rounded-full bg-indigo-50",
  line: "rounded-full bg-current",
};

/**
 * The look every segmented control's row shares: a grey pill holding its options,
 * positioned and isolated so a `SlidingThumb` inside it sits under the words.
 */
export const SEGMENTS = "relative isolate flex rounded-full bg-zinc-100 p-0.5";

function reducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * The mark under the chosen option of a segmented control or a row of tabs, which
 * slides to the next one chosen with Motion's spring. Placed once inside the row
 * (which must be `relative isolate`, as `SEGMENTS` is), it finds the chosen option by
 * its ARIA state (`CHOSEN`), so each control keeps its own markup and semantics.
 *
 * `on` is whatever names the chosen option; when it changes the thumb slides, and
 * when only the row's size changes (a font loading, a label growing) it is placed. It
 * is placed at once after a key press and for someone who asks for less motion. The
 * thumb is hidden while nothing is chosen.
 */
export function SlidingThumb({
  on,
  look = "raised",
  inset = 0,
  className,
}: {
  on: unknown;
  look?: ThumbLook;
  /** For a line: how far in from each side of the tab it stops. */
  inset?: number;
  className?: string;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const shown = useRef(false);
  const sliding = useRef(false);
  /** Counts each move, so only the latest slide ending says the thumb has settled. */
  const moves = useRef(0);
  const lastOn = useRef<unknown>(on);
  const place = useRef<(chosenChanged: boolean) => void>(() => {});

  place.current = (chosenChanged) => {
    const thumb = ref.current;
    const row = thumb?.parentElement;
    if (!thumb || !row) return;
    const option = row.querySelector<HTMLElement>(CHOSEN);
    const box = option && boxWithin(option, row);
    if (!box) {
      thumb.style.opacity = "0";
      shown.current = false;
      return;
    }
    const to = thumbBox(box, look, inset);
    const transition = thumbTransition({
      chosenChanged,
      shownBefore: shown.current,
      sliding: sliding.current,
      input: lastInput(),
      reducedMotion: reducedMotion(),
    });
    thumb.style.opacity = "1";
    shown.current = true;
    const motion = animate(
      thumb,
      { x: to.x, y: to.y, width: to.width, height: to.height },
      transition,
    );
    const move = ++moves.current;
    sliding.current = transition === SLIDE;
    void motion.finished.then(() => {
      if (moves.current === move) sliding.current = false;
    });
  };

  // Placed before paint, so the first frame already has the thumb where it belongs.
  useLayoutEffect(() => {
    const changed = !Object.is(lastOn.current, on);
    lastOn.current = on;
    place.current(changed);
  }, [on]);

  useLayoutEffect(() => {
    const thumb = ref.current;
    const row = thumb?.parentElement;
    if (!thumb || !row) return;
    const unwatch = watchInput(window);
    const resized = new ResizeObserver(() => place.current(false));
    resized.observe(row);
    for (const child of row.children) {
      if (child !== thumb) resized.observe(child);
    }
    return () => {
      resized.disconnect();
      unwatch();
    };
  }, []);

  return (
    <span
      ref={ref}
      aria-hidden
      data-testid="sliding-thumb"
      className={clsx(
        "pointer-events-none absolute top-0 left-0 -z-10 opacity-0",
        LOOKS[look],
        className,
      )}
    />
  );
}
