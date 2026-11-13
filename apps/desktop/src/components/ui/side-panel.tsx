"use client";

import { clsx } from "clsx";

/** How a panel's last change should look. */
export type PanelMotion = "slide" | "instant";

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
  children: React.ReactNode;
}

/**
 * A panel at the side of the window that slides open and shut.
 *
 * Its width changes, so whatever sits beside it, such as the plots, makes room as it
 * moves instead of jumping once it has finished. The contents keep their full width
 * throughout and are only revealed or covered, so nothing inside reflows. While shut,
 * the contents stay in the page, so a search typed into them is still there later,
 * but they can neither be seen nor reached.
 */
export function SidePanel({
  name,
  open,
  motion,
  side,
  width,
  children,
}: Props) {
  const timing =
    motion === "slide"
      ? "duration-200 ease-(--ease-out) motion-reduce:duration-0"
      : "duration-0";
  return (
    <div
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
          timing,
          width,
          open ? "visible opacity-100" : "invisible opacity-0",
        )}
      >
        {children}
      </div>
    </div>
  );
}
