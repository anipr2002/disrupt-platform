/**
 * Pieces shared by the design mock-ups.
 *
 * Everything under `src/app/design` shows what a screen is meant to look like, with
 * made-up data and nothing behind it. It is not product code: when a screen is built
 * for real, its mock-up is deleted.
 */

import { clsx } from "clsx";
import type { ReactNode } from "react";
import { ArrowDown2Icon } from "@/components/icons/bulk/arrow-down-2";
import { MagnifierIcon } from "@/components/icons/bulk/magnifier";
import { HAIRLINE, PILL_BUTTON } from "@/components/ui/styles";
import { SERIES_COLORS } from "@/lib/workbench/palette";

export function Kbd({ children }: { children: ReactNode }) {
  return (
    <kbd className="rounded-md bg-zinc-100 px-1.5 py-0.5 font-sans text-[11px] text-zinc-500">
      {children}
    </kbd>
  );
}

/**
 * The line across the top: what the app is connected to on the left, and on the
 * right the two things that must always be in reach, the command palette and Stop.
 */
export function TopBar({ agent }: { agent?: ReactNode }) {
  return (
    <header className="flex h-11 shrink-0 items-center gap-3 px-4">
      <button
        type="button"
        className="flex items-center gap-2 rounded-lg py-1 pr-1.5 pl-1 text-[13px] font-medium tracking-tighter text-zinc-900 hover:bg-zinc-100"
      >
        <span aria-hidden className="size-1.5 rounded-full bg-emerald-500" />
        bench-arm-01
        <ArrowDown2Icon className="size-3.5 text-zinc-400" />
      </button>
      {agent}
      <div className="ml-auto flex items-center gap-2">
        <button
          type="button"
          className={clsx(PILL_BUTTON, "gap-2 px-2.5 text-zinc-400")}
        >
          <MagnifierIcon className="size-3.5" />
          Search or run
          <Kbd>⌘K</Kbd>
        </button>
        {/* The only loud thing on the screen, and always in the same place. */}
        <button
          type="button"
          className={clsx(
            PILL_BUTTON,
            "gap-2 bg-red-600 pr-2 pl-3 font-medium text-white hover:bg-red-700",
          )}
        >
          Stop
          <kbd className="rounded-md bg-white/20 px-1.5 py-0.5 font-sans text-[11px]">
            Esc
          </kbd>
        </button>
      </div>
    </header>
  );
}

export interface Thing {
  name: string;
  /** What kind of component it is, shown once beside its name. */
  kind: string;
  /** Says something is wrong with it. A healthy component says nothing. */
  problem?: string;
  selected?: boolean;
  signals: { name: string; slot?: number }[];
}

/** What is on the machine: its components, and under each the signals it produces. */
export function Things({ things }: { things: Thing[] }) {
  return (
    <aside className="flex w-64 shrink-0 flex-col border-r border-zinc-100">
      <label className="relative mx-3 mt-1 mb-2 block">
        <MagnifierIcon className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-zinc-400" />
        <input
          type="search"
          aria-label="Search this machine"
          placeholder="Search"
          className="h-8 w-full rounded-full bg-zinc-100 pr-3 pl-8 text-[13px] outline-none placeholder:text-zinc-400"
        />
      </label>
      <ul className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {things.map((thing) => (
          <li key={thing.name} className="mb-1">
            <div
              className={clsx(
                "flex h-8 items-center gap-2 rounded-lg px-2 text-[13px]",
                thing.selected
                  ? "bg-indigo-50 text-indigo-700"
                  : "text-zinc-900",
              )}
            >
              <span className="font-medium tracking-tighter">{thing.name}</span>
              {/* Said only when the name does not already say it. */}
              {thing.kind !== thing.name && (
                <span className="text-zinc-400">{thing.kind}</span>
              )}
              {thing.problem && (
                <span className="ml-auto flex items-center gap-1.5 text-red-600">
                  <span
                    aria-hidden
                    className="size-1.5 rounded-full bg-red-500"
                  />
                  {thing.problem}
                </span>
              )}
            </div>
            <ul>
              {thing.signals.map((signal) => (
                <li
                  key={signal.name}
                  className={clsx(
                    "flex h-7 items-center gap-2.5 rounded-lg pr-2 pl-4 text-[13px]",
                    signal.slot === undefined
                      ? "text-zinc-500"
                      : "bg-zinc-100 text-zinc-900",
                  )}
                >
                  <span
                    aria-hidden
                    className="size-2 rounded-full bg-zinc-200"
                    style={
                      signal.slot === undefined
                        ? undefined
                        : { backgroundColor: SERIES_COLORS[signal.slot] }
                    }
                  />
                  {signal.name}
                </li>
              ))}
            </ul>
          </li>
        ))}
      </ul>
    </aside>
  );
}

