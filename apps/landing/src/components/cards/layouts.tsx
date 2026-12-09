"use client";

import { clsx } from "clsx";
import { type CSSProperties, type ReactNode, useRef } from "react";
import {
  CELL_RANGE,
  type Completion,
  cellVoltages,
  completeField,
  knobAt,
  panelsOpened,
} from "~/lib/layout-cards";
import { useFrame, useScene } from "~/lib/motion";
import { linePath, window } from "~/lib/signals";
import { Icon } from "../brand/icons";
import { Cursor } from "../cursor";
import {
  FLOATING,
  Floating,
  Kbd,
  LEVEL,
  LevelBadge,
  LiveDot,
  Num,
  SERIES,
  Topic,
} from "./kit";

/* ------------------------------------------------------------------------------------ */
/* Small pieces drawn inside the cards' dashboards.                                      */

/**
 * A dashboard as the app splits one: panels side by side on one floating surface, a
 * hairline between each rather than a box round each.
 */
function Dash({
  className,
  style,
  children,
}: {
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "grid gap-px overflow-hidden rounded-[14px] bg-zinc-100",
        FLOATING,
        className,
      )}
      style={style}
    >
      {children}
    </div>
  );
}

/** A panel of a dashboard: its kind and topic along the top. Empty until `shown`. */
function Tile({
  kind,
  title,
  shown = true,
  className,
  children,
}: {
  kind: string;
  title?: ReactNode;
  shown?: boolean;
  className?: string;
  children?: ReactNode;
}) {
  return (
    <div
      className={clsx("relative min-h-0 overflow-hidden bg-white", className)}
    >
      <div
        className="flex size-full flex-col transition-[opacity,translate] duration-300 ease-out"
        style={{ opacity: shown ? 1 : 0, translate: shown ? "0 0" : "0 4px" }}
      >
        <div className="flex h-8 shrink-0 items-center gap-1.5 px-3 text-[11px]">
          <span className="text-zinc-400">{kind}</span>
          {title && (
            <span className="truncate font-mono tracking-normal text-zinc-700">
              {title}
            </span>
          )}
        </div>
        <div className="relative min-h-0 flex-1">{children}</div>
      </div>
    </div>
  );
}

/** Dashed rules across a plot, the last one solid, as the app's Plot draws them. */
function Rules({
  width,
  height,
  count,
}: {
  width: number;
  height: number;
  count: number;
}) {
  return (
    <>
      {Array.from({ length: count + 1 }, (_, i) => (
        <line
          // biome-ignore lint/suspicious/noArrayIndexKey: the rules never change order
          key={i}
          x1={0}
          x2={width}
          y1={(i * height) / count}
          y2={(i * height) / count}
          className="stroke-zinc-200"
          strokeDasharray={i === count ? undefined : "2 4"}
        />
      ))}
    </>
  );
}

/** A still line of made-up signal `seed`, for the small plots inside a dashboard. */
function Sketch({
  seed,
  colour,
  width,
  height,
  scale = 0.8,
  rules = 3,
}: {
  seed: number;
  colour: string;
  width: number;
  height: number;
  scale?: number;
  rules?: number;
}) {
  const values = window(seed, 12, 90, 0.12, scale);
  return (
    <svg
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      aria-hidden="true"
      className="overflow-visible"
    >
      <Rules width={width} height={height} count={rules} />
      <path
        d={linePath(values, { width, height, min: -1.1, max: 1.1 })}
        fill="none"
        stroke={colour}
        strokeWidth={1.5}
        strokeLinejoin="round"
        strokeLinecap="round"
      />
    </svg>
  );
}

/**
 * A plot that runs as a live one does, its line redrawn on each frame straight into
 * the path, never through React.
 */
