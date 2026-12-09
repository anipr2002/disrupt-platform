"use client";

import NumberFlow from "@number-flow/react";
import { clsx } from "clsx";
import { type CSSProperties, type ReactNode, useId, useRef } from "react";
import { columns as binsTo, clock as clockText } from "~/lib/drive";
import { useFrame, useScene } from "~/lib/motion";
import { density, MEMORY, memoryAt } from "~/lib/ticks";
import {
  CARD,
  columnsOf,
  copiesFor,
  EVENTS,
  GAP,
  OVERCURRENT,
  RANGE,
  ROVER,
  rulerMarks,
  SLIDING,
  slideTo,
  spotlight,
  stackTops,
  type View,
  xOf,
} from "~/lib/timeline-cards";
import { Cursor } from "../cursor";
import { RecordingClock, useClock } from "../drive/clock";
import { type Drive, LENGTH, useDrive } from "../drive/data";
import { type FilmCamera, Filmstrip } from "../drive/timeline";
import {
  Button,
  LEVEL,
  type Level,
  Measured,
  Num,
  Pill,
  Rolling,
  Segmented,
  Topic,
} from "./kit";

/*
 * The timeline's cards, drawn as the other rows' are: one part in focus, and the tracks
 * it sits on wider than the card, running off its edge and fading into the ground
 * rather than boxed in a panel. Where things fall is worked out in `lib/timeline-cards.ts`.
 */

/* ------------------------------------------------------------------ pieces */

/** The tracks run off the card's right edge, gone by the time they reach it. */
const OFF_RIGHT: CSSProperties = {
  maskImage: "linear-gradient(to right, black 64%, transparent 96%)",
};

/** Columns across the rover's minute: one every five pixels. */
const COLUMNS = ROVER.width / 5;

/** A row's height: its topic above, its track under it. */
const ROW = 40;

/** A track's messages per column, darker where there are more, as the app draws them. */
function Strip({
  values,
  width = ROVER.width,
  height = 14,
}: {
  values: number[];
  width?: number;
  height?: number;
}) {
  const column = width / values.length;
  return (
    <svg
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      aria-hidden="true"
      className="block"
    >
      {values.map((v, i) =>
        v ? (
          <rect
            // biome-ignore lint/suspicious/noArrayIndexKey: a track's columns keep their order
            key={i}
            x={(i * column).toFixed(2)}
            width={(column - 1).toFixed(2)}
            height={height}
            rx="1"
            className="fill-zinc-400"
            opacity={(0.25 + v * 0.5).toFixed(3)}
          />
        ) : null,
      )}
    </svg>
  );
}

/** A log's entries as single marks in their levels' colours. */
function Ticks({
  marks,
  view = ROVER,
  height = 14,
}: {
  marks: readonly (readonly [number, Level])[];
  view?: View;
  height?: number;
}) {
  return (
    <svg
      width={view.width}
      height={height}
      aria-hidden="true"
      className="block"
    >
      {marks.map(([t, level]) => (
        <rect
          key={t}
          x={(xOf(t, view) - view.left).toFixed(1)}
          width="2"
          height={height}
          rx="1"
          fill={LEVEL[level].tick}
        />
      ))}
    </svg>
  );
}

/** A stretch where a topic went quiet, hatched as the timeline marks a gap. */
function Hatch({
  left,
  width,
  height = 14,
  lit = false,
}: {
  left: number;
  width: number;
  height?: number;
  lit?: boolean;
}) {
  const id = useId();
  return (
    <svg
      className={clsx(
        "absolute top-0 overflow-visible rounded-[3px] transition-[box-shadow,opacity] duration-300",
        lit
          ? "opacity-100 shadow-[0_0_0_1px_var(--color-indigo-500)]"
          : "opacity-0",
      )}
      style={{ left, width, height }}
      aria-hidden="true"
    >
      <defs>
        <pattern
          id={id}
          width="5"
          height="5"
          patternUnits="userSpaceOnUse"
          patternTransform="rotate(45)"
        >
          <rect width="1.5" height="5" className="fill-zinc-300" />
        </pattern>
      </defs>
      <rect width="100%" height="100%" fill={`url(#${id})`} />
    </svg>
  );
}

