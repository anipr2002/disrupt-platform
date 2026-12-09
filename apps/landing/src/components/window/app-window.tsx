"use client";

import { type ReactNode, type RefObject, useEffect, useState } from "react";
import { useInView, useReducedMotion } from "~/lib/motion";
import { HERO, heroVideo } from "~/lib/shots";
import { Fit } from "../fit";

/**
 * The app itself, filmed playing the Argoverse drive once round (`scripts/capture/
 * hero.mjs`): every pixel is the real window's. It loops where the recording does,
 * plays only while on screen, and holds on its first frame for someone who asks for
 * less motion. What `children` draws lies over the film in its own pixels, 1440 × 900.
 */
export function AppWindow({
  frame,
  video,
  className,
  style,
  children,
}: {
  /** The window, for whoever places it. */
  frame: RefObject<HTMLDivElement | null>;
  /** The film, for whoever holds its playback to a range. */
  video: RefObject<HTMLVideoElement | null>;
  className?: string;
  style?: React.CSSProperties;
  children?: ReactNode;
}) {
  const shown = useInView(frame, { margin: "0px" });
  const reduced = useReducedMotion();
  // Chosen once the page knows the screen; until then only the poster shows.
  const [source, setSource] = useState<string | null>(null);

  useEffect(() => {
    setSource(heroVideo(window.innerWidth));
  }, []);

  useEffect(() => {
    const element = video.current;
    if (!element || !source) return;
    if (shown && !reduced) {
      // A browser may refuse to play before the person does anything; the poster stays.
      element.play().catch(() => {});
    } else {
      element.pause();
    }
  }, [shown, reduced, source, video]);

  return (
    <div
      ref={frame}
      className={
        className ??
        "relative overflow-hidden rounded-[clamp(10px,1.4vw,18px)] bg-zinc-950 shadow-[0_0_0_1px_rgb(0_0_0/0.08),0_2px_4px_rgb(0_0_0/0.06),0_40px_80px_-32px_rgb(0_0_0/0.45)]"
      }
      style={{ aspectRatio: `${HERO.width} / ${HERO.height}`, ...style }}
    >
      <video
        ref={video}
        src={source ?? undefined}
        poster={HERO.poster}
        width={HERO.width}
        height={HERO.height}
        muted
        loop
        playsInline
        preload="metadata"
        aria-label="Disrupt playing a recording of a car's drive: a 3D view of its lidar and the objects around it, its three front cameras, a plot of where it is, and the timeline of every topic with filmstrips of the cameras."
        className="block size-full"
      />
      {children && (
        <Fit
          width={HERO.width}
          height={HERO.height}
          className="!absolute inset-0"
        >
          {children}
        </Fit>
      )}
    </div>
  );
}
