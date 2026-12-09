"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { loaderFill } from "~/lib/film";
import { HERO } from "~/lib/shots";
import { BrandMark, Wordmark } from "./brand/brand-mark";

/** The shortest time the logo shows, so the colour is seen to set out. */
const LEAST_MS = 400;
/** The longest the page is held: past it, it shows anyway. */
const MOST_MS = 4000;
/** How long the colour takes to fill the rest of the logo once the page is ready. */
const FILL_MS = 700;
/** How long the screen takes to fade away. */
const FADE_MS = 300;

type Phase = "waiting" | "filling" | "lifting" | "gone";

/** Resolves once `src` has loaded and decoded, or failed: either way it is done. */
function pictureReady(src: string): Promise<void> {
  const picture = new Image();
  picture.src = src;
  return picture.decode().catch(() => {});
}

/**
 * The page as it first opens, as the app opens a recording: the logo and the word,
 * grey, filling with their colour from the left while the type and the film's first
 * frame arrive, then fading away. The page under it waits (`[data-holding]` in
 * globals.css) so its parts rise in only once it lifts. Not shown to someone who asked
 * for less motion, nor without scripts (`app/layout.tsx`).
 */
export function PageLoader() {
  const [phase, setPhase] = useState<Phase>("waiting");
  const colour = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const started = performance.now();
    let live = true;
    let frame = 0;
    const timers: number[] = [];
    const later = (ms: number, then: () => void) =>
      timers.push(window.setTimeout(then, ms));

    // While waiting the colour walks slowly on, drawn outside React.
    const walk = () => {
      const element = colour.current;
      if (element) {
        const filled = loaderFill(performance.now() - started, false);
        element.style.clipPath = `inset(0 ${((1 - filled) * 100).toFixed(2)}% 0 0)`;
      }
      frame = requestAnimationFrame(walk);
    };
    frame = requestAnimationFrame(walk);

    const ready = Promise.all([
      document.fonts.ready,
      pictureReady(HERO.poster),
    ]);
    const most = new Promise((resolve) => later(MOST_MS, () => resolve(null)));
    void Promise.race([ready, most]).then(() => {
      if (!live) return;
      const waited = performance.now() - started;
      later(Math.max(0, LEAST_MS - waited), () => {
        cancelAnimationFrame(frame);
        setPhase("filling");
        later(FILL_MS + 80, () => {
          setPhase("lifting");
          later(FADE_MS, () => setPhase("gone"));
        });
      });
    });

    return () => {
      live = false;
      cancelAnimationFrame(frame);
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, []);

  if (phase === "gone") return null;
  const done = phase !== "waiting";
  return (
    <output
      data-testid="page-loader"
      data-holding={phase === "waiting" || phase === "filling" ? "" : undefined}
      aria-busy={!done}
      aria-label="Opening Disrupt"
      className={clsx(
        "page-loader fixed inset-0 z-50 grid place-items-center bg-white transition-opacity ease-out",
        phase === "lifting" && "pointer-events-none opacity-0",
      )}
      style={{ transitionDuration: `${FADE_MS}ms` }}
    >
      <div className="relative">
        {/* The logo without its colour, under the one that fills. */}
        <div
          aria-hidden
          className="flex items-center gap-3 opacity-30 grayscale"
        >
          <BrandMark className="h-14" />
          <Wordmark className="h-14" />
        </div>
        <div
          ref={colour}
          aria-hidden
          className="absolute inset-0 flex items-center gap-3 ease-out"
          style={{
            clipPath: done ? "inset(0 0% 0 0)" : "inset(0 100% 0 0)",
            transition: done ? `clip-path ${FILL_MS}ms ease-out` : undefined,
          }}
        >
          <BrandMark className="h-14" />
          <Wordmark className="h-14" />
        </div>
      </div>
    </output>
  );
}