/** The times over the rover's minute: a tick a second, named every fifteen. */
function Ruler({ view = ROVER }: { view?: View }) {
  const marks = rulerMarks(view.to - view.from, 15);
  const per = view.width / (view.to - view.from);
  return (
    <svg width={view.width} height={22} aria-hidden="true" className="block">
      {marks.map(({ s, label }) => (
        <g key={s}>
          <line
            x1={s * per + 0.5}
            x2={s * per + 0.5}
            y1={label ? 14 : 17}
            y2={22}
            className={label ? "stroke-zinc-300" : "stroke-zinc-200"}
          />
          {label && (
            <text
              x={s * per + (s ? 0 : 1)}
              y={9}
              textAnchor={s ? "middle" : "start"}
              className="fill-zinc-400 font-mono text-[10.5px]"
            >
              {label}
            </text>
          )}
        </g>
      ))}
    </svg>
  );
}

/** One topic of the rover's recording: its name, then its track under it. */
interface RoverRow {
  topic: string;
  seed: number;
  /** Seconds where the topic went quiet. */
  gaps?: readonly (readonly [number, number])[];
  /** How full the track runs, against the busiest. */
  scale?: number;
  /** A log's entries instead of counts. */
  ticks?: readonly (readonly [number, Level])[];
  /** What is drawn over the track: a gap found, a missing message. */
  over?: ReactNode;
}

/** The rover's tracks under a ruler, starting at the view's left and running off the right. */
function RoverTracks({ rows }: { rows: readonly RoverRow[] }) {
  return (
    <>
      <div style={{ paddingLeft: ROVER.left }}>
        <Ruler />
      </div>
      <RoverTracksBody rows={rows} />
    </>
  );
}

/** The top line of a card: what it shows, and a little about it, in grey. */
function Heading({ children }: { children: ReactNode }) {
  return (
    <span className="absolute top-8 left-8 flex items-center gap-2 text-[12px] text-zinc-500">
      {children}
    </span>
  );
}

function Dot() {
  return <span className="size-0.5 rounded-full bg-zinc-400" />;
}

const ROVER_FILE = "rover_2026-12-09-10-14-03.mcap";

/* ------------------------------------------------------------------ tracks */

const LENGTH_PX = LENGTH * SLIDING.pxPerS;
const COPIES = copiesFor(LENGTH_PX, SLIDING.head, CARD);

/** The drive's topics as the card draws them, each bars or a camera's pictures. */
const DRIVE_ROWS: readonly {
  topic: string;
  label: string;
  film?: FilmCamera;
}[] = [
  { topic: "tf", label: "tf" },
  { topic: "/LIDAR_TOP", label: "/LIDAR_TOP" },
  {
    topic: "/camera/ring_front_center/compressed_image_downsampled",
    label: "/camera/ring_front_center",
    film: "ring_front_center",
  },
  { topic: "/markers/annotations", label: "/markers/annotations" },
  {
    topic: "/camera/ring_front_left/compressed_image_downsampled",
    label: "/camera/ring_front_left",
    film: "ring_front_left",
  },
  {
    topic: "/camera/ring_side_right/compressed_image_downsampled",
    label: "/camera/ring_side_right",
  },
];

const BAR_HEIGHT = 18;
const FILM_HEIGHT = 58;
/** The height of a row's name over its track. */
const NAME = 22;

/** Each row's top under the ruler, in the card's pixels: its name, then its track. */
const DRIVE_TOPS = stackTops(
  DRIVE_ROWS.map((row) => NAME + (row.film ? FILM_HEIGHT : BAR_HEIGHT)),
  28,
  12,
);

/**
 * Every topic of the Argoverse drive as a track, sliding under a playhead held in the
 * card's middle as a video editor's does, the cameras' tracks as their pictures.
 */
export function TracksCard() {
  return (
    <RecordingClock>
      <SlidingTracks />
    </RecordingClock>
  );
}

