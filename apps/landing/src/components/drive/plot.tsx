"use client";

import { useMemo, useRef } from "react";
import { derivative, linePathOf, sampleAt, signed } from "~/lib/drive";
import { useFrame } from "~/lib/motion";
import { SERIES } from "../cards/kit";
import { useClock } from "./clock";
import { type Drive, LENGTH, useDrive } from "./data";

/** The paths plotted, as a person would type them into the app's Plot. */
export const PLOT_PATHS = [
  'tf{child_frame_id=="base_link"}.translation.x.@derivative',
  'tf{child_frame_id=="base_link"}.translation.y.@derivative',
] as const;

/** The car's velocity along the map's axes, from its recorded transforms. */
export function velocities(drive: Drive): [number, number][][] {
  const tf = drive.info.tf;
  return [1, 2].map((axis) =>
    derivative(tf.map((row) => [row[0], row[axis] ?? 0])),
  );
}

const LIGHT = {
  axis: "#a1a1aa",
  rule: "#f4f4f5",
  head: "#18181b",
};

const DARK = {
  axis: "#63636b",
  rule: "rgba(255,255,255,0.06)",
  head: "#f4f4f5",
};

/**
 * Plot over the whole recording, as the app shows a recording's series: the lines past
 * the playhead dimmed, the playhead, and each series' reading at it in the legend.
 */
export function DrivePlot({
  width,
  height,
  dark = false,
  readings,
}: {
  width: number;
  height: number;
  dark?: boolean;
  /** Elements whose text is each series' value at the playhead. */
  readings?: React.RefObject<(HTMLElement | null)[]>;
}) {
  const root = useRef<SVGSVGElement>(null);
  const reveal = useRef<SVGRectElement>(null);
  const head = useRef<SVGLineElement>(null);
  const drive = useDrive();
  const clock = useClock();
  const look = dark ? DARK : LIGHT;
  const left = 30;
  const bottom = 22;
  const plotW = width - left;
  const plotH = height - bottom;

  const drawn = useMemo(() => {
    if (!drive) return null;
    const series = velocities(drive);
    const values = series.flat().map((s) => s[1]);
    const lo = Math.floor(Math.min(...values) - 0.5);
    const hi = Math.ceil(Math.max(...values) + 0.5);
    const x = (t: number) => left + (t / LENGTH) * plotW;
    const y = (v: number) => plotH - ((v - lo) / (hi - lo)) * plotH;
    const ticks: number[] = [];
    const step = hi - lo > 12 ? 4 : 2;
    for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) ticks.push(v);
    return {
      series,
      x,
      ticks: ticks.map((v) => ({ v, y: y(v) })),
      paths: series.map((s) => linePathOf(s.map(([t, v]) => [x(t), y(v)]))),
    };
  }, [drive, plotW, plotH]);

  useFrame(root, () => {
    if (!drawn) return;
    const t = clock.now();
    const at = drawn.x(t);
    reveal.current?.setAttribute("width", (at - left).toFixed(1));
    head.current?.setAttribute("x1", at.toFixed(1));
    head.current?.setAttribute("x2", at.toFixed(1));
    drawn.series.forEach((s, i) => {
      const el = readings?.current[i];
      if (el) el.textContent = signed(sampleAt(s, t));
    });
  });

  const clip = `plot-${dark ? "d" : "l"}-${width}`;
  return (
    <svg
      ref={root}
      viewBox={`0 0 ${width} ${height}`}
      width={width}
      height={height}
      aria-hidden="true"
      className="overflow-visible"
    >
      <defs>
        <clipPath id={clip}>
          <rect ref={reveal} x={left} y={-4} width={0} height={plotH + 8} />
        </clipPath>
      </defs>
      {drawn?.ticks.map(({ v, y }) => (
        <g key={v}>
          <line x1={left} x2={width} y1={y} y2={y} stroke={look.rule} />
          <text
            x={left - 8}
            y={y + 3.5}
            textAnchor="end"
            fontSize={10.5}
            fill={look.axis}
          >
            {v < 0 ? `−${-v}` : v}
          </text>
        </g>
      ))}
      {[0, 5, 10, 15].map((s) => (
        <text
          key={s}
          x={left + (s / LENGTH) * plotW}
          y={height - 4}
          textAnchor={s === 0 ? "start" : "middle"}
          fontSize={10.5}
          fill={look.axis}
        >
          {s} s
        </text>
      ))}
      {drawn?.paths.map((d, i) => (
        <path
          // biome-ignore lint/suspicious/noArrayIndexKey: one path per series, in order
          key={i}
          d={d}
          fill="none"
          stroke={SERIES[i]}
          strokeWidth={1.6}
          strokeLinejoin="round"
          opacity={0.28}
        />
      ))}
      <g clipPath={`url(#${clip})`}>
        {drawn?.paths.map((d, i) => (
          <path
            // biome-ignore lint/suspicious/noArrayIndexKey: one path per series, in order
            key={i}
            d={d}
            fill="none"
            stroke={SERIES[i]}
            strokeWidth={1.8}
            strokeLinejoin="round"
          />
        ))}
      </g>
      <line
        ref={head}
        x1={left}
        x2={left}
        y1={-4}
        y2={plotH}
        stroke={look.head}
        strokeWidth={1.25}
      />
    </svg>
  );
}
