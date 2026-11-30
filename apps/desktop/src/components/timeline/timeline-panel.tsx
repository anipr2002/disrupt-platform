"use client";

import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { SourcePanelData, SourceSession } from "@/lib/live/panel-data";
import {
  clockText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "@/lib/live/playback-time";
import { readDensity } from "@/lib/timeline/density";
import { zoomKey } from "@/lib/timeline/keys";
import { type Listing, readListing, sameRows } from "@/lib/timeline/listing";
import { elapsedLabel, rulerTicks, tickLabel } from "@/lib/timeline/ruler";
import { askFor, msOf, nsOf, stillGood } from "@/lib/timeline/tracks";
import {
  clampView,
  DRAG_THRESHOLD_PX,
  fitAll,
  type Limits,
  panBy,
  reveal,
  timeAt,
  type View,
  wheelGesture,
  zoomAround,
} from "@/lib/timeline/view";
import type { View as PlotView } from "../trace-panel/view";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";
import { type DrawnTrack, draw, type Held, hold } from "./draw";

/** One track's row. */
export const ROW_HEIGHT = 28;
/** The ruler along the top. */
const RULER_HEIGHT = 28;
/** The names down the left. */
const NAMES_WIDTH = 288;
/** How often a live source's tracks are asked for again. */
const LIVE_EVERY_MS = 200;
/** How often a live source's list of tracks is asked for again. */
const LIVE_LIST_EVERY_MS = 1000;
/** A live view's first span, until the person zooms. */
const LIVE_SPAN_MS = 60_000;

/** The stretch of a recording the timeline shows, as shares of its length. */
export interface Shown {
  from: number;
  to: number;
}

/**
 * The timeline, summoned under the dashboard: every topic of the source as a track of
 * where its messages are in time and where it went quiet, under one playhead.
 *
 * For recordings, the playhead is the playback bar's, and pressing or dragging
 * anywhere on the tracks or the ruler seeks there. For a live source, the right edge
 * is now and the tracks grow; pressing on them moves the plots back to that moment,
 * and End or "Back to live" returns. Cmd or Ctrl and scroll, or a pinch, zooms around
 * the pointer; a sideways swipe pans; = and - zoom around the playhead, 0 shows it all.
 *
 * Drawn on one canvas outside React, every frame; the names are page elements over a
 * virtual list, and only the tracks in view are asked for, at one column a pixel.
 */
export function TimelinePanel({
  session,
  sourceKey,
  live,
  viewRef,
  shownRef,
  onSeek,
  height,
  onHeight,
  onError,
}: {
  session: SourceSession;
  /** Changes when another source is opened, so its tracks are asked for afresh. */
  sourceKey: string;
  live: boolean;
  /** The plots' view in time, which a live timeline moves. */
  viewRef: React.RefObject<PlotView>;
  /** Where the playback bar is told what stretch of the recording is shown. */
  shownRef?: React.RefObject<Shown | null>;
  /** Moves a recording's playback to `ns`. */
  onSeek: (ns: bigint) => void;
  height: number;
  onHeight: (height: number) => void;
  onError: (message: string) => void;
}) {
  const data = useMemo<SourcePanelData>(
    () => session.panel("timeline"),
    [session],
  );
  useEffect(() => () => data.dispose(), [data]);

  const [listing, setListing] = useState<Listing | null>(null);
  const listingRef = useRef<Listing | null>(null);
  const [behind, setBehind] = useState(false);

  // ── The list of tracks ───────────────────────────────────────────────────────
  useEffect(() => {
    void sourceKey;
    let current = true;
    listingRef.current = null;
    setListing(null);
    const ask = () =>
      data
        .ask("timeline", { what: "tracks" })
        .then((body) => {
          if (!current) return;
          const next = readListing(body);
          const before = listingRef.current;
          listingRef.current = next;
          if (!before || !sameRows(before, next)) setListing(next);
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        });
    ask();
    if (!live)
      return () => {
        current = false;
      };
    const timer = setInterval(ask, LIVE_LIST_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [data, sourceKey, live, onError]);

  // ── Rows ──────────────────────────────────────────────────────────────────────
  const scroller = useRef<HTMLDivElement>(null);
  const tracks = listing?.tracks ?? [];
  const rows = useVirtualizer({
    count: tracks.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 4,
  });
  const visible = rows.getVirtualItems();
  const visibleRef = useRef<string[]>([]);
  visibleRef.current = visible
    .map((row) => tracks[row.index]?.topic)
    .filter((t): t is string => t !== undefined);

  // ── Where the timeline looks, and the moment ─────────────────────────────────
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewMs = useRef<View | null>(null);
  const following = useRef(true);
  const originRef = useRef<bigint | null>(null);
  const heldRef = useRef<Held | null>(null);
  const askingRef = useRef(false);
  const askedAtRef = useRef(0);
  const listedAt = useRef({ toNs: null as bigint | null, at: 0 });
  const hoverRef = useRef<number | null>(null);
  const answersRef = useRef(0);

  // Another source starts from nothing.
  useEffect(() => {
    void sourceKey;
    viewMs.current = null;
    originRef.current = null;
    heldRef.current = null;
    following.current = true;
  }, [sourceKey]);

  useEffect(() => {
    if (!listing) return;
    listedAt.current = { toNs: listing.toNs, at: performance.now() };
    if (originRef.current === null && listing.fromNs !== null)
      originRef.current = listing.fromNs;
  }, [listing]);

  /** The newest moment, in ms from the origin: a live source's grows as time passes. */
  const nowMs = useCallback(() => {
    const origin = originRef.current;
    const { toNs, at } = listedAt.current;
    if (origin === null || toNs === null) return 0;
    const ms = msOf(toNs, origin);
    return live ? ms + (performance.now() - at) : ms;
  }, [live]);

  const limits = useCallback((): Limits | null => {
    const origin = originRef.current;
    const list = listingRef.current;
    if (origin === null || !list || list.fromNs === null) return null;
    const startMs = msOf(list.fromNs, origin);
    const endMs = Math.max(startMs + 1, nowMs());
    const pad = live ? 0 : (endMs - startMs) * 0.02;
    return {
      minMs: startMs - pad,
      maxMs: endMs + pad,
      minSpanMs: 5,
    };
  }, [live, nowMs]);

  /** The playhead, in ms from the origin, or null where there is none. */
  const playheadMs = useCallback((): number | null => {
    const origin = originRef.current;
    if (origin === null) return null;
    if (!live) {
      const at = session.playbackNow()?.atNs;
      return at === undefined ? null : msOf(at, origin);
    }
    const end = viewRef.current.endNs;
    return end === null ? null : msOf(end, origin);
  }, [live, session, viewRef]);

  const currentView = useCallback((): View | null => {
    const bounds = limits();
    if (!bounds) return null;
    if (!viewMs.current) {
      viewMs.current = live
        ? {
            startMs: bounds.maxMs - LIVE_SPAN_MS,
            spanMs: LIVE_SPAN_MS,
          }
        : fitAll(bounds);
    }
    if (live && following.current) {
      const span = viewMs.current.spanMs;
      viewMs.current = { startMs: bounds.maxMs - span, spanMs: span };
    }
    return viewMs.current;
  }, [limits, live]);

  const setView = useCallback(
    (next: View) => {
      const bounds = limits();
      if (!bounds) return;
      // A live view that reaches now keeps following it; one moved back stops.
      const clamped = live
        ? {
            startMs: Math.max(
              Math.min(next.startMs, bounds.maxMs - next.spanMs),
              Math.min(bounds.minMs, bounds.maxMs - next.spanMs),
            ),
            spanMs: Math.max(bounds.minSpanMs, next.spanMs),
          }
        : clampView(next, bounds);
      if (live)
        following.current =
          clamped.startMs + clamped.spanMs >= bounds.maxMs - 1;
      viewMs.current = clamped;
    },
    [limits, live],
  );

  // ── Asking for counts ─────────────────────────────────────────────────────────
  const askCounts = useCallback(
    (view: View, width: number) => {
      const origin = originRef.current;
      const topics = visibleRef.current;
      if (origin === null || askingRef.current || topics.length === 0) return;
      const held = heldRef.current;
      const key = topics.join("\n");
      const shifted =
        held &&
        (() => {
          const shift = msOf(held.origin, origin);
          return {
            startMs: held.asked.startMs + shift,
            endMs: held.asked.endMs + shift,
            columns: held.asked.columns,
          };
        })();
      const fresh =
        shifted &&
        held.topics.join("\n") === key &&
        stillGood(shifted, view, width) &&
        !(live && performance.now() - askedAtRef.current > LIVE_EVERY_MS);
      if (fresh) return;
      const asked = askFor(view, width);
      askingRef.current = true;
      askedAtRef.current = performance.now();
      data
        .ask("timeline", {
          what: "density",
          from_ns: nsOf(asked.startMs, origin).toString(),
          to_ns: nsOf(asked.endMs, origin).toString(),
          columns: asked.columns,
          topics,
        })
        .then((body) => {
          if (!(body instanceof ArrayBuffer)) return;
          if (originRef.current !== origin) return;
          heldRef.current = hold(asked, origin, topics, readDensity(body));
          answersRef.current += 1;
          markGaps(scroller.current, heldRef.current);
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        )
        .finally(() => {
          askingRef.current = false;
        });
    },
    [data, live, onError],
  );

  // ── Drawing, every frame ──────────────────────────────────────────────────────
  const tracksRef = useRef<DrawnTrack[]>([]);
  useEffect(() => {
    const origin = listing?.fromNs ?? null;
    tracksRef.current = (listing?.tracks ?? []).map((t, i) => ({
      topic: t.topic,
      top: i * ROW_HEIGHT,
      height: ROW_HEIGHT,
      count: t.count,
      firstMs:
        t.firstNs === null || origin === null
          ? Number.NaN
          : msOf(t.firstNs, originRef.current ?? origin),
      lastMs:
        t.lastNs === null || origin === null
          ? Number.NaN
          : msOf(t.lastNs, originRef.current ?? origin),
      taken: t.taken,
    }));
  }, [listing]);

  const shape = useMemo(() => {
    if (!listing || listing.fromNs === null || listing.toNs === null)
      return "s" as const;
    return elapsedShape(listing.toNs - listing.fromNs);
  }, [listing]);
  const clocked = listing?.fromNs != null && isClockTime(listing.fromNs);

  useEffect(() => {
    let frame = 0;
    const paint = () => {
      frame = requestAnimationFrame(paint);
      const canvas = canvasRef.current;
      const origin = originRef.current;
      const view = currentView();
      if (!canvas || origin === null || !view) return;
      const dpr = window.devicePixelRatio || 1;
      const width = canvas.clientWidth;
      const tall = canvas.clientHeight;
      if (width <= 0 || tall <= 0) return;
      if (canvas.width !== Math.round(width * dpr)) {
        canvas.width = Math.round(width * dpr);
      }
      if (canvas.height !== Math.round(tall * dpr)) {
        canvas.height = Math.round(tall * dpr);
      }
      let head = playheadMs();
      // Playing on past the right edge turns the page, without a slide.
      if (!live && head !== null && session.playbackNow()?.playback.playing) {
        const bounds = limits();
        if (bounds) viewMs.current = reveal(view, head, bounds);
      }
      const shown = viewMs.current ?? view;
      if (live && head !== null && head >= nowMs()) head = null;
      const dayOffsetMs = live ? msOfDay(origin) : 0;
      const ticks = rulerTicks(
        shown.startMs,
        shown.spanMs,
        width,
        dayOffsetMs,
        110,
        live ? tickLabel : elapsedLabel,
      );
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      const hover = hoverRef.current;
      draw(ctx, {
        width,
        height: tall,
        dpr,
        rulerHeight: RULER_HEIGHT,
        scrollTop: scroller.current?.scrollTop ?? 0,
        view: shown,
        ticks,
        tracks: tracksRef.current,
        held: heldRef.current,
        origin,
        playheadMs: head,
        hover:
          hover === null
            ? null
            : {
                ms: hover,
                text: timeText(hover, origin, live, shape, clocked),
              },
      });
      askCounts(shown, width);
      // For tests and measurements: what is shown, without asking React.
      const from = shown.startMs.toFixed(3);
      if (canvas.dataset.fromMs !== from) canvas.dataset.fromMs = from;
      const span = shown.spanMs.toFixed(3);
      if (canvas.dataset.spanMs !== span) canvas.dataset.spanMs = span;
      const answers = String(answersRef.current);
      if (canvas.dataset.answers !== answers) canvas.dataset.answers = answers;
      if (shownRef) {
        const bounds = limits();
        shownRef.current =
          bounds && !live
            ? {
                from: (shown.startMs - 0) / Math.max(1, nowMs()),
                to: (shown.startMs + shown.spanMs) / Math.max(1, nowMs()),
              }
            : null;
      }
      const isBehind = live && viewRef.current.endNs !== null;
      setBehind((was) => (was === isBehind ? was : isBehind));
    };
    paint();
    return () => {
      cancelAnimationFrame(frame);
      if (shownRef) shownRef.current = null;
    };
  }, [
    askCounts,
    currentView,
    playheadMs,
    live,
    limits,
    nowMs,
    session,
    shape,
    clocked,
    shownRef,
    viewRef,
  ]);

  // ── Pointer: seek, scrub, zoom, pan ───────────────────────────────────────────
  const pressRef = useRef<{ x: number; moved: boolean } | null>(null);
  const timeAtX = (clientX: number): number | null => {
    const canvas = canvasRef.current;
    const view = viewMs.current;
    if (!canvas || !view) return null;
    const box = canvas.getBoundingClientRect();
    return timeAt(view, box.width, clientX - box.left);
  };
  const seekTo = (ms: number) => {
    const origin = originRef.current;
    const bounds = limits();
    if (origin === null || !bounds) return;
    const list = listingRef.current;
    const first =
      list?.fromNs != null ? msOf(list.fromNs, origin) : bounds.minMs;
    const clamped = Math.min(nowMs(), Math.max(first, ms));
    if (live) {
      viewRef.current = {
        spanNs: viewRef.current.spanNs,
        endNs: nsOf(clamped, origin),
      };
      return;
    }
    onSeek(nsOf(clamped, origin));
  };
  const backToLive = useCallback(() => {
    viewRef.current = { spanNs: viewRef.current.spanNs, endNs: null };
    following.current = true;
  }, [viewRef]);

  // The wheel is taken whole, so a pinch zooms the tracks rather than the page.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const onWheel = (event: WheelEvent) => {
      const view = viewMs.current;
      if (!view) return;
      const box = canvas.getBoundingClientRect();
      const gesture = wheelGesture(event, event.clientX - box.left, box.width);
      event.preventDefault();
      if (!gesture) {
        if (scroller.current) scroller.current.scrollTop += event.deltaY;
        return;
      }
      const bounds = limits();
      if (!bounds) return;
      if (gesture.kind === "zoom")
        setView(zoomAround(view, gesture.factor, gesture.anchor, bounds));
      else setView(panBy(view, gesture.fraction * view.spanMs, bounds));
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onWheel);
  }, [limits, setView]);

  const onKeyDown = (event: React.KeyboardEvent) => {
    const view = viewMs.current;
    const bounds = limits();
    if (!view || !bounds) return;
    if (live && event.key === "End" && !event.metaKey && !event.ctrlKey) {
      backToLive();
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    const zoom = zoomKey(event);
    if (!zoom) return;
    const head = playheadMs();
    const anchor =
      head === null
        ? live
          ? 1
          : 0.5
        : Math.min(1, Math.max(0, (head - view.startMs) / view.spanMs));
    if (zoom === "all") setView(fitAll(bounds));
    else setView(zoomAround(view, zoom === "in" ? 0.5 : 2, anchor, bounds));
    event.preventDefault();
    event.stopPropagation();
  };

  // ── Height ────────────────────────────────────────────────────────────────────
  const resizeFrom = useRef<{ y: number; height: number } | null>(null);

  const shownCount = listing?.tracks.length ?? 0;
  return (
    <section
      aria-label="Timeline"
      data-testid="timeline"
      data-source={listing?.source ?? "waiting"}
      style={{ height }}
      className="relative flex shrink-0 flex-col border-t border-zinc-100 bg-white"
    >
      {/* biome-ignore lint/a11y/useSemanticElements: a window splitter is a focusable separator, which <hr> cannot be */}
      <div
        role="separator"
        aria-orientation="horizontal"
        aria-label="Timeline height"
        aria-valuenow={height}
        tabIndex={0}
        data-testid="timeline-resize"
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          resizeFrom.current = { y: event.clientY, height };
        }}
        onPointerMove={(event) => {
          const from = resizeFrom.current;
          if (!from || event.buttons !== 1) return;
          onHeight(from.height + from.y - event.clientY);
        }}
        onPointerUp={() => {
          resizeFrom.current = null;
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowUp") onHeight(height + 24);
          else if (event.key === "ArrowDown") onHeight(height - 24);
          else return;
          event.preventDefault();
        }}
        className={`absolute inset-x-0 -top-1 z-10 h-2 cursor-row-resize ${FOCUS}`}
      />
      <div className="flex min-h-0 flex-1">
        <div
          className="flex shrink-0 flex-col border-r border-zinc-100"
          style={{ width: NAMES_WIDTH }}
        >
          <div
            className="flex shrink-0 items-center gap-2 px-4 text-xs text-zinc-500"
            style={{ height: RULER_HEIGHT }}
          >
            <span>
              <span className={`text-zinc-900 ${NUMBER}`}>{shownCount}</span>{" "}
              {shownCount === 1 ? "topic" : "topics"}
            </span>
            {live && behind && (
              <button
                type="button"
                data-testid="timeline-live"
                aria-keyshortcuts="End"
                title="Back to live (End)"
                onClick={backToLive}
                className={`ml-auto ${PILL_BUTTON} h-6 px-2 text-xs text-indigo-700 hover:bg-indigo-50`}
              >
                Back to live
              </button>
            )}
            {listing === null && <span className="ml-auto">Reading…</span>}
          </div>
          <div
            ref={scroller}
            data-testid="timeline-names"
            className="min-h-0 flex-1 overflow-y-auto overscroll-contain [scrollbar-width:none]"
          >
            <div className="relative" style={{ height: rows.getTotalSize() }}>
              {visible.map((row) => {
                const track = tracks[row.index];
                if (!track) return null;
                return (
                  <div
                    key={track.topic}
                    data-testid="timeline-row"
                    data-topic={track.topic}
                    data-count={track.count}
                    data-taken={track.taken}
                    title={`${track.topic}${track.schema ? `\n${track.schema}` : ""}`}
                    className="absolute inset-x-0 flex items-center gap-2 px-4 text-[13px]"
                    style={{ height: ROW_HEIGHT, top: row.start }}
                  >
                    <span
                      className={clsx(
                        "min-w-0 shrink truncate",
                        track.taken ? "text-zinc-900" : "text-zinc-400",
                      )}
                    >
                      {track.topic}
                    </span>
                    <span className="min-w-0 flex-1 truncate text-xs text-zinc-400">
                      {track.schema}
                    </span>
                    <span
                      className={`shrink-0 text-xs text-zinc-500 ${NUMBER}`}
                    >
                      {track.count.toLocaleString("en-US")}
                    </span>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
        <canvas
          ref={canvasRef}
          data-testid="timeline-canvas"
          tabIndex={0}
          aria-label="Tracks: press or drag to move the playhead; = and - zoom, 0 shows everything"
          onKeyDown={onKeyDown}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            pressRef.current = { x: event.clientX, moved: false };
            const ms = timeAtX(event.clientX);
            if (ms !== null) seekTo(ms);
          }}
          onPointerMove={(event) => {
            hoverRef.current = timeAtX(event.clientX);
            const press = pressRef.current;
            if (!press || event.buttons !== 1) return;
            if (Math.abs(event.clientX - press.x) >= DRAG_THRESHOLD_PX)
              press.moved = true;
            if (!press.moved) return;
            const ms = timeAtX(event.clientX);
            if (ms !== null) seekTo(ms);
          }}
          onPointerUp={() => {
            pressRef.current = null;
          }}
          onPointerLeave={() => {
            hoverRef.current = null;
          }}
          className={`min-w-0 flex-1 cursor-text touch-none ${FOCUS}`}
        />
      </div>
    </section>
  );
}

/** The time of day at `ns`, in milliseconds since local midnight. */
function msOfDay(ns: bigint): number {
  const ms = Number(ns / 1_000_000n);
  const date = new Date(ms);
  const midnight = new Date(date);
  midnight.setHours(0, 0, 0, 0);
  return ms - midnight.getTime() + Number(ns % 1_000_000n) / 1e6;
}

/** The time under the pointer, as the playback bar writes it. */
function timeText(
  ms: number,
  origin: bigint,
  live: boolean,
  shape: "s" | "m" | "h",
  clocked: boolean,
): string {
  const ns = nsOf(ms, origin);
  if (live) return clockText(ns);
  const into = elapsedText(ns - origin, shape);
  return clocked ? `${into} · ${clockText(ns)}` : into;
}

/** Writes each row's gaps, as the latest answer has them, for tests to read. */
function markGaps(names: HTMLElement | null, held: Held | null) {
  if (!names || !held) return;
  held.topics.forEach((topic, i) => {
    const row = names.querySelector<HTMLElement>(
      `[data-topic="${CSS.escape(topic)}"]`,
    );
    if (!row) return;
    row.dataset.gaps = held.gaps[i]
      .map((g) => `${g.startMs.toFixed(3)}-${g.endMs.toFixed(3)}`)
      .join(" ");
  });
}