function SlidingTracks() {
  const root = useRef<HTMLDivElement>(null);
  const slide = useRef<HTMLDivElement>(null);
  const time = useRef<HTMLSpanElement>(null);
  const clock = useClock();
  const drive = useDrive();
  useFrame(root, () => {
    const t = clock.now();
    if (slide.current)
      slide.current.style.translate = `${slideTo(t, SLIDING.pxPerS, SLIDING.head).toFixed(1)}px 0`;
    if (time.current) time.current.textContent = clockText(t);
  });
  return (
    <div ref={root} className="absolute inset-0">
      <Heading>
        <Topic className="text-zinc-700">Example 023 AV Argo 2.mcap</Topic>
        <Dot />
        <span>
          <Num className="text-zinc-700">3,301</Num> messages
        </span>
        <Dot />
        <span>
          <Num className="text-zinc-700">23</Num> topics
        </span>
      </Heading>

      <div className="fade-b-soft absolute inset-x-0 top-[112px] bottom-0">
        <div className="fade-x absolute inset-0 overflow-hidden">
          <div ref={slide} className="absolute top-0 left-0">
            {COPIES.map((k) => (
              <div
                key={k}
                className="absolute top-0"
                style={{ left: k * LENGTH_PX, width: LENGTH_PX }}
              >
                <DriveRuler />
                {drive &&
                  DRIVE_ROWS.map((row, i) => (
                    <div
                      key={row.topic}
                      className="absolute left-0"
                      style={{ top: (DRIVE_TOPS[i] ?? 0) + NAME }}
                    >
                      {row.film ? (
                        <Filmstrip
                          drive={drive}
                          camera={row.film}
                          width={LENGTH_PX}
                          height={FILM_HEIGHT}
                          dark={false}
                        />
                      ) : (
                        <DriveBars drive={drive} topic={row.topic} />
                      )}
                    </div>
                  ))}
              </div>
            ))}
          </div>
        </div>

        {DRIVE_ROWS.map((row, i) => (
          <span
            key={row.topic}
            className="absolute left-8 font-mono text-[11px] leading-none tracking-normal text-zinc-500"
            style={{ top: (DRIVE_TOPS[i] ?? 0) + 6 }}
          >
            {row.label}
          </span>
        ))}

        <span
          className="absolute top-[22px] bottom-0 w-[2px] -translate-x-1/2 rounded-full bg-indigo-500"
          style={{ left: SLIDING.head }}
        />
      </div>

      <span
        className="glass absolute top-[78px] flex h-7 -translate-x-1/2 items-center rounded-full px-3"
        style={{ left: SLIDING.head }}
      >
        <Num className="text-[12px] text-zinc-900">
          <span ref={time}>00:00:07.600</span>
        </Num>
      </span>
    </div>
  );
}

/** The drive's ruler, a tick a second and the time every five, over one copy of it. */
function DriveRuler() {
  return (
    <svg width={LENGTH_PX} height={22} aria-hidden="true" className="block">
      {rulerMarks(LENGTH).map(({ s, label }) => (
        <g key={s}>
          <line
            x1={s * SLIDING.pxPerS + 0.5}
            x2={s * SLIDING.pxPerS + 0.5}
            y1={label ? 14 : 17}
            y2={22}
            className={label ? "stroke-zinc-300" : "stroke-zinc-200"}
          />
          {label && (
            <text
              x={s * SLIDING.pxPerS + 4}
              y={20}
              className="fill-zinc-400 font-mono text-[10.5px]"
            >
              {label}
            </text>
          )}
        </g>
      ))}
    </svg>
  );
}

/** A topic of the drive as its messages counted in each of the recording's bins. */
function DriveBars({ drive, topic }: { drive: Drive; topic: string }) {
  const found = drive.info.topics.find((t) => t.topic === topic);
  const counts = found ? binsTo(found.bins, found.bins.length) : [];
  const most = Math.max(1, ...counts);
  const column = LENGTH_PX / Math.max(1, counts.length);
  return (
    <svg
      width={LENGTH_PX}
      height={BAR_HEIGHT}
      aria-hidden="true"
      className="block"
    >
      {counts.map((n, i) => {
        if (!n) return null;
        const v = n / most;
        const h = Math.max(0.3, v) * BAR_HEIGHT;
        return (
          <rect
            // biome-ignore lint/suspicious/noArrayIndexKey: a track's bins keep their order
            key={i}
            x={(i * column).toFixed(2)}
            y={(BAR_HEIGHT - h).toFixed(2)}
            width={Math.max(1, column - 1).toFixed(2)}
            height={h.toFixed(2)}
            rx="1"
            className="fill-zinc-400"
            opacity={(0.35 + v * 0.5).toFixed(3)}
          />
        );
      })}
    </svg>
  );
}

/* -------------------------------------------------------------------- gaps */

const ROSOUT: readonly (readonly [number, Level])[] = [
  [4.4, "info"],
  [10.2, "debug"],
  [15.4, "info"],
  [21.6, "warn"],
  [24.1, "error"],
  [30, "info"],
  [32.2, "info"],
  [38, "error"],
  [38.8, "warn"],
  [44.6, "info"],
  [51.2, "debug"],
  [56.3, "warn"],
];

