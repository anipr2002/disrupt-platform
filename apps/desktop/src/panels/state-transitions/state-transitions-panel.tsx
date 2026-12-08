"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { PathStart } from "@/components/live/path-field";
import { clockTime } from "@/components/trace-panel/axis";
import { NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { topicOfPath } from "../gauge/values";
import { useResolvedPaths } from "../variables";
import {
  DEFAULT_RANGE_S,
  lanesOf,
  type RunsAnswer,
  type StateTransitionsConfig,
  shownPaths,
  stateColour,
  wirePaths,
} from "./runs";

const LABEL_PX = 16;
const BAR_PX = 18;
const GAP_PX = 10;
const AXIS_PX = 20;
const PAD_X = 12;
const ASK_EVERY_MS = 100;
const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

interface Hovered {
  path: string;
  slot?: string;
  state: string;
  startNs: bigint;
  endNs: bigint;
}

/**
 * Message paths over time as runs of states, one lane each, coloured by state and named
 * where a run is wide enough; with recordings compared, each path's lane from each, the
 * compared one's under the first's. Rust keeps each path's changes (`state_transitions`); the
 * runs in the window shown are asked for ten times a second and drawn on a canvas,
 * outside React. The state under the pointer is said above the lanes.
 */
export default function StateTransitionsPanel({
  context,
}: PanelProps<StateTransitionsConfig>) {
  const { config, data, moment } = context;
  const typed = useMemo(() => shownPaths(config), [config]);
  const resolved = useResolvedPaths(
    context.variables,
    typed.map((path) => path.value),
  );
  const compared = context.source.compared;
  const paths = useMemo(
    () =>
      lanesOf(
        typed.map((path, i) => ({ ...path, value: resolved[i] ?? path.value })),
        compared ?? [],
      ),
    [typed, resolved, compared],
  );
  const rangeS =
    typeof config.xAxisRange === "number" && config.xAxisRange > 0
      ? config.xAxisRange
      : DEFAULT_RANGE_S;
  const canvas = useRef<HTMLCanvasElement>(null);
  const answer = useRef<RunsAnswer | null>(null);
  const pointer = useRef<{ x: number; y: number } | null>(null);
  const [problems, setProblems] = useState<string[]>([]);
  const [hovered, setHovered] = useState<Hovered | null>(null);
  const key = JSON.stringify(wirePaths(paths));

  // Ask for the runs in the window ten times a second.
  useEffect(() => {
    const asked = JSON.parse(key) as { value: string }[];
    data.want([
      ...new Set(asked.map((p) => topicOfPath(p.value)).filter(Boolean)),
    ]);
    answer.current = null;
    if (asked.length === 0) return;
    let alive = true;
    const windowNs = BigInt(Math.round(rangeS * 1e9));
    (async () => {
      while (alive) {
        const started = performance.now();
        const now = moment.now();
        const body =
          moment.live() || now === null
            ? { paths: asked, window_ns: windowNs.toString() }
            : {
                paths: asked,
                from_ns: (now - windowNs).toString(),
                to_ns: now.toString(),
              };
        try {
          const got = await data.ask<RunsAnswer>("state_transitions", body);
          if (!alive) return;
          if (!(got instanceof ArrayBuffer)) {
            answer.current = got;
            const found = got.paths
              .filter((p) => p.problem)
              .map((p) => `${p.path}: ${p.problem}`);
            setProblems((was) =>
              JSON.stringify(was) === JSON.stringify(found) ? was : found,
            );
          }
        } catch (error) {
          if (!alive) return;
          const said = error instanceof Error ? error.message : String(error);
          setProblems((was) => (was[0] === said ? was : [said]));
          await new Promise((r) => setTimeout(r, 1000));
        }
        const left = ASK_EVERY_MS - (performance.now() - started);
        if (left > 0) await new Promise((r) => setTimeout(r, left));
      }
    })();
    return () => {
      alive = false;
    };
  }, [data, key, rangeS, moment]);

  // Draw every frame the answer or the size changed.
  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    let frame = 0;
    let drawn: RunsAnswer | null = null;
    let size = "";
    let pointed = "";
    const draw = () => {
      frame = requestAnimationFrame(draw);
      const width = element.clientWidth;
      const height = element.clientHeight;
      const ratio = window.devicePixelRatio || 1;
      const sizeNow = `${width}x${height}x${ratio}`;
      const pointedNow = JSON.stringify(pointer.current);
      if (
        drawn === answer.current &&
        size === sizeNow &&
        pointed === pointedNow
      )
        return;
      drawn = answer.current;
      size = sizeNow;
      pointed = pointedNow;
      if (element.width !== Math.round(width * ratio)) {
        element.width = Math.round(width * ratio);
        element.height = Math.round(height * ratio);
      }
      const g = element.getContext("2d");
      if (!g) return;
      g.setTransform(ratio, 0, 0, ratio, 0, 0);
      g.clearRect(0, 0, width, height);
      const got = drawn;
      if (!got) return;
      // Each lane's latest run, its recording and when it began, for tests to read.
      element.dataset.latest = got.paths
        .map((lane, i) => {
          const run = lane.runs.at(-1);
          return `${paths[i]?.slot ?? ""}:${run ? `${run[1]}@${run[0]}` : ""}`;
        })
        .join(" ");
      const from = BigInt(got.from_ns);
      const to = BigInt(got.to_ns);
      const span = Number(to - from) || 1;
      const plotWidth = Math.max(1, width - PAD_X * 2);
      const xOf = (ns: bigint) =>
        PAD_X + (Number(ns - from) / span) * plotWidth;
      let hover: Hovered | null = null;
      g.font = "11px Inter, system-ui, sans-serif";
      g.textBaseline = "middle";
      got.paths.forEach((lane, index) => {
        const top = index * (LABEL_PX + BAR_PX + GAP_PX);
        const barTop = top + LABEL_PX;
        const name = paths[index]?.name || lane.path;
        const slot = paths[index]?.slot;
        g.fillStyle = "#71717a";
        g.fillText(name, PAD_X, top + LABEL_PX / 2, plotWidth);
        if (slot) {
          // The recording it is read from, after its name, as Plot's legend says it.
          const after = PAD_X + Math.min(plotWidth, g.measureText(name).width);
          g.fillStyle = "#a1a1aa";
          g.fillText(slot, after + 6, top + LABEL_PX / 2);
        }
        g.fillStyle = "#f4f4f5";
        g.fillRect(PAD_X, barTop, plotWidth, BAR_PX);
        const last = lane.last_ns === null ? null : BigInt(lane.last_ns);
        lane.runs.forEach(([startText, state], i) => {
          const start = BigInt(startText);
          const next = lane.runs[i + 1];
          const end = next ? BigInt(next[0]) : (last ?? start);
          const x0 = Math.max(PAD_X, xOf(start));
          const x1 = Math.min(PAD_X + plotWidth, xOf(end));
          if (x1 <= x0 - 0.5) return;
          const w = Math.max(1, x1 - x0);
          g.fillStyle = stateColour(state);
          g.fillRect(x0, barTop, w, BAR_PX);
          const text = state;
          const measured = g.measureText(text).width;
          if (measured + 8 < w) {
            g.fillStyle = "#ffffff";
            g.fillText(text, x0 + 4, barTop + BAR_PX / 2);
          }
          const at = pointer.current;
          if (
            at &&
            at.y >= barTop &&
            at.y <= barTop + BAR_PX &&
            at.x >= x0 &&
            at.x <= x0 + w
          ) {
            hover = { path: name, slot, state, startNs: start, endNs: end };
          }
        });
      });
      // The time axis: seconds before the window's end.
      const axisTop = height - AXIS_PX;
      g.strokeStyle = "#e4e4e7";
      g.beginPath();
      g.moveTo(PAD_X, axisTop + 0.5);
      g.lineTo(PAD_X + plotWidth, axisTop + 0.5);
      g.stroke();
      g.fillStyle = "#a1a1aa";
      const ticks = Math.max(2, Math.min(7, Math.floor(plotWidth / 90)));
      for (let i = 0; i <= ticks; i++) {
        const x = PAD_X + (plotWidth * i) / ticks;
        const before = (rangeS * (ticks - i)) / ticks;
        const text = before === 0 ? "now" : `−${+before.toFixed(1)} s`;
        g.textAlign = i === 0 ? "left" : i === ticks ? "right" : "center";
        g.fillText(text, x, axisTop + AXIS_PX / 2);
      }
      g.textAlign = "left";
      setHovered((was) => {
        const now = hover as Hovered | null;
        if (
          was?.path === now?.path &&
          was?.slot === now?.slot &&
          was?.state === now?.state &&
          was?.startNs === now?.startNs
        )
          return was;
        return now;
      });
    };
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, [paths, rangeS]);

  const height = paths.length * (LABEL_PX + BAR_PX + GAP_PX) + AXIS_PX + GAP_PX;

  if (paths.length === 0 && (config.paths ?? []).length === 0) {
    return (
      <PathStart
        words="Show values over time as runs of states."
        wants="value"
        data={data}
        topics={context.topics}
        onCommit={(next) =>
          context.setConfig((now) => ({
            ...now,
            paths: [
              ...(now.paths ?? []),
              { value: next, enabled: true, timestampMethod: "receiveTime" },
            ],
          }))
        }
      />
    );
  }

  return (
    <div
      data-testid="state-transitions"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      <output
        className={`h-6 shrink-0 truncate px-3 pt-1.5 text-zinc-500`}
        data-testid="state-hovered"
      >
        {hovered ? (
          <>
            {hovered.path}
            {hovered.slot && (
              <span data-testid="state-hovered-slot"> in {hovered.slot}</span>
            )}{" "}
            = <span className="text-zinc-900">{hovered.state}</span> from{" "}
            <span className={NUMBER}>
              {clockTime(hovered.startNs, MILLISECOND, utcOffsetNs())}
            </span>
            , for{" "}
            <span className={NUMBER}>
              {(Number(hovered.endNs - hovered.startNs) / 1e9).toFixed(3)}
            </span>{" "}
            s
          </>
        ) : paths.length === 0 ? (
          "Add a message path in settings."
        ) : (
          ""
        )}
      </output>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <canvas
          ref={canvas}
          className="block w-full"
          style={{ height }}
          onPointerMove={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            pointer.current = {
              x: event.clientX - box.left,
              y: event.clientY - box.top,
            };
          }}
          onPointerLeave={() => {
            pointer.current = null;
          }}
        />
        {problems.map((problem) => (
          <p key={problem} className="px-3 pb-1 text-pretty text-red-700">
            {problem}
          </p>
        ))}
      </div>
    </div>
  );
}
