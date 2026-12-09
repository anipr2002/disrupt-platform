import { clsx } from "clsx";
import type { CSSProperties, ReactNode } from "react";

/**
 * A drawing made at `width` × `height` pixels, scaled to the width it is given (see
 * `.fit` in globals.css), so its type and lines keep their proportions everywhere.
 */
export function Fit({
  width,
  height,
  className,
  stageClassName,
  children,
}: {
  width: number;
  height: number;
  className?: string;
  stageClassName?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx("fit", className)}
      style={{ "--fit-w": width, "--fit-h": height } as CSSProperties}
    >
      <div className={clsx("fit-stage", stageClassName)}>{children}</div>
    </div>
  );
}