function Trace({
  seed,
  colour,
  width,
  height,
  scale = 0.8,
  offset = 0,
  rules = 3,
}: {
  seed: number;
  colour: string;
  width: number;
  height: number;
  scale?: number;
  offset?: number;
  rules?: number;
}) {
  const root = useRef<SVGSVGElement>(null);
  const line = useRef<SVGPathElement>(null);
  const box = { width, height, min: -1.1, max: 1.1 };
  const at = (t: number) =>
    linePath(
      window(seed, t, 140, 0.07, scale).map((v) => v + offset),
      box,
    );
  useFrame(root, (t) => line.current?.setAttribute("d", at(t)));
  return (
    <svg
      ref={root}
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      aria-hidden="true"
      className="overflow-visible"
    >
      <Rules width={width} height={height} count={rules} />
      <path
        ref={line}
        d={at(12)}
        fill="none"
        stroke={colour}
        strokeWidth={1.75}
        strokeLinejoin="round"
        strokeLinecap="round"
      />
    </svg>
  );
}

/** A small piece of a street map with a rover's track across it. */
function MiniMap() {
  return (
    <svg
      viewBox="0 0 220 150"
      preserveAspectRatio="xMidYMid slice"
      className="absolute inset-0 size-full"
      aria-hidden="true"
    >
      <rect width="220" height="150" fill="#1c1c1f" />
      {[
        [10, 8, 58, 40],
        [80, 6, 60, 34],
        [154, 10, 58, 46],
        [8, 92, 48, 50],
        [150, 98, 62, 46],
      ].map(([x, y, w, h]) => (
        <rect
          key={`${x}-${y}`}
          x={x}
          y={y}
          width={w}
          height={h}
          rx={3}
          fill="#26262a"
        />
      ))}
      <rect x="66" y="56" width="74" height="64" rx="6" fill="#1d2a21" />
      {[
        [84, 72],
        [118, 80],
        [96, 104],
      ].map(([cx, cy]) => (
        <circle key={`${cx}-${cy}`} cx={cx} cy={cy} r={7} fill="#26392b" />
      ))}
      <g stroke="#34343a" strokeWidth="7" strokeLinecap="round" fill="none">
        <path d="M-4 50 L224 46" />
        <path d="M-4 128 L224 124" />
        <path d="M148 -4 L144 154" />
        <path d="M62 -4 L60 154" />
      </g>
      <path
        d="M30 128 C 60 126, 62 100, 66 86 S 110 54, 132 62 S 142 98, 168 96"
        fill="none"
        stroke={SERIES[0]}
        strokeWidth="2.25"
        strokeLinecap="round"
      />
      <circle
        cx="168"
        cy="96"
        r="4.5"
        fill={SERIES[0]}
        stroke="#1c1c1f"
        strokeWidth="2"
      />
    </svg>
  );
}

const LOG_ROWS: [string, keyof typeof LEVEL, string][] = [
  ["01:53:29.000", "info", "Waypoint 2 reached in 41.2 s"],
  ["01:53:34.200", "warn", "GNSS fix lost: 3 satellites"],
  ["01:53:37.800", "info", "GNSS fix recovered: 12 satellites"],
  ["01:53:43.400", "warn", "Replanning: obstacle 1.8 m ahead"],
  ["01:53:44.100", "info", "New path found, 4.6 m longer"],
  ["01:53:51.000", "error", "Left wheel current 18.2 A over its 15.0 A limit"],
  ["01:53:51.100", "warn", "Speed limited to 0.8 m/s for 5 s"],
  ["01:53:56.200", "info", "Left wheel current back to 6.1 A"],
  ["01:54:00.500", "debug", "Exposure 6.5 ms, gain 1.2"],
  ["01:54:05.000", "info", "Waypoint 3 reached in 36.0 s"],
];

