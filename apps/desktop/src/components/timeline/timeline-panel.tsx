"use client";

import { Popover } from "@base-ui/react/popover";
import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { panelForDropped } from "@/lib/dashboard/dropped";
import type { DataLink } from "@/lib/datalink/client";
import type { Frame } from "@/lib/datalink/frame";
import type { SourcePanelData, SourceSession } from "@/lib/live/panel-data";
import { topicOfPath } from "@/lib/live/panel-data";
import {
  clockText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "@/lib/live/playback-time";
import { readDensity } from "@/lib/timeline/density";
import { type Plotted, valueFor } from "@/lib/timeline/envelope";
import { Pacer, readFilm, slotsFor } from "@/lib/timeline/film";
import { zoomKey } from "@/lib/timeline/keys";
import { kindOfTrack, type TrackKind } from "@/lib/timeline/kinds";
import {
  type Listing,
  readListing,
  sameRows,
  type TrackInfo,
} from "@/lib/timeline/listing";
import {
  type Arrangement,
  arrange,
  hiddenCount,
  hide,
  moveSelection,
  ROWS_KEY,
  readArrangement,
  setValue,
  showAll,
  togglePin,
  writeArrangement,
} from "@/lib/timeline/rows";
import { elapsedLabel, rulerTicks, tickLabel } from "@/lib/timeline/ruler";
import { sliceBetween, sliceTracks } from "@/lib/timeline/slice";
import { askFor, msOf, nsOf, stillGood } from "@/lib/timeline/tracks";
import {
  clampView,
  DRAG_THRESHOLD_PX,
  fitAll,
  type Limits,
  panBy,
  type Range,
  reveal,
  timeAt,
  type View,
  wheelGesture,
  zoomAround,
} from "@/lib/timeline/view";
import { askAbout } from "@/lib/workbench/assistant-slice";
import type { SourceKind } from "@/panels/context";
import type { Dropped } from "@/panels/describe";
import { levelLook, levelWords } from "@/panels/ros-out/rows";
import { AskSparkleIcon } from "../icons/ask-sparkle";
import { MoreIcon, XIcon } from "../icons/bulk.generated";
import { askThroughPanel, PathField } from "../live/path-field";
import { LEVEL_LOOK } from "../trace-panel/log-look";
import type { View as PlotView } from "../trace-panel/view";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "../ui/dropdown-menu";
import {
  FLOATING,
  FOCUS,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
} from "../ui/styles";
import {
  type DrawnTrack,
  draw,
  type FilmRow,
  type Held,
  hold,
  ROW_PAD,
} from "./draw";
import { imageOf } from "./film-pictures";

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

/** How often Plot's processor is asked how each value shown stands. */
const VALUES_EVERY_MS = 1000;
/** The most buckets the engine gives a frame (`MAX_BUCKETS`). */
const MOST_BUCKETS = 16_384;

/** How often a filmstrip may be asked for: ten times a second at most, never back to back. */
const FILM_EVERY_MS = 100;
/** The pixel between two pictures of a filmstrip. */
const FILM_GAP_PX = 1;
/** The most pictures one filmstrip holds; the oldest go first. */
const FILM_MOST_HELD = 400;
/** The most pictures held that a question says it has. */
const FILM_MOST_HAVE = 256;

/** How far either side of the pointer a log message is looked for, in pixels. */
const SAID_REACH_PX = 3;

/** A log message shown under the pointer. */
interface SaidShown {
  topic: string;
  /** Where it is shown, in pixels from the tracks' left and top. */
  x: number;
  y: number;
  /** Whether the pointer is past the middle, so the card goes to its left. */
  flip: boolean;
  logNs: bigint;
  level: number;
  name: string;
  msg: string;
  /** How many messages the pointer is over. */
  count: number;
}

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
 * Pressing a track's name selects it, outlined in indigo across the tracks; the arrows
 * move the selection, and Enter, a right click or the row's button opens what can be
 * done with it: open it in the panel its schema suits, pin it to the top, hide it.
 * Pinned and hidden rows are kept per source in this browser.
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
  panelSource,
  onOpen,
  link,
  plotted,
  sourceName,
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
  /** The kind of source, as panels know it: which panel a topic opens in. */
  panelSource: SourceKind;
  /** Opens a new panel showing a topic, as one dropped on the dashboard would. */
  onOpen: (dropped: Dropped) => void;
  /** Where the engine's frames of values shown as envelopes are asked for. */
  link: DataLink;
  /** Every path a Plot on the dashboard draws, in its colour. */
  plotted: readonly Plotted[];
  /** What the source is called, as the assistant is told about a slice of it. */
  sourceName?: string;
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

  // ── Rows: pinned, hidden, selected ────────────────────────────────────────────
  const [arrangement, setArrangement] = useState<Arrangement>(() =>
    readKept(sourceKey),
  );
  useEffect(() => setArrangement(readKept(sourceKey)), [sourceKey]);
  const arrangeRows = (change: (was: Arrangement) => Arrangement) =>
    setArrangement((was) => {
      const next = change(was);
      keep(sourceKey, next);
      return next;
    });
  const [selected, setSelected] = useState<string | null>(null);
  const selectedRef = useRef<string | null>(null);
  selectedRef.current = selected;
  const [menuFor, setMenuFor] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const tracks = useMemo(
    () => arrange(listing?.tracks ?? [], arrangement),
    [listing, arrangement],
  );
  const hiddenRows = hiddenCount(listing?.tracks ?? [], arrangement);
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

  // ── Values shown as envelopes ────────────────────────────────────────────────
  const [choosingFor, setValueFor] = useState<string | null>(null);
  const values = useMemo(() => {
    const shown = new Map<string, Plotted>();
    for (const t of listing?.tracks ?? []) {
      const value = valueFor(t.topic, arrangement.values[t.topic], plotted);
      if (value) shown.set(t.topic, value);
    }
    return shown;
  }, [listing, arrangement, plotted]);
  const valuesKey = JSON.stringify([...values]);
  /** Each value's engine signal by topic, as Plot's processor last said. */
  const signalsRef = useRef({
    key: "",
    byTopic: new Map<string, number>(),
    loading: false,
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the values changed
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const paths = [...new Set([...values.values()].map((v) => v.path))];
    data.want([...new Set(paths.map(topicOfPath))]);
    const ask = () =>
      data
        .ask<{
          plots: { path: string; signal: number | null; loading?: boolean }[];
        }>("plot", { paths })
        .then((answer) => {
          if (stopped || answer instanceof ArrayBuffer) return;
          const byPath = new Map(answer.plots.map((p) => [p.path, p]));
          const byTopic = new Map<string, number>();
          let loading = false;
          for (const [topic, value] of values) {
            const plot = byPath.get(value.path);
            if (plot?.signal === null || plot?.signal === undefined) continue;
            byTopic.set(topic, plot.signal);
            loading ||= plot.loading === true;
          }
          const key = JSON.stringify([...byTopic, loading]);
          if (key !== signalsRef.current.key)
            signalsRef.current = { key, byTopic, loading };
        })
        .catch(() => {})
        .finally(() => {
          if (!stopped && paths.length > 0)
            timer = setTimeout(ask, VALUES_EVERY_MS);
        });
    ask();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [data, valuesKey]);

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
  /** Each camera's filmstrip, by topic. */
  const filmRef = useRef(new Map<string, FilmRow>());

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
        !(live && performance.now() - askedAtRef.current > LIVE_EVERY_MS) &&
        // A log still being read is asked again until its levels come.
        !(
          (held.density.tracks.some((t) => t.readingLevels) ||
            held.loadingValues) &&
          performance.now() - askedAtRef.current > LIVE_EVERY_MS
        ) &&
        // A value shown or put away is asked for at once.
        held.signalsKey === signalsRef.current.key;
      if (fresh) return;
      const asked = askFor(view, width);
      askingRef.current = true;
      askedAtRef.current = performance.now();
      const values = signalsRef.current;
      const signals = new Map(
        topics.flatMap((t) => {
          const signal = values.byTopic.get(t);
          return signal === undefined ? [] : [[t, signal] as const];
        }),
      );
      const frame: Promise<Frame | null> =
        signals.size === 0
          ? Promise.resolve(null)
          : link
              .frame({
                signals: [...new Set(signals.values())],
                spanNs: Math.round((asked.endMs - asked.startMs) * 1e6),
                buckets: Math.min(MOST_BUCKETS, asked.columns),
                t1Ns: nsOf(asked.endMs, origin),
              })
              .catch(() => null);
      Promise.all([
        data.ask("timeline", {
          what: "density",
          from_ns: nsOf(asked.startMs, origin).toString(),
          to_ns: nsOf(asked.endMs, origin).toString(),
          columns: asked.columns,
          topics,
        }),
        frame,
      ])
        .then(([body, frame]) => {
          if (!(body instanceof ArrayBuffer)) return;
          if (originRef.current !== origin) return;
          heldRef.current = hold(asked, origin, topics, readDensity(body), {
            frame,
            signals,
            key: values.key,
            loading: values.loading,
          });
          answersRef.current += 1;
          markGaps(scroller.current, heldRef.current, filmRef.current);
        })
        .catch((error: unknown) =>
          onError(error instanceof Error ? error.message : String(error)),
        )
        .finally(() => {
          askingRef.current = false;
        });
    },
    [data, link, live, onError],
  );

  // ── Filmstrips ────────────────────────────────────────────────────────────────
  const pacerRef = useRef(new Pacer(FILM_EVERY_MS));
  useEffect(() => {
    void sourceKey;
    filmRef.current = new Map();
  }, [sourceKey]);
  const kindsRef = useRef(new Map<string, TrackKind>());
  kindsRef.current = useMemo(
    () =>
      new Map(
        (listing?.tracks ?? []).map((t) => [t.topic, kindOfTrack(t.schema)]),
      ),
    [listing],
  );
  /**
   * Asks for one camera's pictures across `view`, if any row in sight lacks them and
   * the pacer lets a question go: a recording's only, since a live source keeps none.
   */
  const askFilm = useCallback(
    (view: View, width: number, dpr: number) => {
      const origin = originRef.current;
      const pacer = pacerRef.current;
      const now = performance.now();
      if (live || origin === null || !pacer.ready(now)) return;
      const inner = ROW_HEIGHT - 2 * ROW_PAD;
      for (const topic of visibleRef.current) {
        const kind = kindsRef.current.get(topic);
        if (kind !== "picture" && kind !== "video") continue;
        let row = filmRef.current.get(topic);
        if (!row) {
          row = {
            key: "",
            ms: [],
            origin,
            logs: [],
            pictures: new Map(),
            pending: new Set(),
            aspect: 16 / 9,
            settled: false,
            againAt: 0,
          };
          filmRef.current.set(topic, row);
        }
        const film = row;
        const slots = slotsFor(
          view,
          width,
          Math.round(inner * film.aspect) + FILM_GAP_PX,
        );
        const key = `${origin}|${slots.stepMs}|${slots.ms[0]}|${slots.ms.length}`;
        const missing = film.logs.some(
          (log) =>
            log !== 0n && !film.pictures.has(log) && !film.pending.has(log),
        );
        const again = film.againAt > 0 && now >= film.againAt;
        if (key === film.key && !again && (film.settled || !missing)) continue;
        pacer.start(now);
        const height = Math.max(1, Math.round(inner * dpr));
        data
          .ask("timeline", {
            what: "film",
            topic,
            times_ns: slots.ms.map((ms) => nsOf(ms, origin).toString()),
            height,
            have: [...film.pictures.keys()].slice(-FILM_MOST_HAVE).map(String),
          })
          .then((body) => {
            if (!(body instanceof ArrayBuffer)) return;
            if (originRef.current !== origin) return;
            const answer = readFilm(body);
            const fresh = answer.pictures.filter(
              (p) => !film.pictures.has(p.logNs) && !film.pending.has(p.logNs),
            );
            film.settled = key === film.key && fresh.length === 0;
            film.key = key;
            film.ms = slots.ms;
            film.origin = origin;
            film.logs = answer.slots;
            film.againAt = answer.finding ? performance.now() + 250 : 0;
            for (const picture of fresh) {
              film.pending.add(picture.logNs);
              void imageOf(picture, height).then((image) => {
                film.pending.delete(picture.logNs);
                if (!image) return;
                film.pictures.set(picture.logNs, image.canvas);
                film.aspect = image.aspect;
                for (const old of film.pictures.keys()) {
                  if (film.pictures.size <= FILM_MOST_HELD) break;
                  film.pictures.delete(old);
                }
                markFilm(scroller.current, topic, film.pictures.size);
              });
            }
          })
          .catch(() => {
            film.settled = true;
            film.key = key;
          })
          .finally(() => pacer.done());
        return;
      }
    },
    [data, live],
  );

  // ── Drawing, every frame ──────────────────────────────────────────────────────
  const tracksRef = useRef<DrawnTrack[]>([]);
  useEffect(() => {
    const origin = listing?.fromNs ?? null;
    tracksRef.current = tracks.map((t, i) => ({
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
      selected: t.topic === selected,
      valueColor: values.get(t.topic)?.color ?? null,
    }));
  }, [listing, tracks, selected, values]);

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
        film: filmRef.current,
        slice: markingRef.current ?? sliceRef.current,
        hover:
          hover === null
            ? null
            : {
                ms: hover,
                text: timeText(hover, origin, live, shape, clocked),
              },
      });
      askCounts(shown, width);
      askFilm(shown, width, dpr);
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
    askFilm,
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

  // ── The log message under the pointer ─────────────────────────────────────────
  const [said, setSaid] = useState<SaidShown | null>(null);
  const saidAsk = useRef({
    key: "",
    busy: false,
    next: null as null | (() => void),
  });
  /** Asks what the log under the pointer said, one question at a time, the latest last. */
  const askSaid = (clientX: number, clientY: number) => {
    const canvas = canvasRef.current;
    const view = viewMs.current;
    const origin = originRef.current;
    if (!canvas || !view || origin === null) return;
    const box = canvas.getBoundingClientRect();
    const y =
      clientY - box.top - RULER_HEIGHT + (scroller.current?.scrollTop ?? 0);
    const track = y < 0 ? undefined : tracks[Math.floor(y / ROW_HEIGHT)];
    if (!track || kindOfTrack(track.schema) !== "log") {
      saidAsk.current.key = "";
      saidAsk.current.next = null;
      setSaid(null);
      return;
    }
    const x = Math.round(clientX - box.left);
    const key = `${track.topic}\n${x}\n${view.startMs}\n${view.spanMs}`;
    if (key === saidAsk.current.key) return;
    const ask = () => {
      saidAsk.current.key = key;
      saidAsk.current.busy = true;
      const reach = (SAID_REACH_PX / box.width) * view.spanMs;
      const at = timeAt(view, box.width, x);
      const rowTop =
        RULER_HEIGHT +
        tracks.indexOf(track) * ROW_HEIGHT -
        (scroller.current?.scrollTop ?? 0);
      data
        .ask("timeline", {
          what: "log_at",
          topic: track.topic,
          from_ns: nsOf(at - reach, origin).toString(),
          to_ns: nsOf(at + reach, origin).toString(),
        })
        .then((body) => {
          if (saidAsk.current.key !== key) return;
          const answer = body as {
            count: number;
            said: null | {
              log_ns: string;
              level: number;
              name: string;
              msg: string;
            };
          };
          setSaid(
            answer.said
              ? {
                  topic: track.topic,
                  x,
                  y: rowTop + ROW_HEIGHT,
                  flip: x > box.width / 2,
                  logNs: BigInt(answer.said.log_ns),
                  level: answer.said.level,
                  name: answer.said.name,
                  msg: answer.said.msg,
                  count: answer.count,
                }
              : null,
          );
        })
        .catch(() => setSaid(null))
        .finally(() => {
          saidAsk.current.busy = false;
          const next = saidAsk.current.next;
          saidAsk.current.next = null;
          next?.();
        });
    };
    if (saidAsk.current.busy) saidAsk.current.next = ask;
    else ask();
  };
  const leaveSaid = () => {
    saidAsk.current.key = "";
    saidAsk.current.next = null;
    setSaid(null);
  };

  // ── Pointer: seek, scrub, zoom, pan ───────────────────────────────────────────
  const pressRef = useRef<{ x: number; moved: boolean } | null>(null);
  /** Where a Shift-drag began, and the slice it marks so far, drawn each frame. */
  const markAnchor = useRef<number | null>(null);
  const markingRef = useRef<Range | null>(null);
  const [slice, setSlice] = useState<Range | null>(null);
  const sliceRef = useRef<Range | null>(null);
  sliceRef.current = slice;
  const [sliceProblem, setSliceProblem] = useState<string | null>(null);
  // Another source's slice is not this one's.
  useEffect(() => {
    void sourceKey;
    setSlice(null);
  }, [sourceKey]);
  /**
   * Hands the slice to the assistant with what each topic did over it, counted by the
   * timeline processor as one column of exactly that stretch.
   */
  const askAboutSlice = () => {
    const marked = sliceRef.current;
    const origin = originRef.current;
    const list = listingRef.current;
    if (!marked || origin === null || !list || sourceName === undefined) return;
    const fromNs = nsOf(marked.startMs, origin);
    const toNs = nsOf(marked.endMs, origin);
    const counted = list.tracks.slice(0, MOST_SLICE_TRACKS);
    setSliceProblem(null);
    data
      .ask("timeline", {
        what: "density",
        from_ns: fromNs.toString(),
        to_ns: toNs.toString(),
        columns: 1,
        topics: counted.map((t) => t.topic),
      })
      .then((body) => {
        if (!(body instanceof ArrayBuffer)) return;
        askAbout({
          source: sourceName,
          t0Ns: fromNs,
          t1Ns: toNs,
          from: timeText(marked.startMs, origin, live, shape, clocked),
          to: timeText(marked.endMs, origin, live, shape, clocked),
          duration: sliceLength(marked),
          readings: [],
          tracks: sliceTracks(counted, readDensity(body), fromNs, toNs),
        });
      })
      .catch((error: unknown) =>
        setSliceProblem(error instanceof Error ? error.message : String(error)),
      );
  };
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
    if (event.key === "Escape" && sliceRef.current) {
      setSlice(null);
      event.preventDefault();
      event.stopPropagation();
      return;
    }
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
  const select = (topic: string) => {
    setSelected(topic);
    const index = tracks.findIndex((t) => t.topic === topic);
    if (index >= 0) rows.scrollToIndex(index);
  };
  const onNamesKey = (event: React.KeyboardEvent) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.key === "Enter" || (event.key === "F10" && event.shiftKey)) {
      if (selected === null) return;
      setMenuFor(selected);
    } else if (event.key === "Escape" && selected !== null) {
      setSelected(null);
    } else {
      const next = moveSelection(
        tracks.map((t) => t.topic),
        selected,
        event.key,
      );
      if (next === null) return;
      select(next);
    }
    event.preventDefault();
    event.stopPropagation();
  };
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
            {slice && originRef.current !== null ? (
              <SliceBar
                slice={slice}
                text={(ms) =>
                  timeText(ms, originRef.current ?? 0n, live, shape, clocked)
                }
                problem={sliceProblem}
                onAsk={sourceName === undefined ? undefined : askAboutSlice}
                onClear={() => setSlice(null)}
              />
            ) : (
              <span>
                <span className={`text-zinc-900 ${NUMBER}`}>{shownCount}</span>{" "}
                {shownCount === 1 ? "topic" : "topics"}
              </span>
            )}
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
            {hiddenRows > 0 && (
              <button
                type="button"
                data-testid="timeline-show-hidden"
                title="Show the hidden tracks again"
                onClick={() => arrangeRows(showAll)}
                className={`${live && behind ? "" : "ml-auto"} ${PILL_BUTTON} h-6 px-2 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900`}
              >
                <span className={`${NUMBER} text-zinc-900`}>{hiddenRows}</span>{" "}
                hidden
              </button>
            )}
            {listing === null && <span className="ml-auto">Reading…</span>}
          </div>
          <div
            ref={scroller}
            data-testid="timeline-names"
            role="listbox"
            aria-label="Tracks by topic: the arrows select one, Enter says what can be done with it"
            aria-activedescendant={
              selected === null ? undefined : rowId(selected)
            }
            tabIndex={0}
            onKeyDown={onNamesKey}
            className={`min-h-0 flex-1 overflow-y-auto overscroll-contain [scrollbar-width:none] ${FOCUS}`}
          >
            <div className="relative" style={{ height: rows.getTotalSize() }}>
              {visible.map((row) => {
                const track = tracks[row.index];
                if (!track) return null;
                const isSelected = track.topic === selected;
                return (
                  <div
                    key={track.topic}
                    id={rowId(track.topic)}
                    role="option"
                    tabIndex={-1}
                    aria-selected={isSelected}
                    data-testid="timeline-row"
                    data-topic={track.topic}
                    data-count={track.count}
                    data-taken={track.taken}
                    data-pinned={arrangement.pinned.includes(track.topic)}
                    title={`${track.topic}${track.schema ? `\n${track.schema}` : ""}`}
                    onMouseDown={(event) => {
                      if (event.button !== 0) return;
                      setSelected(track.topic);
                      if ((event.target as Element).closest("button")) return;
                      // The list, not the row, takes the keys that move the selection.
                      event.preventDefault();
                      scroller.current?.focus({ preventScroll: true });
                    }}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      setSelected(track.topic);
                      setMenuFor(track.topic);
                    }}
                    className={clsx(
                      "group absolute inset-x-0 flex cursor-default items-center gap-2 pr-1 pl-4 text-[13px]",
                      isSelected ? "bg-indigo-50/70" : "hover:bg-zinc-50",
                    )}
                    style={{ height: ROW_HEIGHT, top: row.start }}
                  >
                    <span
                      className={clsx(
                        "min-w-0 shrink truncate",
                        isSelected
                          ? "text-indigo-700"
                          : track.taken
                            ? "text-zinc-900"
                            : "text-zinc-400",
                      )}
                    >
                      {track.topic}
                    </span>
                    {values.has(track.topic) ? (
                      <span
                        data-testid="timeline-row-value-path"
                        className="flex min-w-0 flex-1 items-center gap-1.5 truncate text-xs text-zinc-500"
                      >
                        <span
                          aria-hidden
                          className="size-1.5 shrink-0 rounded-full"
                          style={{
                            background: values.get(track.topic)?.color,
                          }}
                        />
                        <span className="truncate">
                          {values
                            .get(track.topic)
                            ?.path.slice(track.topic.length)}
                        </span>
                      </span>
                    ) : (
                      <span className="min-w-0 flex-1 truncate text-xs text-zinc-400">
                        {track.schema}
                      </span>
                    )}
                    <span
                      className={`shrink-0 text-xs text-zinc-500 ${NUMBER}`}
                    >
                      {track.count.toLocaleString("en-US")}
                    </span>
                    <RowMenu
                      track={track}
                      open={menuFor === track.topic}
                      onOpenChange={(open) =>
                        setMenuFor(open ? track.topic : null)
                      }
                      shown={isSelected}
                      pinned={arrangement.pinned.includes(track.topic)}
                      panelSource={panelSource}
                      onOpen={() =>
                        onOpen({ topic: track.topic, schema: track.schema })
                      }
                      onPin={() =>
                        arrangeRows((was) => togglePin(was, track.topic))
                      }
                      onHide={() => {
                        arrangeRows((was) => hide(was, track.topic));
                        if (isSelected) setSelected(null);
                      }}
                      chosenValue={arrangement.values[track.topic] ?? null}
                      onValue={() => setValueFor(track.topic)}
                      onNoValue={() =>
                        arrangeRows((was) => setValue(was, track.topic, null))
                      }
                    />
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
            const ms = timeAtX(event.clientX);
            // Shift-dragging marks a slice to ask about, and leaves the playhead be.
            if (event.shiftKey && ms !== null) {
              event.preventDefault();
              markAnchor.current = ms;
              markingRef.current = null;
              return;
            }
            pressRef.current = { x: event.clientX, moved: false };
            if (ms !== null) seekTo(ms);
          }}
          onPointerMove={(event) => {
            hoverRef.current = timeAtX(event.clientX);
            if (event.buttons === 0) askSaid(event.clientX, event.clientY);
            const anchor = markAnchor.current;
            if (anchor !== null && event.buttons === 1) {
              const ms = timeAtX(event.clientX);
              const view = viewMs.current;
              const box = event.currentTarget.getBoundingClientRect();
              if (ms !== null && view)
                markingRef.current = sliceBetween(
                  anchor,
                  ms,
                  (view.spanMs / box.width) * DRAG_THRESHOLD_PX,
                );
              return;
            }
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
            if (markAnchor.current === null) return;
            markAnchor.current = null;
            const marked = markingRef.current;
            markingRef.current = null;
            // A Shift-press with no drag lets go of the slice.
            setSlice(marked);
            setSliceProblem(null);
            const canvas = canvasRef.current;
            if (canvas) {
              canvas.dataset.sliceFromMs = marked
                ? marked.startMs.toFixed(3)
                : "";
              canvas.dataset.sliceToMs = marked ? marked.endMs.toFixed(3) : "";
            }
          }}
          onPointerLeave={() => {
            hoverRef.current = null;
            leaveSaid();
          }}
          className={`min-w-0 flex-1 cursor-text touch-none ${FOCUS}`}
        />
        <ValuePopover
          topic={choosingFor}
          anchor={
            choosingFor === null
              ? null
              : () => document.getElementById(rowId(choosingFor))
          }
          chosen={
            choosingFor ? (arrangement.values[choosingFor] ?? null) : null
          }
          ask={askThroughPanel(data)}
          onChoose={(path) => {
            const topic = choosingFor;
            if (topic && path.startsWith(topic))
              arrangeRows((was) => setValue(was, topic, path));
            setValueFor(null);
          }}
          onClose={() => setValueFor(null)}
        />
        {said && originRef.current !== null && (
          <SaidCard
            said={said}
            left={NAMES_WIDTH}
            time={timeText(
              msOf(said.logNs, originRef.current),
              originRef.current,
              live,
              shape,
              clocked,
            )}
          />
        )}
      </div>
    </section>
  );
}

