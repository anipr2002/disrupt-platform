"use client";

import { clsx } from "clsx";
import { useEffect, useRef } from "react";
import type { DataLink, Reading } from "@/lib/datalink/client";
import type { Frame } from "@/lib/datalink/frame";
import { rgb, SERIES_COLORS } from "@/lib/workbench/palette";
import { clockTime, timeTicks } from "../trace-panel/axis";
import {
  columnAt,
  describeAt,
  fractionAt,
  timeAt,
} from "../trace-panel/readout";
import { type LaneScene, TraceRenderer } from "../trace-panel/renderer";
import { Rolling } from "../trace-panel/stats";
import {
  writeReading,
  writeTimeAxis,
  writeValueAxis,
} from "../trace-panel/trace-panel";
import {
  apply,
  FramePacer,
  type Gesture,
  keyGesture,
  type Shown,
  type View,
  wheelGesture,
} from "../trace-panel/view";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

const SERIES_RGB = SERIES_COLORS.map(rgb);
/** Widest plot asked for; the engine's own limit is 16384. */
const MAX_BUCKETS = 8192;
/** Room each time label needs, in CSS pixels. */
const TIME_TICK_SPACING = 140;
/** Room each value label needs. */
const VALUE_TICK_SPACING = 30;
/** How far the pointer moves before a press on a plot pans it. */
const DRAG_THRESHOLD = 4;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/** The parts of one plot on the page that the loop measures and writes into. */
interface PlotParts {
  signals: string[];
  body: HTMLElement;
  valueAxis: HTMLElement;
  timeAxis: HTMLElement;
  crosshair: HTMLElement;
  legend: HTMLElement;
}

/** What the loop keeps of one plot between frames. */
interface PlotRun {
  pacer: FramePacer;
  readPacer: FramePacer;
  arrived?: Frame;
  frame: Frame | null;
  shown: Shown | null;
  ticks: number[];
}

/**
 * Every plot of a dashboard, for the one loop that draws them all on one canvas. Each
 * plot puts its parts here while it is on the page; the loop measures where each is,
 * asks the engine for each one's own width, draws them, and writes their axes and
 * readings straight into the page.
 *
 * Where the dashboard looks in time is the view the timeline and the Scene's strip
 * share, so dragging or zooming any plot moves all of them, and the strip with them.
 */
export class Plots {
  readonly parts = new Map<string, PlotParts>();
  readonly runs = new Map<string, PlotRun>();
  /** The plot under the pointer, and where across it, as a share of its width. */
  pointer: { plot: string; fraction: number } | null = null;

  constructor(
    /** The view in time, shared with the timeline and the strip. */
    readonly viewRef: React.RefObject<View>,
    /** The moment under the pointer, for the rest of the dashboard to follow. */
    readonly pointerRef: React.RefObject<bigint | null>,
  ) {}

  put(id: string, parts: PlotParts | null) {
    if (parts) this.parts.set(id, parts);
    else {
      this.parts.delete(id);
      this.runs.delete(id);
      if (this.pointer?.plot === id) this.pointer = null;
    }
  }

  run(id: string): PlotRun {
    let run = this.runs.get(id);
    if (!run) {
      run = {
        pacer: new FramePacer(),
        readPacer: new FramePacer(),
        frame: null,
        shown: null,
        ticks: [],
      };
      this.runs.set(id, run);
    }
    return run;
  }

  /** Moves the shared view by a gesture made on plot `id`. */
  act(id: string, gesture: Gesture) {
    const shown = this.runs.get(id)?.shown;
    if (shown)
      this.viewRef.current = apply(this.viewRef.current, gesture, shown);
  }
}

/**
 * The canvas every plot of a dashboard is drawn on, behind the panels, and the loop
 * that draws them. One canvas and one WebGL context, however many plots: WebKit keeps
 * at most sixteen contexts a page and loses the oldest past that.
 */
