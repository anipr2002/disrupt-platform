"use client";

import { clsx } from "clsx";
import {
  type CSSProperties,
  type ReactNode,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { CameraVideo } from "~/components/drive/camera";
import { RecordingClock, useClock } from "~/components/drive/clock";
import { useDrive } from "~/components/drive/data";
import { DriveScene } from "~/components/drive/scene";
import { clock as clockText, indexAt } from "~/lib/drive";
import { along, distanceText, offset, type Point, scaleBar } from "~/lib/map";
import { useFrame, useScene } from "~/lib/motion";
import {
  clockSeconds,
  dealRows,
  keyColumns,
  logPace,
  logWindow,
  PANEL_NAMES,
} from "~/lib/panels";
import { linePath, wave } from "~/lib/signals";
import {
  Field,
  FLOATING,
  LEVEL,
  type Level,
  LevelBadge,
  LiveDot,
  Num,
  SERIES,
  Topic,
} from "./kit";

/* ------------------------------------------------------------------ Plot */

/** Where the plot's lines are drawn, in the card's pixels: the card's width, less the scale. */
const PLOT = { width: 500, height: 290, top: 168 } as const;
/** Room above the plot for the top tick label, which a mask at the edge would cut. */
const PLOT_PAD = 12;
const PLOT_RANGE = { min: 1.8, max: 3.0 } as const;
const PLOT_SECONDS = 10;
const PLOT_SAMPLES = 200;

/** The two wheels: the right one turning a little behind the left, as on a curve. */
const WHEELS = [
  { path: "/wheels/speed.left", seed: 1, lag: 0 },
  { path: "/wheels/speed.right", seed: 1, lag: 0.45 },
] as const;

/** A wheel's speed in m/s at `t` seconds: about 2.4, swinging with the drive. */
function wheelSpeed(seed: number, t: number): number {
  return 2.4 + 0.36 * wave(seed, t * 0.8) + 0.04 * wave(seed + 5, t * 3.1);
}

function wheelSeries(seed: number, t: number): number[] {
  const dt = PLOT_SECONDS / PLOT_SAMPLES;
  return Array.from({ length: PLOT_SAMPLES }, (_, i) =>
    wheelSpeed(seed, t - (PLOT_SAMPLES - 1 - i) * dt),
  );
}

function plotY(value: number): number {
  const { min, max } = PLOT_RANGE;
  const clamped = Math.min(max, Math.max(min, value));
  return PLOT.height - ((clamped - min) / (max - min)) * PLOT.height;
}

/**
 * Plot: both wheels' latest readings large, and their last ten seconds across the
 * card, the newest at the right with the scale beside it and the oldest fading out at
 * the left. Drawn straight into the paths on each frame.
 */
export function PlotCard() {
  const root = useRef<SVGSVGElement>(null);
  const lines = useRef<(SVGPathElement | null)[]>([]);
  const heads = useRef<(SVGGElement | null)[]>([]);
  const readings = useRef<(HTMLSpanElement | null)[]>([]);
  const box = { width: PLOT.width, height: PLOT.height, ...PLOT_RANGE };

  useFrame(root, (now) => {
    WHEELS.forEach((wheel, i) => {
      const t = now - wheel.lag;
      const values = wheelSeries(wheel.seed, t);
      lines.current[i]?.setAttribute("d", linePath(values, box));
      const last = values[values.length - 1] ?? 0;
      heads.current[i]?.setAttribute(
        "transform",
        `translate(${PLOT.width} ${plotY(last).toFixed(1)})`,
      );
      const reading = readings.current[i];
      if (reading) reading.textContent = last.toFixed(3);
    });
  });

  const ticks = [3.0, 2.6, 2.2, 1.8];
  const times = ["−10 s", "−7.5 s", "−5 s", "−2.5 s", "0 s"];
  return (
    <div className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7">
        <div className="flex items-center gap-2 text-[12.5px]">
          <span className="text-zinc-400">Plot</span>
          <Topic className="text-[12px]">/wheels/speed</Topic>
          <span className="ml-auto flex items-center gap-1.5 text-zinc-400">
            <LiveDot /> Live
          </span>
        </div>
        <div className="mt-5 grid grid-cols-2 gap-6">
          {WHEELS.map((wheel, i) => (
            <div key={wheel.path}>
              <span className="flex items-center gap-2">
                <span
                  className="h-[3px] w-3.5 shrink-0 rounded-full"
                  style={{ background: SERIES[i] }}
                />
                <Topic className="truncate text-[11.5px] text-zinc-500">
                  {wheel.path}
                </Topic>
              </span>
              <span className="mt-2 flex items-baseline gap-1.5 leading-none">
                <Num className="text-[34px] font-medium tracking-[-0.03em] text-zinc-900">
                  <span
                    ref={(el) => {
                      readings.current[i] = el;
                    }}
                  >
                    {wheelSpeed(wheel.seed, 12 - wheel.lag).toFixed(3)}
                  </span>
                </Num>
                <span className="text-[13px] text-zinc-400">m/s</span>
              </span>
            </div>
          ))}
        </div>
      </div>

      <svg
        ref={root}
        width={560}
        height={PLOT.height + 40 + PLOT_PAD}
        className="fade-l absolute left-0 block overflow-visible"
        style={{ top: PLOT.top - PLOT_PAD }}
        aria-hidden="true"
      >
        {/* The mask ends at the svg's edge, so the top tick's label needs room above the plot. */}
        <g transform={`translate(0 ${PLOT_PAD})`}>
          <g>
            {ticks.map((tick) => (
              <line
                key={tick}
                x1={0}
                x2={PLOT.width}
                y1={plotY(tick)}
                y2={plotY(tick)}
                strokeDasharray="2 5"
                className="stroke-zinc-200"
              />
            ))}
            {WHEELS.map((wheel, i) => (
              <path
                key={wheel.path}
                ref={(el) => {
                  lines.current[i] = el;
                }}
                d={linePath(wheelSeries(wheel.seed, 12 - wheel.lag), box)}
                fill="none"
                stroke={SERIES[i]}
                strokeWidth={2}
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            ))}
            {times.map((time, i) => (
              <text
                key={time}
                x={(i / (times.length - 1)) * PLOT.width}
                y={PLOT.height + 26}
                textAnchor={i === times.length - 1 ? "end" : "middle"}
                className="fill-zinc-400 text-[10.5px]"
              >
                {time}
              </text>
            ))}
          </g>
          {ticks.map((tick) => (
            <text
              key={tick}
              x={PLOT.width + 14}
              y={plotY(tick)}
              dy="0.35em"
              className="fill-zinc-400 text-[10.5px]"
            >
              {tick.toFixed(1)}
            </text>
          ))}
          {WHEELS.map((wheel, i) => (
            <g
              key={wheel.path}
              ref={(el) => {
                heads.current[i] = el;
              }}
              transform={`translate(${PLOT.width} ${plotY(wheelSpeed(wheel.seed, 12 - wheel.lag))})`}
            >
              <circle r={9} fill={SERIES[i]} opacity={0.18} />
              <circle
                r={3.5}
                className="fill-zinc-950"
                stroke={SERIES[i]}
                strokeWidth={2}
              />
            </g>
          ))}
        </g>
      </svg>
    </div>
  );
}

/* -------------------------------------------------------------------- 3D */

const SCENE_TOPICS: [string, string, string][] = [
  [
    "/LIDAR_TOP",
    "PointCloud",
    "linear-gradient(90deg,#3b82f6,#22c55e,#eab308,#ef4444)",
  ],
  ["/markers/annotations", "SceneUpdate", "#ffa600"],
  ["/semantic_map", "SceneUpdate", "#33a02c"],
];

/**
 * 3D: the recording's lidar placed in the map and following the car, the objects it
 * annotates as their boxes and the semantic map's lanes, filling the card and fading
 * into it at the edges, with what it shows floating over it.
 */
export function ThreeDCard() {
  return (
    <RecordingClock>
      <div className="absolute inset-0">
        <div className="fade-vignette absolute -inset-6">
          <DriveScene
            theme="dark"
            view={{ back: 15, rise: 10, ahead: 14, swing: 0.55, fov: 1.05 }}
            className="absolute inset-0"
          />
        </div>
        <div className="absolute top-7 right-7 left-7 flex items-center justify-between gap-2 text-[12px]">
          <span className="glass flex h-8 items-center gap-2 rounded-full px-3.5">
            <span className="text-zinc-400">3D</span>
            <Topic className="text-[11.5px]">/LIDAR_TOP +3</Topic>
          </span>
          <span className="glass flex h-8 items-center gap-1.5 rounded-full px-3.5 text-zinc-400">
            Following <Topic className="text-[11.5px]">base_link</Topic> in{" "}
            <Topic className="text-[11.5px]">map</Topic>
          </span>
        </div>
        <div className="glass absolute bottom-7 left-7 flex flex-col gap-1.5 rounded-[14px] px-3.5 py-3 text-[11.5px]">
          {SCENE_TOPICS.map(([topic, kind, swatch]) => (
            <span key={topic} className="flex items-center gap-2">
              <span
                className="h-1.5 w-3.5 rounded-full"
                style={{ background: swatch }}
              />
              <Topic className="text-[11.5px]">{topic}</Topic>
              <span className="text-zinc-400">{kind}</span>
            </span>
          ))}
        </div>
      </div>
    </RecordingClock>
  );
}

/* ----------------------------------------------------------------- Image */

/** The ring cameras' pictures are 2048 × 1550 at the sides (and 1550 × 2048 ahead). */
const LANDSCAPE = "2048 / 1550";

/** The large picture, in the card's pixels, and the column of smaller ones beside it. */
const IMAGE = { height: 504, side: 214, gap: 14 } as const;

/**
 * Image: the car's front camera decoded from H.264 at its own shape, in front, with
 * its size, codec and time over it; three more of its cameras beside it, running off
 * the card's edge.
 */
/**
 * A picture's edge: white at a tenth, drawn over it so it stays the same on any
 * frame. Pure white, not the stage's `white`, which is the panel's grey.
 */
const OUTLINE =
  "after:pointer-events-none after:absolute after:inset-0 after:rounded-[inherit] after:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.1)]";

export function ImageCard() {
  const video = useRef<HTMLVideoElement>(null);
  const main = (IMAGE.height * 1550) / 2048;
  return (
    <RecordingClock video={video}>
      <div className="absolute inset-0">
        <div
          className={clsx(
            "absolute top-7 left-7 overflow-hidden rounded-[18px] bg-white",
            OUTLINE,
            FLOATING,
          )}
          style={{ width: main, height: IMAGE.height }}
        >
          <CameraVideo
            name="ring_front_center"
            videoRef={video}
            className="!outline-0"
          />
          <span className="glass absolute top-2 left-2 flex h-7 items-center gap-1.5 rounded-[10px] px-2.5 text-[11.5px]">
            <span className="text-zinc-400">Image</span>
            <Topic className="text-[11px]">ring_front_center</Topic>
          </span>
          <ImageDetails />
        </div>
        <div
          className="fade-r absolute top-7 bottom-7 flex flex-col justify-between"
          style={{ left: 28 + main + IMAGE.gap, width: IMAGE.side }}
        >
          {["ring_front_left", "ring_front_right", "ring_side_left"].map(
            (camera) => (
              <div key={camera}>
                <Topic className="mb-1.5 block text-[11px] text-zinc-500">
                  {camera}
                </Topic>
                <div
                  className={clsx(
                    "relative overflow-hidden rounded-[12px]",
                    OUTLINE,
                  )}
                  style={{ aspectRatio: LANDSCAPE }}
                >
                  <CameraVideo name={camera} className="!outline-0" />
                </div>
              </div>
            ),
          )}
        </div>
      </div>
    </RecordingClock>
  );
}

/** The picture's size, codec and time, the time following the playhead. */
function ImageDetails() {
  const root = useRef<HTMLDivElement>(null);
  const time = useRef<HTMLSpanElement>(null);
  const clock = useClock();
  useFrame(root, () => {
    if (time.current) time.current.textContent = clockText(clock.now());
  });
  return (
    <div
      ref={root}
      className="glass absolute bottom-2 left-2 flex h-7 items-center gap-1.5 rounded-[10px] px-2.5 text-[11px] whitespace-nowrap text-zinc-400"
    >
      <Num className="text-zinc-600">1550 × 2048</Num>·<span>H.264</span>·
      <Num className="text-zinc-600">
        <span ref={time}>00:00:07.600</span>
      </Num>
    </div>
  );
}

/* ---------------------------------------------------------- Raw Messages */

/** The recording's first time, as `tf` stamps it. */
const STAMP = { sec: 315_967_384, nsec: 862_451_264 } as const;

type MessageField = {
  depth: number;
  key: string;
  value?: ReactNode;
  live?: number;
};

/** The fields of a transform as Raw Messages lays them out; `live` is a column of `tf`. */
const TRANSFORM: MessageField[] = [
  { depth: 0, key: "timestamp" },
  { depth: 1, key: "sec", live: -1 },
  { depth: 1, key: "nsec", live: -2 },
  { depth: 0, key: "parent_frame_id", value: <Text>map</Text> },
  { depth: 0, key: "child_frame_id", value: <Text>base_link</Text> },
  { depth: 0, key: "translation" },
  { depth: 1, key: "x", live: 1 },
  { depth: 1, key: "y", live: 2 },
  { depth: 1, key: "z", live: 3 },
  { depth: 0, key: "rotation" },
  { depth: 1, key: "x", live: 4 },
  { depth: 1, key: "y", live: 5 },
  { depth: 1, key: "z", live: 6 },
  { depth: 1, key: "w", live: 7 },
];

/** Where the tree starts, how far each level steps in, and the disclosure's width. */
const TREE = { left: 28, indent: 18, chevron: 10 } as const;

/** Each field's name column, so siblings' values start in one column. */
const COLUMNS = keyColumns(
  TRANSFORM.map((field) => ({
    depth: field.depth,
    key: field.key,
    leaf: field.value !== undefined || field.live !== undefined,
  })),
);

/** An open field's disclosure: a chevron pointing down. */
function Chevron() {
  return (
    <svg width={10} height={10} viewBox="0 0 10 10" aria-hidden="true">
      <path
        d="M2.5 3.75 5 6.25l2.5-2.5"
        fill="none"
        stroke="currentColor"
        strokeWidth={1.4}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function Text({ children }: { children: string }) {
  return <span className="text-emerald-700">&quot;{children}&quot;</span>;
}

/** The first transform of the drive, shown until the recording has loaded. */
const FIRST_TF = [
  0, 1618.813592, 263.400392, 14.076816, 0.006656, 0.005332, 0.973158, -0.22998,
];

/** A stamp `seconds` after the recording's first, as `[sec, nsec]`. */
function stampAt(seconds: number): [number, number] {
  const nsec = STAMP.nsec + Math.round(seconds * 1e9);
  return [STAMP.sec + Math.floor(nsec / 1e9), nsec % 1e9];
}

/**
 * Raw Messages: the car's transform as it was recorded, every field of it, following
 * the playhead through the drive.
 */
export function RawMessagesCard() {
  return (
    <RecordingClock>
      <RawMessages />
    </RecordingClock>
  );
}

function RawMessages() {
  const root = useRef<HTMLDivElement>(null);
  const cells = useRef<(HTMLSpanElement | null)[]>([]);
  const time = useRef<HTMLSpanElement>(null);
  const drive = useDrive();
  const clock = useClock();
  const times = useMemo(
    () => (drive ? Float64Array.from(drive.info.tf, (row) => row[0]) : null),
    [drive],
  );

  const text = (row: readonly number[], live: number): string => {
    const [sec, nsec] = stampAt(row[0] ?? 0);
    if (live === -1) return String(sec);
    if (live === -2) return String(nsec);
    return String(row[live] ?? 0);
  };

  useFrame(root, () => {
    if (!drive || !times) return;
    const row = drive.info.tf[indexAt(times, clock.now())];
    if (!row) return;
    TRANSFORM.forEach((field, i) => {
      const cell = cells.current[i];
      if (cell && field.live !== undefined)
        cell.textContent = text(row, field.live);
    });
    if (time.current) time.current.textContent = clockText(row[0]);
  });

  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7">
        <div className="mb-3 flex items-center gap-2 text-[12.5px]">
          <span className="text-zinc-400">Raw Messages</span>
          <Topic className="text-[12px]">tf</Topic>
        </div>
        <div className="flex h-11 items-center rounded-[12px] bg-white px-4 shadow-[0_8px_24px_rgb(0_0_0/0.35)] ring-1 ring-indigo-500/45">
          <Topic className="text-[13px]">
            tf<span className="text-zinc-400">{"{"}</span>
            <span className="text-zinc-600">child_frame_id</span>
            <span className="text-zinc-400">==</span>
            <span className="text-emerald-700">&quot;base_link&quot;</span>
            <span className="text-zinc-400">{"}"}</span>
          </Topic>
          <span className="caret ml-0.5 h-4 w-px bg-indigo-600" />
        </div>
        <div className="mt-3 flex items-center gap-1.5 px-1 text-[11.5px] text-zinc-400">
          <span>foxglove.FrameTransform</span>·
          <Num className="text-zinc-600">
            <span ref={time}>00:00:00.000</span>
          </Num>
          ·<Num className="text-zinc-600">97</Num>
          <span>bytes</span>
        </div>
      </div>
      <ul className="fade-b absolute inset-x-0 top-[148px] -bottom-2 font-mono text-[13px] leading-7 tracking-normal">
        {TRANSFORM.map((field, i) => {
          const parent = field.value === undefined && field.live === undefined;
          const chosen = field.key === "x" && field.live === 1;
          return (
            <li
              // biome-ignore lint/suspicious/noArrayIndexKey: the message's fields keep their order
              key={i}
              className={clsx(
                "relative flex items-center pr-7",
                chosen && "bg-indigo-50",
              )}
              style={{ paddingLeft: TREE.left + field.depth * TREE.indent }}
            >
              {Array.from({ length: field.depth }, (_, level) => (
                <span
                  // biome-ignore lint/suspicious/noArrayIndexKey: one guide per level, in order
                  key={level}
                  className="absolute inset-y-0 w-px bg-zinc-200"
                  style={{
                    left: TREE.left + level * TREE.indent + TREE.chevron / 2,
                  }}
                />
              ))}
              <span className="mr-2 flex w-[10px] shrink-0 justify-center text-zinc-400">
                {parent && <Chevron />}
              </span>
              <span
                className={clsx(
                  "shrink-0",
                  parent ? "text-zinc-600" : "text-zinc-500",
                )}
                style={{ width: parent ? undefined : `${COLUMNS[i]}ch` }}
              >
                {field.key}
              </span>
              <span className="ml-[2ch] min-w-0">
                {field.value}
                {field.live !== undefined && (
                  <span
                    ref={(el) => {
                      cells.current[i] = el;
                    }}
                    className={clsx(
                      "tabular-nums",
                      chosen ? "text-indigo-700" : "text-zinc-900",
                    )}
                  >
                    {text(FIRST_TF, field.live)}
                  </span>
                )}
              </span>
              {chosen && (
                <span className="ml-auto text-[11px] text-zinc-400">
                  .translation.x
                </span>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/* ------------------------------------------------------------------- Log */

const LOG_LINES: [string, Level, string, string][] = [
  ["01:53:22.000", "info", "/planner", "Route loaded: 8 waypoints, 166.3 m"],
  ["01:53:25.500", "debug", "/camera", "Exposure 8.0 ms, gain 1.4"],
  ["01:53:29.000", "info", "/planner", "Waypoint 2 reached in 41.2 s"],
  ["01:53:34.200", "warn", "/localization", "GNSS fix lost: 3 satellites"],
  ["01:53:37.800", "info", "/localization", "GNSS fix back: 12 satellites"],
  ["01:53:43.400", "warn", "/planner", "Replanning: obstacle 1.8 m ahead"],
  ["01:53:44.100", "info", "/planner", "New path found, 4.6 m longer"],
  [
    "01:53:51.000",
    "error",
    "/motor_driver",
    "Left wheel at 18.2 A, over 15.0 A",
  ],
  ["01:53:51.100", "warn", "/motor_driver", "Speed limited to 0.8 m/s for 5 s"],
  ["01:53:56.200", "info", "/motor_driver", "Left wheel current back to 6.1 A"],
  ["01:54:00.500", "debug", "/camera", "Exposure 6.5 ms, gain 1.2"],
  ["01:54:05.000", "info", "/planner", "Waypoint 3 reached in 36.0 s"],
  ["01:54:12.700", "warn", "/battery", "Battery at 71 %, 38 min left"],
  ["01:54:17.300", "info", "/planner", "Waypoint 4 reached in 12.3 s"],
  ["01:54:19.900", "debug", "/camera", "Exposure 7.2 ms, gain 1.3"],
  ["01:54:23.400", "warn", "/localization", "Wheel slip on the left, 0.14 m"],
  ["01:54:26.000", "info", "/planner", "Route done: 166.3 m in 4 min 4 s"],
];

/** The log's times in seconds, and how long it takes to go round: its span and a pause. */
const LOG_TIMES = LOG_LINES.map(([time]) => clockSeconds(time));
const LOG_LAP = (LOG_TIMES.at(-1) ?? 0) - (LOG_TIMES[0] ?? 0) + 4;

/**
 * How many lines the card holds: more than the list has room for, so the list is full
 * from the first frame and a line is always waiting under the fade to slide down into.
 */
const LOG_ROWS = 16;
const LOG_ROW = 30;
/**
 * Where the stream stands at the scene's first step. The still frame, the scene's last
 * step, then ends on the camera's last exposure, with the motor's error in the middle
 * of the list.
 */
const LOG_START = LOG_ROWS;
/** Each step's wait before the next line, from the log's own gaps. */
const LOG_PACE = (() => {
  const waits = logPace(LOG_TIMES, LOG_LAP);
  return LOG_LINES.map(
    (_, step) => waits[(LOG_START + step) % LOG_LINES.length] ?? 1000,
  );
})();
/** How long the list takes to slide up a row; shorter than the shortest wait. */
const LOG_SLIDE_MS = 380;

/**
 * Where the stream stands: each step of the scene adds a line, and the scene going
 * round adds a lap, so the log runs on for ever instead of starting over. A step that
 * goes back is the scene going round, or the card starting to play from its still
 * frame, the last step, which a lap carries on from without a jump.
 */
function useLogStream(step: number): { end: number; moved: boolean } {
  const [seen, setSeen] = useState({ step, laps: 0, moved: false });
  if (step !== seen.step) {
    setSeen({
      step,
      laps: seen.laps + (step < seen.step ? 1 : 0),
      moved: true,
    });
  }
  return {
    end: LOG_START + step + seen.laps * LOG_LINES.length,
    moved: seen.moved,
  };
}

/**
 * Log: /rosout as it comes, the list full from the start and sliding up a row as
 * each line arrives, the newest coming into focus at the foot and the oldest blurring
 * out at the top, each level in its own colour.
 */
export function LogCard() {
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const step = useScene(root, LOG_PACE);
  const { end, moved } = useLogStream(step);
  const shown = logWindow(LOG_LINES, end, LOG_ROWS);

  // The new line takes the foot and pushes the rest up a row in the layout; the list
  // starts a row down and glides up, so every line moves together instead of jumping.
  // A step only changes while the scene plays, so someone who asked for less motion
  // never sees it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: each new line is what slides the list
  useLayoutEffect(() => {
    if (!moved) return;
    list.current?.animate(
      [{ transform: `translateY(${LOG_ROW}px)` }, { transform: "none" }],
      { duration: LOG_SLIDE_MS, easing: "cubic-bezier(0.23, 1, 0.32, 1)" },
    );
  }, [end, moved]);

  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7">
        <div className="mb-3 flex items-center gap-2 text-[12.5px]">
          <span className="text-zinc-400">Log</span>
          <Topic className="text-[12px]">/rosout</Topic>
          <span className="ml-auto flex items-center gap-1.5 text-zinc-400">
            <LiveDot />
            <Num className="text-zinc-600">{end}</Num> messages
          </span>
        </div>
        <Field className="h-11 px-5">
          <span className="text-zinc-400">
            Filter by node or text, commas between terms
          </span>
        </Field>
      </div>
      <div className="log-stream absolute top-[116px] right-0 bottom-0 left-0 overflow-hidden">
        <ul
          ref={list}
          className="absolute right-0 bottom-6 left-0 flex flex-col"
        >
          {shown.map(({ index, lap, line: [time, level, node, text] }) => (
            <li
              key={index}
              className={clsx(
                "flex shrink-0 items-center gap-2.5 px-7 text-[12px]",
                LEVEL[level].row,
                moved && index === end - 1 && "log-in",
              )}
              style={{ height: LOG_ROW }}
            >
              <Num className="w-[84px] shrink-0 text-[11.5px] text-zinc-400">
                {clockText(clockSeconds(time) + lap * LOG_LAP)}
              </Num>
              <LevelBadge level={level} />
              <span className="w-[90px] shrink-0 truncate text-zinc-500">
                {node}
              </span>
              <span className={clsx("min-w-0 truncate", LEVEL[level].message)}>
                {text}
              </span>
            </li>
          ))}
        </ul>
        {/* Lines leaving at the top blur as they fade: three layers, each blurring more
            over less of the list, so the blur deepens towards the edge. */}
        <div className="log-blur" aria-hidden="true">
          <div />
          <div />
          <div />
        </div>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------- Map */

/** The map's drawing, as its streets and route were laid out: 504 wide, 468 high. */
const MAP = { width: 504, height: 468 } as const;

/** The map's tiles in the dark: roads a step lighter than the blocks between them. */
const MAP_LOOK = {
  ground: "#161619",
  park: "#18241d",
  tree: "#1f3326",
  block: "#1e1e22",
  blockEdge: "#25252a",
  kerb: "#2a2a30",
  road: "#35353c",
} as const;
/** Metres a pixel of the drawing stands for. */
const METRES_PER_PIXEL = 0.5;
/** Where the middle of the drawing is on Earth. */
const MAP_ORIGIN: [number, number] = [37.4274195, -122.1703545];

/** The streets: avenues across, and a road curving through. */
const AVENUES = [96, 262, 398];
const CROSS_STREETS = [118, 300, 436];
const CURVE = "M-20 470 C 120 430, 170 330, 300 262 S 470 150, 540 120";

/** The fixes' path, along the streets and through the park. */
const ROUTE: Point[] = [
  [40, 398],
  [300, 398],
  [300, 262],
  [366, 262],
  [384, 230],
  [420, 214],
  [436, 180],
  [436, 96],
  [520, 96],
];

/** The blocks between the streets, each holding a building or two, or a park. */
function blocks(): {
  x: number;
  y: number;
  w: number;
  h: number;
  park: boolean;
}[] {
  const xs = [-20, ...CROSS_STREETS, MAP.width + 20];
  const ys = [-20, ...AVENUES, MAP.height + 20];
  const out: { x: number; y: number; w: number; h: number; park: boolean }[] =
    [];
  for (let r = 0; r < ys.length - 1; r++) {
    for (let c = 0; c < xs.length - 1; c++) {
      const x0 = (xs[c] ?? 0) + 14;
      const x1 = (xs[c + 1] ?? 0) - 14;
      const y0 = (ys[r] ?? 0) + 14;
      const y1 = (ys[r + 1] ?? 0) - 14;
      const park = (r === 1 && c === 1) || (r === 2 && c === 3);
      if (park) {
        out.push({ x: x0, y: y0, w: x1 - x0, h: y1 - y0, park });
        continue;
      }
      // Two buildings a block, split one way or the other by the block's place.
      if ((r + c) % 2 === 0) {
        const mid = x0 + (x1 - x0) * 0.55;
        out.push({ x: x0, y: y0, w: mid - x0 - 5, h: y1 - y0, park });
        out.push({
          x: mid + 5,
          y: y0,
          w: x1 - mid - 5,
          h: (y1 - y0) * 0.6,
          park,
        });
      } else {
        const mid = y0 + (y1 - y0) * 0.5;
        out.push({ x: x0, y: y0, w: x1 - x0, h: mid - y0 - 5, park });
        out.push({
          x: x0,
          y: mid + 5,
          w: (x1 - x0) * 0.7,
          h: y1 - mid - 5,
          park,
        });
      }
    }
  }
  return out;
}

const BLOCKS = blocks();
const TRACK = `M${ROUTE.map(([x, y]) => `${x} ${y}`).join(" L")}`;
const BAR = scaleBar(METRES_PER_PIXEL, 110);
/** The drawing fills the 560 px card, cut at its sides: card pixels a drawing's pixel. */
const MAP_SCALE = 560 / MAP.height;

function latLonAt([x, y]: Point): [number, number] {
  return offset(
    MAP_ORIGIN,
    (x - MAP.width / 2) * METRES_PER_PIXEL,
    (MAP.height / 2 - y) * METRES_PER_PIXEL,
  );
}

/**
 * Map: streets drawn plainly, the fixes a GNSS gave along them in indigo, where the
 * robot is now and its latitude and longitude, and a scale bar.
 */
export function MapCard() {
  const root = useRef<SVGSVGElement>(null);
  const travelled = useRef<SVGPathElement>(null);
  const head = useRef<SVGCircleElement>(null);
  const ring = useRef<SVGCircleElement>(null);
  const lat = useRef<HTMLSpanElement>(null);
  const lon = useRef<HTMLSpanElement>(null);
  const still = 0.62;
  const [sx, sy] = along(ROUTE, still);
  const [slat, slon] = latLonAt([sx, sy]);

  useFrame(root, (t) => {
    const share = (t / 16) % 1;
    const point = along(ROUTE, share);
    travelled.current?.setAttribute(
      "stroke-dasharray",
      `${share.toFixed(4)} 1`,
    );
    for (const el of [head.current, ring.current]) {
      el?.setAttribute("cx", point[0].toFixed(1));
      el?.setAttribute("cy", point[1].toFixed(1));
    }
    const pulse = (t * 0.9) % 1;
    ring.current?.setAttribute("r", (7 + 12 * pulse).toFixed(1));
    ring.current?.setAttribute("opacity", (0.35 * (1 - pulse)).toFixed(2));
    const [a, b] = latLonAt(point);
    if (lat.current) lat.current.textContent = a.toFixed(7);
    if (lon.current) lon.current.textContent = b.toFixed(7);
  });

  return (
    <div className="absolute inset-0">
      <div className="fade-vignette absolute inset-0">
        <svg
          ref={root}
          viewBox={`0 0 ${MAP.width} ${MAP.height}`}
          preserveAspectRatio="xMidYMid slice"
          className="absolute inset-0 block size-full"
          aria-hidden="true"
        >
          <rect width={MAP.width} height={MAP.height} fill={MAP_LOOK.ground} />
          {BLOCKS.map((b) =>
            b.park ? (
              <g key={`${b.x}-${b.y}`}>
                <rect
                  x={b.x}
                  y={b.y}
                  width={b.w}
                  height={b.h}
                  rx={10}
                  fill={MAP_LOOK.park}
                />
                {[0.25, 0.55, 0.8].map((f, i) => (
                  <circle
                    key={f}
                    cx={b.x + b.w * f}
                    cy={b.y + b.h * (i % 2 ? 0.35 : 0.65)}
                    r={9}
                    fill={MAP_LOOK.tree}
                  />
                ))}
              </g>
            ) : (
              <rect
                key={`${b.x}-${b.y}`}
                x={b.x}
                y={b.y}
                width={Math.max(0, b.w)}
                height={Math.max(0, b.h)}
                rx={4}
                fill={MAP_LOOK.block}
                stroke={MAP_LOOK.blockEdge}
              />
            ),
          )}
          <g fill="none" strokeLinecap="round">
            {AVENUES.map((y) => (
              <path
                key={`a${y}`}
                d={`M-10 ${y} H${MAP.width + 10}`}
                stroke={MAP_LOOK.kerb}
                strokeWidth={17}
              />
            ))}
            {CROSS_STREETS.map((x) => (
              <path
                key={`c${x}`}
                d={`M${x} -10 V${MAP.height + 10}`}
                stroke={MAP_LOOK.kerb}
                strokeWidth={17}
              />
            ))}
            <path d={CURVE} stroke={MAP_LOOK.kerb} strokeWidth={13} />
            {AVENUES.map((y) => (
              <path
                key={`a${y}w`}
                d={`M-10 ${y} H${MAP.width + 10}`}
                stroke={MAP_LOOK.road}
                strokeWidth={14}
              />
            ))}
            {CROSS_STREETS.map((x) => (
              <path
                key={`c${x}w`}
                d={`M${x} -10 V${MAP.height + 10}`}
                stroke={MAP_LOOK.road}
                strokeWidth={14}
              />
            ))}
            <path d={CURVE} stroke={MAP_LOOK.road} strokeWidth={10} />
          </g>
          <path
            d={TRACK}
            fill="none"
            stroke="#6366f1"
            strokeOpacity={0.22}
            strokeWidth={3}
            strokeLinejoin="round"
          />
          <path
            ref={travelled}
            d={TRACK}
            pathLength={1}
            strokeDasharray={`${still} 1`}
            fill="none"
            stroke="#6366f1"
            strokeWidth={3}
            strokeLinejoin="round"
            strokeLinecap="round"
          />
          <circle
            ref={ring}
            cx={sx}
            cy={sy}
            r={12}
            fill="#6366f1"
            opacity={0.2}
          />
          <circle
            ref={head}
            cx={sx}
            cy={sy}
            r={6}
            fill="#fafafa"
            stroke="#6366f1"
            strokeWidth={3}
          />
        </svg>
      </div>
      <div className="absolute top-7 right-7 left-7 flex items-center justify-between gap-2 text-[12px]">
        <span className="glass flex h-8 items-center gap-2 rounded-full px-3.5">
          <span className="text-zinc-400">Map</span>
          <Topic className="text-[11.5px]">/gps/fix</Topic>
        </span>
        <span className="glass flex h-8 items-center gap-2 rounded-full px-3.5">
          <span className="size-2 rounded-full bg-indigo-500" />
          <Num className="text-[11.5px] text-zinc-800">
            <span ref={lat}>{slat.toFixed(7)}</span>
          </Num>
          <Num className="text-[11.5px] text-zinc-800">
            <span ref={lon}>{slon.toFixed(7)}</span>
          </Num>
        </span>
      </div>
      <div className="absolute right-6 bottom-6 left-6 flex items-end justify-between text-[11px] text-zinc-500">
        <span className="flex flex-col gap-1">
          <span>{distanceText(BAR.metres)}</span>
          <span
            className="h-[5px] border-x border-b border-zinc-500"
            style={{ width: BAR.pixels * MAP_SCALE }}
          />
        </span>
        <span className="text-zinc-400">
          ± <Num>0.8</Num> m
        </span>
      </div>
    </div>
  );
}

/* ------------------------------------------------------- And the rest */

/** The gauge's sweep, from lower left round to lower right, in degrees from up. */
const SWEEP = { from: -125, to: 125 } as const;
const GAUGE = { cx: 112, cy: 92, r: 64 } as const;

function polar(angle: number, r: number): [number, number] {
  const a = (angle * Math.PI) / 180;
  return [GAUGE.cx + r * Math.sin(a), GAUGE.cy - r * Math.cos(a)];
}

/** Red to amber to green, as the Gauge's default colour map runs. */
function gaugeColour(share: number): string {
  const stops = [
    [229, 72, 77],
    [245, 165, 36],
    [31, 165, 101],
  ];
  const at = Math.min(1, Math.max(0, share)) * (stops.length - 1);
  const i = Math.min(stops.length - 2, Math.floor(at));
  const f = at - i;
  const a = stops[i] ?? [0, 0, 0];
  const b = stops[i + 1] ?? a;
  const mix = a.map((v, k) => Math.round(v + ((b[k] ?? v) - v) * f));
  return `rgb(${mix.join(",")})`;
}

const ARC_STEPS = 40;
const ARC = Array.from({ length: ARC_STEPS }, (_, i) => {
  const span = SWEEP.to - SWEEP.from;
  const a0 = SWEEP.from + (span * i) / ARC_STEPS;
  const a1 = SWEEP.from + (span * (i + 1)) / ARC_STEPS + 0.4;
  const [x0, y0] = polar(a0, GAUGE.r);
  const [x1, y1] = polar(a1, GAUGE.r);
  return {
    d: `M${x0.toFixed(2)} ${y0.toFixed(2)} A${GAUGE.r} ${GAUGE.r} 0 0 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`,
    colour: gaugeColour(i / (ARC_STEPS - 1)),
  };
});

function batteryAt(t: number): number {
  return 73.9 + 0.6 * wave(9, t * 0.35);
}

function Gauge() {
  const root = useRef<SVGSVGElement>(null);
  const needle = useRef<SVGGElement>(null);
  const value = useRef<HTMLSpanElement>(null);
  const angle = (v: number) => SWEEP.from + (v / 100) * (SWEEP.to - SWEEP.from);
  useFrame(root, (t) => {
    const v = batteryAt(t);
    needle.current?.setAttribute(
      "transform",
      `rotate(${angle(v).toFixed(2)} ${GAUGE.cx} ${GAUGE.cy})`,
    );
    if (value.current) value.current.textContent = v.toFixed(1);
  });
  const [lx, ly] = polar(SWEEP.from, GAUGE.r);
  const [hx, hy] = polar(SWEEP.to, GAUGE.r);
  return (
    <div className="relative mx-auto w-[300px]">
      <svg
        ref={root}
        viewBox="0 0 224 170"
        className="block w-[300px]"
        aria-hidden="true"
      >
        {ARC.map((segment) => (
          <path
            key={segment.d}
            d={segment.d}
            fill="none"
            stroke={segment.colour}
            strokeWidth={12}
          />
        ))}
        <g
          ref={needle}
          transform={`rotate(${angle(batteryAt(12)).toFixed(2)} ${GAUGE.cx} ${GAUGE.cy})`}
        >
          <line
            x1={GAUGE.cx}
            y1={GAUGE.cy}
            x2={GAUGE.cx}
            y2={GAUGE.cy - GAUGE.r + 6}
            className="stroke-zinc-900"
            strokeWidth={2.5}
            strokeLinecap="round"
          />
        </g>
        <circle cx={GAUGE.cx} cy={GAUGE.cy} r={4.5} className="fill-zinc-900" />
        <text
          x={lx}
          y={ly + 18}
          textAnchor="middle"
          className="fill-zinc-400 font-mono text-[9px]"
        >
          0
        </text>
        <text
          x={hx}
          y={hy + 18}
          textAnchor="middle"
          className="fill-zinc-400 font-mono text-[9px]"
        >
          100
        </text>
      </svg>
      <div className="absolute inset-x-0 bottom-3 text-center leading-none font-medium text-zinc-900">
        <Num className="text-[34px] tracking-[-0.03em]">
          <span ref={value}>{batteryAt(12).toFixed(1)}</span>
        </Num>
        <span className="ml-0.5 text-[15px] text-zinc-400">%</span>
      </div>
    </div>
  );
}

const MODES = [
  { name: "Autonomous", colour: "#1fa565" },
  { name: "Limited", colour: "#e2701f" },
] as const;

/** Indicator: the rover's mode as a word in the mode's own colour. */
function Indicator() {
  const root = useRef<HTMLSpanElement>(null);
  const step = useScene(root, [2600, 2600]);
  const mode = MODES[step] ?? MODES[1];
  return (
    <span
      ref={root}
      className="glass flex h-8 items-center gap-2 rounded-full px-3.5 text-[12px]"
    >
      <span className="text-zinc-400">Indicator</span>
      <span
        className="size-2 rounded-full transition-colors duration-200"
        style={{ background: mode.colour }}
      />
      <span
        className="w-[74px] font-medium transition-colors duration-200"
        style={{ color: `color-mix(in oklab, ${mode.colour} 55%, #fff)` }}
      >
        {mode.name}
      </span>
    </span>
  );
}

/** A state held over a stretch of the last 30 s, as a share of it. */
type Stretch = [from: number, to: number, label: string, colour: string];

const STATES: [string, Stretch[]][] = [
  [
    "mode",
    [
      [0, 0.56, "AUTONOMOUS", "#6d74f2"],
      [0.56, 0.74, "LIMITED", "#e2701f"],
      [0.74, 1, "AUTONOMOUS", "#6d74f2"],
    ],
  ],
  [
    "gps.status",
    [
      [0, 0.3, "FIX", "#2390d8"],
      [0.3, 0.42, "NO FIX", "#bf8300"],
      [0.42, 1, "FIX", "#2390d8"],
    ],
  ],
];

/** State Transitions: each state as a lane of stretches, running off both edges. */
function StateTransitions() {
  return (
    <div className="fade-x flex flex-col gap-2">
      {STATES.map(([path, stretches]) => (
        <div key={path} className="flex items-center gap-3 px-7">
          <Topic className="w-[76px] shrink-0 text-[11px] text-zinc-500">
            {path}
          </Topic>
          <div className="relative h-[22px] flex-1">
            {stretches.map(([from, to, label, colour]) => (
              <span
                key={`${from}`}
                className="absolute inset-y-0 flex items-center overflow-hidden rounded-[5px] px-2 font-mono text-[10px] tracking-normal whitespace-nowrap"
                style={{
                  left: `calc(${from * 100}% + 1px)`,
                  width: `calc(${(to - from) * 100}% - 2px)`,
                  background: `color-mix(in oklab, ${colour} 30%, var(--ground))`,
                  boxShadow: `inset 0 0 0 1px color-mix(in oklab, ${colour} 55%, transparent)`,
                  color: `color-mix(in oklab, ${colour} 45%, #fff)`,
                }}
              >
                {label}
              </span>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

/** Two rows of every panel's name, drifting opposite ways. */
const PANEL_ROWS = dealRows(PANEL_NAMES, 2);

/**
 * And the rest: a Gauge in focus, the rover's mode as an Indicator, its states over
 * the last half minute, and under them the name of every panel Foxglove has, drifting.
 */
export function MorePanelsCard() {
  return (
    <div className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex items-center justify-between text-[12.5px]">
        <span className="flex items-center gap-2">
          <span className="text-zinc-400">Gauge</span>
          <Topic className="text-[12px]">/battery.percentage</Topic>
        </span>
        <Indicator />
      </div>
      <div className="absolute inset-x-0 top-[76px]">
        <Gauge />
      </div>
      <div className="absolute inset-x-0 top-[322px]">
        <StateTransitions />
      </div>
      <div className="fade-x absolute inset-x-0 bottom-9 flex flex-col gap-2.5 overflow-hidden">
        {PANEL_ROWS.map((row, r) => (
          <div
            // biome-ignore lint/suspicious/noArrayIndexKey: the rows keep their order
            key={r}
            className="marquee gap-2.5"
            data-reverse={r % 2 === 1 || undefined}
            style={{ "--marquee-s": `${56 + r * 8}s` } as CSSProperties}
          >
            {[...row, ...row].map((name, i) => (
              <span
                // biome-ignore lint/suspicious/noArrayIndexKey: a name shows twice, once in each copy
                key={i}
                className="flex h-9 shrink-0 items-center rounded-full bg-white px-4 text-[12.5px] whitespace-nowrap text-zinc-700 shadow-[0_0_0_1px_rgb(255_255_255/0.07),inset_0_1px_0_rgb(255_255_255/0.04)]"
              >
                {name}
              </span>
            ))}
          </div>
        ))}
      </div>
    </div>
  );
}
