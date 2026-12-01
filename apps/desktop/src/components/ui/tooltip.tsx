"use client";

import { Tooltip as Base } from "@base-ui/react/tooltip";
import type { ReactElement, ReactNode } from "react";

/**
 * Shares one delay among the tooltips inside it: once one has opened, moving to the
 * next opens it at once, as down a collapsed sidebar.
 */
export function TooltipProvider({
  delay = 280,
  children,
}: {
  delay?: number;
  children: ReactNode;
}) {
  return <Base.Provider delay={delay}>{children}</Base.Provider>;
}

/**
 * A name shown beside a control that has only an icon. It grows from the control in
 * 150 ms and goes faster; opened by focus from the keyboard (`data-instant`, set by
 * Base UI) or for someone who asks for less motion, it appears at once.
 */
export function Tooltip({
  trigger,
  content,
  side = "right",
  sideOffset = 12,
  disabled = false,
}: {
  /** The control, rendered as the tooltip's trigger. */
  trigger: ReactElement<Record<string, unknown>>;
  content: ReactNode;
  side?: "top" | "right" | "bottom" | "left";
  sideOffset?: number;
  /** Shows nothing, while keeping the trigger mounted so its focus stays. */
  disabled?: boolean;
}) {
  return (
    <Base.Root disabled={disabled}>
      <Base.Trigger render={trigger} />
      <Base.Portal>
        <Base.Positioner side={side} sideOffset={sideOffset} className="z-50">
          <Base.Popup
            data-testid="tooltip"
            className="origin-(--transform-origin) rounded-lg bg-zinc-900 px-2.5 py-1 text-xs tracking-tight text-white transition-[opacity,scale] duration-150 ease-out-strong data-ending-style:scale-95 data-ending-style:opacity-0 data-ending-style:duration-100 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none"
          >
            {content}
          </Base.Popup>
        </Base.Positioner>
      </Base.Portal>
    </Base.Root>
  );
}
