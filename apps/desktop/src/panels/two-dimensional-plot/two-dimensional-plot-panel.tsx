"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { NUMBER, PILL_BUTTON } from "@/components/ui/styles";
import { formatValue, valueTicks } from "@/lib/workbench/ticks";
import type { PanelProps } from "../context";
import { topicOfPath } from "../gauge/values";
import { useResolvedPath } from "../variables";
import {
  axesOf,
  type Bounds,
  dataBounds,
  fromScreen,
  type Look,
  legendOf,
  lookOf,
  type Nearest,
  nearestPoint,
  numberOf,
  type Plot2D,
  type Plot2DAnswer,
  panned,
  pathOf,
  type TwoDimensionalPlotConfig,
  toScreen,
  zoomed,
} from "./plot2d";

/** Room around the plot's area for the axes' numbers, in CSS pixels. */
const LEFT = 52;
const BOTTOM = 26;
const TOP = 14;
const RIGHT = 12;
/** The least time between two questions, as the other panels of one value. */
const LEAST_GAP_MS = 100;

/** What the panel says around the plot, which changes only when the message's does. */
interface Said {
  title: string | null;
  xAxisLabel: string | null;
  yAxisLabel: string | null;
  legend: { label: string; colour: string }[];
  cut: string | null;
}

const NOTHING_SAID: Said = {
  title: null,
  xAxisLabel: null,
  yAxisLabel: null,
  legend: [],
  cut: null,
};

function marker(
  g: CanvasRenderingContext2D,
  look: Look,
  x: number,
  y: number,
  r: number,
) {
  g.beginPath();
  switch (look.shape) {
    case "rect":
      g.rect(x - r, y - r, r * 2, r * 2);
      break;
    case "triangle":
      g.moveTo(x, y - r);
      g.lineTo(x + r, y + r);
      g.lineTo(x - r, y + r);
      g.closePath();
      break;
    case "cross":
      g.moveTo(x - r, y);
      g.lineTo(x + r, y);
      g.moveTo(x, y - r);
      g.lineTo(x, y + r);
      g.stroke();
      return;
    case "crossRot":
      g.moveTo(x - r, y - r);
      g.lineTo(x + r, y + r);
      g.moveTo(x + r, y - r);
      g.lineTo(x - r, y + r);
      g.stroke();
      return;
    default:
      g.arc(x, y, r, 0, Math.PI * 2);
  }
  g.fill();
}