/** Where `/wheels/speed`'s sequence numbers say messages never came. */
const MISSING = [45.8, 50.3, 50.9];

/**
 * A sweep along the tracks that stops where `/gps/fix` went quiet: the gap lit, and
 * how long it lasted rolling up above it, with what the sequence numbers say below.
 */
export function GapsCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1500, 4600]);
  const found = step === 1;
  const gapLeft = xOf(GAP.from, ROVER) - ROVER.left;
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-8 right-8 left-8">
        <span className="flex items-center gap-2 text-[12.5px] text-zinc-500">
          <Topic className="text-zinc-700">/gps/fix</Topic> went quiet
          <Dot />
          <span>
            usually <Num className="text-zinc-700">5.0</Num> Hz
          </span>
        </span>
        <div className="mt-5 flex items-baseline leading-none font-medium text-zinc-900">
          <Rolling
            value={(GAP.to - GAP.from).toFixed(3)}
            shown={found}
            className="text-[96px] tracking-[-0.05em]"
          />
          <span className="ml-2 text-[40px] tracking-[-0.02em] text-zinc-400">
            s
          </span>
        </div>
        <span className="mt-3 block text-[13.5px] text-zinc-500">
          from <Num className="text-zinc-700">0:21.400</Num>, found against the
          topic's own rate
        </span>
      </div>

      <div
        className="absolute top-[232px] left-0"
        style={{ ...OFF_RIGHT, width: ROVER.left + ROVER.width }}
      >
        <RoverTracks
          rows={[
            { topic: "/battery", seed: 1, scale: 0.5 },
            {
              topic: "/gps/fix",
              seed: 2,
              gaps: [[GAP.from, GAP.to]],
              over: (
                <Hatch
                  left={gapLeft}
                  width={xOf(GAP.to, ROVER) - xOf(GAP.from, ROVER)}
                  lit={found}
                />
              ),
            },
            { topic: "/rosout", seed: 4, ticks: ROSOUT },
            {
              topic: "/wheels/speed",
              seed: 6,
              over: MISSING.map((t) => (
                <span
                  key={t}
                  className="absolute -top-1 h-[22px] w-[2px] rounded-full bg-amber-400"
                  style={{ left: xOf(t, ROVER) - ROVER.left }}
                />
              )),
            },
          ]}
        />
        {step === 0 && (
          <span
            key="sweep"
            className="sweep absolute top-[22px] bottom-0 w-px bg-indigo-400/70"
            style={
              {
                left: ROVER.left,
                "--sweep-to": `${gapLeft}px`,
              } as CSSProperties
            }
          />
        )}
      </div>

      <dl className="absolute right-8 bottom-8 left-8 grid grid-cols-3 items-end">
        <div>
          <dd>
            <Topic className="text-[12px] text-zinc-700">/wheels/speed</Topic>
          </dd>
          <dt className="mt-1.5 text-[11.5px] text-zinc-500">
            by sequence number
          </dt>
        </div>
        {(
          [
            ["12", "missing"],
            ["3", "late, taken back"],
          ] as const
        ).map(([value, label]) => (
          <div key={label} className="border-l border-zinc-100 pl-5">
            <dd className="text-[24px] leading-none font-medium text-zinc-900">
              <Num className="tracking-[-0.03em]">{value}</Num>
            </dd>
            <dt className="mt-1.5 text-[11.5px] text-zinc-500">{label}</dt>
          </div>
        ))}
      </dl>
    </div>
  );
}

/* --------------------------------------------------------------- filmstrips */

/** The filmstrips' width: the whole drive, wider than the card on both sides. */
const STRIP = { left: -40, width: CARD + 80, height: 112, gap: 150 } as const;

const CAMERAS = [
  ["ring_front_center", "/camera/ring_front_center"],
  ["ring_front_left", "/camera/ring_front_left"],
  ["ring_side_right", "/camera/ring_side_right"],
] as const;

/**
 * Three of the car's cameras as filmstrips across the card, lit where the playhead
 * crosses them and dimmed either side, so the picture at the moment shown stands out.
 */
export function FilmstripCard() {
  return (
    <RecordingClock>
      <Filmstrips />
    </RecordingClock>
  );
}

