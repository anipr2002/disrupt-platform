"use client";

import { Popover } from "@base-ui/react/popover";
import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { panelForDropped } from "@/lib/dashboard/dropped";
import type { DataLink } from "@/lib/datalink/client";
import type { Frame } from "@/lib/datalink/frame";
import {
  type ComparedRecording,
  offsetText,
  orderCompared,
  slotOfTopic,
} from "@/lib/live/compare";
import type { SourcePanelData, SourceSession } from "@/lib/live/panel-data";
import { topicOfPath } from "@/lib/live/panel-data";
import {
  clockText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "@/lib/live/playback-time";
import { rangeLength } from "@/lib/timeline/ask-range";
import { readDensity } from "@/lib/timeline/density";
import { type Plotted, valueFor } from "@/lib/timeline/envelope";
import {
  dragged,
  type EventGrip,
  type Stretch,
  snappedStretch,
  toMillisecond,
} from "@/lib/timeline/event-times";
import type { EventType } from "@/lib/timeline/event-types";
import {
  editable,
  eventAt,
  eventColors,
  eventLabel,
  gripAt,
  type TimelineEvent,
} from "@/lib/timeline/events";
import { Pacer, readFilm, slotsFor } from "@/lib/timeline/film";
import { rangeKey, zoomKey } from "@/lib/timeline/keys";
import { kindOfTrack, type TrackKind } from "@/lib/timeline/kinds";
import {
  type Listing,
  readListing,
  sameRows,
  type TrackInfo,
} from "@/lib/timeline/listing";
import {
  draggedMs,
  edgeAt,
  nsAtMs,
  type RangeNs,
  rangeBetween,
  rangeCopy,
  rangeMs,
  viewOfRange,
} from "@/lib/timeline/range";
import type { RangeAction, RangeActionId } from "@/lib/timeline/range-actions";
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
import { askFor, msOf, nsOf, stillGood } from "@/lib/timeline/tracks";
import {
  clampView,
  DRAG_THRESHOLD_PX,
  fitAll,
  type Limits,
  msPerPixel,
  panBy,
  reveal,
  timeAt,
  type View,
  wheelGesture,
  xAt,
  zoomAround,
} from "@/lib/timeline/view";
import type { SourceKind } from "@/panels/context";
import type { Dropped } from "@/panels/describe";
import { levelLook, levelWords } from "@/panels/ros-out/rows";
import { AskSparkleIcon } from "../icons/ask-sparkle";
import { MoreIcon } from "../icons/bulk/more";
import { XIcon } from "../icons/bulk/x";
import { SlotBadge } from "../live/compare-popover";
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
import {
  type Anchor,
  EventCard,
  type EventChange,
  EventsList,
} from "./event-card";
import { EventTypesEditor } from "./event-types-editor";
import { imageOf } from "./film-pictures";
import { RangeMenu } from "./range-menu";

/** One track's row. */
export const ROW_HEIGHT = 28;
/** Nothing compared, one list for every render. */
const NONE_COMPARED: readonly ComparedRecording[] = [];
/** The ruler along the top. */
const RULER_HEIGHT = 28;
/** The row of a recording's events, under the ruler. */
const EVENTS_HEIGHT = 26;
/** How near, in pixels, a dragged event's end comes to the playhead, the range or another event before it meets it. */
const SNAP_PX = 6;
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
/** How often a live camera's filmstrip is asked for again, for what has arrived since. */
const FILM_LIVE_AGAIN_MS = 1_000;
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
 * Dragging along the ruler, or Shift-dragging anywhere on the tracks, chooses a range,
 * drawn across every track, and pressing near either of its ends on the ruler takes
 * hold of that end; pressing the ruler without dragging seeks. With the tracks in
 * focus, Z zooms to the range, Command-C copies its times and Escape lets it go. A
 * recording's range is said on the playback bar, a live source's above the names, each
 * with the range's menu.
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
  mac = true,
  rangeRef,
  onRange,
  hasRange = false,
  rangeActions = [],
  onRangeAction = () => {},
  zoomToRangeRef,
  events,
  compared = NONE_COMPARED,
  openedAs,
  interleaved = true,
  onSlide,
  editing = null,
  onSelectEvent,
  onCloseEvent,
  onSaveEvent,
  onDeleteEvent,
  eventTypes,
  onSaveType,
  onDeleteType,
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
  /** Whether Command (else Control) is the key held with others. */
  mac?: boolean;
  /** The range chosen, read every frame. */
  rangeRef?: React.RefObject<RangeNs | null>;
  /** A range chosen or let go; `settled` once the drag that chose it ends. */
  onRange?: (range: RangeNs | null, settled: boolean) => void;
  /** Whether there is a range, so a live source's says what it is above the names. */
  hasRange?: boolean;
  /** What the range's menu offers, and what each does, for a live source's range. */
  rangeActions?: readonly RangeAction[];
  onRangeAction?: (id: RangeActionId) => void;
  /** Set to ask the tracks to show the range; cleared once they do. */
  zoomToRangeRef?: React.RefObject<boolean>;
  /** The recording's events, drawn on a row above the tracks; none for a live source. */
  events?: readonly TimelineEvent[];
  /** The recordings compared with the one open, their tracks beside its. */
  compared?: readonly ComparedRecording[];
  /** Changes whenever the source is opened again (compared, slid), so its tracks are asked for again. */
  openedAs?: string;
  /** Whether each of B's tracks sits under A's of the same name, or in a group of its own. */
  interleaved?: boolean;
  /** Slides the recording compared to start `offsetNs` after the first's start. */
  onSlide?: (offsetNs: bigint) => void;
  /** The event whose card is open. */
  editing?: string | null;
  /** Jumps to an event and opens its card. */
  onSelectEvent?: (event: TimelineEvent) => void;
  /** Closes the card open. */
  onCloseEvent?: () => void;
  /** Keeps an event's properties, as its card changed them. */
  /** Keeps an event's times and properties, as its card or a drag changed them. */
  onSaveEvent?: (id: string, change: EventChange) => void;
  onDeleteEvent?: (id: string) => void;
  /** The event types defined, which give events of theirs a colour and properties. */
  eventTypes?: readonly EventType[];
  /** Keeps a type, new (`was` null) or changed from the one named `was`. */
  onSaveType?: (was: string | null, type: EventType) => Promise<unknown>;
  onDeleteType?: (name: string) => Promise<unknown>;
}) {
  const eventsHeight = events ? EVENTS_HEIGHT : 0;
  const tracksTop = RULER_HEIGHT + eventsHeight;
  const colorOf = useMemo(
    () => eventColors(events ?? [], eventTypes ?? []),
    [events, eventTypes],
  );
  /** An event being dragged, drawn where it is dragged to until the events come back changed. */
  const heldEventRef = useRef<({ id: string } & Stretch) | null>(null);
  useEffect(() => {
    void events;
    heldEventRef.current = null;
  }, [events]);
  /** What the canvas draws of the events, read every frame. */
  const eventsRef = useRef({
    events: [] as readonly TimelineEvent[],
    editing: null as string | null,
    colorOf,
    height: 0,
  });
  eventsRef.current = {
    events: events ?? [],
    editing,
    colorOf,
    height: eventsHeight,
  };
  const data = useMemo<SourcePanelData>(
    () => session.panel("timeline"),
    [session],
  );
  useEffect(() => () => data.dispose(), [data]);

  const [listing, setListing] = useState<Listing | null>(null);
  const listingRef = useRef<Listing | null>(null);
  const [behind, setBehind] = useState(false);

  // ── The list of tracks ───────────────────────────────────────────────────────
  const opened = openedAs ?? sourceKey;
  /** The source the tracks listed are of: the same one opened again keeps them until new ones come, so the list stays where it is scrolled. */
  const listedFor = useRef(sourceKey);
  useEffect(() => {
    void opened;
    let current = true;
    if (listedFor.current !== sourceKey) {
      listedFor.current = sourceKey;
      listingRef.current = null;
      setListing(null);
    }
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
  }, [data, opened, sourceKey, live, onError]);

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
    () =>
      orderCompared(
        arrange(listing?.tracks ?? [], arrangement),
        compared,
        interleaved,
      ),
    [listing, arrangement, compared, interleaved],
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
  /** A live source's range length in words, written as it is dragged. */
  const rangeLengthRef = useRef<HTMLSpanElement>(null);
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
  /** How far B's tracks are slid while dragged, in ms, until the engine places them there. */
  const slideRef = useRef(0);
  const comparedRef = useRef(compared);
  comparedRef.current = compared;
  // The same recordings opened again, compared or slid: the view stays, what it showed goes.
  useEffect(() => {
    void opened;
    heldRef.current = null;
    filmRef.current = new Map();
    slideRef.current = 0;
  }, [opened]);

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
   * the pacer lets a question go. A live camera's are what arrived while it was taken.
   */
  const askFilm = useCallback(
    (view: View, width: number, dpr: number) => {
      const origin = originRef.current;
      const pacer = pacerRef.current;
      const now = performance.now();
      if (origin === null || !pacer.ready(now)) return;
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
            // A live camera's pictures keep coming, so its strip is asked for again.
            film.againAt = answer.finding
              ? performance.now() + 250
              : live
                ? performance.now() + FILM_LIVE_AGAIN_MS
                : 0;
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
      slid: slotOfTopic(t.topic, compared).slot !== "A",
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
  }, [listing, tracks, selected, values, compared]);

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
      const range = rangeRef?.current ?? null;
      const ranged = range ? rangeMs(range, origin) : null;
      if (ranged && zoomToRangeRef?.current) {
        zoomToRangeRef.current = false;
        const bounds = limits();
        if (bounds) setView(viewOfRange(ranged, bounds));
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
      const marked = eventsRef.current;
      const moving = heldEventRef.current;
      const drawnEvents = marked.events.map((event) => {
        const at = moving?.id === event.id ? moving : event;
        return {
          startMs: msOf(at.startNs, origin),
          endMs: msOf(at.endNs, origin),
          label: eventLabel(event),
          color: marked.colorOf(event),
          selected: event.id === marked.editing,
        };
      });
      draw(ctx, {
        width,
        height: tall,
        dpr,
        rulerHeight: RULER_HEIGHT,
        eventsHeight: marked.height,
        events: drawnEvents,
        scrollTop: scroller.current?.scrollTop ?? 0,
        view: shown,
        ticks,
        tracks: tracksRef.current,
        held: heldRef.current,
        origin,
        playheadMs: head,
        film: filmRef.current,
        range: ranged,
        slideMs: slideRef.current,
        hover:
          hover === null
            ? null
            : {
                ms: hover,
                text:
                  slideRef.current !== 0 && comparedRef.current[0]
                    ? `${comparedRef.current[0].slot} ${offsetText(
                        comparedRef.current[0].offsetNs +
                          BigInt(slideRef.current) * 1_000_000n,
                      )}`
                    : timeText(hover, origin, live, shape, clocked),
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
      const rangeText = ranged
        ? `${ranged.startMs.toFixed(3)}-${ranged.endMs.toFixed(3)}`
        : "";
      if (canvas.dataset.range !== rangeText) canvas.dataset.range = rangeText;
      // A live source's range in words, as it is dragged.
      const length = range ? rangeLength(range).slice(0, -2) : "";
      const words = rangeLengthRef.current;
      if (words && words.textContent !== length) words.textContent = length;
      const eventsText = drawnEvents
        .map(
          (e, i) =>
            `${marked.events[i].id}:${e.startMs.toFixed(3)}-${e.endMs.toFixed(3)}`,
        )
        .join(" ");
      if (canvas.dataset.events !== eventsText)
        canvas.dataset.events = eventsText;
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
    rangeRef,
    zoomToRangeRef,
    setView,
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
      clientY - box.top - tracksTop + (scroller.current?.scrollTop ?? 0);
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
        tracksTop +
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
  const pressRef = useRef<{
    /**
     * On the tracks it scrubs; on the ruler it chooses a range, or moves one end; on
     * the events row it chooses the event under it.
     */
    kind: "scrub" | "ruler" | "mark" | "from" | "to" | "event" | "slide";
    x: number;
    moved: boolean;
    /** Where a press on the ruler began, in ms from the origin. */
    atMs: number;
    /** The event made here that a press on the events row took hold of, and by what. */
    grip?: { event: TimelineEvent; hold: EventGrip };
  } | null>(null);
  /** Where a press lands: the ruler of a recording, near the range's ends or not. */
  const pressAt = (
    clientX: number,
    clientY: number,
  ): "scrub" | "ruler" | "from" | "to" | "event" | "slide" => {
    const canvas = canvasRef.current;
    const view = viewMs.current;
    if (!onRange || !canvas || !view) return "scrub";
    const box = canvas.getBoundingClientRect();
    if (clientY - box.top >= tracksTop) {
      // The compared recording's tracks slide it, as Foxglove's source bars do.
      const row =
        tracks[
          Math.floor(
            (clientY -
              box.top -
              tracksTop +
              (scroller.current?.scrollTop ?? 0)) /
              ROW_HEIGHT,
          )
        ];
      return onSlide && row && slotOfTopic(row.topic, compared).slot !== "A"
        ? "slide"
        : "scrub";
    }
    if (clientY - box.top >= RULER_HEIGHT) return "event";
    const range = rangeRef?.current;
    const origin = originRef.current;
    if (!range || origin === null) return "ruler";
    return (
      edgeAt(rangeMs(range, origin), view, box.width, clientX - box.left) ??
      "ruler"
    );
  };
  /** The event on the events row at `clientX`, if any. */
  const eventUnder = (clientX: number): TimelineEvent | null => {
    const canvas = canvasRef.current;
    const view = viewMs.current;
    const origin = originRef.current;
    if (!canvas || !view || origin === null || !events) return null;
    const box = canvas.getBoundingClientRect();
    return eventAt(events, origin, view, box.width, clientX - box.left);
  };

  /** What a press on the events row at `clientX` takes hold of, if it can be changed. */
  const gripUnder = (
    clientX: number,
  ): { event: TimelineEvent; hold: EventGrip } | null => {
    const canvas = canvasRef.current;
    const view = viewMs.current;
    const origin = originRef.current;
    const event = eventUnder(clientX);
    if (!onSaveEvent || !canvas || !view || origin === null) return null;
    if (!event || !editable(event)) return null;
    const box = canvas.getBoundingClientRect();
    return {
      event,
      hold: gripAt(event, origin, view, box.width, clientX - box.left),
    };
  };
  /**
   * The event held, as dragged to `clientX`: to the millisecond, kept within the
   * recording, and meeting the playhead, the range's ends or another event's when it
   * comes near one.
   */
  const dragEvent = (clientX: number): ({ id: string } & Stretch) | null => {
    const press = pressRef.current;
    const canvas = canvasRef.current;
    const view = viewMs.current;
    const origin = originRef.current;
    const list = listingRef.current;
    if (!press?.grip || !canvas || !view || origin === null) return null;
    if (!list || list.fromNs === null || list.toNs === null) return null;
    const { event: held, hold } = press.grip;
    const nsPerPx =
      msPerPixel(view, canvas.getBoundingClientRect().width) * 1e6;
    const moved = dragged(
      held,
      hold,
      BigInt(Math.round((clientX - press.x) * nsPerPx)),
      list.fromNs,
      list.toNs,
    );
    const rounded = {
      startNs: toMillisecond(moved.startNs, list.fromNs),
      endNs: toMillisecond(moved.endNs, list.fromNs),
    };
    const targets: bigint[] = [];
    const head = playheadMs();
    if (head !== null) targets.push(nsAtMs(head, origin));
    for (const other of events ?? [])
      if (other.id !== held.id) targets.push(other.startNs, other.endNs);
    // The range of the event itself, chosen when it was, is where it was: no target.
    const range = rangeRef?.current;
    if (range && (range.fromNs !== held.startNs || range.toNs !== held.endNs))
      targets.push(range.fromNs, range.toNs);
    const reachNs = BigInt(Math.round(SNAP_PX * nsPerPx));
    return { id: held.id, ...snappedStretch(rounded, hold, targets, reachNs) };
  };

  /** The range from a press on the ruler, or with one end moved, as dragged to `clientX`. */
  const dragRange = (clientX: number): RangeNs | null => {
    const press = pressRef.current;
    const canvas = canvasRef.current;
    const view = viewMs.current;
    const origin = originRef.current;
    const list = listingRef.current;
    if (!press || !canvas || !view || origin === null) return null;
    if (!list || list.fromNs === null || list.toNs === null) return null;
    const box = canvas.getBoundingClientRect();
    const to = nsAtMs(draggedMs(view, box.width, clientX - box.left), origin);
    const range = rangeRef?.current;
    const from =
      press.kind === "ruler" || press.kind === "mark" || !range
        ? nsAtMs(press.atMs, origin)
        : press.kind === "from"
          ? range.toNs
          : range.fromNs;
    // A live source's range may reach now, which its listing last said a moment ago.
    const end = live ? nsAtMs(nowMs(), origin) : list.toNs;
    return rangeBetween(
      from,
      to,
      list.fromNs,
      end > list.toNs ? end : list.toNs,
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
    const view = viewMs.current;
    const bounds = limits();
    if (!view || !bounds) return;
    const range = rangeRef?.current;
    const origin = originRef.current;
    const withRange = range && origin !== null ? rangeKey(event, mac) : null;
    if (range && origin !== null && withRange) {
      if (withRange === "zoom")
        setView(viewOfRange(rangeMs(range, origin), bounds));
      else if (withRange === "copy")
        void navigator.clipboard?.writeText(rangeCopy(range)).catch(() => {});
      else onRange?.(null, true);
      event.preventDefault();
      event.stopPropagation();
      return;
    }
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
  // The card hangs from its event on the events row, wherever the view has it.
  const editingEvent = events?.find((e) => e.id === editing) ?? null;
  const cardAnchor = useMemo<Anchor | null>(
    () =>
      editingEvent && {
        getBoundingClientRect: () => {
          const canvas = canvasRef.current;
          const view = viewMs.current;
          const origin = originRef.current;
          if (!canvas || !view || origin === null) return new DOMRect();
          const box = canvas.getBoundingClientRect();
          const at = (ns: bigint) =>
            Math.min(
              box.width,
              Math.max(0, xAt(view, box.width, msOf(ns, origin))),
            );
          const x0 = at(editingEvent.startNs);
          return new DOMRect(
            box.left + x0,
            box.top + RULER_HEIGHT,
            Math.max(1, at(editingEvent.endNs) - x0),
            EVENTS_HEIGHT,
          );
        },
      },
    [editingEvent],
  );
  const startOf = listing?.fromNs ?? null;
  const unit = shape === "s" ? " s" : "";
  /** When an event starts, as the playback bar writes times. */
  const eventStart = (event: TimelineEvent) =>
    startOf === null ? "" : elapsedText(event.startNs - startOf, shape);
  /** How long it lasts, or null for a moment. */
  const eventLength = (event: TimelineEvent) =>
    event.endNs === event.startNs
      ? null
      : `${elapsedText(event.endNs - event.startNs, shape)}${unit}`;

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
            {live && hasRange ? (
              <div
                data-testid="timeline-range"
                className="-ml-1 flex min-w-0 flex-1 items-center gap-0.5"
              >
                <span className="mr-1 ml-1 shrink-0 whitespace-nowrap">
                  Range{" "}
                  <span
                    ref={rangeLengthRef}
                    data-testid="timeline-range-length"
                    className={`text-zinc-900 ${NUMBER}`}
                  />{" "}
                  s
                </span>
                <RangeMenu
                  actions={rangeActions}
                  onAction={onRangeAction}
                  testId="timeline-range"
                  side="bottom"
                />
                <button
                  type="button"
                  data-testid="timeline-range-clear"
                  aria-label="Let the range go"
                  aria-keyshortcuts="Escape"
                  title="Let the range go (Esc on the tracks)"
                  onClick={() => onRange?.(null, true)}
                  className={ICON_BUTTON}
                >
                  <XIcon className="size-3.5" />
                </button>
              </div>
            ) : (
              <span>
                <span className={`text-zinc-900 ${NUMBER}`}>{shownCount}</span>{" "}
                {shownCount === 1 ? "topic" : "topics"}
              </span>
            )}
            {hasRange && rangeActions.some((action) => action.id === "ask") && (
              // Shown as soon as a range is chosen, where the drag ends the eye on the
              // tracks, so the assistant is found without opening the range's menu.
              <button
                type="button"
                data-testid="timeline-ask"
                title="Ask the assistant about the range, with what each topic did over it"
                onClick={() => onRangeAction("ask")}
                // A filled slab like the bar's Assistant button, so it is seen at once
                // (the owner's ask, 2026-12-09). Beside a live range, which shares the
                // names' width with its length, Actions and close, it is the sparkle
                // alone, or it would lie over Actions.
                className={`${PILL_BUTTON} h-6 shrink-0 gap-1.5 bg-zinc-100 ${live ? "px-1.5" : "px-2.5"} text-xs font-medium text-zinc-800 hover:bg-zinc-200/80 hover:text-zinc-900`}
              >
                <AskSparkleIcon className="size-3.5" />
                <span className={live ? "sr-only" : undefined}>
                  Ask the assistant
                </span>
              </button>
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
          {events && (
            <div
              className="flex shrink-0 items-center border-y border-zinc-100 px-4"
              style={{ height: EVENTS_HEIGHT }}
            >
              <EventsList
                events={events}
                color={colorOf}
                startText={(event) => `${eventStart(event)}${unit}`}
                lengthText={eventLength}
                onChoose={(event) => onSelectEvent?.(event)}
                mac={mac}
              />
              {onSaveType && onDeleteType && (
                <EventTypesEditor
                  types={eventTypes ?? []}
                  onSave={onSaveType}
                  onDelete={onDeleteType}
                />
              )}
            </div>
          )}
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
                    {compared.length > 0 && (
                      <SlotBadge
                        slot={slotOfTopic(track.topic, compared).slot}
                      />
                    )}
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
                      {slotOfTopic(track.topic, compared).topic}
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
          aria-label="Tracks: press or drag to move the playhead, or drag along the ruler or Shift-drag to choose a range; = and - zoom, 0 shows everything, Z shows the range"
          onKeyDown={onKeyDown}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            const ms = timeAtX(event.clientX);
            // Shift-dragging anywhere chooses a range, and leaves the playhead be.
            const kind =
              event.shiftKey && onRange
                ? "mark"
                : pressAt(event.clientX, event.clientY);
            if (kind === "mark") event.preventDefault();
            pressRef.current = {
              kind,
              x: event.clientX,
              moved: false,
              atMs: Math.round(ms ?? 0),
              grip:
                kind === "event"
                  ? (gripUnder(event.clientX) ?? undefined)
                  : undefined,
            };
            if (kind === "scrub" && ms !== null) seekTo(ms);
          }}
          onPointerMove={(event) => {
            hoverRef.current = timeAtX(event.clientX);
            const press = pressRef.current;
            if (event.buttons === 0) {
              askSaid(event.clientX, event.clientY);
              const at = pressAt(event.clientX, event.clientY);
              const grip = at === "event" ? gripUnder(event.clientX) : null;
              const cursor =
                at === "from" ||
                at === "to" ||
                grip?.hold === "start" ||
                grip?.hold === "end"
                  ? "ew-resize"
                  : grip
                    ? "grab"
                    : at === "event" && eventUnder(event.clientX)
                      ? "pointer"
                      : "";
              if (event.currentTarget.style.cursor !== cursor)
                event.currentTarget.style.cursor = cursor;
            }
            if (!press || event.buttons !== 1) return;
            if (Math.abs(event.clientX - press.x) >= DRAG_THRESHOLD_PX)
              press.moved = true;
            if (!press.moved) return;
            if (press.kind === "event") {
              const moved = dragEvent(event.clientX);
              if (moved) heldEventRef.current = moved;
              return;
            }
            if (press.kind === "slide") {
              const view = viewMs.current;
              const box = event.currentTarget.getBoundingClientRect();
              if (view)
                slideRef.current = Math.round(
                  ((event.clientX - press.x) / box.width) * view.spanMs,
                );
              return;
            }
            if (press.kind !== "scrub") {
              const range = dragRange(event.clientX);
              if (range) onRange?.(range, false);
              return;
            }
            const ms = timeAtX(event.clientX);
            if (ms !== null) seekTo(ms);
          }}
          onPointerUp={() => {
            const press = pressRef.current;
            pressRef.current = null;
            if (!press || press.kind === "scrub") return;
            if (press.kind === "slide") {
              const other = compared[0];
              if (!press.moved) seekTo(press.atMs);
              else if (other && slideRef.current !== 0)
                onSlide?.(
                  other.offsetNs + BigInt(slideRef.current) * 1_000_000n,
                );
              return;
            }
            if (press.kind === "event") {
              const held = press.grip?.event;
              const moved = heldEventRef.current;
              if (press.moved && held && moved?.id === held.id) {
                if (
                  moved.startNs === held.startNs &&
                  moved.endNs === held.endNs
                )
                  heldEventRef.current = null;
                else
                  onSaveEvent?.(held.id, {
                    startNs: moved.startNs,
                    endNs: moved.endNs,
                    metadata: { ...held.metadata },
                  });
                return;
              }
              const chosen = press.moved ? null : eventUnder(press.x);
              if (chosen) onSelectEvent?.(chosen);
              return;
            }
            // A press on the ruler that did not drag seeks, as one on the tracks does;
            // a Shift-press that did not drag does nothing.
            if (!press.moved) {
              if (press.kind !== "mark") seekTo(press.atMs);
            } else onRange?.(rangeRef?.current ?? null, true);
          }}
          onPointerLeave={() => {
            hoverRef.current = null;
            leaveSaid();
          }}
          className={`min-w-0 flex-1 cursor-text touch-none ${FOCUS}`}
        />
        <EventCard
          event={editingEvent}
          anchor={cardAnchor}
          color={editingEvent ? colorOf(editingEvent) : ""}
          times={
            editingEvent
              ? editingEvent.endNs === editingEvent.startNs
                ? `${eventStart(editingEvent)}${unit}`
                : `${eventStart(editingEvent)}–${
                    startOf === null
                      ? ""
                      : elapsedText(editingEvent.endNs - startOf, shape)
                  } · ${eventLength(editingEvent)}`
              : ""
          }
          types={eventTypes}
          recorded={
            listing?.fromNs != null && listing.toNs != null
              ? { startNs: listing.fromNs, endNs: listing.toNs, shape }
              : null
          }
          onSave={(change) => {
            if (editingEvent) onSaveEvent?.(editingEvent.id, change);
          }}
          onDelete={() => {
            if (editingEvent) onDeleteEvent?.(editingEvent.id);
          }}
          onClose={() => onCloseEvent?.()}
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