/** Rows of a log, each level in its own colour. */
function LogRows({ rows, wide = false }: { rows: number; wide?: boolean }) {
  return (
    <ul className="flex flex-col">
      {LOG_ROWS.slice(0, rows).map(([time, level, text]) => (
        <li
          key={time}
          className={clsx(
            "flex h-[26px] items-center gap-2.5 px-3 text-[10.5px]",
            LEVEL[level].row,
          )}
        >
          {wide && <Num className="shrink-0 text-zinc-400">{time}</Num>}
          <LevelBadge level={level} />
          <span className={clsx("truncate", LEVEL[level].message)}>{text}</span>
        </li>
      ))}
    </ul>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Import a layout.                                                                     */

/**
 * The layout file's lines, as Foxglove writes them, each panel's line naming which of
 * the dashboard's panels it opens.
 */
const LAYOUT_LINES: { indent: number; text: string; panel?: number }[] = [
  { indent: 0, text: "{" },
  { indent: 1, text: '"configById": {' },
  { indent: 2, text: '"map!4x1": { "topic": "/gps/fix" },', panel: 0 },
  { indent: 2, text: '"Plot!7ab": { "paths": [ … ] },', panel: 1 },
  { indent: 2, text: '"BatteryHealth.Panel!9c": { "cells": 6 },', panel: 2 },
  { indent: 2, text: '"RosOut!2e": { "minLogLevel": 1 }', panel: 3 },
  { indent: 1, text: "}," },
  { indent: 1, text: '"globalVariables": { "cell": 3 }, "layout": { … }' },
  { indent: 0, text: "}" },
];

const LAYOUT_PANELS = 4;

/** A panel's line of the file: its id lit once its panel has opened. */
function LayoutLine({ text, lit }: { text: string; lit: boolean }) {
  const end = text.indexOf('":');
  if (end < 0) return <>{text}</>;
  return (
    <>
      <span
        className={clsx(
          "transition-colors duration-300",
          lit ? "text-indigo-600" : "text-zinc-400",
        )}
      >
        {text.slice(0, end + 1)}
      </span>
      <span
        className={clsx(
          "transition-colors duration-300",
          lit ? "text-zinc-600" : "text-zinc-400",
        )}
      >
        {text.slice(end + 1)}
      </span>
    </>
  );
}

/**
 * A Foxglove layout file read into a dashboard: each panel's line lights as its panel
 * opens, and the one not drawn yet opens as a place that says so, its settings kept.
 */
export function ImportCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1000, 480, 480, 480, 480, 4200]);
  const opened = panelsOpened(step, LAYOUT_PANELS);
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex items-center gap-2 text-[12.5px]">
        <Topic className="text-[12.5px] text-zinc-900">rover-layout.json</Topic>
        <span className="text-zinc-400">Layout file</span>
        <span className="ml-auto text-zinc-400">
          <Num className="text-zinc-600">{opened}</Num> of{" "}
          <Num className="text-zinc-600">{LAYOUT_PANELS}</Num> panels
        </span>
      </div>

      <pre className="absolute top-[72px] left-7 font-mono text-[11.5px] leading-5 tracking-normal text-zinc-400">
        {LAYOUT_LINES.map((line) => (
          <div key={line.text} style={{ paddingLeft: `${line.indent * 2}ch` }}>
            {line.panel === undefined ? (
              line.text
            ) : (
              <LayoutLine text={line.text} lit={line.panel < opened} />
            )}
          </div>
        ))}
      </pre>

      <Dash
        className="fade-b-soft absolute top-[256px] left-[140px] h-[400px] w-[440px] grid-cols-[1.3fr_1fr] grid-rows-2"
        style={{ gridTemplateAreas: '"map battery" "plot log"' }}
      >
        <Tile
          kind="Map"
          title="/gps/fix"
          shown={opened > 0}
          className="[grid-area:map]"
        >
          <MiniMap />
        </Tile>
        <Tile
          kind="Plot"
          title="/wheels/speed.left +1"
          shown={opened > 1}
          className="[grid-area:plot]"
        >
          <svg
            viewBox="0 0 240 120"
            preserveAspectRatio="none"
            className="absolute inset-x-3 top-1 bottom-4 h-[calc(100%-20px)] w-[calc(100%-24px)] overflow-visible"
            aria-hidden="true"
          >
            <Rules width={240} height={120} count={3} />
            {[3, 5].map((seed, i) => (
              <path
                key={seed}
                d={linePath(window(seed, 12, 80, 0.12, 0.55), {
                  width: 240,
                  height: 120,
                  min: -1.1,
                  max: 1.1,
                })}
                fill="none"
                stroke={SERIES[i]}
                strokeWidth={1.5}
                vectorEffect="non-scaling-stroke"
              />
            ))}
          </svg>
        </Tile>
        <Tile
          kind="BatteryHealth"
          shown={opened > 2}
          className="[grid-area:battery]"
        >
          <div className="absolute inset-0 bg-[repeating-linear-gradient(135deg,rgb(255_255_255/0.035)_0_1px,transparent_1px_7px)]" />
          <div className="relative flex h-full flex-col justify-center px-3 pb-6">
            <Topic className="text-[11px] text-zinc-600">
              BatteryHealth.Panel
            </Topic>
            <span className="mt-1.5 text-[11px] leading-snug text-pretty text-zinc-400">
              Not drawn yet. Its settings are kept and saved back.
            </span>
          </div>
        </Tile>
        <Tile
          kind="Log"
          title="/rosout"
          shown={opened > 3}
          className="[grid-area:log]"
        >
          <LogRows rows={6} />
        </Tile>
      </Dash>
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Message paths.                                                                       */