/** The controls for moving through time. */
export function TimeControls({ live = true }: { live?: boolean }) {
  return (
    <div className="flex h-11 shrink-0 items-center gap-3 px-6">
      <span
        className={clsx(
          PILL_BUTTON,
          "gap-1.5 pr-3 pl-2.5",
          live ? "bg-indigo-50 text-indigo-600" : `text-zinc-500 ${HAIRLINE}`,
        )}
      >
        <span
          aria-hidden
          className={clsx(
            "size-1.5 rounded-full",
            live ? "bg-indigo-500" : "bg-zinc-300",
          )}
        />
        Live
      </span>
      <div className="flex h-7 items-center rounded-full bg-zinc-100 p-0.5">
        {["100 ms", "1 s", "10 s", "1 min", "5 min"].map((span) => (
          <span
            key={span}
            className={clsx(
              "flex h-6 items-center rounded-full px-2.5 text-[13px]",
              span === "10 s"
                ? "bg-white text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.04),0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-zinc-500",
            )}
          >
            {span}
          </span>
        ))}
      </div>
    </div>
  );
}

/** A made-up trace: a wave with a little wobble, as a path across a 1000-wide box. */
function wave(seed: number, height: number, events: number[] = []): string {
  const points: string[] = [];
  for (let x = 0; x <= 1000; x += 4) {
    const t = x / 1000;
    let y =
      Math.sin(t * (5 + seed * 2.3) + seed) * 0.5 +
      Math.sin(t * (17 + seed * 5.1) + seed * 2) * 0.14;
    // Something happens at each event: the signal jumps and takes a while to settle.
    for (const at of events) {
      if (t >= at)
        y += Math.exp(-(t - at) * 14) * Math.sin((t - at) * 60) * 0.9;
    }
    points.push(`${x},${(height / 2 - y * height * 0.34).toFixed(1)}`);
  }
  return `M${points.join(" L")}`;
}

export interface MockSignal {
  name: string;
  value: string;
  slot: number;
}

/**
 * One plot. Each signal is named with its colour and its value under the cursor,
 * which is the one number the reader is usually after.
 */
