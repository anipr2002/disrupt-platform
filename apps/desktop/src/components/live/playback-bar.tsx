"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useRef } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { Playback } from "@/lib/live/bridge";
import type { SourceSession } from "@/lib/live/panel-data";
import {
  PauseIcon,
  PlayIcon,
  RectangleRepeatIcon,
} from "../icons/bulk.generated";
import type { View } from "../trace-panel/view";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, ICON_BUTTON, NUMBER, PILL_BUTTON } from "../ui/styles";

/** Foxglove's playback speeds. */
export const SPEEDS = [
  0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 0.8, 1, 2, 3, 5,
] as const;

const MS = 1_000_000n;

/** A speed as the bar shows it: `0.01×`, `1×`. */
const speedText = (speed: number) => `${speed}×`;

/** Seconds into the recording, to the millisecond: `12.345 s`. */
function secondsText(ns: bigint): string {
  const ms = ns / MS;
  const whole = ms / 1000n;
  const part = (ms % 1000n).toString().padStart(3, "0");
  return `${whole}.${part}`;
}

/** The next speed up or down Foxglove's steps from `speed`. */
function stepSpeed(speed: number, up: boolean): number {
  if (up)
    return SPEEDS.find((s) => s > speed + 1e-9) ?? SPEEDS[SPEEDS.length - 1];
  return [...SPEEDS].reverse().find((s) => s < speed - 1e-9) ?? SPEEDS[0];
}

/** Whether a key press belongs to something being typed into. */
function typing(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT"
  );
}

/**
 * Playback of files, as Foxglove's bar: play and pause, where the clock is to the
 * millisecond, a track to seek along, the speed and looping. Foxglove's keys: Space
 * plays and pauses, ← and → seek 100 ms (10 ms with Shift, 500 ms with Alt), Shift+↑
 * and Shift+↓ change the speed, Home and End jump to the start and the end.
 *
 * The clock is run here between the engine's answers and drawn outside React, every
 * frame; only a change made by a person reaches React.
 */