/** Draws `plot` over `view`, with the point under the pointer ringed. */
function draw(
  canvas: HTMLCanvasElement,
  plot: Plot2D | null,
  view: Bounds,
  radiusOverride: number | null,
  hovered: Nearest | null,
) {
  const ratio = Math.min(window.devicePixelRatio || 1, 2);
  const cssWidth = canvas.clientWidth;
  const cssHeight = canvas.clientHeight;
  const width = Math.max(1, Math.round(cssWidth * ratio));
  const height = Math.max(1, Math.round(cssHeight * ratio));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
  const g = canvas.getContext("2d");
  if (!g) return;
  g.setTransform(ratio, 0, 0, ratio, 0, 0);
  g.clearRect(0, 0, cssWidth, cssHeight);
  const w = Math.max(1, cssWidth - LEFT - RIGHT);
  const h = Math.max(1, cssHeight - TOP - BOTTOM);

  // Grid and the axes' numbers: scale, so Inter, in grey.
  const xTicks = valueTicks(view.xMin, view.xMax, Math.max(2, w / 80));
  const yTicks = valueTicks(view.yMin, view.yMax, Math.max(2, h / 40));
  const xStep = xTicks.length > 1 ? xTicks[1] - xTicks[0] : 1;
  const yStep = yTicks.length > 1 ? yTicks[1] - yTicks[0] : 1;
  g.strokeStyle = plot?.gridColor ?? "#f4f4f5";
  g.lineWidth = 1;
  g.fillStyle = "#a1a1aa";
  g.font = "11px Inter, system-ui, sans-serif";
  g.textAlign = "center";
  g.textBaseline = "top";
  for (const tick of xTicks) {
    const [sx] = toScreen(view, w, h, tick, 0);
    const x = Math.round(LEFT + sx) + 0.5;
    g.beginPath();
    g.moveTo(x, TOP);
    g.lineTo(x, TOP + h);
    g.stroke();
    g.fillText(formatValue(tick, xStep), x, TOP + h + 6);
  }
  g.textAlign = "right";
  g.textBaseline = "middle";
  for (const tick of yTicks) {
    const [, sy] = toScreen(view, w, h, 0, tick);
    const y = Math.round(TOP + sy) + 0.5;
    g.beginPath();
    g.moveTo(LEFT, y);
    g.lineTo(LEFT + w, y);
    g.stroke();
    g.fillText(formatValue(tick, yStep), LEFT - 8, y);
  }
  if (!plot) return;

  g.save();
  g.beginPath();
  g.rect(LEFT, TOP, w, h);
  g.clip();
  g.translate(LEFT, TOP);
  plot.series.forEach((series, index) => {
    const look = lookOf(series, index, radiusOverride);
    const { xy } = series;
    const count = xy.length / 2;
    if (series.kind !== "points" && count > 1) {
      g.beginPath();
      for (let i = 0; i < count; i++) {
        const [sx, sy] = toScreen(view, w, h, xy[i * 2], xy[i * 2 + 1]);
        if (i === 0) g.moveTo(sx, sy);
        else g.lineTo(sx, sy);
      }
      if (series.kind === "polygon") {
        g.closePath();
        g.fillStyle = look.fill;
        g.fill();
      }
      if (look.width > 0) {
        g.setLineDash(look.dash);
        g.strokeStyle = look.stroke;
        g.lineWidth = look.width;
        g.lineJoin = "round";
        g.stroke();
        g.setLineDash([]);
      }
    }
    if (look.radius > 0) {
      g.fillStyle = look.pointFill;
      g.strokeStyle = look.pointStroke;
      g.lineWidth = Math.max(1, series.pointBorderWidth ?? 1);
      for (let i = 0; i < count; i++) {
        const [sx, sy] = toScreen(view, w, h, xy[i * 2], xy[i * 2 + 1]);
        marker(g, look, sx, sy, look.radius);
      }
    }
  });
  if (hovered) {
    const [sx, sy] = toScreen(view, w, h, hovered.x, hovered.y);
    g.beginPath();
    g.arc(sx, sy, 5, 0, Math.PI * 2);
    g.strokeStyle = "#18181b";
    g.lineWidth = 1.5;
    g.stroke();
  }
  g.restore();
}

/** The plot's area's size and the pointer's place in it, in CSS pixels. */
function areaOf(
  element: HTMLCanvasElement | null,
  event: { clientX: number; clientY: number },
) {
  if (!element) return null;
  const box = element.getBoundingClientRect();
  return {
    w: Math.max(1, box.width - LEFT - RIGHT),
    h: Math.max(1, box.height - TOP - BOTTOM),
    px: event.clientX - box.left - LEFT,
    py: event.clientY - box.top - TOP,
  };
}

function saidOf(plot: Plot2D | null, radiusOverride: number | null): Said {
  if (!plot) return NOTHING_SAID;
  return {
    title: plot.title,
    xAxisLabel: plot.xAxisLabel,
    yAxisLabel: plot.yAxisLabel,
    legend: legendOf(plot.series, radiusOverride),
    cut: plot.cut
      ? `Showing ${(plot.series.reduce((n, s) => n + s.xy.length / 2, 0)).toLocaleString("en-US")} of ${plot.points.toLocaleString("en-US")} points`
      : null,
  };
}

/**
 * Foxglove's 2D Plot: the latest message at one path drawn as lines, points and
 * polygons. The message and the view move without React rendering; only what is said
 * around the plot (its title, axis labels, legend) re-renders, when it changes.
 * Scrolling zooms about the pointer, dragging pans, and a double click or Reset view
 * goes back to the axes' own ranges.
 */