const BATTERY: Completion[] = [
  { field: "voltage", type: "float64" },
  { field: "current", type: "float64" },
  { field: "percentage", type: "float64" },
  { field: "cells", type: "float64[]" },
];

/** What is typed at each step, and which completion is under the keyboard. */
const PATH_STEPS: { typed: string; chosen?: number }[] = [
  { typed: "/" },
  { typed: "/bat" },
  { typed: "/battery" },
  { typed: "/battery.", chosen: 0 },
  { typed: "/battery.", chosen: 1 },
  { typed: "/battery.", chosen: 2 },
  { typed: "/battery.percentage" },
];

/** The battery plot's box, its values in percent, and where its scale is marked. */
const CHARGE = { width: 500, height: 250, top: 236 } as const;
const CHARGE_RANGE = { min: 64, max: 80 } as const;
const CHARGE_TICKS = [80, 76, 72, 68, 64] as const;
const CHARGE_VALUES = window(9, 12, 90, 0.12, 0.5).map((v) => 72 + v * 6);

/**
 * A Plot's message path completed against the schema as it is typed, and the series
 * drawn in once the path names a number.
 */
export function PathsCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [350, 350, 450, 1100, 600, 900, 3600]);
  const current = PATH_STEPS[step] ?? { typed: "/battery.percentage" };
  const offered =
    current.chosen === undefined ? [] : completeField(current.typed, BATTERY);
  const done = step === PATH_STEPS.length - 1;
  const box = { ...CHARGE, ...CHARGE_RANGE };
  const y = (v: number) =>
    CHARGE.height -
    ((v - CHARGE_RANGE.min) / (CHARGE_RANGE.max - CHARGE_RANGE.min)) *
      CHARGE.height;
  const latest = CHARGE_VALUES.at(-1) ?? 0;
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 left-7 flex items-center gap-2 text-[12.5px]">
        <span className="text-zinc-400">Plot</span>
        <span className="text-zinc-700">Message path</span>
      </div>

      <div className="absolute top-[60px] right-7 left-7 flex h-12 items-center rounded-[12px] bg-white px-4 shadow-[0_8px_24px_rgb(0_0_0/0.35)] ring-1 ring-indigo-500/45">
        <span
          className="mr-3 size-2 shrink-0 rounded-full"
          style={{ background: SERIES[1] }}
        />
        <Topic className="text-[15px] text-zinc-900">{current.typed}</Topic>
        <span className="caret ml-px h-5 w-px bg-indigo-600" />
        <span
          className="ml-auto flex items-center gap-1.5 font-mono text-[11.5px] tracking-normal text-zinc-400 transition-opacity duration-200"
          style={{ opacity: done ? 1 : 0 }}
        >
          <Icon name="check" className="size-3.5" />
          float64
        </span>
      </div>

      <div
        className="absolute top-[136px] left-7 transition-opacity duration-300"
        style={{ opacity: done ? 1 : 0 }}
      >
        <Topic className="text-[11.5px] text-zinc-500">
          /battery.percentage
        </Topic>
        <div className="mt-1 flex items-baseline gap-1">
          <Num className="text-[34px] leading-none tracking-[-0.03em] text-zinc-900">
            {latest.toFixed(1)}
          </Num>
          <span className="text-[13px] text-zinc-400">%</span>
        </div>
      </div>

      <svg
        width={560}
        height={CHARGE.height + 12}
        className="fade-l absolute left-0 block overflow-visible"
        style={{ top: CHARGE.top - 6 }}
        aria-hidden="true"
      >
        <g transform="translate(0 6)">
          {CHARGE_TICKS.map((tick, i) => (
            <line
              key={tick}
              x1={0}
              x2={CHARGE.width}
              y1={y(tick)}
              y2={y(tick)}
              className="stroke-zinc-200"
              strokeDasharray={
                i === CHARGE_TICKS.length - 1 ? undefined : "2 5"
              }
            />
          ))}
          <path
            d={linePath(CHARGE_VALUES, box)}
            fill="none"
            stroke={SERIES[1]}
            strokeWidth={2}
            strokeLinejoin="round"
            strokeLinecap="round"
            pathLength={1}
            strokeDasharray={1}
            strokeDashoffset={done ? 0 : 1}
            style={{
              transition: done
                ? "stroke-dashoffset 1200ms var(--ease-out)"
                : "none",
            }}
          />
          <g
            transform={`translate(${CHARGE.width} ${y(latest)})`}
            className="transition-opacity duration-300"
            style={{
              opacity: done ? 1 : 0,
              transitionDelay: done ? "1000ms" : "0ms",
            }}
          >
            <circle r={9} fill={SERIES[1]} opacity={0.18} />
            <circle
              r={3.5}
              className="fill-zinc-950"
              stroke={SERIES[1]}
              strokeWidth={2}
            />
          </g>
          {CHARGE_TICKS.map((tick) => (
            <text
              key={tick}
              x={CHARGE.width + 14}
              y={y(tick)}
              dy="0.35em"
              className="fill-zinc-400 text-[10.5px]"
            >
              {tick}
            </text>
          ))}
        </g>
      </svg>

      {offered.length > 0 && (
        <Floating className="absolute top-[118px] left-[62px] w-[300px] p-1.5">
          {offered.map((option, i) => (
            <div
              key={option.field}
              className={clsx(
                "flex h-9 items-center justify-between rounded-[8px] px-3",
                i === current.chosen && "bg-zinc-200",
              )}
            >
              <Topic className="text-[12.5px] text-zinc-900">
                {option.field}
              </Topic>
              <span className="font-mono text-[11.5px] tracking-normal text-zinc-400">
                {option.type}
              </span>
            </div>
          ))}
          <div className="mt-1.5 flex h-8 items-center gap-1.5 border-t border-zinc-200 px-3 pt-1.5 text-[11px] text-zinc-400">
            <Kbd>↑</Kbd>
            <Kbd>↓</Kbd> to choose, <Kbd>Tab</Kbd> to complete
          </div>
        </Floating>
      )}
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* User scripts.                                                                        */