export function PlaybackBar({
  link,
  session,
  playback,
  viewRef,
  onChanged,
  onError,
}: {
  link: DataLink;
  session: SourceSession;
  /** As the engine last said. */
  playback: Playback;
  viewRef: React.RefObject<View>;
  /** Playback changed here; the page asks the engine how it stands. */
  onChanged: () => void;
  onError: (message: string) => void;
  pointerRef: React.RefObject<bigint | null>;
}) {
  const { startNs, endNs } = playback;
  const length = endNs - startNs;
  const trackRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLDivElement>(null);
  const fillRef = useRef<HTMLDivElement>(null);
  const timeRef = useRef<HTMLSpanElement>(null);

  // The plots show the whole recording, as Foxglove's Plot does for a file.
  useEffect(() => {
    if (length <= 0n) return;
    viewRef.current = {
      spanNs: Math.round(Number(length) * 1.02),
      endNs: endNs + length / 100n,
    };
  }, [viewRef, length, endNs]);

  const change = useCallback(
    (asked: {
      playing?: boolean;
      seekNs?: bigint;
      speed?: number;
      looping?: boolean;
    }) => {
      link
        .playback(asked)
        .then(({ playback: next, epoch }) => {
          session.notePlayback(next);
          session.noteEpoch(epoch);
          onChanged();
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        );
    },
    [link, session, onChanged, onError],
  );

  const now = useCallback(
    () => session.playbackNow()?.atNs ?? playback.atNs,
    [session, playback.atNs],
  );

  // The playhead, the fill and the time, every frame.
  useEffect(() => {
    let frame = 0;
    const draw = () => {
      const at = now();
      const done = length > 0n ? Number(at - startNs) / Number(length) : 0;
      const percent = `${Math.min(100, Math.max(0, done * 100))}%`;
      if (headRef.current) headRef.current.style.left = percent;
      if (fillRef.current) fillRef.current.style.width = percent;
      if (timeRef.current) {
        const text = secondsText(at - startNs);
        if (timeRef.current.textContent !== text)
          timeRef.current.textContent = text;
      }
      frame = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(frame);
  }, [now, length, startNs]);

  // Foxglove's keys.
  const latest = useRef({ playback, change, now });
  latest.current = { playback, change, now };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (typing(event.target) || event.metaKey || event.ctrlKey) return;
      const { playback: shown, change: ask, now: at } = latest.current;
      const seekBy = (ns: bigint) => {
        let next = at() + ns;
        if (next < shown.startNs) next = shown.startNs;
        if (next > shown.endNs) next = shown.endNs;
        ask({ seekNs: next });
      };
      const step = event.altKey ? 500n : event.shiftKey ? 10n : 100n;
      switch (event.key) {
        case " ":
          ask({ playing: !shown.playing });
          break;
        case "ArrowLeft":
          seekBy(-step * MS);
          break;
        case "ArrowRight":
          seekBy(step * MS);
          break;
        case "ArrowUp":
          if (!event.shiftKey) return;
          ask({ speed: stepSpeed(shown.speed, true) });
          break;
        case "ArrowDown":
          if (!event.shiftKey) return;
          ask({ speed: stepSpeed(shown.speed, false) });
          break;
        case "Home":
          ask({ seekNs: shown.startNs });
          break;
        case "End":
          ask({ seekNs: shown.endNs });
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Seeking along the track by pointer.
  const seekAt = (clientX: number) => {
    const track = trackRef.current;
    if (!track || length <= 0n) return;
    const box = track.getBoundingClientRect();
    const share = Math.min(1, Math.max(0, (clientX - box.left) / box.width));
    change({ seekNs: startNs + BigInt(Math.round(Number(length) * share)) });
  };

  return (
    <div
      data-testid="playback-bar"
      data-playing={playback.playing}
      className="flex h-11 shrink-0 items-center gap-3 border-t border-zinc-100 px-4"
    >
      <button
        type="button"
        data-testid="play"
        aria-label={playback.playing ? "Pause" : "Play"}
        aria-keyshortcuts="Space"
        title={`${playback.playing ? "Pause" : "Play"} (Space)`}
        onClick={() => change({ playing: !playback.playing })}
        className={`-ml-1.5 ${ICON_BUTTON}`}
      >
        {playback.playing ? (
          <PauseIcon className="size-4" />
        ) : (
          <PlayIcon className="size-4" />
        )}
      </button>
      <p className="shrink-0 text-[13px] text-zinc-500">
        <span
          ref={timeRef}
          data-testid="playback-time"
          className={`inline-block min-w-[7ch] text-right text-zinc-900 ${NUMBER}`}
        />{" "}
        <span className={NUMBER}>/ {secondsText(length)}</span> s
      </p>
      <div
        ref={trackRef}
        role="slider"
        tabIndex={0}
        aria-label="Seek"
        aria-valuemin={0}
        aria-valuemax={Number(length / MS)}
        aria-valuenow={Number((playback.atNs - startNs) / MS)}
        data-testid="playback-track"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          seekAt(event.clientX);
        }}
        onPointerMove={(event) => {
          if (event.buttons === 1) seekAt(event.clientX);
        }}
        className={`group relative h-6 min-w-0 flex-1 cursor-pointer touch-none rounded-full ${FOCUS}`}
      >
        <div className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-100" />
        <div
          ref={fillRef}
          className="absolute top-1/2 left-0 h-1 -translate-y-1/2 rounded-full bg-indigo-500"
        />
        <div
          ref={headRef}
          className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-indigo-500 shadow-[0_0_0_2px_white]"
        />
      </div>
      <Select
        value={playback.speed}
        onValueChange={(speed) => {
          if (speed !== null) change({ speed });
        }}
      >
        <SelectTrigger
          aria-label="Speed"
          data-testid="playback-speed"
          title="Speed (Shift+↑, Shift+↓)"
          variant="ghost"
          className={NUMBER}
        >
          <SelectValue>{(speed: number) => speedText(speed)}</SelectValue>
        </SelectTrigger>
        <SelectContent className={NUMBER}>
          {SPEEDS.map((speed) => (
            <SelectItem key={speed} value={speed}>
              {speedText(speed)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <button
        type="button"
        aria-label="Loop"
        aria-pressed={playback.looping}
        data-testid="playback-loop"
        title="Loop"
        onClick={() => change({ looping: !playback.looping })}
        className={clsx(
          ICON_BUTTON,
          playback.looping ? "text-indigo-600" : "text-zinc-400",
        )}
      >
        <RectangleRepeatIcon className="size-4" />
      </button>
    </div>
  );
}
