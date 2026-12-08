"use client";

import { clsx } from "clsx";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { FLOATING } from "./styles";

/** How a panel's last change should look. */
export type PanelMotion = "slide" | "instant";

/**
 * The narrowest the page beside a side panel may become before the panel floats over
 * it instead of pushing it aside: about one plot or one camera, readable.
 */
export const LEAST_MAIN_PX = 480;

/**
 * The same for a panel as tall as the window, which narrows the page's bar too: a
 * source's bar needs about 600 px once its words have given way (`live-page.tsx`).
 */
export const LEAST_BESIDE_BAR_PX = 640;

interface Props {
  /** Names the panel in tests, as `data-panel`. */
  name: string;
  open: boolean;
  /**
   * "slide" when the person pressed something with the pointer. "instant" for the
   * keyboard, which is used too often to wait on, and for the first paint.
   */
  motion: PanelMotion;
  /** Which edge of the window the panel belongs to. */
  side: "left" | "right";
  /** Its width when open, as a Tailwind class such as `w-64`. */
  width: string;
  /**
   * Called when another right-hand panel opens, for this one to shut: only one panel
   * stands at the right at a time (Problems, a panel's settings). Left out, the panel
   * stays open whatever else opens.
   */
  onDisplaced?: () => void;
  /**
   * Where it starts when floating, as a Tailwind class such as `top-11`: below the
   * page's bar, for a panel that spans the window's height, so floating never covers
   * the bar and the Stop in it. Left out, it starts at the top of its row.
   */
  floatBelow?: string;
  /** The narrowest the page beside it may become before it floats. */
  leastMain?: number;
  /**
   * How it opens with the pointer. "cover" (the default): the width and the contents
   * move together in 200 ms. "column": the assistant's, from the owner's Serena
   * apps: the width moves in 300 ms on `--ease-out-strong`, the contents fade out
   * first and fast (100 ms) and in only once the width has nearly landed (150 ms
   * after 150 ms), so the panel never shows words in a box too small for them.
   */
  reveal?: "cover" | "column";
  children: React.ReactNode;
}

/** Right-hand panels that shut when another opens, by a key of their own. */
const displaceable = new Map<symbol, () => void>();

/** A width class's pixels: `w-80` is 320. Unknown classes count as 320. */
function widthPx(width: string): number {
  const units = /^w-(\d+(?:\.\d+)?)$/.exec(width)?.[1];
  return units ? Number(units) * 4 : 320;
}

/**
 * A panel at the side of the window that slides open and shut.
 *
 * Its width changes, so whatever sits beside it, such as the plots, makes room as it
 * moves instead of jumping once it has finished. The contents keep their full width
 * throughout and are only revealed or covered, so nothing inside reflows. While shut,
 * the contents stay in the page, so a search typed into them is still there later,
 * but they can neither be seen nor reached.
 *
 * When making room would leave the page beside it narrower than `LEAST_MAIN_PX`, as
 * in a small window with the topics open too, the panel floats over the page instead,
 * so the data is never squeezed to nothing. Only one right-hand panel that says so
 * (`onDisplaced`) is open at a time.
 */
export function SidePanel({
  name,
  open,
  motion,
  side,
  width,
  onDisplaced,
  floatBelow = "top-0",
  leastMain = LEAST_MAIN_PX,
  reveal = "cover",
  children,
}: Props) {
  const outer = useRef<HTMLDivElement>(null);
  const [floating, setFloating] = useState(false);
  const px = widthPx(width);

  // Whether to float is decided by the room the panel's own row has, so it holds
  // wherever the panel is used, as the window or the panels beside it change.
  useLayoutEffect(() => {
    const row = outer.current?.parentElement;
    // The list on the left is where a person works from; only the right floats.
    if (!row || side !== "right") return;
    const decide = () => {
      let others = 0;
      for (const child of row.children) {
        if (child === outer.current) continue;
        // Other side panels take room the page cannot have.
        if (child instanceof HTMLElement && child.dataset.panel)
          others += child.getBoundingClientRect().width;
      }
      setFloating(row.clientWidth - others - px < leastMain);
    };
    decide();
    const watcher = new ResizeObserver(decide);
    watcher.observe(row);
    for (const child of row.children)
      if (
        child instanceof HTMLElement &&
        child.dataset.panel &&
        child !== outer.current
      )
        watcher.observe(child);
    return () => watcher.disconnect();
  }, [px, side, leastMain]);

  const displaced = useRef(onDisplaced);
  displaced.current = onDisplaced;
  const key = useRef(Symbol(name));
  const takesTurns = side === "right" && onDisplaced !== undefined;
  useEffect(() => {
    if (!takesTurns || !open) return;
    const me = key.current;
    for (const [other, shut] of displaceable) if (other !== me) shut();
    displaceable.set(me, () => displaced.current?.());
    return () => {
      displaceable.delete(me);
    };
  }, [open, takesTurns]);

  const slide = motion === "slide";
  const column = reveal === "column";
  const timing = !slide
    ? "duration-0"
    : column
      ? "duration-300 ease-out-strong motion-reduce:duration-0"
      : "duration-200 ease-(--ease-out) motion-reduce:duration-0";
  // What is inside: with the width, or, for a column, after it opening and before it
  // closing.
  const contentTiming = !slide
    ? "duration-0"
    : !column
      ? timing
      : open
        ? "delay-150 duration-150 ease-out-strong motion-reduce:delay-0 motion-reduce:duration-0"
        : "duration-100 ease-out-strong motion-reduce:duration-0";

  if (floating)
    return (
      <div
        ref={outer}
        data-panel={name}
        data-floating
        className="relative z-40 w-0 shrink-0"
      >
        {/* Shut, the panel sits a little past the window's edge to slide in from it;
          clipped there, so the page never grows wider than the window. The room on the
          left is for its shadow, and takes no presses. */}
        <div
          className={clsx(
            "pointer-events-none absolute right-0 bottom-0 overflow-x-clip pl-12",
            floatBelow,
          )}
        >
          <div
            inert={!open}
            className={clsx(
              "pointer-events-auto h-full bg-white transition-[translate,opacity,visibility]",
              column ? contentTiming : timing,
              width,
              FLOATING,
              open
                ? "visible translate-x-0 opacity-100"
                : "invisible translate-x-4 opacity-0",
            )}
          >
            {children}
          </div>
        </div>
      </div>
    );

  return (
    <div
      ref={outer}
      data-panel={name}
      className={clsx(
        "flex shrink-0 overflow-hidden transition-[width]",
        timing,
        side === "right" && "justify-end",
        open ? width : "w-0",
      )}
    >
      <div
        inert={!open}
        className={clsx(
          "h-full shrink-0 transition-[opacity,visibility]",
          contentTiming,
          width,
          open ? "visible opacity-100" : "invisible opacity-0",
        )}
      >
        {children}
      </div>
    </div>
  );
}
