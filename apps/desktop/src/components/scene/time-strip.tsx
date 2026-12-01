"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useRef, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { DataLink } from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import {
  behindText,
  type Extent,
  moved,
  played,
  positionOf,
  stripKey,
  timeAtPosition,
  viewAt,
} from "@/lib/scene/time-strip";
import { PauseIcon } from "../icons/bulk/pause";
import { PlayIcon } from "../icons/bulk/play";
import { clockTime } from "../trace-panel/axis";
import type { View } from "../trace-panel/view";
import {
  FOCUS,
  HAIRLINE,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
} from "../ui/styles";

const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;
/** How long a window the strip asks the engine about: it wants only the moment. */
const ASK_SPAN_NS = 1e6;

interface Props {
  link: DataLink;
  /** Signals to learn the moment and the history from: the joints' first. */
  signalIds: readonly number[];
  /** The view in time the timeline's plots share. */
  viewRef: React.RefObject<View>;
  /** Written as the plots write it, for the scene, which follows it. */
  cursorRef: React.RefObject<PlotCursor | null>;
  /** Where the scene writes the moment it shows, as data for tests. */
  momentRef: React.RefObject<HTMLSpanElement | null>;
  playback: boolean;
}

/**
 * The thin strip of time under the Scene: live or not, the moment shown to the
 * millisecond, how far behind the newest sample it is, and a track across everything
 * the engine holds, to scrub through. It moves the same view in time as the
 * timeline's plots, so either page opens on the moment the other left.
 *
 * Like the plots it keeps the moment out of React: a loop asks the engine where the
 * view is, writes the cursor the scene follows, and writes the numbers and the
 * playhead straight into the page.
 */