export function PlotsLayer({
  plots,
  link,
  idByName,
  onError,
}: {
  plots: Plots;
  link: DataLink;
  idByName: ReadonlyMap<string, number>;
  onError: (message: string) => void;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const idsRef = useRef(idByName);
  idsRef.current = idByName;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const renderer = new TraceRenderer(canvas);
    let stopped = false;
    let drawnScene = "";
    let settled = true;
    // About ten seconds of frames: what each one cost, for the benchmark.
    const work = new Rolling(600);
    let frames = 0;

    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      const started = performance.now();
      renderer.resize();
      const ratio = window.devicePixelRatio || 1;
      const canvasBox = canvas.getBoundingClientRect();
      const view = plots.viewRef.current;
      const live = view.endNs === null;

      // Measure every plot first, then write: one layout a frame, however many plots.
      const measured: { id: string; parts: PlotParts; box: DOMRect }[] = [];
      for (const [id, parts] of plots.parts) {
        const box = parts.body.getBoundingClientRect();
        if (box.width > 0 && box.height > 0) measured.push({ id, parts, box });
      }

      let fresh = false;
      const lanes: LaneScene[] = [];
      for (const { id, parts, box } of measured) {
        const run = plots.run(id);
        const left = Math.round((box.left - canvasBox.left) * ratio);
        const right = Math.round((box.right - canvasBox.left) * ratio);
        const top = Math.round((box.top - canvasBox.top) * ratio);
        const bottom = Math.round((box.bottom - canvasBox.top) * ratio);
        const series = parts.signals.flatMap((name, slot) => {
          const signalId = idsRef.current.get(name);
          return signalId === undefined
            ? []
            : [{ signalId, color: SERIES_RGB[slot % SERIES_RGB.length] }];
        });
        const ids = series.map((s) => s.signalId);
        const buckets = Math.max(1, Math.min(right - left, MAX_BUCKETS));
        const key = `${view.spanNs}|${view.endNs ?? "live"}|${buckets}|${ids}`;
        if (run.pacer.shouldRequest(key, live)) {
          link
            .frame({
              signals: ids,
              spanNs: view.spanNs,
              buckets,
              t1Ns: view.endNs ?? undefined,
            })
            .then((reply) => {
              run.arrived = reply;
              run.pacer.replied();
            })
            .catch((error: unknown) => {
              if (!stopped)
                onError(error instanceof Error ? error.message : String(error));
            });
        }
        if (run.arrived) {
          run.frame = run.arrived;
          run.arrived = undefined;
          run.shown = { endNs: run.frame.t1Ns, extent: run.frame.extent };
          const ticks = timeTicks(
            run.frame.t0Ns,
            run.frame.t1Ns,
            Math.max(1, Math.floor(box.width / TIME_TICK_SPACING)),
            utcOffsetNs(),
          );
          run.ticks = ticks.map((t) => t.x);
          writeTimeAxis(parts.timeAxis, ticks);
          fresh = true;
        }
        lanes.push({
          key: id,
          top,
          rows: bottom - top,
          left,
          cols: right - left,
          fixed: null,
          series,
          maxTicks: Math.max(2, Math.floor(box.height / VALUE_TICK_SPACING)),
          frame: run.frame,
          timeTicks: run.ticks,
        });
      }

      const scene = JSON.stringify([
        canvas.width,
        canvas.height,
        lanes.map(({ frame: _frame, ...lane }) => lane),
      ]);
      if (fresh || !settled || scene !== drawnScene) {
        drawnScene = scene;
        const drawn = renderer.draw(null, lanes);
        settled = drawn.settled;
        for (const lane of drawn.lanes) {
          const parts = plots.parts.get(lane.key);
          if (parts) writeValueAxis(parts.valueAxis, lane);
        }
      }
      showPointer(measured);
      work.add(performance.now() - started);
      frames += 1;
      if (frames % 30 === 0) {
        canvas.dataset.workP50 = String(work.percentile(50) ?? "");
        canvas.dataset.workP95 = String(work.percentile(95) ?? "");
      }
    };

    /** The crosshair in every plot at the moment under the pointer, and each one's readings. */
    const showPointer = (
      measured: { id: string; parts: PlotParts; box: DOMRect }[],
    ) => {
      const pointer = plots.pointer;
      const under = pointer ? plots.runs.get(pointer.plot)?.frame : null;
      const pointerNs =
        pointer && under
          ? timeAt(
              under.t0Ns,
              under.t1Ns,
              Math.min(Math.max(pointer.fraction, 0), 1),
            )
          : null;
      plots.pointerRef.current = pointerNs;
      for (const { id, parts, box } of measured) {
        const run = plots.runs.get(id);
        const shown = run?.frame;
        if (!run || !shown) continue;
        const at =
          pointerNs === null
            ? null
            : fractionAt(shown.t0Ns, shown.t1Ns, pointerNs);
        const crosshair = parts.crosshair;
        crosshair.hidden = at === null || at < 0 || at > 1;
        if (at !== null) {
          crosshair.style.transform = `translateX(${(at * box.width).toFixed(1)}px)`;
          crosshair.dataset.tNs = String(pointerNs);
          crosshair.title = clockTime(
            pointerNs ?? BigInt(0),
            Number(shown.t1Ns - shown.t0Ns) / shown.buckets,
            utcOffsetNs(),
          );
        }
        const ids = parts.signals.flatMap((name) => {
          const signalId = idsRef.current.get(name);
          return signalId === undefined ? [] : [signalId];
        });
        if (ids.length === 0) continue;
        const last = shown.t1Ns - BigInt(1);
        const column =
          at === null
            ? { t0Ns: last, t1Ns: last }
            : columnAt(shown.t0Ns, shown.t1Ns, shown.buckets, at);
        const key = `${column.t0Ns}|${column.t1Ns}|${ids}`;
        if (!run.readPacer.shouldRequest(key, false)) continue;
        link
          .read({ signals: ids, t0Ns: column.t0Ns, t1Ns: column.t1Ns })
          .then((readings) => {
            run.readPacer.replied();
            if (!stopped) writeReadouts(parts, readings);
          })
          .catch((error: unknown) => {
            if (!stopped)
              onError(error instanceof Error ? error.message : String(error));
          });
      }
    };

    const writeReadouts = (parts: PlotParts, readings: Reading[]) => {
      const byId = new Map(readings.map((r) => [r.signalId, r]));
      for (const span of parts.legend.querySelectorAll<HTMLElement>(
        '[data-testid="plot-readout"]',
      )) {
        const id = idsRef.current.get(span.dataset.signal ?? "");
        const reading = id === undefined ? undefined : byId.get(id);
        if (reading) writeReading(span, describeAt(reading));
      }
    };

    let frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      renderer.dispose();
      plots.pointerRef.current = null;
    };
  }, [plots, link, onError]);

  return (
    <canvas
      ref={canvasRef}
      data-testid="dashboard-plots-canvas"
      aria-hidden
      className="pointer-events-none absolute inset-0 size-full"
    />
  );
}