function Filmstrips() {
  const root = useRef<HTMLDivElement>(null);
  const heads = useRef<(HTMLSpanElement | null)[]>([]);
  const lights = useRef<(HTMLSpanElement | null)[]>([]);
  const drive = useDrive();
  const clock = useClock();
  useFrame(root, () => {
    const x = (clock.now() / LENGTH) * STRIP.width;
    const light = spotlight(x, {
      dim: "color-mix(in oklab, var(--ground) 62%, transparent)",
    });
    for (const head of heads.current)
      if (head) head.style.translate = `${x.toFixed(1)}px 0`;
    for (const shade of lights.current)
      if (shade) shade.style.backgroundImage = light;
  });
  return (
    <div ref={root} className="absolute inset-0">
      <Heading>
        <span>
          <Num className="text-zinc-700">3</Num> cameras
        </span>
        <Dot />
        <span>H.264</span>
        <Dot />
        <span>read at the track's height</span>
      </Heading>
      {CAMERAS.map(([camera, topic], i) => (
        <div
          key={camera}
          className="absolute inset-x-0"
          style={{ top: 80 + i * STRIP.gap }}
        >
          <span className="ml-8 flex items-baseline gap-2 text-[11px] leading-none">
            <Topic className="text-[11px] text-zinc-600">{topic}</Topic>
            <span className="text-zinc-400">
              <Num className="text-zinc-500">31</Num> pictures
            </span>
          </span>
          <div
            className="fade-x absolute top-[22px]"
            style={{
              left: STRIP.left,
              width: STRIP.width,
              height: STRIP.height,
            }}
          >
            {drive ? (
              <Filmstrip
                drive={drive}
                camera={camera}
                width={STRIP.width}
                height={STRIP.height}
                dark
              />
            ) : (
              <div className="size-full rounded-[4px] bg-zinc-100" />
            )}
            <span
              ref={(element) => {
                lights.current[i] = element;
              }}
              className="pointer-events-none absolute -inset-y-px inset-x-0"
            />
            <span
              ref={(element) => {
                heads.current[i] = element;
              }}
              className="pointer-events-none absolute -inset-y-1.5 left-0 w-[2px] -translate-x-1/2 rounded-full bg-indigo-500"
            />
          </div>
        </div>
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ events */

const TWO_PLACES = { minimumFractionDigits: 3, maximumFractionDigits: 3 };

/** An event over the stretch it covers, in the row above the tracks. */
function EventChip({
  from,
  to,
  chosen = false,
  children,
}: {
  from: number;
  to: number;
  chosen?: boolean;
  children: ReactNode;
}) {
  const left = xOf(from, ROVER);
  return (
    <span
      className={clsx(
        "absolute top-0 flex h-[22px] items-center overflow-hidden rounded-[7px] px-2 text-[11px] whitespace-nowrap transition-[width] duration-[1200ms] ease-[var(--ease-in-out)]",
        chosen
          ? "bg-indigo-100 font-medium text-indigo-700 shadow-[inset_0_0_0_1px_var(--color-indigo-300)]"
          : "bg-zinc-100 text-zinc-500",
      )}
      style={{ left, width: xOf(to, ROVER) - left, minWidth: "max-content" }}
    >
      {children}
    </span>
  );
}

/** The rover's events over its tracks, one's end dragged to where the fault stopped. */
export function EventsCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1500, 1300, 3800]);
  const end = step === 0 ? OVERCURRENT.to : OVERCURRENT.dragged;
  const left = xOf(OVERCURRENT.from, ROVER);
  const right = xOf(end, ROVER);
  return (
    <div ref={root} className="absolute inset-0">
      <Heading>
        <Topic className="text-zinc-700">{ROVER_FILE}</Topic>
        <Dot />
        <span>
          <Num className="text-zinc-700">3</Num> events
        </span>
      </Heading>

      <div className="fade-b-soft absolute inset-x-0 top-[72px] bottom-0">
        <div
          className="absolute inset-y-0 left-0"
          style={{ ...OFF_RIGHT, width: ROVER.left + ROVER.width }}
        >
          <div style={{ paddingLeft: ROVER.left }}>
            <Ruler />
          </div>
          <div className="relative mt-3 h-[22px]">
            <EventChip from={EVENTS[0].from} to={EVENTS[0].to}>
              gnss-lost
            </EventChip>
            <EventChip from={OVERCURRENT.from} to={end} chosen>
              overcurrent
            </EventChip>
            <EventChip from={EVENTS[1].from} to={EVENTS[1].to}>
              docked
            </EventChip>
          </div>
          <RoverTracksBody
            rows={[
              { topic: "/battery", seed: 1, scale: 0.5 },
              { topic: "/gps/fix", seed: 2, gaps: [[GAP.from, GAP.to]] },
              { topic: "/mode", seed: 3, scale: 0.6 },
              { topic: "/wheels/speed", seed: 6 },
              { topic: "/rosout", seed: 4, ticks: ROSOUT },
              { topic: "/tf", seed: 5 },
            ]}
          />
          <span
            className="pointer-events-none absolute top-[57px] bottom-0 bg-indigo-500/[0.07] shadow-[inset_-1px_0_0_var(--color-indigo-400)] transition-[width] duration-[1200ms] ease-[var(--ease-in-out)]"
            style={{ left, width: right - left }}
          />
        </div>
      </div>

      <div className="glass absolute right-6 bottom-6 left-6 rounded-[20px] p-4">
        <div className="flex items-center gap-2">
          <span className="size-2 rounded-full bg-indigo-500" />
          <span className="text-[13px] font-medium text-zinc-900">
            overcurrent
          </span>
          <Pill className="h-5 px-2 text-[10.5px]">fault</Pill>
          <span className="ml-auto text-[12px] text-zinc-400">
            <Num className="text-zinc-900">0:31.000</Num> to{" "}
            <Num className="text-zinc-900">
              0:
              <NumberFlow value={end} format={TWO_PLACES} />
            </Num>
          </span>
        </div>
        <dl className="mt-3.5 grid grid-cols-3">
          {(
            [
              ["peak_a", <Num key="a">18.2</Num>],
              ["wheel", <Num key="w">left</Num>],
              [
                "length",
                <Num key="l">
                  <NumberFlow
                    value={end - OVERCURRENT.from}
                    format={TWO_PLACES}
                  />{" "}
                  <span className="text-zinc-400">s</span>
                </Num>,
              ],
            ] as const
          ).map(([name, value], i) => (
            <div
              key={name}
              className={clsx(i > 0 && "border-l border-zinc-200/70 pl-4")}
            >
              <dt className="text-[11px] text-zinc-400">{name}</dt>
              <dd className="mt-0.5 text-[15px] text-zinc-900">{value}</dd>
            </div>
          ))}
        </dl>
      </div>

      <Cursor x={right} y={117} pressed={step === 1} hidden={step === 2} />
    </div>
  );
}

/** The rover's tracks without their ruler. */
function RoverTracksBody({ rows }: { rows: readonly RoverRow[] }) {
  return (
    <div style={{ paddingLeft: ROVER.left }}>
      {rows.map((row) => (
        <div key={row.topic} className="flex flex-col" style={{ height: ROW }}>
          <span className="mt-2.5 flex h-3.5 items-baseline text-[11px] leading-none">
            <Topic className="text-[11px] text-zinc-600">{row.topic}</Topic>
          </span>
          <span className="relative mt-1.5">
            {row.ticks ? (
              <Ticks marks={row.ticks} />
            ) : (
              <Strip
                values={density(
                  row.seed,
                  COLUMNS,
                  columnsOf(row.gaps ?? [], ROVER, COLUMNS),
                ).map((v) => v * (row.scale ?? 1))}
              />
            )}
            {row.over}
          </span>
        </div>
      ))}
    </div>
  );
}

/* ------------------------------------------------------------------ export */

/** A range shift-dragged across the tracks and written to a new MCAP file. */
export function ExportCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [900, 1100, 1500, 300, 3200], 2);
  const from = xOf(RANGE.from, ROVER);
  const width = step === 0 ? 0 : xOf(RANGE.to, ROVER) - from;
  const popover = step >= 2;
  const writing = step === 4;
  return (
    <div ref={root} className="absolute inset-0">
      <Heading>
        <Topic className="text-zinc-700">{ROVER_FILE}</Topic>
        <Dot />
        <span>
          <Num className="text-zinc-700">6</Num> topics
        </span>
      </Heading>

      <div className="fade-b-soft absolute inset-x-0 top-[72px] bottom-0">
        <div
          className="absolute inset-y-0 left-0"
          style={{ ...OFF_RIGHT, width: ROVER.left + ROVER.width }}
        >
          <div style={{ paddingLeft: ROVER.left }}>
            <Ruler />
          </div>
          <RoverTracksBody
            rows={[
              { topic: "/battery", seed: 1, scale: 0.5 },
              { topic: "/gps/fix", seed: 2, gaps: [[GAP.from, GAP.to]] },
              { topic: "/mode", seed: 3, scale: 0.6 },
              { topic: "/tf", seed: 5 },
              { topic: "/wheels/speed", seed: 6 },
              { topic: "/rosout", seed: 4, ticks: ROSOUT },
            ]}
          />
          <span
            className="pointer-events-none absolute top-[22px] bottom-0 bg-indigo-500/[0.08] shadow-[inset_1px_0_0_var(--color-indigo-400),inset_-1px_0_0_var(--color-indigo-400)] transition-[width] duration-[1000ms] ease-[var(--ease-in-out)]"
            style={{ left: from, width }}
          />
        </div>
      </div>

      <div
        className={clsx(
          "glass absolute right-6 bottom-6 w-[360px] origin-bottom-right rounded-[20px] p-4 transition-[opacity,scale] duration-200 ease-out",
          popover ? "scale-100 opacity-100" : "scale-95 opacity-0",
        )}
      >
        <span className="text-[13px] font-medium text-zinc-900">
          Export the range
        </span>
        <p className="mt-1 text-[12px] leading-[1.45] text-zinc-500">
          <Num className="text-zinc-900">0:12.000</Num>–
          <Num className="text-zinc-900">0:38.000</Num>,{" "}
          <Num className="text-zinc-900">26.000</Num> s, to a new MCAP file. The
          recording is not changed.
        </p>
        <Segmented
          className="mt-3"
          chosen={0}
          options={[
            <span key="every">
              Every topic <Num className="text-zinc-400">6</Num>
            </span>,
            "Choose",
          ]}
        />
        <div className="mt-3 flex items-center gap-2">
          <span className="flex h-8 min-w-0 flex-1 items-center truncate rounded-full bg-zinc-100 px-3 font-mono text-[11px] tracking-normal text-zinc-600">
            …/runs/rover_…_12.000-38.000.mcap
          </span>
          <Button primary pressed={step === 3}>
            Export
          </Button>
        </div>
        <div
          className={clsx(
            "grid transition-[grid-template-rows,opacity] duration-200 ease-out",
            writing
              ? "grid-rows-[1fr] opacity-100"
              : "grid-rows-[0fr] opacity-0",
          )}
        >
          <div className="overflow-hidden">
            <div className="mt-3.5 h-1 overflow-hidden rounded-full bg-zinc-200/60">
              <div
                className="h-full rounded-full bg-indigo-500 transition-[width] ease-linear"
                style={{
                  width: writing ? "100%" : "0%",
                  transitionDuration: writing ? "2600ms" : "0ms",
                }}
              />
            </div>
            <span className="mt-1.5 block text-[11px] text-zinc-400">
              Latched topics carried to its start, events kept
            </span>
          </div>
        </div>
      </div>

      <Cursor
        x={step === 0 ? from : step === 1 ? xOf(RANGE.to, ROVER) : 486}
        y={step <= 1 ? 150 : 503}
        pressed={step === 1 || step === 3}
        hidden={step === 2 || writing}
      />
    </div>
  );
}