export function MockPlot({
  signals,
  ticks,
  active,
  events = [],
  cursor,
}: {
  signals: MockSignal[];
  ticks: string[];
  active?: boolean;
  /** Positions across the plot, 0 to 1, where something happened. */
  events?: number[];
  /** Position of the cursor line, 0 to 1. */
  cursor?: number;
}) {
  return (
    <section className="relative">
      <header className="flex h-9 items-center gap-5 pl-6">
        {active && (
          <span
            aria-hidden
            className="absolute top-2.5 left-2.5 h-4 w-0.5 rounded-full bg-indigo-400"
          />
        )}
        {signals.map((signal) => (
          <p
            key={signal.name}
            className="flex items-baseline gap-1.5 text-[13px]"
          >
            <span
              aria-hidden
              className="size-2 self-center rounded-full"
              style={{ backgroundColor: SERIES_COLORS[signal.slot] }}
            />
            <span className="text-zinc-500">{signal.name}</span>
            <span className="font-medium tabular-nums text-zinc-900">
              {signal.value}
            </span>
          </p>
        ))}
      </header>
      <div className="relative h-30">
        <svg
          viewBox="0 0 1000 120"
          preserveAspectRatio="none"
          role="img"
          className="absolute inset-0 size-full"
        >
          <title>Example traces</title>
          {[0.25, 0.5, 0.75].map((y) => (
            <line
              key={y}
              x1="0"
              x2="1000"
              y1={y * 120}
              y2={y * 120}
              stroke="#eeeef1"
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {signals.map((signal, i) => (
            <path
              key={signal.name}
              d={wave(signal.slot + i * 3 + signals.length, 120, events)}
              fill="none"
              stroke={SERIES_COLORS[signal.slot]}
              strokeWidth="1.5"
              vectorEffect="non-scaling-stroke"
            />
          ))}
        </svg>
        <div className="pointer-events-none absolute inset-y-0 left-6 text-[11px] tabular-nums text-zinc-400">
          {ticks.map((tick, i) => (
            <span
              key={tick}
              className="absolute -translate-y-1/2"
              style={{ top: `${25 + i * 25}%` }}
            >
              {tick}
            </span>
          ))}
        </div>
        {cursor !== undefined && (
          <span
            aria-hidden
            className="absolute inset-y-0 w-px bg-zinc-900/70"
            style={{ left: `${cursor * 100}%` }}
          />
        )}
      </div>
    </section>
  );
}

export function TimeAxis({
  cursor,
}: {
  cursor?: { at: number; label: string };
}) {
  const labels = ["14:02:08", "14:02:10", "14:02:12", "14:02:14", "14:02:16"];
  return (
    <div className="relative h-7 shrink-0 text-[11px] tabular-nums text-zinc-400">
      {labels.map((label, i) => (
        <span
          key={label}
          className="absolute top-1.5 -translate-x-1/2"
          style={{ left: `${10 + i * 20}%` }}
        >
          {label}
        </span>
      ))}
      {cursor && (
        <span
          className="absolute top-1 -translate-x-1/2 rounded-full bg-zinc-900 px-2 py-0.5 text-white"
          style={{ left: `${cursor.at * 100}%` }}
        >
          {cursor.label}
        </span>
      )}
    </div>
  );
}

export interface LogLine {
  time: string;
  /** Position across the timeline, 0 to 1. */
  at: number;
  level: "info" | "warning" | "error";
  from: string;
  text: string;
}

/**
 * The machine's log, on the same timeline as the plots: a mark where each line was
 * written, and the lines themselves underneath. Only trouble is coloured.
 */
export function LogLane({ lines }: { lines: LogLine[] }) {
  const tone = {
    info: "bg-zinc-300",
    warning: "bg-amber-500",
    error: "bg-red-500",
  };
  return (
    <section>
      <header className="flex h-9 items-center pl-6 text-[13px] text-zinc-500">
        Log
      </header>
      <div className="relative h-4">
        {lines.map((line) => (
          <span
            key={line.time + line.text}
            aria-hidden
            className={clsx(
              "absolute top-0 h-4 w-0.5 rounded-full",
              tone[line.level],
            )}
            style={{ left: `${line.at * 100}%` }}
          />
        ))}
      </div>
      <ul className="py-1.5">
        {lines.map((line) => (
          <li
            key={line.time + line.text}
            className="flex h-7 items-center gap-3 pr-6 pl-6 text-[13px]"
          >
            <span className="tabular-nums text-zinc-400">{line.time}</span>
            <span
              aria-hidden
              className={clsx(
                "size-1.5 rounded-full",
                line.level === "info" ? "bg-transparent" : tone[line.level],
              )}
            />
            <span className="text-zinc-400">{line.from}</span>
            <span
              className={clsx(
                "truncate",
                line.level === "error" ? "text-red-700" : "text-zinc-700",
              )}
            >
              {line.text}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The panel on the right that says more about whatever is selected, and lets you act on it. */
export function Inspector({
  title,
  kind,
  children,
}: {
  title: string;
  kind: string;
  children: ReactNode;
}) {
  return (
    <aside className="flex w-80 shrink-0 flex-col gap-5 border-l border-zinc-100 px-5 pt-3 pb-5">
      <header>
        <h2 className="text-[15px] font-semibold tracking-tighter text-zinc-900">
          {title}
        </h2>
        <p className="text-[13px] text-zinc-500">{kind}</p>
      </header>
      {children}
    </aside>
  );
}

/** A name with its value: the quiet label over the number that matters. */
export function Reading({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt className="text-[13px] text-zinc-500">{label}</dt>
      <dd className="text-[15px] font-medium tabular-nums tracking-tighter text-zinc-900">
        {value}
      </dd>
    </div>
  );
}

export const THINGS: Thing[] = [
  {
    name: "arm",
    kind: "arm",
    signals: [{ name: "joint positions" }, { name: "joint torques" }],
  },
  {
    name: "gripper",
    kind: "gripper",
    signals: [{ name: "opening" }, { name: "holding" }],
  },
  {
    name: "left_motor",
    kind: "motor",
    signals: [
      { name: "current", slot: 0 },
      { name: "velocity", slot: 1 },
    ],
  },
  {
    name: "right_motor",
    kind: "motor",
    signals: [{ name: "current" }, { name: "velocity" }],
  },
  {
    name: "imu",
    kind: "movement sensor",
    signals: [{ name: "acceleration" }, { name: "turn rate" }],
  },
  { name: "wrist_cam", kind: "camera", signals: [] },
];

export const LOG: LogLine[] = [
  {
    time: "14:02:09.412",
    at: 0.17,
    level: "info",
    from: "motion",
    text: "plan found in 38 ms, 14 waypoints",
  },
  {
    time: "14:02:12.006",
    at: 0.5,
    level: "warning",
    from: "left_motor",
    text: "current 3.9 A is above the 3.5 A limit",
  },
  {
    time: "14:02:12.031",
    at: 0.51,
    level: "error",
    from: "arm",
    text: "stalled at waypoint 9 of 14",
  },
];