const K = ({ children }: { children: ReactNode }) => (
  <span className="text-violet-600">{children}</span>
);
const S = ({ children }: { children: ReactNode }) => (
  <span className="text-emerald-700">{children}</span>
);
const T = ({ children }: { children: ReactNode }) => (
  <span className="text-sky-700">{children}</span>
);
const C = ({ children }: { children: ReactNode }) => (
  <span className="text-zinc-400">{children}</span>
);

const SCRIPT: ReactNode[] = [
  <>
    <K>import</K> {"{ Input }"} <K>from</K> <S>"./types"</S>
    {";"}
  </>,
  "",
  <>
    <K>type</K> <T>WheelSpeeds</T> = {"{ left: "}
    <T>number</T>; right: <T>number</T>
    {" };"}
  </>,
  "",
  <>
    <K>export const</K> inputs = [<S>"/wheels/speed"</S>];
  </>,
  <>
    <K>export const</K> output = <S>"/studio_script/wheel_slip"</S>
    {";"}
  </>,
  "",
  <C key="c">{"// How much faster the right wheel turns than the left"}</C>,
  <>
    <K>export default function</K> script(
  </>,
  <>
    {"  "}event: <T>Input</T>
    {"<"}
    <S>"/wheels/speed"</S>
    {">"},
  </>,
  <>
    ): {"{ slip: "}
    <T>number</T>
    {" } {"}
  </>,
  <>
    {"  "}
    <K>const</K> {"{ left, right }"} = event.message <K>as</K>{" "}
    <T>WheelSpeeds</T>
    {";"}
  </>,
  <>
    {"  "}
    <K>return</K> {"{ slip: right - left };"}
  </>,
  "}",
];

