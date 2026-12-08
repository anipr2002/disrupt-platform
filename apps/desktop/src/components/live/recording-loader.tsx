"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import {
  busyNow,
  FILLED,
  type Opening,
  type OpeningPhase,
  onBusy,
  openingPhase,
  SHOWN_AFTER_MS,
} from "@/lib/live/opening";
import { BrandMark, Wordmark } from "../ui/brand-mark";

/** How long the screen fades in, and out once the page has read the recording. */
const FADE_MS = 200;
/** How often the phase is looked at again, for the waits that no panel announces. */
const LOOK_EVERY_MS = 100;
/**
 * How long the colour takes to reach each phase's share of the logo. Slow while
 * waiting, so it keeps moving however long the engine takes; quick once done.
 */
const FILL_MS: Record<OpeningPhase, number> = {
  opening: 4_000,
  reading: 3_000,
  done: 250,
};

/**
 * The page while a recording opens (the owner's ask, 2026-12-08): the logo and the
 * word, grey, filling with their colour from the left as the engine reads the
 * recording and the panels read what they show of it, then fading away. It covers
 * only the page's inset, below the bar whenever Stop is in it, so the sidebar and Stop
 * stay where they are. A recording that cannot be opened lifts it at once, and the
 * page says why as it always has.
 */
export function RecordingLoader({
  opening,
  belowBar,
  onDone,
}: {
  opening: Opening | null;
  /** True while the bar holds Stop: the screen starts below it. */
  belowBar: boolean;
  onDone: () => void;
}) {
  const [phase, setPhase] = useState<OpeningPhase>("opening");
  const [shown, setShown] = useState(false);
  const [mounted, setMounted] = useState(false);
  const shownRef = useRef(false);
  shownRef.current = shown;
  const doneRef = useRef(onDone);
  doneRef.current = onDone;
  // What it says while fading out, once the opening is over.
  const [name, setName] = useState("");

  const startedMs = opening?.startedMs ?? null;
  const openedMs = opening?.openedMs ?? null;

  useEffect(() => {
    if (startedMs === null) return;
    setMounted(true);
    setPhase("opening");
    const timer = setTimeout(() => setShown(true), SHOWN_AFTER_MS);
    return () => clearTimeout(timer);
  }, [startedMs]);

  useEffect(() => {
    if (opening) setName(opening.name);
  }, [opening]);

  // The phase from what the engine and the panels have said; done, the colour fills
  // the rest of the logo before the screen goes, unless it never showed.
  useEffect(() => {
    if (startedMs === null) return;
    let finishing: ReturnType<typeof setTimeout> | null = null;
    const look = () => {
      const next = openingPhase({
        openedMs,
        nowMs: performance.now(),
        ...busyNow(),
      });
      setPhase(next);
      if (next === "done" && finishing === null)
        finishing = setTimeout(
          () => doneRef.current(),
          shownRef.current ? FILL_MS.done : 0,
        );
    };
    look();
    const stop = onBusy(look);
    const timer = setInterval(look, LOOK_EVERY_MS);
    return () => {
      stop();
      clearInterval(timer);
      if (finishing !== null) clearTimeout(finishing);
    };
  }, [startedMs, openedMs]);

  useEffect(() => {
    if (opening) return;
    setShown(false);
    const timer = setTimeout(() => setMounted(false), FADE_MS);
    return () => clearTimeout(timer);
  }, [opening]);

  if (!mounted) return null;
  // Grey until the screen shows, so the colour visibly sets out from the left edge.
  const filled = !opening ? 1 : shown ? FILLED[phase] : 0;
  return (
    <output
      data-testid="recording-loader"
      data-shown={shown || undefined}
      data-phase={opening ? phase : "done"}
      aria-busy={opening !== null}
      aria-label={`Opening ${name}`}
      className={clsx(
        "absolute inset-x-0 bottom-0 z-30 grid place-items-center bg-white transition-opacity duration-200 ease-out motion-reduce:transition-none",
        belowBar ? "top-11" : "top-0",
        shown ? "opacity-100" : "pointer-events-none opacity-0",
      )}
    >
      <div className="relative">
        {/* The logo without its colour, under the one that fills. */}
        <div
          aria-hidden
          data-testid="loader-grey"
          className="flex items-center gap-3 opacity-30 grayscale"
        >
          <BrandMark className="h-14" />
          <Wordmark className="h-14" />
        </div>
        <div
          aria-hidden
          data-testid="loader-colour"
          data-filled={filled}
          className="absolute inset-0 flex items-center gap-3 transition-[clip-path] ease-out motion-reduce:transition-none"
          style={{
            clipPath: `inset(0 ${((1 - filled) * 100).toFixed(1)}% 0 0)`,
            transitionDuration: `${FILL_MS[opening ? phase : "done"]}ms`,
          }}
        >
          <BrandMark className="h-14" />
          <Wordmark className="h-14" />
        </div>
      </div>
    </output>
  );
}
