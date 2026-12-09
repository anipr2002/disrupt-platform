"use client";

import { clsx } from "clsx";
import { useRef } from "react";
import { clock as clockText, columns, filmstrip } from "~/lib/drive";
import { useFrame } from "~/lib/motion";
import { SERIES } from "../cards/kit";
import { useClock } from "./clock";
import { ARGO, type Drive, LENGTH, useDrive } from "./data";

/** One row of the timeline: a topic, drawn as its messages per column or its pictures. */
export interface TrackRow {
  topic: string;
  /** What the row is called; the topic, shortened, when not given. */
  label?: string;
  /** The camera drawn as a filmstrip on this row, instead of the topic's counts. */
  film?: FilmCamera;
}

/** The width of each picture in a camera's `film-*.webp`, at 96 high, 31 side by side. */
const FILMS = {
  ring_front_center: 72,
  ring_front_left: 126,
  ring_side_right: 126,
} as const;
const FILM_FRAMES = 31;

export type FilmCamera = keyof typeof FILMS;

/**
 * The timeline under the panels, from the recording: a track per topic with its
 * messages counted per column (grey on the light surface, as the app draws them), the front camera as a filmstrip, and the playhead,
 * moving with the panels' clock. `width` is the tracks' own width in the drawing.
 */
export function DriveTimeline({
  rows,
  width,
  dark = false,
  trackHeight = 22,
  filmHeight = 40,
  labelWidth = 176,
  bars = 120,
  time,
}: {
  rows: TrackRow[];
  width: number;
  dark?: boolean;
  trackHeight?: number;
  filmHeight?: number;
  labelWidth?: number;
  bars?: number;
  /** An element whose text is the playhead's time. */
  time?: React.RefObject<HTMLElement | null>;
}) {
  const root = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLDivElement>(null);
  const drive = useDrive();
  const clock = useClock();

  useFrame(root, () => {
    const t = clock.now();
    if (head.current)
      head.current.style.translate = `${((t / LENGTH) * width).toFixed(1)}px 0`;
    if (time?.current) time.current.textContent = clockText(t);
  });

  return (
    <div ref={root} className="relative">
      {rows.map((row, i) => (
        <div
          key={row.topic}
          className={clsx(
            "flex items-center gap-3 border-t",
            dark ? "border-white/[0.06]" : "border-zinc-100",
          )}
          style={{ height: (row.film ? filmHeight : trackHeight) + 8 }}
        >
          <span
            className={clsx(
              "shrink-0 truncate font-mono text-[11.5px] tracking-normal",
              dark ? "text-[var(--d-text)]" : "text-zinc-600",
            )}
            style={{ width: labelWidth }}
          >
            {row.label ?? row.topic}
          </span>
          {drive &&
            (row.film ? (
              <Filmstrip
                drive={drive}
                camera={row.film}
                width={width}
                height={filmHeight}
                dark={dark}
              />
            ) : (
              <Bars
                drive={drive}
                topic={row.topic}
                width={width}
                height={trackHeight}
                count={bars}
                colour={
                  dark
                    ? (SERIES[i % SERIES.length] ?? SERIES[0])
                    : "var(--color-zinc-400)"
                }
              />
            ))}
        </div>
      ))}
      <div
        className="pointer-events-none absolute inset-y-0"
        style={{ left: labelWidth + 12, width }}
      >
        <div
          ref={head}
          className={clsx(
            "absolute -top-1 bottom-0 left-0 w-[2px] -translate-x-1/2 rounded-full",
            dark ? "bg-[var(--d-strong)]" : "bg-indigo-500",
          )}
        />
      </div>
    </div>
  );
}

function Bars({
  drive,
  topic,
  width,
  height,
  count,
  colour,
}: {
  drive: Drive;
  topic: string;
  width: number;
  height: number;
  count: number;
  colour: string;
}) {
  const found = drive.info.topics.find((t) => t.topic === topic);
  const counts = found ? columns(found.bins, count) : [];
  const most = Math.max(1, ...counts);
  return (
    <div className="flex items-end gap-px" style={{ width, height }}>
      {counts.map((n, c) => {
        const v = n / most;
        return (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: a track's columns keep their order
            key={c}
            className="flex-1 rounded-[1px]"
            style={{
              height: n ? `${Math.max(14, v * 100).toFixed(1)}%` : "0%",
              backgroundColor: colour,
              opacity: Number((0.3 + v * 0.55).toFixed(3)),
            }}
          />
        );
      })}
    </div>
  );
}

/**
 * A camera's pictures along its track, each at the track's height and its own shape,
 * as many as fit, each the one taken at the middle of the stretch it stands over.
 */
export function Filmstrip({
  drive,
  camera,
  width,
  height,
  dark,
}: {
  drive: Drive;
  camera: FilmCamera;
  width: number;
  height: number;
  dark: boolean;
}) {
  const times = drive.info.camera_times[camera] ?? [];
  const aspect = FILMS[camera] / 96;
  const frame = height * aspect;
  const shown = filmstrip(times, LENGTH, width, height, aspect);
  return (
    <div className="relative" style={{ width, height }}>
      {shown.map(({ index, left }) => (
        <span
          key={left}
          className={clsx(
            "absolute top-0 rounded-[3px] outline outline-1 -outline-offset-1",
            dark ? "outline-white/10" : "outline-black/10",
          )}
          style={{
            left,
            width: frame - 2,
            height,
            backgroundImage: `url(${ARGO}/film-${camera}.webp)`,
            backgroundSize: `${(FILM_FRAMES * frame).toFixed(1)}px ${height}px`,
            backgroundPosition: `${(-index * frame).toFixed(1)}px 0`,
          }}
        />
      ))}
    </div>
  );
}