/** The script's line that makes what it publishes. */
const RETURN_LINE = 12;

/**
 * A user script in TypeScript, set straight on the ground as an editor shows it, and
 * the topic it publishes floating over it, plotted like any other.
 */
export function ScriptsCard() {
  return (
    <div className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex items-center gap-2 text-[12.5px]">
        <span className="text-zinc-400">User Scripts</span>
        <span className="text-zinc-900">Wheel slip</span>
        <span className="ml-auto flex items-center gap-3 text-zinc-400">
          <span className="flex items-center gap-1.5 text-indigo-600">
            <LiveDot />
            Running
          </span>
          <span>
            <Num className="text-zinc-600">18.6</Num> µs/msg
          </span>
        </span>
      </div>

      <ol className="absolute top-[66px] right-0 left-0 font-mono text-[12px] leading-[21px] tracking-normal text-zinc-800">
        {SCRIPT.map((line, i) => (
          <li
            // biome-ignore lint/suspicious/noArrayIndexKey: the script's lines keep their order
            key={i}
            className={clsx(
              "flex pr-7 pl-7 whitespace-pre",
              i === RETURN_LINE && "bg-indigo-50",
            )}
          >
            <span
              className={clsx(
                "mr-4 w-5 shrink-0 text-right tabular-nums",
                i === RETURN_LINE ? "text-indigo-600" : "text-zinc-300",
              )}
            >
              {i + 1}
            </span>
            <span>{line}</span>
          </li>
        ))}
      </ol>

      <Floating className="absolute top-[392px] left-[100px] h-[200px] w-[500px] overflow-hidden">
        <div className="flex h-10 items-center gap-2 px-4 text-[11.5px]">
          <span className="text-zinc-400">Plot</span>
          <Topic className="text-[11.5px]">
            /studio_script/wheel_slip.slip
          </Topic>
        </div>
        <div className="px-4 pt-2">
          <Trace
            seed={14}
            colour={SERIES[4]}
            width={420}
            height={96}
            scale={0.45}
            offset={0.1}
            rules={2}
          />
        </div>
      </Floating>
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Variables.                                                                           */

const CELLS = 6;
const CELL_SAMPLES = 72;
const CELL_PLOT = { width: 500, height: 260, top: 150 } as const;
const CELL_TICKS = [4.08, 4.0, 3.92, 3.84] as const;

/** The slider's bar, along the card's foot, and its track inside it. */
const SLIDER = { left: 28, width: 504, top: 476, height: 56 } as const;
const SLIDER_TRACK = { left: 76, width: 376 } as const;
const SLIDER_MAX = 5;

/** The value the slider takes at each step of the scene. */
const CELL_STEPS = [3, 1, 4, 2] as const;

/** A variable set by a slider, and the plot whose path names it following. */
export function VariablesCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1900, 1900, 1900, 1900], 0);
  const cell = CELL_STEPS[step] ?? 3;
  const box = {
    width: CELL_PLOT.width,
    height: CELL_PLOT.height,
    ...CELL_RANGE,
  };
  const lines = Array.from({ length: CELLS }, (_, c) =>
    linePath(cellVoltages(c, CELL_SAMPLES), box),
  );
  const latest = cellVoltages(cell, CELL_SAMPLES).at(-1) ?? 0;
  const y = (v: number) =>
    CELL_PLOT.height -
    ((v - CELL_RANGE.min) / (CELL_RANGE.max - CELL_RANGE.min)) *
      CELL_PLOT.height;
  const knob = knobAt(cell, SLIDER_MAX, SLIDER_TRACK);
  const move = "700ms var(--ease-in-out)";
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex items-center gap-2 text-[12.5px]">
        <span className="text-zinc-400">Plot</span>
        <Topic className="text-[12.5px]">
          /battery.cells[
          <span className="rounded-[5px] bg-indigo-50 px-1 text-indigo-700">
            $cell
          </span>
          ]
        </Topic>
      </div>

      <div className="absolute top-[64px] left-7">
        <Topic className="text-[11.5px] text-zinc-500">
          /battery.cells[<Num className="text-zinc-900">{cell}</Num>]
        </Topic>
        <div className="mt-1 flex items-baseline gap-1">
          <Num className="text-[34px] leading-none tracking-[-0.03em] text-zinc-900">
            {latest.toFixed(3)}
          </Num>
          <span className="text-[13px] text-zinc-400">V</span>
        </div>
      </div>

      <svg
        width={560}
        height={CELL_PLOT.height + 12}
        className="fade-l absolute left-0 block overflow-visible"
        style={{ top: CELL_PLOT.top - 6 }}
        aria-hidden="true"
      >
        <g transform="translate(0 6)">
          {CELL_TICKS.map((tick) => (
            <line
              key={tick}
              x1={0}
              x2={CELL_PLOT.width}
              y1={y(tick)}
              y2={y(tick)}
              strokeDasharray="2 5"
              className="stroke-zinc-200"
            />
          ))}
          {lines.map((d, c) => (
            <path
              // biome-ignore lint/suspicious/noArrayIndexKey: a cell's line is the cell's
              key={c}
              d={d}
              fill="none"
              className="stroke-zinc-300"
              strokeWidth={1}
              strokeLinejoin="round"
            />
          ))}
          <path
            d={lines[cell]}
            fill="none"
            stroke={SERIES[0]}
            strokeWidth={2}
            strokeLinejoin="round"
          />
          <g
            style={{
              transform: `translate(${CELL_PLOT.width}px, ${y(latest)}px)`,
              transition: `transform ${move}`,
            }}
          >
            <circle r={9} fill={SERIES[0]} opacity={0.18} />
            <circle
              r={3.5}
              className="fill-zinc-950"
              stroke={SERIES[0]}
              strokeWidth={2}
            />
          </g>
          {CELL_TICKS.map((tick) => (
            <text
              key={tick}
              x={CELL_PLOT.width + 14}
              y={y(tick)}
              dy="0.35em"
              className="fill-zinc-400 text-[10.5px]"
            >
              {tick.toFixed(2)}
            </text>
          ))}
        </g>
      </svg>

      <div
        className="glass absolute rounded-full"
        style={{
          left: SLIDER.left,
          top: SLIDER.top,
          width: SLIDER.width,
          height: SLIDER.height,
        }}
      >
        <Topic className="absolute top-1/2 left-5 -translate-y-1/2 text-[12.5px] text-zinc-500">
          $cell
        </Topic>
        <div
          className="absolute top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-200"
          style={{ left: SLIDER_TRACK.left, width: SLIDER_TRACK.width }}
        />
        <div
          className="absolute top-1/2 h-1 -translate-y-1/2 rounded-full bg-indigo-500"
          style={{
            left: SLIDER_TRACK.left,
            width: knob - SLIDER_TRACK.left,
            transition: `width ${move}`,
          }}
        />
        <span
          className="absolute top-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full bg-zinc-900 shadow-[0_1px_4px_rgb(0_0_0/0.5)]"
          style={{ left: knob, transition: `left ${move}` }}
        />
        <Num className="absolute top-1/2 right-6 -translate-y-1/2 text-[15px] text-zinc-900">
          {cell}
        </Num>
      </div>
      <Cursor
        x={SLIDER.left + knob}
        y={SLIDER.top + SLIDER.height / 2}
        pressed
      />
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Tabs and splits.                                                                     */

