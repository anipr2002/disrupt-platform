"use client";

import { clsx } from "clsx";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { timeTicks } from "@/components/trace-panel/axis";
import {
  columnAt,
  describeAt,
  fractionAt,
  timeAt,
} from "@/components/trace-panel/readout";
import {
  writeReading,
  writeTimeAxis,
  writeValueAxis,
} from "@/components/trace-panel/trace-panel";
import {
  apply,
  FramePacer,
  type Gesture,
  keyGesture,
  type View,
  wheelGesture,
} from "@/components/trace-panel/view";
import { HAIRLINE, NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import type { Reading } from "@/lib/datalink/client";
import { decodeFrame, type Frame } from "@/lib/datalink/frame";
import { inSlots } from "@/lib/live/compare";
import { setBusy } from "@/lib/live/opening";
import { topicOfPath } from "@/lib/live/panel-data";
import { clockText } from "@/lib/live/playback-time";
import { rgb } from "@/lib/workbench/palette";
import type { PanelProps } from "../context";
import { useResolvedPaths } from "../variables";
import {
  extentOf,
  fixedRange,
  goneBefore,
  type Kept,
  keptAfter,
  NEW_PATH,
  type PlotConfig,
  type PlotWindow,
  plotWindow,
  shownSeries,
  windowOf,
} from "./config";
import { paint } from "./painter";
import { shared } from "./sync";

/** How often Plot's processor is asked how each path stands, as topics come and go. */
const STATUS_EVERY_MS = 1000;
/** The widest frame asked for; the engine's own limit is 16384. */
const MAX_BUCKETS = 8192;
/** Room each time label needs, in CSS pixels. */
const TIME_TICK_SPACING = 140;
/** Half the width of one character of a time label, 11 px Inter, in CSS pixels. */
const LABEL_HALF_CHAR = 3.3;
/** Room each value label needs. */
const VALUE_TICK_SPACING = 30;
/** How far the pointer moves before a press on a plot pans it. */
const DRAG_THRESHOLD = 4;
/** How long to wait before asking again after the engine could not answer. */
const RETRY_MS = 1000;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/** How a path stands, as Plot's processor says. */
interface Status {
  signal: number | null;
  problem: string | null;
  loading: boolean;
  /**
   * Read as a recording plays rather than whole (a user script's output), so what it
   * holds grows while the moment stands still.
   */
  played: boolean;
}

interface WireStatus {
  path: string;
  signal: number | null;
  problem: string | null;
  loading: boolean;
  played?: boolean;
}

interface WireSample {
  t_ns: string;
  value: number | null;
}

interface WireReading {
  signal: number;
  at_start: WireSample | null;
  at_end: WireSample | null;
  summary: { count: number; min: number; max: number; mean: number } | null;
}

const sampleOf = (wire: WireSample | null) =>
  wire ? { tNs: BigInt(wire.t_ns), value: wire.value ?? Number.NaN } : null;

const readingOf = (wire: WireReading): Reading => ({
  signalId: wire.signal,
  atStart: sampleOf(wire.at_start),
  atEnd: sampleOf(wire.at_end),
  summary: wire.summary,
});

/**
 * Plot: any number of message paths against time. Plot's processor reads each path into
 * an engine signal; the panel asks the signals' processor for a frame of them as wide
 * as it is, min/max per pixel, and the shared painter draws it (`painter.ts`). The axes,
 * crosshair and readings are written into the page from the loop, never through React.
 *
 * Dragging pans through time, Ctrl or ⌘ with the wheel zooms, and with the keyboard in
 * it the arrows pan and plus and minus zoom; double-click, or the button that shows
 * while not following, goes back to the newest data. Plots that move with the others
 * share one view. A recording is shown whole, with a line at the moment played back,
 * and a live source everything the engine holds of it, which is everything since
 * connecting until a series fills what it keeps, as Foxglove shows them, unless the
 * layout sets a following width.
 */
export default function PlotPanel({ context }: PanelProps<PlotConfig>) {
  const { config, data, moment, id } = context;
  const typed = useMemo(() => shownSeries(config), [config]);
  // Read with the dashboard's variables in place; labelled as typed.
  const resolved = useResolvedPaths(
    context.variables,
    typed.map((s) => s.path),
  );
  // Recordings compared: each path drawn from each, as Foxglove's Plot does.
  const compared = context.source.compared;
  const series = useMemo(
    () =>
      inSlots(
        typed.map((s, i) => ({ ...s, path: resolved[i] ?? s.path })),
        compared ?? [],
      ),
    [typed, resolved, compared],
  );
  const seriesKey = JSON.stringify(series);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when they changed
  const paths = useMemo(() => series.map((s) => s.path), [seriesKey]);
  const pathsKey = JSON.stringify(paths);

  // ── How each path stands ────────────────────────────────────────────────────────
  const [statuses, setStatuses] = useState<ReadonlyMap<string, Status>>(
    new Map(),
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key says when the paths changed
  useEffect(() => {
    let stopped = false;
    let said = "";
    let timer: ReturnType<typeof setTimeout> | null = null;
    data.want([...new Set(paths.map(topicOfPath))]);
    const ask = () => {
      data
        .ask<{ plots: WireStatus[] }>("plot", { paths })
        .then((answer) => {
          if (stopped || answer instanceof ArrayBuffer) return;
          const key = JSON.stringify(answer.plots);
          if (key !== said) {
            said = key;
            setStatuses(
              new Map(
                answer.plots.map((p) => [
                  p.path,
                  {
                    signal: p.signal,
                    problem: p.problem,
                    loading: p.loading,
                    played: p.played === true,
                  },
                ]),
              ),
            );
          }
        })
        .catch(() => {})
        .finally(() => {
          if (!stopped && paths.length > 0)
            timer = setTimeout(ask, STATUS_EVERY_MS);
        });
    };
    ask();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [data, pathsKey]);

  // A recording's whole range is read in the background; until each path has said how
  // it stands and none is still being read, the loading screen waits for this plot.
  const busyKey = `plot:${useId()}`;
  const reading =
    series.length > 0 &&
    (statuses.size === 0 ||
      series.some((s) => statuses.get(s.path)?.loading === true));
  useEffect(() => setBusy(busyKey, reading), [busyKey, reading]);
  useEffect(() => () => setBusy(busyKey, false), [busyKey]);

  // ── What the loop reads ─────────────────────────────────────────────────────────
  const drawRef = useRef({
    series: [] as {
      signalId: number;
      color: readonly [number, number, number];
    }[],
    paths: [] as (string | null)[],
    loading: false,
    played: false,
    config,
  });
  drawRef.current = {
    series: series.flatMap((s) => {
      const signal = statuses.get(s.path)?.signal;
      return signal === null || signal === undefined
        ? []
        : [{ signalId: signal, color: rgb(s.color) }];
    }),
    paths: series.map((s) => s.path),
    loading: series.some((s) => statuses.get(s.path)?.loading === true),
    played: series.some((s) => statuses.get(s.path)?.played === true),
    config,
  };
  const signalPath = useMemo(() => {
    const byId = new Map<number, string>();
    for (const [path, status] of statuses)
      if (status.signal !== null) byId.set(status.signal, path);
    return byId;
  }, [statuses]);
  const signalPathRef = useRef(signalPath);
  signalPathRef.current = signalPath;
  // A path's status changing renders its readout afresh, empty: its reading is asked
  // again rather than taken as written.
  const legendDrawn = useRef(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: counts each new set of statuses
  const legendKey = useMemo(() => ++legendDrawn.current, [statuses]);
  const legendKeyRef = useRef(legendKey);
  legendKeyRef.current = legendKey;

  const ownView = useRef<View>({ spanNs: windowOf(config), endNs: null });
  const viewOf = () =>
    drawRef.current.config.isSynced ? shared.view : ownView.current;
  // A new window in the settings is shown at once.
  const windowNs = windowOf(config);
  useEffect(() => {
    ownView.current = { ...ownView.current, spanNs: windowNs };
    if (drawRef.current.config.isSynced)
      shared.view = { ...shared.view, spanNs: windowNs };
  }, [windowNs]);

  const bodyRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const valueRef = useRef<HTMLDivElement>(null);
  const timeRef = useRef<HTMLDivElement>(null);
  const crossRef = useRef<HTMLDivElement>(null);
  const headRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLDivElement>(null);
  const followRef = useRef<HTMLButtonElement>(null);
  const keptRef = useRef<HTMLParagraphElement>(null);
  const runRef = useRef({
    pacer: new FramePacer(),
    readPacer: new FramePacer(),
    arrived: undefined as Frame | undefined,
    frame: null as Frame | null,
    ticks: [] as number[],
    /** What the plot draws now, for gestures to move from. */
    window: null as PlotWindow | null,
    /** The oldest samples seen held while live, to say when older ones are gone. */
    kept: null as Kept | null,
  });

  // ── The loop's part for this plot ───────────────────────────────────────────────
  // biome-ignore lint/correctness/useExhaustiveDependencies: everything it reads changes through refs
  useEffect(() => {
    const body = bodyRef.current;
    const canvas = canvasRef.current;
    if (!body || !canvas) return;
    const run = runRef.current;
    let stopped = false;

    const writeReadouts = (readings: Reading[]) => {
      const legend = legendRef.current;
      if (!legend) return;
      const byPath = new Map<string, Reading>();
      for (const reading of readings) {
        const path = signalPathRef.current.get(reading.signalId);
        if (path !== undefined) byPath.set(path, reading);
      }
      for (const span of legend.querySelectorAll<HTMLElement>(
        '[data-testid="plot-readout"]',
      )) {
        const reading = byPath.get(span.dataset.path ?? "");
        if (reading) {
          // "gap" is the trace panel's word; here nothing came in that column of time.
          const said = describeAt(reading);
          const none = said === "gap";
          writeReading(span, none ? "no data" : said);
          span.classList.toggle("text-zinc-400", none);
          span.classList.toggle("text-zinc-900", !none);
          // Words stay in Inter; only numbers are set in mono.
          span.classList.toggle("font-mono", !none);
        } else if (span.dataset.text !== undefined) {
          // Nothing to read: the reading's fixed-width boxes give their room back.
          span.replaceChildren();
          delete span.dataset.text;
          delete span.dataset.width;
        }
      }
    };

    /** Puts a line at `tNs` across the plot, or hides it when that is not in view. */
    const placeLine = (
      line: HTMLElement | null,
      shown: Frame,
      box: DOMRect,
      tNs: bigint | null,
    ) => {
      const at = tNs === null ? null : fractionAt(shown.t0Ns, shown.t1Ns, tNs);
      const inside = at !== null && at >= 0 && at <= 1;
      if (line) {
        line.hidden = !inside;
        if (inside)
          line.style.transform = `translateX(${(at * box.width).toFixed(1)}px)`;
      }
      return inside ? at : null;
    };

    const readings = (
      shown: Frame,
      box: DOMRect,
      live: boolean,
      nowNs: bigint | null,
    ) => {
      const draw = drawRef.current;
      const ids = draw.series.map((s) => s.signalId);
      const at = placeLine(crossRef.current, shown, box, shared.pointerNs);
      // The moment played back, which a recording shown whole moves across.
      placeLine(headRef.current, shown, box, live ? null : nowNs);
      if (ids.length === 0) return;
      // Away from the pointer, the legend reads at the moment shown, as Foxglove's does
      // with values in the legend: the cursor of a recording, the newest while live.
      const last = live || nowNs === null ? shown.t1Ns - BigInt(1) : nowNs;
      const column =
        at !== null
          ? columnAt(shown.t0Ns, shown.t1Ns, shown.buckets, at)
          : draw.config.showPlotValuesInLegend
            ? { t0Ns: last, t1Ns: last }
            : null;
      if (!column) {
        writeReadouts([]);
        return;
      }
      const key = `${column.t0Ns}|${column.t1Ns}|${ids}|${legendKeyRef.current}`;
      // A path read as a recording plays may gain its sample at the moment after it
      // was asked, so it is asked again while it shows one.
      if (!run.readPacer.shouldRequest(key, draw.played)) return;
      data
        .ask<{ readings: WireReading[] }>("signals", {
          read: {
            signals: ids,
            t0_ns: column.t0Ns.toString(),
            t1_ns: column.t1Ns.toString(),
          },
        })
        .then((answer) => {
          run.readPacer.replied();
          if (stopped || answer instanceof ArrayBuffer) return;
          writeReadouts(answer.readings.map(readingOf));
        })
        .catch(() => {
          setTimeout(() => run.readPacer.replied(), RETRY_MS);
        });
    };

    const stop = paint(id, {
      body,
      canvas,
      prepare(cols, _rows, box) {
        const draw = drawRef.current;
        const view = viewOf();
        const live = moment.live();
        const now = moment.now();
        const shownWindow = plotWindow(view, draw.config, {
          live,
          nowNs: now,
          range: moment.range(),
          held: live ? (run.frame?.extent ?? null) : null,
        });
        run.window = shownWindow;
        const t1 = shownWindow.t1Ns;
        const spanNs = shownWindow.spanNs;
        const ids = draw.series.map((s) => s.signalId);
        if (ids.length > 0) {
          const buckets = Math.max(1, Math.min(cols, MAX_BUCKETS));
          const key = `${spanNs}|${t1 ?? "live"}|${buckets}|${ids}`;
          // A recording's whole range is read in the background: asked again until done.
          const following =
            (t1 === null && live) || draw.loading || draw.played;
          if (run.pacer.shouldRequest(key, following)) {
            data
              .ask("signals", {
                frame: {
                  signals: ids,
                  span_ns: spanNs,
                  buckets,
                  ...(t1 === null ? {} : { t1_ns: t1.toString() }),
                },
              })
              .then((answer) => {
                if (answer instanceof ArrayBuffer)
                  run.arrived = decodeFrame(answer);
                run.pacer.replied();
              })
              .catch(() => {
                // A signal gone with a source that closed; asked again shortly.
                setTimeout(() => run.pacer.replied(), RETRY_MS);
              });
          }
        } else if (run.frame) {
          run.frame = null;
          run.arrived = undefined;
        }
        let fresh = false;
        if (run.arrived) {
          run.frame = run.arrived;
          run.arrived = undefined;
          fresh = true;
          // How much time is drawn, for the tests and anyone inspecting the page.
          body.dataset.spanNs = String(run.frame.t1Ns - run.frame.t0Ns);
          run.kept = live
            ? keptAfter(
                run.kept,
                run.frame.series.map((s) => s.signalId).join(","),
                run.frame.extent,
              )
            : null;
          const ticks = timeTicks(
            run.frame.t0Ns,
            run.frame.t1Ns,
            Math.max(1, Math.floor(box.width / TIME_TICK_SPACING)),
            utcOffsetNs(),
          );
          run.ticks = ticks.map((t) => t.x);
          const axis = timeRef.current;
          if (axis) {
            writeTimeAxis(axis, ticks);
            // A label that would be cut by either edge is moved inside it, its grid line
            // staying where it is.
            ticks.forEach((t, i) => {
              const label = axis.children[i] as HTMLElement | undefined;
              if (!label) return;
              const half = t.label.length * LABEL_HALF_CHAR + 2;
              const x = t.x * box.width;
              label.style.translate =
                x < half
                  ? `${-x}px 0`
                  : x > box.width - half
                    ? `${box.width - x - half * 2}px 0`
                    : "";
            });
          }
        }
        const follow = followRef.current;
        if (follow) {
          follow.hidden = view.endNs === null;
          // Where double-click goes back to: the whole recording, or the newest.
          const words = plotWindow({ ...view, endNs: null }, draw.config, {
            live,
            nowNs: now,
            range: moment.range(),
          }).whole
            ? "Show whole recording"
            : "Follow newest";
          if (!follow.hidden && follow.textContent !== words)
            follow.textContent = words;
        }
        const keptNote = keptRef.current;
        if (keptNote) {
          // Shown whole while live, it says when the engine has dropped the oldest.
          const gone = shownWindow.all ? goneBefore(run.kept) : null;
          keptNote.hidden = gone === null;
          const at = keptNote.lastElementChild;
          if (gone !== null && at) {
            const words = clockText(gone);
            if (at.textContent !== words) at.textContent = words;
          }
        }
        if (run.frame) readings(run.frame, box, live, now);
        return {
          series: draw.series,
          fixed: fixedRange(draw.config, extentOf(run.frame)),
          frame: run.frame,
          timeTicks: run.ticks,
          maxTicks: Math.max(2, Math.floor(box.height / VALUE_TICK_SPACING)),
          fresh,
        };
      },
      drawn(lane) {
        if (valueRef.current && drawRef.current.config.showYAxisLabels)
          writeValueAxis(valueRef.current, lane);
      },
    });
    return () => {
      stopped = true;
      stop();
    };
  }, [data, moment, id]);

  // ── Gestures ────────────────────────────────────────────────────────────────────
  // biome-ignore lint/correctness/useExhaustiveDependencies: everything it reads changes through refs
  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return;
    const run = runRef.current;
    const act = (gesture: Gesture) => {
      const shown = run.frame;
      if (!shown) return;
      const view = viewOf();
      // A recording or a live source shown whole is moved from where it is, as a window
      // held in place.
      const whole = run.window?.whole || run.window?.all ? run.window : null;
      let next = apply(
        whole
          ? { spanNs: whole.spanNs, endNs: whole.t1Ns ?? shown.t1Ns }
          : view,
        gesture,
        { endNs: shown.t1Ns, extent: shown.extent },
      );
      // Back to following, it is shown whole again, and live later as before.
      if (whole && next.endNs === null) next = view;
      if (drawRef.current.config.isSynced) shared.view = next;
      else ownView.current = next;
    };
    let press: { pointer: number; x: number; dragging: boolean } | null = null;
    const pointerAt = (event: PointerEvent) => {
      const shown = run.frame;
      if (!shown) return;
      const box = body.getBoundingClientRect();
      const fraction = (event.clientX - box.left) / Math.max(box.width, 1);
      shared.pointerNs = timeAt(shown.t0Ns, shown.t1Ns, fraction);
      shared.pointerIn = id;
    };
    const down = (event: PointerEvent) => {
      if (event.button !== 0) return;
      press = { pointer: event.pointerId, x: event.clientX, dragging: false };
    };
    const move = (event: PointerEvent) => {
      pointerAt(event);
      if (!press || press.pointer !== event.pointerId) return;
      const moved = event.clientX - press.x;
      if (!press.dragging) {
        if (Math.abs(moved) < DRAG_THRESHOLD) return;
        press.dragging = true;
        body.setPointerCapture(press.pointer);
      }
      press.x = event.clientX;
      act({ kind: "pan", fraction: moved / Math.max(body.clientWidth, 1) });
    };
    const up = () => {
      press = null;
    };
    const leave = () => {
      if (shared.pointerIn === id) {
        shared.pointerNs = null;
        shared.pointerIn = null;
      }
    };
    const wheel = (event: WheelEvent) => {
      const box = body.getBoundingClientRect();
      const gesture = wheelGesture(event, event.clientX - box.left, box.width);
      if (!gesture) return;
      event.preventDefault();
      act(gesture);
    };
    const key = (event: KeyboardEvent) => {
      if (event.altKey || event.metaKey || event.ctrlKey) return;
      const gesture = keyGesture(event.key);
      if (!gesture) return;
      event.preventDefault();
      act(gesture);
    };
    const followAgain = () => {
      const view = viewOf();
      const next = { spanNs: view.spanNs, endNs: null };
      if (drawRef.current.config.isSynced) shared.view = next;
      else ownView.current = next;
    };
    body.addEventListener("pointerdown", down);
    body.addEventListener("pointermove", move);
    body.addEventListener("pointerup", up);
    body.addEventListener("pointercancel", up);
    body.addEventListener("pointerleave", leave);
    body.addEventListener("wheel", wheel, { passive: false });
    body.addEventListener("keydown", key);
    body.addEventListener("dblclick", followAgain);
    const button = followRef.current;
    button?.addEventListener("click", followAgain);
    return () => {
      leave();
      body.removeEventListener("pointerdown", down);
      body.removeEventListener("pointermove", move);
      body.removeEventListener("pointerup", up);
      body.removeEventListener("pointercancel", up);
      body.removeEventListener("pointerleave", leave);
      body.removeEventListener("wheel", wheel);
      body.removeEventListener("keydown", key);
      body.removeEventListener("dblclick", followAgain);
      button?.removeEventListener("click", followAgain);
    };
  }, [id]);

  const legendShown = config.showLegend !== false && series.length > 0;
  const left = config.legendDisplay === "left";
  const legend = legendShown && (
    <div
      ref={legendRef}
      data-testid="plot-legend"
      className={clsx(
        "flex shrink-0 text-[12px]",
        left
          ? "w-48 flex-col gap-1 overflow-y-auto py-2 pl-3"
          : "min-h-6 flex-wrap items-center gap-x-4 gap-y-0.5 px-3 pt-1",
      )}
    >
      {series.map((s) => {
        const status = statuses.get(s.path);
        const why = status?.problem ?? null;
        return (
          <span
            key={s.path}
            title={s.label === s.path ? s.path : `${s.label}: ${s.path}`}
            className="flex min-w-0 items-center gap-1.5"
          >
            <span
              aria-hidden
              className="size-1.5 shrink-0 rounded-full"
              style={{ backgroundColor: s.color }}
            />
            {s.slot && (
              <span
                data-testid="plot-slot"
                className="shrink-0 rounded bg-zinc-100 px-1 text-[10px] font-medium text-zinc-600"
              >
                {s.slot}
              </span>
            )}
            <span className="truncate text-zinc-500">{s.label}</span>
            {why ? (
              <span
                data-testid="plot-not-read"
                title={why}
                className="truncate text-zinc-400"
              >
                {why}
              </span>
            ) : status?.loading ? (
              <span className="text-zinc-400">reading…</span>
            ) : (
              <span
                data-testid="plot-readout"
                data-path={s.path}
                className={`shrink-0 whitespace-nowrap text-zinc-900 ${NUMBER}`}
              />
            )}
          </span>
        );
      })}
    </div>
  );

  return (
    <div
      data-testid="plot-panel"
      className={clsx("flex size-full", left ? "flex-row" : "flex-col")}
    >
      {legend}
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <div
          ref={bodyRef}
          data-testid="plot-body"
          data-panel-focus
          // biome-ignore lint/a11y/noNoninteractiveTabindex: focusable so the arrow keys can move through time
          tabIndex={0}
          role="img"
          aria-label="Plot. Drag or use the arrow keys to move through time; plus and minus zoom; double-click to follow the newest data."
          className={clsx(
            "relative min-h-0 flex-1 touch-pan-y outline-none",
            "focus-visible:shadow-[inset_0_0_0_2px_rgba(165,180,252,1)]",
          )}
        >
          {/* No grid or axes until there is a series: a made-up range says nothing. */}
          <canvas
            ref={canvasRef}
            aria-hidden
            className={clsx(
              "pointer-events-none absolute inset-0 size-full",
              series.length === 0 && "invisible",
            )}
          />
          <div
            ref={valueRef}
            data-testid="value-axis"
            hidden={!config.showYAxisLabels || series.length === 0}
            className="pointer-events-none absolute inset-y-0 left-3 text-[11px] tabular-nums text-zinc-400"
          />
          <div
            ref={headRef}
            data-testid="plot-playhead"
            hidden
            className="pointer-events-none absolute inset-y-0 left-0 w-px bg-indigo-500"
          />
          <div
            ref={crossRef}
            hidden
            className="pointer-events-none absolute inset-y-0 left-0 w-px bg-zinc-400/70"
          />
          <button
            ref={followRef}
            type="button"
            hidden
            className={`${PILL_BUTTON} ${HAIRLINE} absolute top-2 right-2 bg-white px-2.5 text-zinc-600 hover:text-zinc-900`}
          >
            Follow newest
          </button>
          <p
            ref={keptRef}
            data-testid="plot-kept"
            hidden
            className="pointer-events-none absolute top-2 right-2 text-[11px] text-zinc-400"
          >
            Older data is gone; kept from{" "}
            <span className={`${NUMBER} text-zinc-500`} />
          </p>
          {config.paths.length === 0 && (
            <div className="absolute inset-0 bg-white">
              <PathStart
                words="Plot numbers from messages over time."
                wants="number"
                data={data}
                topics={context.topics}
                onCommit={(path) =>
                  context.setConfig((now) => ({
                    ...now,
                    paths: [...now.paths, { ...NEW_PATH, value: path }],
                  }))
                }
              />
            </div>
          )}
        </div>
        {config.showXAxisLabels && (
          <div
            ref={timeRef}
            data-testid="plot-time-axis"
            className={clsx(
              "relative h-6 shrink-0 overflow-hidden text-[11px] tabular-nums text-zinc-400",
              series.length === 0 && "invisible",
            )}
          />
        )}
      </div>
    </div>
  );
}
