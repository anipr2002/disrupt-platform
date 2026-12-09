"use client";

import { clsx } from "clsx";
import { type RefObject, useContext, useEffect, useRef } from "react";
import { Playing, useInView, useReducedMotion } from "~/lib/motion";
import { ARGO } from "./data";

/**
 * One of the car's cameras, as its H.264 played back: fetched only as it comes near the
 * screen, playing while its card plays, its first picture shown until then and for
 * someone who asked for less motion. A hairline of light or dark keeps its edge.
 */
export function CameraVideo({
  name,
  videoRef,
  dark = false,
  fit = "cover",
  className,
}: {
  name: string;
  videoRef?: RefObject<HTMLVideoElement | null>;
  dark?: boolean;
  fit?: "cover" | "contain";
  className?: string;
}) {
  const own = useRef<HTMLVideoElement>(null);
  const ref = videoRef ?? own;
  const near = useInView(ref, { margin: "400px" });
  const playing = useContext(Playing);
  const reduced = useReducedMotion();

  useEffect(() => {
    const video = ref.current;
    if (!video) return;
    if (near && playing && !reduced) {
      if (video.preload !== "auto") video.preload = "auto";
      video.play().catch(() => {});
    } else {
      video.pause();
    }
  }, [near, playing, reduced, ref]);

  return (
    <video
      ref={ref}
      className={clsx(
        "block size-full",
        fit === "cover" ? "object-cover" : "object-contain",
        dark
          ? "outline outline-1 -outline-offset-1 outline-white/10"
          : "outline outline-1 -outline-offset-1 outline-black/10",
        className,
      )}
      src={`${ARGO}/${name}.mp4`}
      poster={`${ARGO}/${name}.webp`}
      muted
      loop
      playsInline
      preload="none"
      aria-hidden="true"
      tabIndex={-1}
      disablePictureInPicture
    />
  );
}