const TABS = ["Drive", "Power", "Log"] as const;
const TAB_W = 74;

/** The dashboard under the tabs: larger than the card, cut by its right and foot. */
const TAB_DASH = "fade-b-soft absolute top-[104px] left-7 h-[500px] w-[572px]";

/** What each tab of the Tab panel holds: a split of its own. */
function TabContent({ tab }: { tab: (typeof TABS)[number] }) {
  if (tab === "Drive") {
    return (
      <Dash className={clsx(TAB_DASH, "swap-in grid-rows-2")}>
        <Tile kind="Plot" title="/wheels/speed.left">
          <div className="px-3 pt-2">
            <Trace seed={3} colour={SERIES[0]} width={500} height={170} />
          </div>
        </Tile>
        <Tile kind="Plot" title="/wheels/speed.right">
          <div className="px-3 pt-2">
            <Trace seed={5} colour={SERIES[1]} width={500} height={170} />
          </div>
        </Tile>
      </Dash>
    );
  }
  if (tab === "Power") {
    return (
      <Dash
        className={clsx(TAB_DASH, "swap-in grid-cols-[1fr_1.5fr] grid-rows-2")}
      >
        <Tile kind="Gauge" title="/battery.percentage" className="row-span-2">
          <Gauge value={73.9} />
        </Tile>
        <Tile kind="Plot" title="/battery.voltage">
          <div className="px-3 pt-2">
            <Sketch
              seed={21}
              colour={SERIES[2]}
              width={300}
              height={170}
              scale={0.4}
              rules={2}
            />
          </div>
        </Tile>
        <Tile kind="Table" title="/battery">
          <div className="grid grid-cols-3 gap-y-1.5 px-3 pt-2 text-[11px]">
            {["voltage", "current", "percentage"].map((name) => (
              <span key={name} className="text-zinc-400">
                {name}
              </span>
            ))}
            {["23.864", "18.2", "73.9"].map((value) => (
              <Num key={value} className="text-zinc-900">
                {value}
              </Num>
            ))}
          </div>
        </Tile>
      </Dash>
    );
  }
  return (
    <Dash className={clsx(TAB_DASH, "swap-in")}>
      <Tile kind="Log" title="/rosout">
        <LogRows rows={LOG_ROWS.length} wide />
      </Tile>
    </Dash>
  );
}