/**
 * Where a track's value is chosen: one message path to a number in its topic, through
 * the one field every path is typed in, beside the track's row.
 */
function ValuePopover({
  topic,
  anchor,
  chosen,
  ask,
  onChoose,
  onClose,
}: {
  topic: string | null;
  anchor: (() => Element | null) | null;
  chosen: string | null;
  ask: ReturnType<typeof askThroughPanel>;
  onChoose: (path: string) => void;
  onClose: () => void;
}) {
  // Focused without scrolling: focused as it mounts, before it is placed, or by the
  // popup in the usual way, the field scrolls the page sideways when the page is wider
  // than the window, as it is while the Problems panel is put away to the right.
  const input = useRef<HTMLInputElement | null>(null);
  return (
    <Popover.Root
      open={topic !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor ?? undefined}
          side="top"
          align="start"
          sideOffset={4}
          className="z-50"
        >
          <Popover.Popup
            initialFocus={() => {
              input.current?.focus({ preventScroll: true });
              return false;
            }}
            data-testid="timeline-value"
            className={`w-96 origin-(--transform-origin) rounded-2xl bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            <Popover.Title className="px-1 pb-2 text-xs text-zinc-500">
              A number in {topic} to draw along its track
            </Popover.Title>
            {topic !== null && (
              <PathField
                value={chosen ?? `${topic}.`}
                wants="number"
                ask={ask}
                inline
                inputRef={(node) => {
                  input.current = node;
                }}
                testId="timeline-value-path"
                label={`A number in ${topic}`}
                onCommit={(path) => {
                  if (path !== "" && path !== `${topic}.`) onChoose(path);
                }}
              />
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/**
 * The log message under the pointer: its level's badge, who said it and when, and what
 * it said, under the track, beside the pointer.
 */
function SaidCard({
  said,
  left,
  time,
}: {
  said: SaidShown;
  /** Where the tracks start, in pixels from the timeline's left. */
  left: number;
  time: string;
}) {
  const look = LEVEL_LOOK[levelLook(said.level)];
  return (
    <div
      data-testid="timeline-said"
      data-level={said.level}
      className={`pointer-events-none absolute z-20 w-max max-w-96 rounded-xl bg-white px-3 py-2 text-xs ${FLOATING}`}
      style={
        said.flip
          ? { left: left + said.x - 8, top: said.y + 4, translate: "-100% 0" }
          : { left: left + said.x + 8, top: said.y + 4 }
      }
    >
      <div className="flex items-center gap-2">
        <span
          className={clsx(
            "inline-flex h-[18px] shrink-0 items-center rounded-full px-1.5 text-[11px] font-medium ring-1 ring-inset",
            look.badge,
          )}
        >
          {levelWords(said.level)}
        </span>
        <span className="min-w-0 truncate text-zinc-500">{said.name}</span>
        <span className={`ml-auto shrink-0 pl-2 text-zinc-400 ${NUMBER}`}>
          {time}
        </span>
      </div>
      <p className={clsx("mt-1 line-clamp-3 break-words", look.message)}>
        {said.msg}
      </p>
      {said.count > 1 && (
        <p className="mt-1 text-zinc-400">
          <span className={NUMBER}>{said.count - 1}</span> more here
        </p>
      )}
    </div>
  );
}

/** What can be done with a track: the button at its row's end, and its menu. */
function RowMenu({
  track,
  open,
  onOpenChange,
  shown,
  pinned,
  panelSource,
  onOpen,
  onPin,
  onHide,
  chosenValue,
  onValue,
  onNoValue,
}: {
  track: TrackInfo;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  /** Whether the button shows when the row is not hovered: its row is selected. */
  shown: boolean;
  pinned: boolean;
  panelSource: SourceKind;
  onOpen: () => void;
  onPin: () => void;
  onHide: () => void;
  /** The value chosen for its envelope, or null. */
  chosenValue: string | null;
  onValue: () => void;
  onNoValue: () => void;
}) {
  const panel = panelForDropped(
    { topic: track.topic, schema: track.schema },
    panelSource,
  );
  return (
    <DropdownMenu open={open} onOpenChange={onOpenChange}>
      <DropdownMenuTrigger
        data-testid="timeline-row-menu"
        aria-label={`What to do with ${track.topic}`}
        className={clsx(
          ICON_BUTTON,
          "size-6 shrink-0",
          shown || open
            ? "opacity-100"
            : "opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
        )}
      >
        <MoreIcon className="size-4" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" data-testid="timeline-menu">
        <DropdownMenuItem data-testid="timeline-row-open" onClick={onOpen}>
          Open in {panel.title}
        </DropdownMenuItem>
        <DropdownMenuItem data-testid="timeline-row-value" onClick={onValue}>
          {chosenValue ? "Show another value" : "Show a value"}
        </DropdownMenuItem>
        {chosenValue && (
          <DropdownMenuItem
            data-testid="timeline-row-no-value"
            onClick={onNoValue}
          >
            Stop showing {chosenValue.slice(track.topic.length)}
          </DropdownMenuItem>
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem data-testid="timeline-row-pin" onClick={onPin}>
          {pinned ? "Unpin" : "Pin to top"}
        </DropdownMenuItem>
        <DropdownMenuItem data-testid="timeline-row-hide" onClick={onHide}>
          Hide
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The page id of a track's row, for the list to say which is selected. */
function rowId(topic: string): string {
  return `timeline-row-${encodeURIComponent(topic)}`;
}

/** The arrangement kept for `source`, or none where the browser keeps nothing. */
function readKept(source: string): Arrangement {
  try {
    return readArrangement(localStorage.getItem(ROWS_KEY), source);
  } catch {
    return readArrangement(null, source);
  }
}

/** Keeps `arrangement` for `source`; a browser that keeps nothing forgets it. */
function keep(source: string, arrangement: Arrangement) {
  try {
    localStorage.setItem(
      ROWS_KEY,
      writeArrangement(localStorage.getItem(ROWS_KEY), source, arrangement),
    );
  } catch {
    // Nothing kept: the rows go back to the source's order next time.
  }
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

/** Writes how many pictures a row's filmstrip holds, for tests and measurements. */
function markFilm(names: HTMLElement | null, topic: string, count: number) {
  const row = names?.querySelector<HTMLElement>(
    `[data-topic="${CSS.escape(topic)}"]`,
  );
  if (row) row.dataset.film = String(count);
}

/** Writes each row's gaps and what it draws, as the latest answer has them, for tests to read. */
function markGaps(
  names: HTMLElement | null,
  held: Held | null,
  film: ReadonlyMap<string, FilmRow>,
) {
  if (!names || !held) return;
  held.topics.forEach((topic, i) => {
    const row = names.querySelector<HTMLElement>(
      `[data-topic="${CSS.escape(topic)}"]`,
    );
    if (!row) return;
    // Rows come and go as the list scrolls: what their filmstrips hold is said again.
    const pictures = film.get(topic)?.pictures.size;
    if (pictures) row.dataset.film = String(pictures);
    row.dataset.gaps = held.gaps[i]
      .map((g) => `${g.startMs.toFixed(3)}-${g.endMs.toFixed(3)}`)
      .join(" ");
    const track = held.density.tracks[i];
    row.dataset.envelope = held.frame && held.signals.has(topic) ? topic : "";
    row.dataset.drawn = held.signals.has(topic)
      ? "envelope"
      : track?.levels
        ? "logs"
        : track?.readingLevels
          ? "reading-logs"
          : "messages";
  });
}

/** The most topics a slice handed to the assistant says what they did. */
const MOST_SLICE_TRACKS = 200;

/** A slice's length, in seconds to the millisecond. */
function sliceLength(slice: Range): string {
  return `${((slice.endMs - slice.startMs) / 1000).toFixed(3)} s`;
}

/**
 * The slice Shift-dragged on the tracks, where the count of topics was: its length and
 * ends, asking the assistant about it, and letting it go (also Escape).
 */
function SliceBar({
  slice,
  text,
  problem,
  onAsk,
  onClear,
}: {
  slice: Range;
  /** Writes a time as the ruler's pointer does. */
  text: (ms: number) => string;
  problem: string | null;
  /** Absent where the source cannot be named to the assistant. */
  onAsk?: () => void;
  onClear: () => void;
}) {
  const length = sliceLength(slice);
  return (
    <div
      data-testid="timeline-slice"
      title={`${text(slice.startMs)} to ${text(slice.endMs)}${problem ? `. ${problem}` : ""}`}
      className="-ml-1 flex min-w-0 flex-1 items-center gap-1.5"
    >
      <span className="shrink-0 text-zinc-500">
        <span
          data-testid="timeline-slice-length"
          className={`text-zinc-900 ${NUMBER}`}
        >
          {length.slice(0, -2)}
        </span>{" "}
        s
      </span>
      {onAsk && (
        <button
          type="button"
          data-testid="timeline-ask"
          title="Ask the assistant about this slice, with what each topic did over it"
          onClick={onAsk}
          className={`${PILL_BUTTON} h-6 gap-1 px-2 text-xs text-zinc-700 hover:bg-zinc-100 hover:text-zinc-900`}
        >
          <AskSparkleIcon className="size-3.5 text-zinc-400" />
          Ask the assistant
        </button>
      )}
      {problem && <span className="truncate text-red-600">{problem}</span>}
      <button
        type="button"
        aria-label="Let go of the slice"
        title="Let go of the slice (Esc)"
        onClick={onClear}
        className={`relative ml-auto grid size-6 shrink-0 place-items-center rounded-full text-zinc-400 after:absolute after:-inset-1 hover:bg-zinc-100 hover:text-zinc-700 ${FOCUS}`}
      >
        <XIcon className="size-3" />
      </button>
    </div>
  );
}
