"use client";

import {
  createContext,
  type ReactNode,
  type RefObject,
  useContext,
  useEffect,
  useMemo,
  useRef,
} from "react";
import { recordingTime } from "~/lib/drive";
import { Playing, useReducedMotion } from "~/lib/motion";
import { FIRST_PICTURE, LENGTH } from "./data";

/** Seconds into the recording, read on each frame by everything drawing it. */
export interface Clock {
  now(): number;
}

/** The moment shown when nothing plays: the bus ahead, people crossing. */
export const STILL = 7.6;

const ClockContext = createContext<Clock>({ now: () => STILL });

/** The clock of the panels inside, as the app's one playhead is every panel's. */
export function useClock(): Clock {
  return useContext(ClockContext);
}

/**
 * Plays the recording round and round. With `video`, the camera's own video is the
 * playhead once it plays, so the lidar, the boxes and the plots stay on its picture;
 * before then, and without one, the page's clock is. Holds on `STILL` while the card is
 * at the side, or for someone who asked for less motion.
 */
export function RecordingClock({
  video,
  speed = 1,
  children,
}: {
  video?: RefObject<HTMLVideoElement | null>;
  speed?: number;
  children: ReactNode;
}) {
  const playing = useContext(Playing);
  const reduced = useReducedMotion();
  const started = useRef(0);
  const still = reduced || !playing;
  const state = useRef({ still, speed });
  state.current = { still, speed };

  useEffect(() => {
    if (!still) started.current = performance.now();
  }, [still]);

  const clock = useMemo<Clock>(
    () => ({
      now() {
        const v = video?.current;
        return recordingTime(
          {
            still: state.current.still,
            video: v
              ? {
                  ready: v.readyState >= 2,
                  paused: v.paused,
                  currentTime: v.currentTime,
                }
              : null,
            seconds: (performance.now() - started.current) / 1000,
            speed: state.current.speed,
          },
          LENGTH,
          FIRST_PICTURE,
          STILL,
        );
      },
    }),
    [video],
  );

  return (
    <ClockContext.Provider value={clock}>{children}</ClockContext.Provider>
  );
}