/** A gauge's arc, the needle at `value` of 100. */
function Gauge({ value }: { value: number }) {
  const a = Math.PI * (1 - value / 100);
  const needle = [80 + 46 * Math.cos(a), 86 - 46 * Math.sin(a)];
  return (
    <svg
      viewBox="0 0 160 160"
      className="absolute inset-x-0 top-6 w-full"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="gauge-arc" x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stopColor="#ef4444" />
          <stop offset="0.5" stopColor="#f59e0b" />
          <stop offset="1" stopColor="#22c55e" />
        </linearGradient>
      </defs>
      <path
        d="M24 86 A56 56 0 0 1 136 86"
        fill="none"
        stroke="url(#gauge-arc)"
        strokeWidth="10"
        strokeLinecap="round"
      />
      <line
        x1="80"
        y1="86"
        x2={needle[0]}
        y2={needle[1]}
        className="stroke-zinc-900"
        strokeWidth="2.5"
        strokeLinecap="round"
      />
      <circle cx="80" cy="86" r="4" className="fill-zinc-900" />
      <text
        x="80"
        y="116"
        textAnchor="middle"
        className="fill-zinc-900 font-mono text-[15px]"
      >
        {value.toFixed(1)}
        <tspan className="fill-zinc-400 text-[10px]"> %</tspan>
      </text>
    </svg>
  );
}

/** A Tab panel of named tabs, each holding a split of its own panels. */
export function TabsCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [2600, 2600, 2600], 0);
  const tab = TABS[step] ?? "Drive";
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 left-7 flex items-center gap-2 text-[12.5px]">
        <span className="text-zinc-400">Tab</span>
        <span className="text-zinc-900">Rover</span>
      </div>
      <div className="absolute top-[58px] left-7 isolate flex h-8 items-center rounded-full bg-zinc-100 p-[3px]">
        <span
          className="absolute inset-y-[3px] -z-10 rounded-full bg-zinc-200 shadow-[0_1px_2px_rgb(0_0_0/0.3)] transition-[left] duration-300 ease-[var(--ease-out)]"
          style={{ left: 3 + step * TAB_W, width: TAB_W }}
        />
        {TABS.map((name) => (
          <span
            key={name}
            className={clsx(
              "flex h-full items-center justify-center text-[12px] transition-colors duration-200",
              name === tab ? "font-medium text-zinc-900" : "text-zinc-500",
            )}
            style={{ width: TAB_W }}
          >
            {name}
          </span>
        ))}
      </div>
      <TabContent key={tab} tab={tab} />
      <Cursor x={28 + 3 + step * TAB_W + TAB_W / 2} y={74} pressed />
    </div>
  );
}