export function TimeStrip({
  link,
  signalIds,
  viewRef,
  cursorRef,
  momentRef,
  playback,
}: Props) {
  const trackRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLSpanElement>(null);
  const behindRef = useRef<HTMLSpanElement>(null);
  const hoverRef = useRef<HTMLSpanElement>(null);
  const extentRef = useRef<Extent | null>(null);
  const momentNsRef = useRef<bigint | null>(null);
  const playingRef = useRef(false);
  const [live, setLive] = useState(viewRef.current.endNs === null);
  const [playing, setPlaying] = useState(false);

  const setView = useCallback(
    (view: View) => {
      viewRef.current = view;
      setLive(view.endNs === null);
    },
    [viewRef],
  );

  const play = useCallback((on: boolean) => {
    playingRef.current = on;
    setPlaying(on);
  }, []);

  // The loop: asks where the view is, one request at a time, every frame while it
  // follows live data or plays, and only when it moved otherwise.
  useEffect(() => {
    let stopped = false;
    let inFlight = false;
    let shownKey = "";
    let last = performance.now();
    const ids = [...signalIds];
    // Nothing with a history to follow: the strip is not shown, and asks nothing.
    if (ids.length === 0) return;

    const write = (tNs: bigint, extent: Extent | null, following: boolean) => {
      const moment = momentRef.current;
      if (moment) {
        const text = clockTime(tNs, MILLISECOND, utcOffsetNs());
        if (moment.textContent !== text) moment.textContent = text;
      }
      const behind = behindRef.current;
      if (behind) {
        const text =
          following || !extent ? "" : behindText(tNs, extent.newestNs);
        if (behind.textContent !== text) behind.textContent = text;
      }
      const head = headRef.current;
      const track = trackRef.current;
      if (head && track && extent) {
        const at = following ? 1 : positionOf(tNs, extent);
        head.style.transform = `translateX(${(at * track.clientWidth).toFixed(1)}px)`;
        head.hidden = false;
        track.dataset.oldestNs = String(extent.oldestNs);
        track.dataset.newestNs = String(extent.newestNs);
        track.setAttribute("aria-valuetext", moment?.textContent ?? "");
        track.setAttribute("aria-valuenow", (at * 100).toFixed(1));
      }
    };

    const tick = (now: number) => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      const elapsed = now - last;
      last = now;
      if (playingRef.current) {
        const view = played(
          viewRef.current,
          BigInt(Math.round(elapsed * 1e6)),
          extentRef.current,
        );
        setView(view);
        if (view.endNs === null) play(false);
      }
      const view = viewRef.current;
      // Plots beside the strip move the same view; the same value again re-renders
      // nothing.
      setLive(view.endNs === null);
      const key = String(view.endNs ?? "live");
      if (inFlight || (view.endNs !== null && key === shownKey)) return;
      inFlight = true;
      shownKey = key;
      link
        .frame({
          signals: ids,
          spanNs: ASK_SPAN_NS,
          buckets: 1,
          t1Ns: view.endNs ?? undefined,
        })
        .then((reply) => {
          if (stopped) return;
          extentRef.current = reply.extent;
          momentNsRef.current = reply.t1Ns;
          const following = view.endNs === null;
          cursorRef.current = {
            t0Ns: reply.t1Ns - BigInt(Math.round(view.spanNs)),
            t1Ns: reply.t1Ns,
            following,
            pointerNs: null,
          };
          write(reply.t1Ns, reply.extent, following);
        })
        .catch(() => {
          // Asked again on a later frame; a link that has gone is said elsewhere.
          shownKey = "";
        })
        .finally(() => {
          inFlight = false;
        });
    };
    let frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      cursorRef.current = null;
    };
  }, [link, signalIds, viewRef, cursorRef, momentRef, setView, play]);

  const goTo = useCallback(
    (fraction: number) => {
      const extent = extentRef.current;
      if (!extent) return;
      setView(
        viewAt(viewRef.current, timeAtPosition(fraction, extent), extent),
      );
    },
    [setView, viewRef],
  );

  const scrubbing = useRef(false);
  const fractionAt = (event: React.PointerEvent<HTMLElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    return (event.clientX - box.left) / Math.max(box.width, 1);
  };
  const showHover = (event: React.PointerEvent<HTMLElement>) => {
    const hover = hoverRef.current;
    const extent = extentRef.current;
    if (!hover || !extent) return;
    const fraction = Math.min(Math.max(fractionAt(event), 0), 1);
    hover.hidden = false;
    hover.style.left = `${(fraction * 100).toFixed(2)}%`;
    hover.textContent = clockTime(
      timeAtPosition(fraction, extent),
      MILLISECOND,
      utcOffsetNs(),
    );
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === " ") {
      event.preventDefault();
      if (!live) play(!playingRef.current);
      return;
    }
    const move = stripKey(event.key, event.shiftKey);
    if (!move) return;
    event.preventDefault();
    play(false);
    setView(
      moved(viewRef.current, move, momentNsRef.current, extentRef.current),
    );
  };

  // An empty line under a dashboard says nothing; the strip shows once something on
  // it has a history to go through.
  if (signalIds.length === 0) return null;

  return (
    <div
      data-testid="scene-time"
      data-live={live}
      className="flex h-10 shrink-0 items-center gap-2 px-3 text-[13px]"
    >
      <button
        type="button"
        data-testid="scene-time-play"
        aria-label={playing ? "Pause" : "Play from here"}
        title={playing ? "Pause (Space)" : "Play from here (Space)"}
        aria-pressed={playing}
        disabled={live}
        onClick={() => play(!playingRef.current)}
        className={ICON_BUTTON}
      >
        {playing ? (
          <PauseIcon className="size-4" />
        ) : (
          <PlayIcon className="size-4" />
        )}
      </button>
      <button
        type="button"
        data-testid="scene-time-live"
        aria-pressed={live}
        title={
          playback ? "Go to the recording's end (End)" : "Follow live (End)"
        }
        onClick={() => {
          play(false);
          setView({ spanNs: viewRef.current.spanNs, endNs: null });
        }}
        className={clsx(
          PILL_BUTTON,
          "gap-1.5 px-2.5",
          live
            ? "bg-indigo-50 text-indigo-600"
            : `text-zinc-500 hover:text-zinc-900 ${HAIRLINE}`,
        )}
      >
        <span
          aria-hidden
          className={clsx(
            "size-1.5 rounded-full",
            live ? "bg-indigo-500" : "bg-zinc-300",
          )}
        />
        <MorphLabel>{playback ? "End" : "Live"}</MorphLabel>
      </button>
      <span
        ref={momentRef}
        data-testid="scene-moment"
        className={`w-[12ch] text-zinc-900 ${NUMBER}`}
      />
      <span
        ref={behindRef}
        data-testid="scene-behind"
        className={`w-[10ch] text-zinc-500 ${NUMBER}`}
      />
      <div
        ref={trackRef}
        data-testid="scene-track"
        role="slider"
        tabIndex={0}
        aria-label="Moment shown"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={100}
        aria-keyshortcuts="ArrowLeft ArrowRight Shift+ArrowLeft Shift+ArrowRight Home End Space"
        title="Drag to go through time. Arrows step a tenth of a second, a second with Shift; Home goes to the oldest, End to the newest."
        onKeyDown={onKeyDown}
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          scrubbing.current = true;
          play(false);
          goTo(fractionAt(event));
        }}
        onPointerMove={(event) => {
          showHover(event);
          if (scrubbing.current) goTo(fractionAt(event));
        }}
        onPointerUp={() => {
          scrubbing.current = false;
        }}
        onPointerCancel={() => {
          scrubbing.current = false;
        }}
        onPointerLeave={() => {
          if (hoverRef.current) hoverRef.current.hidden = true;
        }}
        className={clsx(
          "relative mx-2 h-8 min-w-0 flex-1 cursor-pointer touch-none rounded-sm",
          FOCUS,
        )}
      >
        <span
          aria-hidden
          className="absolute inset-x-0 top-1/2 h-px -translate-y-1/2 bg-zinc-200"
        />
        <span
          ref={headRef}
          aria-hidden
          hidden
          className="absolute top-1/2 left-0 -mt-1.5 -ml-1.5 size-3 rounded-full bg-indigo-500 shadow-[0_0_0_2px_white]"
        />
        <span
          ref={hoverRef}
          aria-hidden
          hidden
          className={`pointer-events-none absolute -top-5 -translate-x-1/2 rounded bg-white/90 px-1 text-xs text-zinc-500 ${NUMBER}`}
        />
      </div>
    </div>
  );
}