/**
 * One plot of a dashboard: its legend with each signal's reading, its value axis and
 * its time axis, laid out by the page. The traces themselves are drawn on the canvas
 * behind it by `PlotsLayer`. Dragging it pans through time, Ctrl or ⌘ with the wheel
 * zooms, and with the keyboard in it the arrows pan and plus and minus zoom, all of
 * them moving every plot and the strip of time together.
 */
export function PlotPanel({
  id,
  signals,
  plots,
  known,
  why,
  onChoose,
}: {
  id: string;
  signals: string[];
  plots: Plots;
  /** Which of `signals` the engine has. */
  known: (name: string) => boolean;
  /** Why a signal the engine does not have is not read, when that is known. */
  why?: (name: string) => string | null;
  /** Opens the choice of signals, for a plot with none. */
  onChoose: () => void;
}) {
  const bodyRef = useRef<HTMLDivElement>(null);
  const valueRef = useRef<HTMLDivElement>(null);
  const timeRef = useRef<HTMLDivElement>(null);
  const crossRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const body = bodyRef.current;
    const valueAxis = valueRef.current;
    const timeAxis = timeRef.current;
    const crosshair = crossRef.current;
    const legend = legendRef.current;
    if (!body || !valueAxis || !timeAxis || !crosshair || !legend) return;
    plots.put(id, { signals, body, valueAxis, timeAxis, crosshair, legend });
    return () => plots.put(id, null);
  }, [plots, id, signals]);

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    let press: { pointer: number; x: number; dragging: boolean } | null = null;
    const fraction = (event: PointerEvent | WheelEvent) => {
      const box = body.getBoundingClientRect();
      return (event.clientX - box.left) / Math.max(box.width, 1);
    };
    const down = (event: PointerEvent) => {
      if (event.button !== 0) return;
      press = { pointer: event.pointerId, x: event.clientX, dragging: false };
    };
    const move = (event: PointerEvent) => {
      plots.pointer = { plot: id, fraction: fraction(event) };
      if (!press || press.pointer !== event.pointerId) return;
      const moved = event.clientX - press.x;
      if (!press.dragging) {
        if (Math.abs(moved) < DRAG_THRESHOLD) return;
        press.dragging = true;
        body.setPointerCapture(press.pointer);
      }
      press.x = event.clientX;
      plots.act(id, {
        kind: "pan",
        fraction: moved / Math.max(body.clientWidth, 1),
      });
    };
    const up = () => {
      press = null;
    };
    const leave = () => {
      if (plots.pointer?.plot === id) plots.pointer = null;
    };
    const wheel = (event: WheelEvent) => {
      const box = body.getBoundingClientRect();
      const gesture = wheelGesture(event, event.clientX - box.left, box.width);
      if (!gesture) return;
      event.preventDefault();
      plots.act(id, gesture);
    };
    const key = (event: KeyboardEvent) => {
      if (event.altKey || event.metaKey || event.ctrlKey) return;
      const gesture = keyGesture(event.key);
      if (!gesture) return;
      event.preventDefault();
      plots.act(id, gesture);
    };
    body.addEventListener("pointerdown", down);
    body.addEventListener("pointermove", move);
    body.addEventListener("pointerup", up);
    body.addEventListener("pointercancel", up);
    body.addEventListener("pointerleave", leave);
    body.addEventListener("wheel", wheel, { passive: false });
    body.addEventListener("keydown", key);
    return () => {
      leave();
      body.removeEventListener("pointerdown", down);
      body.removeEventListener("pointermove", move);
      body.removeEventListener("pointerup", up);
      body.removeEventListener("pointercancel", up);
      body.removeEventListener("pointerleave", leave);
      body.removeEventListener("wheel", wheel);
      body.removeEventListener("keydown", key);
    };
  }, [plots, id]);

  return (
    <div data-testid="dashboard-plot" className="flex size-full flex-col">
      <div
        ref={legendRef}
        className="flex min-h-6 shrink-0 flex-wrap items-center gap-x-4 gap-y-0.5 px-3 pt-1 text-[12px]"
      >
        {signals.map((name, slot) => (
          <span key={name} className="flex min-w-0 items-center gap-1.5">
            <span
              aria-hidden
              className="size-1.5 shrink-0 rounded-full"
              style={{
                backgroundColor: SERIES_COLORS[slot % SERIES_COLORS.length],
              }}
            />
            <span className="truncate text-zinc-500">{name}</span>
            {known(name) ? (
              <span
                data-testid="plot-readout"
                data-signal={name}
                className={`text-zinc-900 ${NUMBER}`}
              />
            ) : (
              <span
                data-testid="plot-not-read"
                title={why?.(name) ?? undefined}
                className="truncate text-zinc-400"
              >
                {why?.(name) ?? "not read"}
              </span>
            )}
          </span>
        ))}
      </div>
      <div
        ref={bodyRef}
        data-testid="dashboard-plot-body"
        data-panel-focus
        // biome-ignore lint/a11y/noNoninteractiveTabindex: focusable so the arrow keys can move through time
        tabIndex={0}
        role="img"
        aria-label="Plot. Drag or use the arrow keys to move through time; plus and minus zoom."
        className={clsx(
          "relative min-h-0 flex-1 touch-pan-y outline-none",
          "focus-visible:shadow-[inset_0_0_0_2px_rgba(165,180,252,1)]",
        )}
      >
        <div
          ref={valueRef}
          data-testid="value-axis"
          className="pointer-events-none absolute inset-y-0 left-3 text-[11px] tabular-nums text-zinc-400"
        />
        <div
          ref={crossRef}
          data-testid="dashboard-crosshair"
          hidden
          className="pointer-events-none absolute inset-y-0 left-0 w-px bg-zinc-400/70"
        />
        {signals.length === 0 && (
          <div className="absolute inset-0 grid place-items-center">
            <button
              type="button"
              onClick={onChoose}
              className={`${PILL_BUTTON} bg-zinc-100 px-3 text-zinc-700 hover:bg-zinc-200 ${FOCUS}`}
            >
              Choose signals
            </button>
          </div>
        )}
      </div>
      <div
        ref={timeRef}
        data-testid="dashboard-time-axis"
        className="relative h-6 shrink-0 overflow-hidden text-[11px] tabular-nums text-zinc-400"
      />
    </div>
  );
}
