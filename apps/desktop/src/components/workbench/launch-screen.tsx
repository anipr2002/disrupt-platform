"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { EngineState } from "@/lib/workbench/use-engine";
import { BrandMark, Wordmark } from "../ui/brand-mark";

/**
 * How long the engine may take before the launch screen shows. Most launches reach it
 * sooner, and a screen that flashes for a frame reads as a glitch, not a welcome.
 */
export const LAUNCH_SHOWN_AFTER_MS = 150;
/** How long the screen takes to fade in, and out once the engine answers. */
const FADE_MS = 200;

/**
 * The window while the app reaches its engine, which happens once, at launch: the logo
 * over everything, its arms closing and opening while it waits, fading away once the
 * engine answers. Nothing can be connected yet, so it never covers a Stop. If the
 * engine cannot be reached it stays, the logo still, with the reason beside a red dot.
 */
export function LaunchScreen({ engine }: { engine: EngineState }) {
  const waiting = engine.status !== "live";
  // Whether it has faded in, and whether it is still in the window at all.
  const [shown, setShown] = useState(false);
  const [mounted, setMounted] = useState(waiting);

  useEffect(() => {
    if (!waiting) return;
    setMounted(true);
    const timer = setTimeout(() => setShown(true), LAUNCH_SHOWN_AFTER_MS);
    return () => clearTimeout(timer);
  }, [waiting]);

  useEffect(() => {
    if (waiting) return;
    setShown(false);
    const timer = setTimeout(() => setMounted(false), FADE_MS);
    return () => clearTimeout(timer);
  }, [waiting]);

  if (!mounted) return null;
  const failed = engine.status === "error";
  return (
    <div
      data-testid="launch"
      data-shown={shown || undefined}
      aria-busy={engine.status === "connecting"}
      className={clsx(
        "fixed inset-0 z-50 grid place-items-center bg-white transition-opacity duration-200 ease-out motion-reduce:transition-none",
        shown ? "opacity-100" : "pointer-events-none opacity-0",
      )}
    >
      <div className="flex flex-col items-center gap-5">
        <div className="flex items-center gap-3">
          <BrandMark className="h-14" working={!failed} />
          <Wordmark className="h-14" />
        </div>
        <p
          data-testid="status"
          data-status={engine.status}
          className="flex max-w-md items-center gap-2 text-center text-[13px] text-pretty text-zinc-500"
        >
          {failed && (
            <span
              aria-hidden
              className="size-1.5 shrink-0 rounded-full bg-red-500"
            />
          )}
          {engine.status === "error"
            ? `Engine unavailable: ${engine.message}`
            : "Starting the engine"}
        </p>
      </div>
    </div>
  );
}