/* ------------------------------------------------------------------ memory */

/** The chart, in the card's pixels, and the megabytes at its top. */
const CHART = { width: 528, height: 210, top: 1500 };

function memoryPath(way: "before" | "after"): string {
  const points = Array.from({ length: 81 }, (_, i) => {
    const messages = (i / 80) * MEMORY.messages;
    const x = (i / 80) * CHART.width;
    const y =
      CHART.height - (memoryAt(messages, way) / CHART.top) * CHART.height;
    return `${i ? "L" : "M"}${x.toFixed(1)} ${y.toFixed(1)}`;
  });
  return points.join("");
}

const BEFORE_PATH = memoryPath("before");
const AFTER_PATH = memoryPath("after");
const AFTER_AREA = `${AFTER_PATH}L${CHART.width} ${CHART.height}L0 ${CHART.height}Z`;

/** The timeline's memory held flat while it reads a recording of fifty million messages. */
export function MemoryCard() {
  const root = useRef<HTMLDivElement>(null);
  const area = useId();
  // Drawn out each time the card comes to the middle; drawn whole while it waits.
  const step = useScene(root, [250, 6000], 1);
  const drawn = step === 1;
  const y = (megabytes: number) =>
    CHART.height - (megabytes / CHART.top) * CHART.height;
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-8 right-8 left-8">
        <span className="flex items-center gap-2 text-[12.5px] text-zinc-500">
          <span>
            <Num className="text-zinc-700">49.9 M</Num> messages
          </span>
          <Dot />
          <span>
            <Num className="text-zinc-700">949</Num> MB
          </span>
          <Dot />
          <span>every track</span>
        </span>
        <div className="mt-5 flex items-end justify-between">
          <div>
            <div className="flex items-baseline leading-none font-medium text-zinc-900">
              <Rolling
                value="235"
                shown={drawn}
                className="text-[96px] tracking-[-0.05em]"
              />
              <span className="ml-2 text-[40px] tracking-[-0.02em] text-zinc-400">
                MB
              </span>
            </div>
            <span className="mt-3 block text-[13.5px] text-zinc-500">
              of memory at most, however large the file
            </span>
          </div>
          <div className="pb-0.5 text-right">
            <div className="text-[28px] leading-none font-medium text-zinc-900">
              <Num className="tracking-[-0.03em]">1.75</Num>
              <span className="ml-1 text-[14px] text-zinc-400">s</span>
            </div>
            <span className="mt-1.5 block text-[11.5px] text-zinc-500">
              to the first tracks
            </span>
          </div>
        </div>
      </div>

      <svg
        viewBox={`0 0 ${CHART.width} ${CHART.height}`}
        width={CHART.width}
        height={CHART.height}
        className="absolute bottom-[84px] left-0 overflow-visible"
        style={{
          maskImage: "linear-gradient(to right, transparent, black 14%)",
        }}
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={area} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0" stopColor="#6366f1" stopOpacity="0.28" />
            <stop offset="1" stopColor="#6366f1" stopOpacity="0" />
          </linearGradient>
        </defs>
        {[500, 1000].map((mb) => (
          <line
            key={mb}
            x1="0"
            x2={CHART.width}
            y1={y(mb)}
            y2={y(mb)}
            className="stroke-zinc-100"
          />
        ))}
        <line
          x1="0"
          x2={CHART.width}
          y1={CHART.height - 0.5}
          y2={CHART.height - 0.5}
          className="stroke-zinc-200"
        />
        <path
          d={BEFORE_PATH}
          fill="none"
          className="stroke-zinc-300"
          strokeWidth="2"
          strokeDasharray="4 5"
          strokeLinecap="round"
        />
        <path
          d={AFTER_AREA}
          fill={`url(#${area})`}
          style={{
            opacity: drawn ? 1 : 0,
            transition: drawn ? "opacity 600ms 900ms" : "none",
          }}
        />
        <path
          d={AFTER_PATH}
          fill="none"
          stroke="#6366f1"
          strokeWidth="2.25"
          strokeLinecap="round"
          pathLength={1}
          strokeDasharray="1"
          style={{
            strokeDashoffset: drawn ? 0 : 1,
            transition: drawn
              ? "stroke-dashoffset 1600ms cubic-bezier(0.23, 1, 0.32, 1)"
              : "none",
          }}
        />
        <circle
          cx={CHART.width}
          cy={y(MEMORY.afterMegabytes)}
          r="3.5"
          fill="#6366f1"
          style={{
            opacity: drawn ? 1 : 0,
            transition: drawn ? "opacity 200ms 1400ms" : "none",
          }}
        />
      </svg>
      <span
        className="absolute flex flex-col items-end text-right"
        style={{
          right: CARD - CHART.width + 4,
          bottom: 84 + CHART.height * (MEMORY.beforeMegabytes / CHART.top) + 8,
        }}
      >
        <Num className="text-[12px] text-zinc-500">1.34 GB</Num>
        <span className="text-[11px] text-zinc-400">every time kept</span>
      </span>
      <span
        className="absolute flex flex-col items-end text-right"
        style={{
          right: CARD - CHART.width + 4,
          bottom: 84 + CHART.height * (MEMORY.afterMegabytes / CHART.top) + 10,
        }}
      >
        <Num className="text-[12px] text-indigo-600">235 MB</Num>
        <span className="text-[11px] text-zinc-400">
          counts in a fixed budget
        </span>
      </span>
      <span className="absolute bottom-[62px] left-8 text-[10.5px] text-zinc-400">
        0
      </span>
      <span
        className="absolute bottom-[62px] text-[10.5px] text-zinc-400"
        style={{ right: CARD - CHART.width }}
      >
        50 M messages read
      </span>
      <div className="absolute bottom-6 left-8">
        <Measured>Measured on one M1 Pro, a generated recording</Measured>
      </div>
    </div>
  );
}