export default function TwoDimensionalPlotPanel({
  context,
}: PanelProps<TwoDimensionalPlotConfig>) {
  const { config, data } = context;
  const path = useResolvedPath(context.variables, pathOf(config));
  const canvas = useRef<HTMLCanvasElement>(null);
  const readout = useRef<HTMLSpanElement>(null);
  const plotRef = useRef<Plot2D | null>(null);
  // The view chosen by zooming or panning; null follows the axes' own ranges.
  const manual = useRef<Bounds | null>(null);
  const hovered = useRef<Nearest | null>(null);
  const [said, setSaid] = useState<Said>(NOTHING_SAID);
  const saidKey = useRef("");
  const [problem, setProblem] = useState<string | null>(null);
  const [waiting, setWaiting] = useState(true);
  const [moved, setMoved] = useState(false);

  const radiusOverride = numberOf(config.pointRadiusOverride);
  const limits = useRef(config);
  limits.current = config;

  const viewNow = useCallback(
    (): Bounds =>
      manual.current ??
      axesOf(limits.current, dataBounds(plotRef.current?.series ?? [])),
    [],
  );

  const frame = useRef(0);
  const redraw = useCallback(() => {
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      if (canvas.current)
        draw(
          canvas.current,
          plotRef.current,
          viewNow(),
          numberOf(limits.current.pointRadiusOverride),
          hovered.current,
        );
    });
  }, [viewNow]);
  // The frame is forgotten as well as cancelled: an effect run again (React's strict
  // mode does so on mounting) would otherwise find one still "pending" and never draw.
  useEffect(
    () => () => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    },
    [],
  );

  // Settings changed: draw again with them.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the settings are read through `limits` when drawing
  useEffect(() => {
    redraw();
    const next = saidOf(plotRef.current, radiusOverride);
    const key = JSON.stringify(next);
    if (key !== saidKey.current) {
      saidKey.current = key;
      setSaid(next);
    }
  }, [config, radiusOverride, redraw]);

  useEffect(() => {
    const topic = topicOfPath(path);
    data.want(topic ? [topic] : []);
    plotRef.current = null;
    manual.current = null;
    hovered.current = null;
    setMoved(false);
    setWaiting(true);
    setProblem(null);
    saidKey.current = "";
    setSaid(NOTHING_SAID);
    redraw();
    if (!path) return;
    let alive = true;
    let after: string | undefined;
    (async () => {
      while (alive) {
        const asked = performance.now();
        try {
          const answer = await data.ask<Plot2DAnswer>("two_d_plot", {
            path,
            after,
          });
          if (!alive) return;
          if (!(answer instanceof ArrayBuffer)) {
            after = answer.seq;
            if (!answer.unchanged) {
              setProblem(answer.problem ?? null);
              setWaiting(!answer.found);
              plotRef.current = answer.plot ?? null;
              const next = saidOf(
                plotRef.current,
                numberOf(limits.current.pointRadiusOverride),
              );
              const key = JSON.stringify(next);
              if (key !== saidKey.current) {
                saidKey.current = key;
                setSaid(next);
              }
              redraw();
            }
          }
        } catch (error) {
          if (!alive) return;
          setProblem(error instanceof Error ? error.message : String(error));
          after = undefined;
          await new Promise((r) => setTimeout(r, 1000));
        }
        const left = LEAST_GAP_MS - (performance.now() - asked);
        if (left > 0) await new Promise((r) => setTimeout(r, left));
      }
    })();
    return () => {
      alive = false;
    };
  }, [data, path, redraw]);

  // The canvas is there only once a path is chosen, so its listeners are attached then.
  const drawn = Boolean(path);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `drawn` says when the canvas appears
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const observer = new ResizeObserver(redraw);
    observer.observe(element);
    return () => observer.disconnect();
  }, [redraw, drawn]);

  const area = (event: { clientX: number; clientY: number }) =>
    areaOf(canvas.current, event);

  const showReadout = (found: Nearest | null) => {
    hovered.current = found;
    const element = readout.current;
    if (!element) return;
    if (!found) {
      element.textContent = "";
      return;
    }
    const label = plotRef.current?.series[found.series]?.label;
    element.textContent = `${label ? `${label}  ` : ""}${found.x}, ${found.y}`;
  };

  const drag = useRef<{ x: number; y: number; view: Bounds } | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `drawn` says when the canvas appears
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    // Not React's: a passive listener could not keep the page from scrolling.
    const onWheel = (event: WheelEvent) => {
      const at = areaOf(element, event);
      if (!at) return;
      event.preventDefault();
      const view = viewNow();
      const point = fromScreen(view, at.w, at.h, at.px, at.py);
      manual.current = zoomed(view, point, Math.exp(-event.deltaY * 0.002));
      setMoved(true);
      redraw();
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  }, [redraw, viewNow, drawn]);

  const reset = () => {
    manual.current = null;
    setMoved(false);
    redraw();
  };

  return (
    <div
      data-testid="two-dimensional-plot"
      className="flex size-full flex-col overflow-hidden text-[13px] tracking-tight"
    >
      {!path ? (
        <div className="flex size-full items-center justify-center p-3">
          <PathStart
            words="Draw lines, points and polygons from a message."
            wants="any"
            data={data}
            topics={context.topics}
            onCommit={(next) =>
              context.setConfig((now) => ({ ...now, path: { value: next } }))
            }
          />
        </div>
      ) : (
        <>
          <div className="flex h-8 shrink-0 items-center gap-3 px-3">
            {said.title && (
              <span className="truncate font-medium tracking-tighter text-zinc-900">
                {said.title}
              </span>
            )}
            <ul
              aria-label="Series"
              className="flex min-w-0 flex-1 items-center gap-3 overflow-hidden"
            >
              {said.legend.map((row) => (
                <li
                  key={row.label}
                  className="flex shrink-0 items-center gap-1.5 text-zinc-500"
                >
                  <span
                    className="size-2 rounded-full"
                    style={{ background: row.colour }}
                  />
                  {row.label}
                </li>
              ))}
            </ul>
            <span
              ref={readout}
              data-testid="two-dimensional-plot-readout"
              className={`shrink-0 text-zinc-700 tabular-nums ${NUMBER} text-xs`}
            />
            {moved && (
              <button
                type="button"
                onClick={reset}
                className={`${PILL_BUTTON} px-2.5 text-zinc-600 hover:bg-zinc-100`}
              >
                Reset view
              </button>
            )}
          </div>
          <div className="relative min-h-0 flex-1">
            <canvas
              ref={canvas}
              data-testid="two-dimensional-plot-canvas"
              aria-label={`2D plot of ${path}`}
              role="img"
              className="absolute inset-0 size-full cursor-crosshair touch-none"
              onDoubleClick={reset}
              onPointerDown={(event) => {
                if (event.button !== 0) return;
                event.currentTarget.setPointerCapture(event.pointerId);
                drag.current = {
                  x: event.clientX,
                  y: event.clientY,
                  view: viewNow(),
                };
              }}
              onPointerMove={(event) => {
                const at = area(event);
                if (!at) return;
                const start = drag.current;
                if (start) {
                  const dx =
                    ((event.clientX - start.x) / at.w) *
                    (start.view.xMax - start.view.xMin);
                  const dy =
                    ((event.clientY - start.y) / at.h) *
                    (start.view.yMax - start.view.yMin);
                  if (dx !== 0 || dy !== 0) {
                    manual.current = panned(start.view, -dx, dy);
                    if (!moved) setMoved(true);
                  }
                  showReadout(null);
                } else {
                  showReadout(
                    nearestPoint(
                      plotRef.current?.series ?? [],
                      viewNow(),
                      at.w,
                      at.h,
                      at.px,
                      at.py,
                      8,
                    ),
                  );
                }
                redraw();
              }}
              onPointerUp={() => {
                drag.current = null;
              }}
              onPointerLeave={() => {
                showReadout(null);
                redraw();
              }}
            />
            {said.yAxisLabel && (
              // Above the axis's numbers, read across rather than turned on its side.
              <span className="pointer-events-none absolute -top-0.5 left-2 max-w-[45%] truncate text-xs text-zinc-400">
                {said.yAxisLabel}
              </span>
            )}
          </div>
          {said.xAxisLabel && (
            <p className="shrink-0 pb-1 text-center text-xs text-zinc-400">
              {said.xAxisLabel}
            </p>
          )}
          {(problem || said.cut || waiting) && (
            <p
              className={`shrink-0 px-3 pb-2 text-pretty ${problem ? "text-red-700" : "text-zinc-500"}`}
            >
              {problem ??
                said.cut ??
                (waiting ? `Waiting for a message on ${path}` : null)}
            </p>
          )}
        </>
      )}
    </div>
  );
}
