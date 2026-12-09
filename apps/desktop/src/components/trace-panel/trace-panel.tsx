"use client";

import { clsx } from "clsx";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type {
  DataLink,
  Episode,
  Reading,
  SignalInfo,
} from "@/lib/datalink/client";
import type { Frame } from "@/lib/datalink/frame";
import type { PlotCursor } from "@/lib/scene/moment";
import { askAbout, sliceReading } from "@/lib/workbench/assistant-slice";
import type { PlayFrom } from "@/lib/workbench/find";
import {
  addPlot,
  type Layout,
  movePlot,
  removePlot,
  removeSignal,
  setActive,
  setRange,
} from "@/lib/workbench/layout";
import { rgb, SERIES_COLORS } from "@/lib/workbench/palette";
import { formatValue } from "@/lib/workbench/ticks";
import { PlusIcon } from "../icons/bulk/plus";
import { type PanelMotion, SidePanel } from "../ui/side-panel";
import { FOCUS, HAIRLINE, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";
import { AgentPanel } from "./agent-panel";
import { clockTime, type Tick, timeTicks } from "./axis";
import { CameraPanel } from "./camera-panel";
import { EpisodeMarks } from "./episode-marks";
import { HealthMarks } from "./health-marks";
import { LogPanel } from "./log-panel";
import { MeasurePanel } from "./measure-panel";
import { PlotCard } from "./plot-card";
import { ProfilePanel, type ShownWindow } from "./profile-panel";
import {
  columnAt,
  describeAt,
  formatDuration,
  fractionAt,
  measure,
  placeReading,
  RANGE_WORD,
  timeAt,
} from "./readout";
import { type LaneDrawn, type LaneScene, TraceRenderer } from "./renderer";
import { signalsInView, toDevice, valueFraction } from "./scene";
import { Rolling } from "./stats";
import {
  apply,
  around,
  FramePacer,
  follow,
  formatSpan,
  type Gesture,
  keyGesture,
  type Shown,
  type View,
  wheelGesture,
  withSpan,
} from "./view";

const SPANS = [
  { label: "100 ms", ns: 0.1e9 },
  { label: "1 s", ns: 1e9 },
  { label: "10 s", ns: 10e9 },
  { label: "1 min", ns: 60e9 },
  { label: "5 min", ns: 300e9 },
];

export const DEFAULT_SPAN_NS = 10e9;

/** Widest plot we ask the engine for; the engine's own limit is 16384. */
const MAX_BUCKETS = 8192;

/** Room each time axis label needs, in CSS pixels. */
const TIME_TICK_SPACING = 140;

/** Room each value axis label needs, in CSS pixels. */
const VALUE_TICK_SPACING = 30;

/** How far the pointer must move before a press on a plot becomes a drag. */
const DRAG_THRESHOLD = 4;

const SERIES_RGB = SERIES_COLORS.map(rgb);

const TIME_TICK_CLASS = "absolute top-1.5 -translate-x-1/2 whitespace-nowrap";
const VALUE_TICK_CLASS = "absolute left-0 -translate-y-1/2 whitespace-nowrap";

/** How far ahead of UTC this computer's clock is, in nanoseconds. */
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * Numbers sit at the left of their box, beside their signal's name. A value without
 * a minus sign is moved over by the width of one, so its digits do not jump when the
 * value crosses zero.
 */
const signRoom = (number: string) => (number.startsWith("-") ? "0" : "1ch");

/** Room kept for the word between the two ends of a range. */
const RANGE_WORD_WIDTH = "1.75rem";

/**
 * Puts a reading into a legend without moving anything after it.
 *
 * The reading is three boxes of fixed width: low number, the word "to", high number.
 * Both number boxes and the word keep their room even while a single value is shown,
 * and each number box is sized in the mono face's character width; see
 * `placeReading`. The word is set in the text face, so it reads as a word and not as
 * part of a number.
 */
export function writeReading(span: HTMLElement, text: string): void {
  if (span.dataset.text === text) return;
  span.dataset.text = text;
  const placed = placeReading(text, Number(span.dataset.width ?? 0));
  span.dataset.width = String(placed.width);

  if (span.childElementCount !== 3) {
    const box = (className: string) => {
      const element = document.createElement("span");
      element.className = `inline-block ${className}`;
      return element;
    };
    span.replaceChildren(
      box(""),
      box("text-center font-sans tracking-tight text-zinc-400"),
      box(""),
    );
  }
  const [low, word, high] = Array.from(span.children) as HTMLElement[];
  const room = `${placed.width}ch`;
  low.textContent = placed.low;
  low.style.width = room;
  low.style.paddingLeft = signRoom(placed.low);
  word.textContent = placed.high === null ? "" : RANGE_WORD;
  word.style.width = RANGE_WORD_WIDTH;
  high.textContent = placed.high ?? "";
  high.style.width = room;
  high.style.paddingLeft = signRoom(placed.high ?? "");
}

/** Makes `parent` hold exactly `count` labels, reusing the ones already there. */
function resizeLabels(parent: HTMLElement, count: number, className: string) {
  while (parent.childElementCount > count) parent.lastElementChild?.remove();
  while (parent.childElementCount < count) {
    const label = document.createElement("span");
    label.className = className;
    parent.append(label);
  }
}

export function writeTimeAxis(axis: HTMLElement, ticks: Tick[]): void {
  resizeLabels(axis, ticks.length, TIME_TICK_CLASS);
  ticks.forEach((tick, i) => {
    const label = axis.children[i] as HTMLElement;
    label.textContent = tick.label;
    label.style.left = `${tick.x * 100}%`;
  });
}

/** Labels a plot's value axis to match the grid lines the renderer drew for it. */
export function writeValueAxis(axis: HTMLElement, lane: LaneDrawn): void {
  // Written only when something changed: this runs every frame while data arrives.
  const key = `${lane.lo}|${lane.hi}|${lane.ticks.join(",")}`;
  if (axis.dataset.drawn === key) return;
  axis.dataset.drawn = key;

  const step =
    lane.ticks.length > 1 ? lane.ticks[1] - lane.ticks[0] : lane.hi - lane.lo;
  // Highest first, so the labels read top to bottom as they appear.
  const ticks = lane.ticks.toReversed();
  resizeLabels(axis, ticks.length, VALUE_TICK_CLASS);
  ticks.forEach((value, i) => {
    const label = axis.children[i] as HTMLElement;
    label.textContent = formatValue(value, step || 1);
    label.style.top = `${valueFraction(value, lane.lo, lane.hi) * 100}%`;
  });
}

/** A stretch of time marked for measuring, its ends in order. */
interface Measurement {
  t0Ns: bigint;
  t1Ns: bigint;
  /** How much time one pixel spanned when it was marked, to write its ends with. */
  resolutionNs: number;
}

interface Props {
  link: DataLink;
  signals: SignalInfo[];
  layout: Layout;
  onLayout: (change: (layout: Layout) => Layout) => void;
  /** Called when the link to the engine stops working. */
  onError: (message: string) => void;
  /** Whether the machine has a log to show, which only one this app ran has. */
  log?: boolean;
  /**
   * Whether this is a recording played back, whose newest moment is its end rather
   * than now.
   */
  playback?: boolean;
  /**
   * Whether to mark where the machine's parts failed, recovered or restarted: for a
   * machine connected now, as a recording keeps no such changes.
   */
  health?: boolean;
  /**
   * Whether stretches of this view can be marked as episodes and its episodes shown:
   * for a machine being recorded or a recording, not the demo robot.
   */
  episodes?: boolean;
  /** Changes when an episode is begun or ended elsewhere, to show it here. */
  episodesKey?: string;
  /** An episode to open on. A new one, by `nonce`, is gone to when it is given. */
  goTo?: (PlayFrom & { nonce: number }) | null;
  /** The cameras whose pictures can be shown beside the plots, by name. */
  cameras?: string[];
  /**
   * Kept up to date with where the plots are in time and the moment under the
   * pointer, every frame, for a view beside them that follows them, such as the scene.
   */
  cursorRef?: React.RefObject<PlotCursor | null>;
  /**
   * Where the plots look in time, kept outside them so another page, such as the
   * Scene's strip of time, can move the same view, and the plots open where it left
   * it. Without one the plots keep their own.
   */
  viewRef?: React.RefObject<View>;
  /**
   * What the plots are of, as the assistant is told when a measurement is handed to
   * it: the machine's address or the recording's name. Without one, a measurement
   * cannot be asked about.
   */
  sourceName?: string;
}

/**
 * The plots, the time axis under them, and the controls for moving through time.
 *
 * Sample data never enters React state. React lays out one element per plot; a
 * single canvas sits behind them all, and a loop asks the engine for a frame when one
 * is needed and draws each plot's signals into the part of the canvas behind it.
 * Where the view is in time lives in a ref for the same reason, and React is told
 * only what its buttons show.
 */
export function TracePanel({
  link,
  signals,
  layout,
  onLayout,
  onError,
  log = false,
  playback = false,
  health = false,
  episodes = false,
  episodesKey = "",
  goTo = null,
  cameras = [],
  cursorRef,
  viewRef: sharedView,
  sourceName,
}: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewportRef = useRef<HTMLElement>(null);
  const axisRef = useRef<HTMLDivElement>(null);
  const hudRef = useRef<HTMLElement>(null);
  const spanRef = useRef<HTMLSpanElement>(null);
  // Opens where the shared view was left, and writes every change back to it.
  const viewRef = useRef<View>(
    sharedView?.current ?? { spanNs: DEFAULT_SPAN_NS, endNs: null },
  );
  /** What the last frame showed; gestures move the view relative to it. */
  const shownRef = useRef<Shown | null>(null);
  /** The page elements of each plot, by plot id, for the loop to measure and label. */
  const bodies = useRef(new Map<string, HTMLDivElement>());
  const valueAxes = useRef(new Map<string, HTMLDivElement>());
  const [following, setFollowing] = useState(true);
  const [presetNs, setPresetNs] = useState<number | null>(DEFAULT_SPAN_NS);
  const [diagnostics, setDiagnostics] = useState(false);
  const [profiling, setProfiling] = useState(false);
  const [watchingCamera, setWatchingCamera] = useState(false);
  const [logging, setLogging] = useState(false);
  const [watchingAgents, setWatchingAgents] = useState(false);
  /** The stretch of time on screen, for the profile, which follows it. */
  const windowRef = useRef<ShownWindow | null>(null);

  // Reading values. Like the traces, what is under the pointer is written straight
  // into the page by the loop, not through React.
  const crosshairRef = useRef<HTMLDivElement>(null);
  const crosshairTimeRef = useRef<HTMLSpanElement>(null);
  const bandRef = useRef<HTMLDivElement>(null);
  const hintRef = useRef<HTMLSpanElement>(null);
  /** The pointer's distance from the plots' left edge in CSS pixels, or null when away. */
  const pointerRef = useRef<number | null>(null);
  /** The moment under the pointer, for the camera, which shows what it saw then. */
  const pointerTimeRef = useRef<bigint | null>(null);
  /** The stretch being marked, in the order it was dragged, while marking or marked. */
  const markRef = useRef<{ fromNs: bigint; toNs: bigint } | null>(null);
  const [measurement, setMeasurement] = useState<Measurement | null>(null);
  const [measureMotion, setMeasureMotion] = useState<PanelMotion>("slide");
  // The panel keeps showing the last measurement while it slides away.
  const [lastMeasurement, setLastMeasurement] = useState<Measurement | null>(
    null,
  );
  if (measurement && measurement !== lastMeasurement) {
    setLastMeasurement(measurement);
  }
  const [measured, setMeasured] = useState<Map<number, Reading> | null>(null);
  // The episode the last measurement is, when it was marked or gone to. Kept while
  // the panel slides away, like the measurement itself.
  const [episode, setEpisode] = useState<Episode | null>(null);
  const [episodeProblem, setEpisodeProblem] = useState<string | null>(null);
  /** Counts the changes made to episodes here, so the marks are asked for again. */
  const [episodeChanges, setEpisodeChanges] = useState(0);

  const unitByName = useMemo(
    () => new Map(signals.map((signal) => [signal.name, signal.unit])),
    [signals],
  );
  const idByName = useMemo(
    () => new Map(signals.map((signal) => [signal.name, signal.id])),
    [signals],
  );
  /** Every signal on a plot that the engine has, once each, in plot order. */
  const plotted = useMemo(() => {
    const seen = new Set<string>();
    return layout.plots
      .flatMap((plot) => plot.signals)
      .filter((signal) => {
        if (!idByName.has(signal.name) || seen.has(signal.name)) return false;
        seen.add(signal.name);
        return true;
      });
  }, [layout, idByName]);
  const missing = useMemo(
    () =>
      new Set(
        layout.plots
          .flatMap((plot) => plot.signals.map((signal) => signal.name))
          .filter((name) => !idByName.has(name)),
      ),
    [layout, idByName],
  );

  // The loop reads these through refs, so it always sees the latest without restarting.
  const layoutRef = useRef(layout);
  layoutRef.current = layout;
  const idByNameRef = useRef(idByName);
  idByNameRef.current = idByName;

  const setView = useCallback(
    (view: View) => {
      viewRef.current = view;
      if (sharedView) sharedView.current = view;
      // Setting state to the value it already has does not re-render, so this is cheap
      // to call for every wheel event.
      setFollowing(view.endNs === null);
      setPresetNs(SPANS.some((s) => s.ns === view.spanNs) ? view.spanNs : null);
      const readout = spanRef.current;
      if (readout) {
        readout.textContent = formatSpan(view.spanNs);
        readout.dataset.spanNs = String(view.spanNs);
      }
    },
    [sharedView],
  );

  const act = useCallback(
    (gesture: Gesture) => {
      // Before the first frame there is nothing on screen to move away from.
      const shown = shownRef.current;
      if (shown) setView(apply(viewRef.current, gesture, shown));
    },
    [setView],
  );

  const endMeasurement = useCallback((motion: PanelMotion) => {
    markRef.current = null;
    setMeasureMotion(motion);
    setMeasurement(null);
  }, []);

  /**
   * Goes to a stretch, an episode or one a search found: the view shows the whole of
   * it, measured. One with no length, a single sample, is shown and not measured.
   */
  const showStretch = useCallback(
    (shown: PlayFrom, motion: PanelMotion) => {
      const view = around(shown.t0Ns, shown.t1Ns, shownRef.current);
      setView(view);
      setEpisode(shown.episode ?? null);
      setEpisodeProblem(null);
      if (shown.t1Ns <= shown.t0Ns) {
        markRef.current = null;
        setMeasurement(null);
        return;
      }
      markRef.current = { fromNs: shown.t0Ns, toNs: shown.t1Ns };
      setMeasureMotion(motion);
      setMeasurement({
        t0Ns: shown.t0Ns,
        t1Ns: shown.t1Ns,
        resolutionNs:
          view.spanNs / Math.max(viewportRef.current?.clientWidth ?? 0, 1),
      });
    },
    [setView],
  );
  const showEpisode = useCallback(
    (shown: Episode, motion: PanelMotion) =>
      showStretch(
        { t0Ns: shown.t0Ns, t1Ns: shown.t1Ns, episode: shown },
        motion,
      ),
    [showStretch],
  );

  useEffect(() => {
    if (goTo) showStretch(goTo, "instant");
  }, [goTo, showStretch]);

  /** Marks, names, notes or deletes an episode, and says so if it could not be done. */
  const changeEpisode = useCallback((work: Promise<Episode | null>) => {
    setEpisodeProblem(null);
    work
      .then((changed) => {
        setEpisode(changed);
        setEpisodeChanges((n) => n + 1);
      })
      .catch((error: unknown) =>
        setEpisodeProblem(
          error instanceof Error ? error.message : String(error),
        ),
      );
  }, []);

  // What each plotted signal did over the measurement, read once when it is made.
  useEffect(() => {
    // Kept when the measurement ends, so the panel has something to slide away with.
    if (!measurement) return;
    setMeasured(null);
    let current = true;
    const ids = plotted.flatMap((signal) => idByName.get(signal.name) ?? []);
    link
      .read({ signals: ids, t0Ns: measurement.t0Ns, t1Ns: measurement.t1Ns })
      .then((readings) => {
        if (current) setMeasured(new Map(readings.map((r) => [r.signalId, r])));
      })
      .catch((error: unknown) => {
        if (current)
          onError(error instanceof Error ? error.message : String(error));
      });
    return () => {
      current = false;
    };
  }, [measurement, plotted, idByName, link, onError]);

  useEffect(() => {
    if (!measurement) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        endMeasurement("instant");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [measurement, endMeasurement]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const viewport = viewportRef.current;
    if (!canvas || !viewport) return;
    setView(viewRef.current);

    let stopped = false;
    const renderer = new TraceRenderer(canvas);
    const pacer = new FramePacer();
    // Readings are paced the same way: one at a time, and not again for the same
    // column unless something changed.
    const readPacer = new FramePacer();
    let arrived: Frame | undefined;
    let onScreen: Frame | null = null;
    let settled = true;
    let drawnScene = "";
    const totals = { frames: 0, roundTripMs: 0, vertices: 0, bytes: 0 };
    let windowStart = performance.now();
    let windowFrames = 0;
    let windowRoundTripMs = 0;
    let requested = 0;
    // About ten seconds of frames, so the figures describe what just happened.
    const work = new Rolling(600);
    const age = new Rolling(600);

    const tick = () => {
      if (stopped) return;
      animation = requestAnimationFrame(tick);
      const started = performance.now();

      // Where each plot is on the canvas right now. Scrolling moves them.
      const ratio = window.devicePixelRatio || 1;
      const buckets = Math.min(renderer.resize(), MAX_BUCKETS);
      const canvasBox = canvas.getBoundingClientRect();
      const plots = layoutRef.current.plots.map((plot) => {
        const box = bodies.current.get(plot.id)?.getBoundingClientRect();
        const rect = box
          ? { top: box.top - canvasBox.top, height: box.height }
          : null;
        const series = plot.signals.flatMap((signal) => {
          const signalId = idByNameRef.current.get(signal.name);
          return signalId === undefined
            ? []
            : [{ signalId, color: SERIES_RGB[signal.slot] }];
        });
        return {
          plot,
          rect,
          series,
          signalIds: series.map((entry) => entry.signalId),
        };
      });

      // Ask only for what is on screen, and only when it could have changed. Asked
      // even with nothing plotted, since the reply also says which stretch of time is
      // on screen, and the log and agent panels show that stretch.
      const view = viewRef.current;
      const wanted = signalsInView(plots, canvasBox.height);
      requested = wanted.length;
      const key = `${view.spanNs}|${view.endNs ?? "live"}|${buckets}|${wanted}`;
      if (pacer.shouldRequest(key, view.endNs === null)) {
        const requestedAt = performance.now();
        link
          .frame({
            signals: wanted,
            spanNs: view.spanNs,
            buckets,
            t1Ns: view.endNs ?? undefined,
          })
          .then((frame) => {
            arrived = frame;
            windowRoundTripMs += performance.now() - requestedAt;
            pacer.replied();
          })
          // The pacer is left waiting, so a broken link is not asked again.
          .catch((error: unknown) => {
            if (stopped) return;
            onError(error instanceof Error ? error.message : String(error));
          });
      }

      const fresh = arrived !== undefined;
      if (arrived) {
        onScreen = arrived;
        arrived = undefined;
        shownRef.current = { endNs: onScreen.t1Ns, extent: onScreen.extent };
        windowRef.current = {
          t0Ns: onScreen.t0Ns,
          t1Ns: onScreen.t1Ns,
          following: viewRef.current.endNs === null,
        };
        // How old the newest sample is as it reaches the screen. Only while following,
        // since a paused view does not draw the newest sample at all. Sample times come
        // from the same clock as this one, so the difference is the whole trip from
        // the source to here.
        if (viewRef.current.endNs === null && onScreen.extent) {
          const nowNs = BigInt(
            Math.round((performance.timeOrigin + performance.now()) * 1e6),
          );
          age.add(Number(nowNs - onScreen.extent.newestNs) / 1e6);
        }
        totals.frames++;
        totals.bytes = onScreen.byteLength;
        windowFrames++;
      }

      const lanes: LaneScene[] = plots.flatMap(({ plot, rect, series }) =>
        rect
          ? [
              {
                key: plot.id,
                ...toDevice(rect, ratio),
                fixed: plot.range.mode === "manual" ? plot.range : null,
                series,
                maxTicks: Math.max(
                  2,
                  Math.floor(rect.height / VALUE_TICK_SPACING),
                ),
              },
            ]
          : [],
      );
      // Everything that decides the picture apart from the data itself.
      const scene = JSON.stringify([canvas.width, canvas.height, lanes]);

      // A paused view is drawn again only while something is still changing: plots
      // scrolled or rearranged, or a value range easing into place.
      if (fresh || !settled || scene !== drawnScene) {
        drawnScene = scene;
        const ticks = onScreen
          ? timeTicks(
              onScreen.t0Ns,
              onScreen.t1Ns,
              Math.floor(canvas.clientWidth / TIME_TICK_SPACING),
              utcOffsetNs(),
            )
          : [];
        const drawn = renderer.draw(
          onScreen,
          lanes,
          ticks.map((t) => t.x),
        );
        settled = drawn.settled;
        totals.vertices = drawn.vertices;
        for (const lane of drawn.lanes) {
          const axis = valueAxes.current.get(lane.key);
          if (axis) writeValueAxis(axis, lane);
        }
        if (fresh && axisRef.current) writeTimeAxis(axisRef.current, ticks);
      }

      if (onScreen) showReadings(onScreen, wanted);
      work.add(performance.now() - started);

      const elapsed = performance.now() - windowStart;
      if (elapsed >= 250 && hudRef.current) {
        const fps = (windowFrames * 1000) / elapsed;
        totals.roundTripMs = windowFrames
          ? windowRoundTripMs / windowFrames
          : totals.roundTripMs;
        const set = (name: string, value: string) => {
          const node = hudRef.current?.querySelector(`[data-hud="${name}"]`);
          if (node) node.textContent = value;
        };
        set("fps", fps.toFixed(0));
        set("roundtrip", `${totals.roundTripMs.toFixed(1)} ms`);
        set("signals", String(requested));
        set("vertices", totals.vertices.toLocaleString());
        set("bytes", `${(totals.bytes / 1024).toFixed(0)} KB`);
        set("frames", String(totals.frames));
        const ms = (value: number | null) =>
          value === null ? "–" : `${value.toFixed(1)} ms`;
        set(
          "work",
          `${ms(work.percentile(50))}, p95 ${ms(work.percentile(95))}`,
        );
        set("age", `${ms(age.percentile(50))}, p95 ${ms(age.percentile(95))}`);
        // Exact figures for the frame benchmark, which reads them off the page.
        const hud = hudRef.current;
        for (const [name, rolling] of [
          ["work", work],
          ["age", age],
        ] as const) {
          for (const p of [50, 95, 99]) {
            hud.dataset[`${name}P${p}`] = String(rolling.percentile(p) ?? "");
          }
        }
        windowStart = performance.now();
        windowFrames = 0;
        windowRoundTripMs = 0;
      }
    };
    /** Writes what each signal read into its plot's legend. */
    const writeReadouts = (readings: Reading[]) => {
      const byId = new Map(readings.map((r) => [r.signalId, r]));
      for (const body of bodies.current.values()) {
        const spans = body.parentElement?.querySelectorAll<HTMLElement>(
          '[data-testid="plot-readout"]',
        );
        for (const span of spans ?? []) {
          const id = idByNameRef.current.get(span.dataset.signal ?? "");
          const reading = id === undefined ? undefined : byId.get(id);
          if (reading) writeReading(span, describeAt(reading));
        }
      }
    };

    /**
     * Places the crosshair and the marked stretch, and reads the values under the
     * pointer, or at the right-hand edge when the pointer is elsewhere.
     */
    const showReadings = (frame: Frame, wanted: number[]) => {
      const width = viewport.clientWidth;
      const { t0Ns, t1Ns } = frame;
      const x = pointerRef.current;

      pointerTimeRef.current =
        x === null
          ? null
          : timeAt(t0Ns, t1Ns, Math.min(Math.max(x / width, 0), 1));
      if (cursorRef) {
        cursorRef.current = {
          t0Ns,
          t1Ns,
          following: viewRef.current.endNs === null,
          pointerNs: pointerTimeRef.current,
        };
      }

      const crosshair = crosshairRef.current;
      const label = crosshairTimeRef.current;
      if (crosshair && label) {
        crosshair.hidden = x === null;
        label.hidden = x === null;
        if (x !== null) {
          crosshair.style.transform = `translateX(${x}px)`;
          label.style.left = `${x}px`;
          label.textContent = clockTime(
            timeAt(t0Ns, t1Ns, x / width),
            Number(t1Ns - t0Ns) / frame.buckets,
            utcOffsetNs(),
          );
        }
      }
      if (hintRef.current) {
        hintRef.current.hidden = x === null || markRef.current !== null;
      }

      const band = bandRef.current;
      const mark = markRef.current;
      if (band) {
        band.hidden = mark === null;
        if (mark) {
          const [from, to] =
            mark.fromNs <= mark.toNs
              ? [mark.fromNs, mark.toNs]
              : [mark.toNs, mark.fromNs];
          // Kept just outside the plots when an end is off screen, so its edge hides.
          const clamp = (px: number) => Math.min(Math.max(px, -2), width + 2);
          const left = clamp(fractionAt(t0Ns, t1Ns, from) * width);
          const right = clamp(fractionAt(t0Ns, t1Ns, to) * width);
          band.style.transform = `translateX(${left}px)`;
          band.style.width = `${Math.max(right - left, 1)}px`;
          band.dataset.t0Ns = String(from);
          band.dataset.t1Ns = String(to);
        }
      }

      // Away from the plots, the legends give the newest value: the last instant of
      // the window, not the whole last column, which can hold several samples.
      const last = t1Ns - BigInt(1);
      const column =
        x === null
          ? { t0Ns: last, t1Ns: last }
          : columnAt(t0Ns, t1Ns, frame.buckets, x / width);
      const key = `${column.t0Ns}|${column.t1Ns}|${wanted}`;
      if (wanted.length === 0 || !readPacer.shouldRequest(key, false)) return;
      link
        .read({ signals: wanted, t0Ns: column.t0Ns, t1Ns: column.t1Ns })
        .then((readings) => {
          readPacer.replied();
          if (stopped) return;
          writeReadouts(readings);
          if (crosshair) {
            crosshair.dataset.t0Ns = String(column.t0Ns);
            crosshair.dataset.t1Ns = String(column.t1Ns);
          }
        })
        // Left waiting, like the frame pacer, so a broken link is not asked again.
        .catch((error: unknown) => {
          if (stopped) return;
          onError(error instanceof Error ? error.message : String(error));
        });
    };

    let animation = requestAnimationFrame(tick);

    // Dragging sideways pans. A press only becomes a drag once the pointer has moved,
    // so a plain click still reaches the plot or button under it.
    // Dragging with Shift held marks a stretch of time to measure instead.
    let press: { id: number; x: number; dragging: boolean } | null = null;
    let marking: number | null = null;
    /** The time under the pointer, or null before anything is on screen. */
    const timeUnder = (event: PointerEvent) => {
      if (!onScreen) return null;
      const box = viewport.getBoundingClientRect();
      const fraction = (event.clientX - box.left) / box.width;
      return timeAt(onScreen.t0Ns, onScreen.t1Ns, fraction);
    };
    const onPointerDown = (event: PointerEvent) => {
      if (event.button !== 0) return;
      if ((event.target as Element).closest("button, input, a")) return;
      const at = event.shiftKey ? timeUnder(event) : null;
      if (at !== null) {
        // Keeps the browser from selecting text as the pointer moves.
        event.preventDefault();
        marking = event.pointerId;
        // Any measurement already open stays until this one is let go of, so the
        // panel does not slide out and back in.
        markRef.current = { fromNs: at, toNs: at };
        viewport.setPointerCapture(event.pointerId);
        return;
      }
      press = { id: event.pointerId, x: event.clientX, dragging: false };
    };
    const onPointerMove = (event: PointerEvent) => {
      pointerRef.current =
        event.clientX - viewport.getBoundingClientRect().left;
      if (marking === event.pointerId && markRef.current) {
        const at = timeUnder(event);
        if (at !== null) markRef.current = { ...markRef.current, toNs: at };
        return;
      }
      if (!press || event.pointerId !== press.id) return;
      const moved = event.clientX - press.x;
      if (!press.dragging) {
        if (Math.abs(moved) < DRAG_THRESHOLD) return;
        press.dragging = true;
        // Captured so the drag carries on if the pointer leaves the plots.
        viewport.setPointerCapture(press.id);
      }
      press.x = event.clientX;
      act({ kind: "pan", fraction: moved / viewport.clientWidth });
    };
    const onPointerEnd = (event: PointerEvent) => {
      press = null;
      if (marking !== event.pointerId) return;
      marking = null;
      const mark = markRef.current;
      if (!mark || !onScreen || mark.fromNs === mark.toNs) {
        markRef.current = null;
        setMeasurement(null);
        return;
      }
      const [t0Ns, t1Ns] =
        mark.fromNs < mark.toNs
          ? [mark.fromNs, mark.toNs]
          : [mark.toNs, mark.fromNs];
      setMeasureMotion("slide");
      // A stretch just dragged is not an episode until it is marked as one.
      setEpisode(null);
      setEpisodeProblem(null);
      setMeasurement({
        t0Ns,
        t1Ns,
        resolutionNs: Number(onScreen.t1Ns - onScreen.t0Ns) / onScreen.buckets,
      });
    };
    const onPointerLeave = () => {
      pointerRef.current = null;
    };
    const onWheel = (event: WheelEvent) => {
      const box = viewport.getBoundingClientRect();
      const gesture = wheelGesture(event, event.clientX - box.left, box.width);
      // A plain scroll is left alone: it scrolls the list of plots.
      if (!gesture) return;
      event.preventDefault();
      act(gesture);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.target as Element).closest("input")) return;
      const gesture = keyGesture(event.key);
      if (!gesture) return;
      event.preventDefault();
      act(gesture);
    };

    viewport.addEventListener("pointerdown", onPointerDown);
    viewport.addEventListener("pointermove", onPointerMove);
    viewport.addEventListener("pointerup", onPointerEnd);
    viewport.addEventListener("pointercancel", onPointerEnd);
    viewport.addEventListener("pointerleave", onPointerLeave);
    // React's own wheel handler is passive and cannot stop the page from zooming.
    viewport.addEventListener("wheel", onWheel, { passive: false });
    viewport.addEventListener("keydown", onKeyDown);

    return () => {
      stopped = true;
      cancelAnimationFrame(animation);
      viewport.removeEventListener("pointerdown", onPointerDown);
      viewport.removeEventListener("pointermove", onPointerMove);
      viewport.removeEventListener("pointerup", onPointerEnd);
      viewport.removeEventListener("pointercancel", onPointerEnd);
      viewport.removeEventListener("pointerleave", onPointerLeave);
      viewport.removeEventListener("wheel", onWheel);
      viewport.removeEventListener("keydown", onKeyDown);
      renderer.dispose();
      // A view following these plots should not follow a place they no longer show.
      if (cursorRef) cursorRef.current = null;
    };
  }, [act, link, onError, setView, cursorRef]);

  return (
    <div className="flex min-w-0 flex-1">
      <section className="flex min-w-0 flex-1 flex-col">
        {/* Never wraps: with side panels open it scrolls sideways instead. */}
        <div className="flex h-11 shrink-0 items-center gap-3 overflow-x-auto px-6 [scrollbar-width:none]">
          <button
            type="button"
            aria-pressed={following}
            onClick={() => setView(follow(viewRef.current))}
            className={clsx(
              PILL_BUTTON,
              "gap-1.5 pr-3 pl-2.5",
              following
                ? "bg-indigo-50 text-indigo-600"
                : `text-zinc-500 hover:text-zinc-900 ${HAIRLINE}`,
            )}
          >
            <span
              aria-hidden
              className={clsx(
                "size-1.5 rounded-full",
                following ? "bg-indigo-500" : "bg-zinc-300",
              )}
            />
            <MorphLabel>{playback ? "End" : "Live"}</MorphLabel>
          </button>

          <fieldset className="relative isolate flex h-7 shrink-0 items-center rounded-full bg-zinc-100 p-0.5">
            <legend className="sr-only">Time window</legend>
            <SlidingThumb on={presetNs} />
            {SPANS.map((span) => (
              <button
                key={span.ns}
                type="button"
                aria-pressed={span.ns === presetNs}
                onClick={() => setView(withSpan(viewRef.current, span.ns))}
                className={`relative h-6 rounded-full px-2.5 text-[13px] whitespace-nowrap text-zinc-500 after:absolute after:inset-x-0 after:-inset-y-2 hover:text-zinc-900 aria-pressed:text-zinc-900 ${PRESS} ${FOCUS}`}
              >
                {span.label}
              </button>
            ))}
          </fieldset>

          {/* Only when the window is not one of the presets: otherwise it repeats a button. */}
          <span
            ref={spanRef}
            data-testid="view-span"
            title="Length of the window on screen"
            hidden={presetNs !== null}
            className="shrink-0 text-[13px] whitespace-nowrap tabular-nums text-zinc-500"
          />

          <button
            type="button"
            aria-pressed={watchingAgents}
            title="What agents did, over the stretch on screen"
            onClick={() => setWatchingAgents((shown) => !shown)}
            className={clsx(
              PILL_BUTTON,
              "ml-auto px-3",
              watchingAgents
                ? "bg-indigo-50 text-indigo-600"
                : `text-zinc-700 hover:bg-zinc-50 ${HAIRLINE}`,
            )}
          >
            Agents
          </button>

          {log && (
            <button
              type="button"
              aria-pressed={logging}
              title="What the machine logged, over the stretch on screen"
              onClick={() => setLogging((shown) => !shown)}
              className={clsx(
                PILL_BUTTON,
                "px-3",
                logging
                  ? "bg-indigo-50 text-indigo-600"
                  : `text-zinc-700 hover:bg-zinc-50 ${HAIRLINE}`,
              )}
            >
              Log
            </button>
          )}

          <button
            type="button"
            aria-pressed={profiling}
            title="Where the robot's software spends its time, over the stretch on screen"
            onClick={() => setProfiling((shown) => !shown)}
            className={clsx(
              PILL_BUTTON,
              "px-3",
              profiling
                ? "bg-indigo-50 text-indigo-600"
                : `text-zinc-700 hover:bg-zinc-50 ${HAIRLINE}`,
            )}
          >
            Profile
          </button>

          {cameras.length > 0 && (
            <button
              type="button"
              aria-pressed={watchingCamera}
              title="What a camera saw, at the moment under the pointer"
              onClick={() => setWatchingCamera((shown) => !shown)}
              className={clsx(
                PILL_BUTTON,
                "px-3",
                watchingCamera
                  ? "bg-indigo-50 text-indigo-600"
                  : `text-zinc-700 hover:bg-zinc-50 ${HAIRLINE}`,
              )}
            >
              Camera
            </button>
          )}

          <button
            type="button"
            onClick={() =>
              onLayout((current) => addPlot(current, crypto.randomUUID()))
            }
            className={clsx(
              PILL_BUTTON,
              HAIRLINE,
              "gap-1 pr-3 pl-2 text-zinc-700 hover:bg-zinc-50",
            )}
          >
            <PlusIcon className="size-3.5" />
            Add plot
          </button>
        </div>

        <div className="relative min-h-0 flex-1">
          <canvas
            ref={canvasRef}
            data-testid="trace-canvas"
            aria-hidden
            className="pointer-events-none absolute inset-0 size-full"
          />
          {/* Under the plots, so the legends above each plot cover them. */}
          <div
            ref={bandRef}
            data-testid="measure-band"
            hidden
            className="pointer-events-none absolute inset-y-0 left-0 border-x border-indigo-300 bg-indigo-500/5"
          />
          <div
            ref={crosshairRef}
            data-testid="crosshair"
            hidden
            className="pointer-events-none absolute inset-y-0 left-0 w-px bg-zinc-400/70"
          />
          <section
            ref={viewportRef}
            data-testid="trace-view"
            // biome-ignore lint/a11y/noNoninteractiveTabindex: focusable so the arrow keys can move through time
            tabIndex={0}
            aria-label="Plots. Drag or use the arrow keys to move through time; pinch or press plus and minus to zoom."
            className="absolute inset-0 flex touch-pan-y flex-col overflow-y-auto outline-none"
          >
            {layout.plots.length === 0 && (
              <p className="px-6 py-4 text-[13px] text-zinc-500">
                No plots yet. Pick a signal from the list to start one.
              </p>
            )}
            {layout.plots.map((plot, index) => (
              <PlotCard
                key={plot.id}
                plot={plot}
                index={index}
                count={layout.plots.length}
                active={plot.id === layout.active}
                missing={missing}
                bodyRef={(element) => {
                  if (element) bodies.current.set(plot.id, element);
                  else bodies.current.delete(plot.id);
                }}
                axisRef={(element) => {
                  if (element) valueAxes.current.set(plot.id, element);
                  else valueAxes.current.delete(plot.id);
                }}
                onActivate={() => onLayout((l) => setActive(l, plot.id))}
                onRemoveSignal={(name) =>
                  onLayout((l) => removeSignal(l, plot.id, name))
                }
                onRange={(range) =>
                  onLayout((l) => setRange(l, plot.id, range))
                }
                onMove={(by) => onLayout((l) => movePlot(l, plot.id, by))}
                onRemove={() => onLayout((l) => removePlot(l, plot.id))}
              />
            ))}
          </section>
        </div>

        <div className="relative h-7 shrink-0">
          <div
            ref={axisRef}
            data-testid="time-axis"
            className="absolute inset-0 overflow-hidden text-[11px] tabular-nums text-zinc-400"
          />
          <span
            ref={crosshairTimeRef}
            data-testid="crosshair-time"
            hidden
            className={`pointer-events-none absolute top-1 -translate-x-1/2 rounded-full bg-zinc-900 px-1.5 py-px text-[11px] whitespace-nowrap text-white shadow-[0_0_0_10px_#fff] ${NUMBER}`}
          />
          {episodes && (
            <EpisodeMarks
              link={link}
              windowRef={windowRef}
              version={`${episodeChanges}|${episodesKey}`}
              selected={measurement && episode ? episode.episode : null}
              onPick={(picked, keyboard) =>
                showEpisode(picked, keyboard ? "instant" : "slide")
              }
              onError={onError}
            />
          )}
          {/* After the episodes, so a failure's mark is not hidden under one. */}
          {health && (
            <HealthMarks link={link} windowRef={windowRef} onError={onError} />
          )}
        </div>

        {watchingAgents && (
          <AgentPanel link={link} windowRef={windowRef} onError={onError} />
        )}
        {log && logging && (
          <LogPanel link={link} windowRef={windowRef} onError={onError} />
        )}
        {profiling && (
          <ProfilePanel link={link} windowRef={windowRef} onError={onError} />
        )}
        {watchingCamera && cameras.length > 0 && (
          <CameraPanel
            link={link}
            cameras={cameras}
            windowRef={windowRef}
            pointerRef={pointerTimeRef}
            playback={playback}
          />
        )}

        {/*
        The frame rate says whether the app is keeping up, so it is always there. The
        rest is for finding out why it is not, and stays out of the way until asked for.
      */}
        <footer
          ref={hudRef}
          className="flex h-7 shrink-0 items-center gap-4 px-6 text-[11px] tabular-nums text-zinc-400"
        >
          <button
            type="button"
            aria-expanded={diagnostics}
            onClick={() => setDiagnostics((shown) => !shown)}
            className={`relative flex gap-1 rounded after:absolute after:-inset-x-2 after:-inset-y-1.5 hover:text-zinc-600 ${FOCUS}`}
          >
            <span
              data-hud="fps"
              data-testid="hud-fps"
              // Room for three digits, so the words after it stay put as it changes.
              className="inline-block min-w-[3ch] text-right text-zinc-600"
            >
              –
            </span>
            frames a second
          </button>
          <dl hidden={!diagnostics} className="flex gap-4">
            {[
              ["roundtrip", "round trip"],
              ["signals", "signals"],
              ["vertices", "vertices"],
              ["bytes", "frame"],
              ["frames", "frames"],
              ["work", "work per frame"],
              ["age", "sample age"],
            ].map(([key, label]) => (
              <div key={key} className="flex gap-1.5">
                <dt>{label}</dt>
                <dd
                  data-hud={key}
                  data-testid={`hud-${key}`}
                  className="text-zinc-600"
                >
                  –
                </dd>
              </div>
            ))}
          </dl>
          <span ref={hintRef} hidden className="ml-auto">
            {episodes
              ? "Shift-drag to measure or mark an episode"
              : "Shift-drag to measure"}
          </span>
        </footer>
      </section>
      <SidePanel
        name="measurement"
        open={measurement !== null}
        motion={measureMotion}
        side="right"
        width="w-80"
      >
        {lastMeasurement && (
          <MeasurePanel
            start={clockTime(
              lastMeasurement.t0Ns,
              lastMeasurement.resolutionNs,
              utcOffsetNs(),
            )}
            end={clockTime(
              lastMeasurement.t1Ns,
              lastMeasurement.resolutionNs,
              utcOffsetNs(),
            )}
            duration={formatDuration(
              lastMeasurement.t1Ns - lastMeasurement.t0Ns,
            )}
            signals={plotted.map((signal) => {
              const id = idByName.get(signal.name);
              const reading = id === undefined ? undefined : measured?.get(id);
              return {
                name: signal.name,
                slot: signal.slot,
                row: reading ? measure(reading) : null,
              };
            })}
            episode={
              episodes
                ? {
                    marked: episode,
                    problem: episodeProblem,
                    onMark: () =>
                      changeEpisode(
                        link.markEpisode({
                          t0Ns: lastMeasurement.t0Ns,
                          t1Ns: lastMeasurement.t1Ns,
                        }),
                      ),
                    onRename: (name) => {
                      if (episode)
                        changeEpisode(
                          link.renameEpisode(episode.episode, name),
                        );
                    },
                    onNote: (note) => {
                      if (episode)
                        changeEpisode(link.noteEpisode(episode.episode, note));
                    },
                    onDelete: () => {
                      if (episode)
                        changeEpisode(
                          link.deleteEpisode(episode.episode).then(() => null),
                        );
                    },
                  }
                : undefined
            }
            onClose={endMeasurement}
            onAsk={
              sourceName === undefined
                ? undefined
                : () =>
                    askAbout({
                      source: sourceName,
                      t0Ns: lastMeasurement.t0Ns,
                      t1Ns: lastMeasurement.t1Ns,
                      from: clockTime(
                        lastMeasurement.t0Ns,
                        lastMeasurement.resolutionNs,
                        utcOffsetNs(),
                      ),
                      to: clockTime(
                        lastMeasurement.t1Ns,
                        lastMeasurement.resolutionNs,
                        utcOffsetNs(),
                      ),
                      duration: formatDuration(
                        lastMeasurement.t1Ns - lastMeasurement.t0Ns,
                      ),
                      readings: plotted.map((signal) =>
                        sliceReading(
                          signal.name,
                          unitByName.get(signal.name) ?? null,
                          (() => {
                            const id = idByName.get(signal.name);
                            const reading =
                              id === undefined ? undefined : measured?.get(id);
                            return reading ? measure(reading) : null;
                          })(),
                        ),
                      ),
                    })
            }
          />
        )}
      </SidePanel>
    </div>
  );
}
