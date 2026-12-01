import { clsx } from "clsx";
import type { ReactNode } from "react";
import { AiSquareSparkleIcon } from "@/components/icons/bulk/ai-square-sparkle";
import { AlertTriangleIcon } from "@/components/icons/bulk/alert-triangle";
import { ArrowDown2Icon } from "@/components/icons/bulk/arrow-down-2";
import { GearSettingIcon } from "@/components/icons/bulk/gear-setting";
import { XIcon } from "@/components/icons/bulk/x";
import { HAIRLINE, PILL_BUTTON } from "@/components/ui/styles";
import { type FrameNode, flameLayout } from "@/lib/charts/flame";
import { SERIES_COLORS } from "@/lib/workbench/palette";

/*
 * Mock-up: every kind of chart the app is expected to need, drawn in its style with
 * made-up data from a robot arm's working day. Nothing here is wired to the engine.
 */

const INDIGO = SERIES_COLORS[0];
const GRID = "#eeeef1";
const MUTED = "#a1a1aa";

/** A repeatable pseudo-random number in [0, 1), so the mock-up looks the same every time. */
function noise(n: number): number {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
}

/** A smooth curve through points, as an SVG path (Catmull-Rom turned into Béziers). */
function smooth(points: [number, number][]): string {
  let d = `M${points[0][0]},${points[0][1]}`;
  for (let i = 0; i < points.length - 1; i++) {
    const [p0, p1, p2, p3] = [
      points[Math.max(0, i - 1)],
      points[i],
      points[i + 1],
      points[Math.min(points.length - 1, i + 2)],
    ];
    const c1 = [p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6];
    const c2 = [p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6];
    d += ` C${c1[0].toFixed(1)},${c1[1].toFixed(1)} ${c2[0].toFixed(1)},${c2[1].toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }
  return d;
}

function Section({
  title,
  about,
  action,
  children,
}: {
  title: string;
  about: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <figure className="mb-24">
      <figcaption className="mb-6 flex items-start justify-between gap-6">
        <div>
          <h2 className="text-[15px] font-semibold tracking-tighter text-zinc-900">
            {title}
          </h2>
          <p className="text-[13px] text-zinc-500">{about}</p>
        </div>
        {action}
      </figcaption>
      {children}
    </figure>
  );
}

function Select({ children }: { children: ReactNode }) {
  return (
    <span className={clsx(PILL_BUTTON, HAIRLINE, "gap-1.5 px-3 text-zinc-700")}>
      {children}
      <ArrowDown2Icon className="size-3.5 text-zinc-400" />
    </span>
  );
}

/**
 * The column's left edge, measured from the window's: what lines labels inside a
 * full-width chart up with the titles above it. Matches `max-w-5xl px-8` on the page.
 */
const GUTTER = "max(2rem, calc((100vw - 64rem) / 2 + 2rem))";

/**
 * Lets a chart break out of the centred column and run the full width of the window,
 * as in the main reference, while titles and numbers stay in the column.
 */
function Bleed({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      data-testid="chart-body"
      className={clsx("relative ml-[calc(50%-50vw)] w-screen", className)}
      style={{ "--gutter": GUTTER } as React.CSSProperties}
    >
      {children}
    </div>
  );
}

/** A label along a full-width axis, kept inside the window at both ends. */
function EdgeLabel({
  at,
  children,
  className,
}: {
  at: number;
  children: ReactNode;
  className?: string;
}) {
  return (
    <span
      className={clsx(
        "absolute whitespace-nowrap",
        at <= 0.02
          ? "translate-x-0"
          : at >= 0.98
            ? "-translate-x-full"
            : "-translate-x-1/2",
        className,
      )}
      style={{ left: `${at * 100}%` }}
    >
      {children}
    </span>
  );
}

/* ---------------------------------------------------------------- session */

const HOURS = ["08:00", "10:00", "12:00", "14:00", "16:00", "18:00"];

function load(t: number, day: "today" | "yesterday"): number {
  if (day === "yesterday") {
    return 0.42 + 0.22 * Math.sin(t * 5.2 + 0.4) + 0.06 * Math.sin(t * 17);
  }
  // A quiet morning, a busy stretch after lunch, and a fault around three.
  const busy = Math.exp(-((t - 0.62) ** 2) / 0.02) * 0.4;
  return 0.2 + 0.1 * Math.sin(t * 7 + 1) + busy + 0.04 * Math.sin(t * 23);
}

const PINS = [
  { at: 0.18, label: "Configuration changed", Icon: GearSettingIcon },
  { at: 0.45, label: "Agent run", Icon: AiSquareSparkleIcon },
  { at: 0.7, label: "Arm stalled", Icon: AlertTriangleIcon, fault: true },
];

/** Where "now" is on the session chart. */
const NOW = 0.78;

function Stat({
  label,
  value,
  change,
  good,
  dot,
}: {
  label: string;
  value: string;
  change: string;
  /** Whether the change is good news, bad news, or neither. */
  good?: boolean;
  dot?: string;
}) {
  return (
    <div>
      <dt className="flex items-center gap-1.5 text-[13px] text-zinc-500">
        {label}
        {dot && (
          <span
            aria-hidden
            className="size-1.5 rounded-full"
            style={{ backgroundColor: dot }}
          />
        )}
      </dt>
      <dd className="text-[15px] font-medium tabular-nums tracking-tighter text-zinc-900">
        {value}
      </dd>
      <dd
        className={clsx(
          "mt-1 inline-block rounded-md px-1.5 text-[11px] tabular-nums",
          good === true && "bg-emerald-50 text-emerald-700",
          good === false && "bg-red-50 text-red-700",
          good === undefined && "bg-zinc-100 text-zinc-600",
        )}
      >
        {change}
      </dd>
    </div>
  );
}

function SessionChart() {
  const W = 1000;
  const H = 260;
  const top = 40;
  const series = (day: "today" | "yesterday") =>
    Array.from({ length: 41 }, (_, i): [number, number] => {
      const t = i / 40;
      return [t * W, top + (1 - load(t, day)) * (H - top)];
    });
  const today = series("today").filter(([x]) => x <= NOW * W + 1);
  const yesterday = series("yesterday");
  const area = (points: [number, number][]) =>
    `${smooth(points)} L${points.at(-1)?.[0]},${H} L0,${H} Z`;

  return (
    <>
      <dl className="mb-10 flex gap-12">
        <Stat label="Motor load" value="38 %" change="+4 %" dot={INDIGO} />
        <Stat
          label="Same time yesterday"
          value="34 %"
          change="steady"
          dot={MUTED}
        />
        <Stat label="Moves" value="1,284" change="+12 %" good />
        <Stat label="Faults" value="3" change="+2" good={false} />
      </dl>

      <Bleed>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          className="h-[26rem] w-full overflow-visible"
          role="img"
        >
          <title>Motor load today compared with yesterday</title>
          <defs>
            <linearGradient id="today-fill" x1="0" x2="0" y1="0" y2="1">
              <stop offset="0" stopColor={INDIGO} stopOpacity="0.14" />
              <stop offset="1" stopColor={INDIGO} stopOpacity="0" />
            </linearGradient>
            <linearGradient id="yesterday-fill" x1="0" x2="0" y1="0" y2="1">
              <stop offset="0" stopColor="#71717a" stopOpacity="0.08" />
              <stop offset="1" stopColor="#71717a" stopOpacity="0" />
            </linearGradient>
          </defs>
          {PINS.map((pin) => (
            <line
              key={pin.label}
              x1={pin.at * W}
              x2={pin.at * W}
              y1={14}
              y2={H}
              stroke={GRID}
              strokeDasharray="3 4"
              vectorEffect="non-scaling-stroke"
            />
          ))}
          <path d={area(yesterday)} fill="url(#yesterday-fill)" />
          <path
            d={smooth(yesterday)}
            fill="none"
            stroke="#d4d4d8"
            strokeWidth="1.5"
            vectorEffect="non-scaling-stroke"
          />
          <path d={area(today)} fill="url(#today-fill)" />
          <path
            d={smooth(today)}
            fill="none"
            stroke={INDIGO}
            strokeWidth="2"
            vectorEffect="non-scaling-stroke"
          />
          <line
            x1={NOW * W}
            x2={NOW * W}
            y1={14}
            y2={H}
            stroke={INDIGO}
            strokeWidth="1.5"
            vectorEffect="non-scaling-stroke"
          />
        </svg>

        {/* Things that happened, pinned to when they happened. */}
        {PINS.map(({ at, label, Icon, fault }) => (
          <span
            key={label}
            title={label}
            className={clsx(
              "absolute -top-3 grid size-7 -translate-x-1/2 place-items-center rounded-full bg-white",
              HAIRLINE,
              fault ? "text-red-500" : "text-zinc-500",
            )}
            style={{ left: `${at * 100}%` }}
          >
            <Icon className="size-3.5" />
          </span>
        ))}

        <div className="relative mx-6 mt-3 h-6 text-[11px] tabular-nums text-zinc-400">
          {HOURS.map((hour, i) =>
            // An hour label right under the "now" marker would be covered by it.
            Math.abs(i / (HOURS.length - 1) - NOW) < 0.06 ? null : (
              <EdgeLabel key={hour} at={i / (HOURS.length - 1)}>
                {hour}
              </EdgeLabel>
            ),
          )}
          <span
            className="absolute -top-0.5 -translate-x-1/2 rounded-full bg-zinc-100 px-2 py-0.5 text-zinc-700"
            style={{ left: `${NOW * 100}%` }}
          >
            15:48
          </span>
        </div>
      </Bleed>
    </>
  );
}

/* -------------------------------------------------------------------- cpu */

const PROCESSES = ["viam-server", "motion", "camera", "disrupt module"];

function CpuChart() {
  const W = 1000;
  const H = 200;
  const samples = 16;
  const lines = PROCESSES.map((_, p) =>
    Array.from({ length: samples }, (_, i): [number, number] => {
      const base = [34, 52, 18, 8][p];
      const swing = [14, 30, 10, 4][p];
      const value = base + (noise(p * 31 + i) - 0.5) * 2 * swing;
      return [(i / (samples - 1)) * W, H - (Math.max(1, value) / 100) * H];
    }),
  );
  const latest = lines.map((points) =>
    Math.round(100 - ((points.at(-1)?.[1] ?? H) / H) * 100),
  );

  return (
    <>
      <ul className="mb-10 flex gap-6">
        {PROCESSES.map((name, i) => (
          <li key={name} className="flex items-baseline gap-1.5 text-[13px]">
            <span
              aria-hidden
              className="size-2 self-center rounded-full"
              style={{ backgroundColor: SERIES_COLORS[i] }}
            />
            <span className="text-zinc-500">{name}</span>
            <span className="font-medium tabular-nums text-zinc-900">
              {latest[i]} %
            </span>
          </li>
        ))}
      </ul>
      <Bleed>
        <svg
          viewBox={`0 0 ${W} ${H}`}
          preserveAspectRatio="none"
          className="h-64 w-full overflow-visible"
          role="img"
        >
          <title>Processor use by process over the last 15 minutes</title>
          {[0, 0.25, 0.5, 0.75, 1].map((f) => (
            <line
              key={f}
              x1="0"
              x2={W}
              y1={f * H}
              y2={f * H}
              stroke={GRID}
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {lines.map((points, i) => (
            <polyline
              key={PROCESSES[i]}
              points={points.map((p) => p.join(",")).join(" ")}
              fill="none"
              stroke={SERIES_COLORS[i]}
              strokeWidth="1.5"
              strokeLinejoin="round"
              vectorEffect="non-scaling-stroke"
            />
          ))}
        </svg>
        {/* Value labels sit on their grid lines, lined up with the column above. */}
        <div className="pointer-events-none absolute inset-y-0 left-(--gutter) text-[11px] tabular-nums text-zinc-400">
          {[100, 75, 50, 25].map((v) => (
            <span
              key={v}
              className="absolute -translate-y-full whitespace-nowrap pb-0.5"
              style={{ top: `${((100 - v) / 100) * 16}rem` }}
            >
              {v} %
            </span>
          ))}
        </div>
        <div className="relative mx-6 mt-3 h-6 text-[11px] tabular-nums text-zinc-400">
          {["15:33", "15:38", "15:43", "15:48"].map((label, i) => (
            <EdgeLabel key={label} at={i / 3}>
              {label}
            </EdgeLabel>
          ))}
        </div>
      </Bleed>
    </>
  );
}

/* ------------------------------------------------------------------ flame */

const leaf = (name: string, self: number): FrameNode => ({
  name,
  self,
  children: [],
});

const CALLS: FrameNode = {
  name: "all",
  self: 0,
  children: [
    {
      name: "viam-server",
      self: 40,
      children: [
        {
          name: "motion.Move",
          self: 30,
          children: [
            {
              name: "planner.cbirrt",
              self: 60,
              children: [
                {
                  name: "ik.Solve",
                  self: 120,
                  children: [leaf("kinematics.Forward", 90)],
                },
                {
                  name: "collision.Check",
                  self: 80,
                  children: [leaf("mesh.Distance", 140)],
                },
              ],
            },
            {
              name: "arm.MoveThrough",
              self: 20,
              children: [leaf("serial.Write", 50), leaf("joints.Read", 40)],
            },
          ],
        },
        {
          name: "grpc.Serve",
          self: 30,
          children: [leaf("proto.Marshal", 45), leaf("tls.Write", 25)],
        },
      ],
    },
    {
      name: "camera",
      self: 20,
      children: [leaf("frame.Capture", 70), leaf("jpeg.Encode", 110)],
    },
    {
      name: "disrupt module",
      self: 10,
      children: [leaf("samples.Batch", 30), leaf("zstd.Compress", 35)],
    },
  ],
};

/** The program each frame belongs to, which decides its colour. */
const PROGRAMS = [
  { name: "viam-server", color: SERIES_COLORS[0] },
  { name: "camera", color: SERIES_COLORS[2] },
  { name: "disrupt module", color: SERIES_COLORS[5] },
];

/** A colour mixed towards white, for a fill that dark text can sit on. */
function tint(hex: string, amount: number): string {
  const value = Number.parseInt(hex.slice(1), 16);
  const mix = (channel: number) =>
    Math.round(channel + (255 - channel) * amount)
      .toString(16)
      .padStart(2, "0");
  return `#${mix(value >> 16)}${mix((value >> 8) & 0xff)}${mix(value & 0xff)}`;
}

function FlameGraph() {
  const blocks = flameLayout(CALLS, { minWidth: 0.004 });
  const programOf = (id: string) =>
    PROGRAMS.find((p) => id.split("/")[1]?.endsWith(`:${p.name}`)) ??
    PROGRAMS[0];
  const rows = Math.max(...blocks.map((b) => b.depth)) + 1;
  const ROW = 26;

  return (
    <>
      <ul className="mb-5 flex gap-6">
        {PROGRAMS.map((program) => (
          <li
            key={program.name}
            className="flex items-center gap-1.5 text-[13px] text-zinc-500"
          >
            <span
              aria-hidden
              className="size-2.5 rounded-sm"
              style={{ backgroundColor: tint(program.color, 0.6) }}
            />
            {program.name}
          </li>
        ))}
      </ul>
      <Bleed className="px-4">
        <div className="relative" style={{ height: rows * ROW }}>
          {blocks.map((block) => {
            const color = programOf(block.id).color;
            const share = Math.round(block.value / 10.15);
            return (
              <div
                key={block.id}
                title={`${block.name}: ${share} % of samples`}
                className="absolute truncate rounded-[3px] px-1.5 font-mono text-[11px] leading-6 text-zinc-800 hover:brightness-95"
                style={{
                  top: block.depth * ROW,
                  left: `calc(${block.x0 * 100}% + 1px)`,
                  width: `calc(${(block.x1 - block.x0) * 100}% - 2px)`,
                  height: ROW - 2,
                  backgroundColor:
                    block.depth === 0
                      ? "#f4f4f5"
                      : tint(color, 0.45 + block.depth * 0.08),
                }}
              >
                {block.name}
              </div>
            );
          })}
        </div>
      </Bleed>
    </>
  );
}

/* ------------------------------------------------------------------ agent */

type Kind = "read" | "plan" | "move" | "wait" | "refused";

interface Step {
  name: string;
  tool: string;
  depth: number;
  /** Start and length in seconds. */
  start: number;
  length: number;
  kind: Kind;
}

const STEPS: Step[] = [
  {
    name: "Pick up the blue block",
    tool: "Claude Code",
    depth: 0,
    start: 0,
    length: 22,
    kind: "plan",
  },
  {
    name: "List components",
    tool: "machine",
    depth: 1,
    start: 0.4,
    length: 0.6,
    kind: "read",
  },
  {
    name: "Look for the block",
    tool: "wrist_cam",
    depth: 1,
    start: 1.2,
    length: 2.1,
    kind: "read",
  },
  {
    name: "Plan the approach",
    tool: "motion",
    depth: 1,
    start: 3.6,
    length: 2.4,
    kind: "plan",
  },
  {
    name: "Move above the block",
    tool: "arm",
    depth: 1,
    start: 6.2,
    length: 6.1,
    kind: "wait",
  },
  {
    name: "Move above the block",
    tool: "arm",
    depth: 2,
    start: 12.3,
    length: 3.2,
    kind: "move",
  },
  {
    name: "Lower through the table",
    tool: "arm",
    depth: 1,
    start: 15.8,
    length: 0.9,
    kind: "refused",
  },
  {
    name: "Plan a lower path",
    tool: "motion",
    depth: 1,
    start: 16.9,
    length: 1.6,
    kind: "plan",
  },
  {
    name: "Lower to the block",
    tool: "arm",
    depth: 1,
    start: 18.7,
    length: 2.6,
    kind: "move",
  },
];

const KINDS: Record<Kind, { label: string; className: string }> = {
  read: { label: "Reads", className: "bg-zinc-200" },
  plan: { label: "Plans", className: "bg-indigo-200" },
  move: { label: "Moves", className: "bg-indigo-500" },
  wait: {
    label: "Waiting for you",
    className:
      "bg-[repeating-linear-gradient(135deg,#e0e7ff_0_5px,#f5f7ff_5px_10px)] shadow-[inset_0_0_0_1px_#c7d2fe]",
  },
  refused: { label: "Refused", className: "bg-red-400" },
};

const SPAN = 30;
const PLAYHEAD = 21.3;

function AgentTimeline() {
  return (
    <>
      <dl className="mb-6 grid grid-cols-4 gap-px overflow-hidden rounded-2xl bg-zinc-100">
        {[
          ["Duration", "21.3 s"],
          ["Calls", "8"],
          ["Waiting for you", "6.1 s"],
          ["Refused", "1"],
        ].map(([label, value]) => (
          <div key={label} className="bg-white px-4 py-3">
            <dt className="text-[13px] text-zinc-500">{label}</dt>
            <dd className="text-[15px] font-medium tabular-nums tracking-tighter text-zinc-900">
              {value}
            </dd>
          </div>
        ))}
      </dl>

      <Bleed className="grid grid-cols-[calc(var(--gutter)+18rem)_1fr] pr-8 text-[13px]">
        <div className="h-7 pl-(--gutter) text-zinc-400">Steps</div>
        <div className="relative h-7 text-[11px] tabular-nums text-zinc-400">
          {[0, 10, 20, 30].map((s) => (
            <span
              key={s}
              className={clsx(
                "absolute whitespace-nowrap",
                s > 0 && "-translate-x-1/2",
                s === SPAN && "-translate-x-full",
              )}
              style={{ left: `${(s / SPAN) * 100}%` }}
            >
              {s} s
            </span>
          ))}
        </div>

        {STEPS.map((step, i) => (
          <div key={`${step.name}${i}`} className="contents">
            <div
              className="flex h-8 items-center gap-2 truncate"
              style={{
                paddingLeft: `calc(var(--gutter) + ${step.depth * 16}px)`,
              }}
            >
              <span
                className={clsx(
                  step.depth === 0 ? "font-medium tracking-tighter" : "",
                  step.kind === "refused" ? "text-red-700" : "text-zinc-900",
                )}
              >
                {step.name}
              </span>
              <span className="text-zinc-400">{step.tool}</span>
            </div>
            <div className="relative h-8">
              {[10, 20].map((s) => (
                <span
                  key={s}
                  aria-hidden
                  className="absolute inset-y-0 w-px bg-zinc-100"
                  style={{ left: `${(s / SPAN) * 100}%` }}
                />
              ))}
              <span
                className={clsx(
                  "absolute top-1.5 grid h-5 min-w-1 place-items-center rounded-md text-white",
                  KINDS[step.kind].className,
                )}
                style={{
                  left: `${(step.start / SPAN) * 100}%`,
                  width: `${(step.length / SPAN) * 100}%`,
                }}
              >
                {step.kind === "refused" && <XIcon className="size-3" />}
              </span>
              <span
                className="absolute top-1.5 pl-2 text-[11px] leading-5 tabular-nums text-zinc-400"
                style={{
                  left: `${((step.start + step.length) / SPAN) * 100}%`,
                }}
              >
                {step.length.toFixed(1)} s
              </span>
            </div>
          </div>
        ))}

        <div />
        <div className="relative h-0">
          {/* Where playback is: the line runs up through every row. */}
          <span
            aria-hidden
            className="absolute bottom-0 w-px bg-zinc-900"
            style={{
              left: `${(PLAYHEAD / SPAN) * 100}%`,
              height: STEPS.length * 32,
            }}
          />
          <span
            aria-hidden
            className="absolute size-2 -translate-x-1/2 -translate-y-1 rounded-full bg-zinc-900"
            style={{
              left: `${(PLAYHEAD / SPAN) * 100}%`,
              bottom: STEPS.length * 32,
            }}
          />
        </div>
      </Bleed>

      <ul className="mt-6 flex gap-5 text-[13px] text-zinc-500">
        {Object.values(KINDS).map((kind) => (
          <li key={kind.label} className="flex items-center gap-1.5">
            <span
              aria-hidden
              className={clsx("h-2.5 w-4 rounded-[3px]", kind.className)}
            />
            {kind.label}
          </li>
        ))}
      </ul>
    </>
  );
}

/* -------------------------------------------------------------- loop timing */

function LoopTiming() {
  // Control loop periods around a 10 ms target, with a small tail of late cycles.
  const bins = Array.from({ length: 36 }, (_, i) => {
    const ms = 9.3 + i * 0.075;
    const body = Math.exp(-((ms - 10) ** 2) / 0.018);
    const tail = ms > 10.6 ? 0.025 * Math.exp(-(ms - 10.6) / 0.9) : 0;
    return { ms, share: body + tail + noise(i) * 0.008 };
  });
  const most = Math.max(...bins.map((b) => b.share));
  const at = (ms: number) => ((ms - 9.3) / (36 * 0.075)) * 100;

  return (
    <>
      <dl className="mb-8 flex gap-12">
        <Stat label="Target" value="10.00 ms" change="100 Hz" />
        <Stat label="Median" value="10.02 ms" change="+0.02 ms" good />
        <Stat
          label="99th percentile"
          value="11.84 ms"
          change="+1.84 ms"
          good={false}
        />
        <Stat
          label="Late cycles"
          value="0.3 %"
          change="18 of 6,000"
          good={false}
        />
      </dl>
      <Bleed>
        <div className="relative h-56">
          <div className="absolute inset-0 flex items-end gap-0.5">
            {bins.map((bin) => (
              <span
                key={bin.ms}
                className="flex-1 rounded-t"
                style={{
                  height: `${(bin.share / most) * 100}%`,
                  backgroundColor: bin.ms > 10.6 ? SERIES_COLORS[7] : INDIGO,
                  opacity: bin.ms > 10.6 ? 0.85 : 1,
                }}
              />
            ))}
          </div>
          {[
            { ms: 10.02, label: "median" },
            { ms: 11.84, label: "99th" },
          ].map((mark) => (
            <span
              key={mark.label}
              className="absolute -top-5 bottom-0 border-l border-dashed border-zinc-400 pl-1.5 text-[11px] text-zinc-500"
              style={{ left: `${at(mark.ms)}%` }}
            >
              {mark.label}
            </span>
          ))}
        </div>
        <div className="relative mx-6 mt-3 h-6 text-[11px] tabular-nums text-zinc-400">
          {[9.3, 10, 10.6, 11.3, 12].map((ms) => (
            <EdgeLabel key={ms} at={at(ms) / 100}>
              {ms.toFixed(1)} ms
            </EdgeLabel>
          ))}
        </div>
      </Bleed>
    </>
  );
}

/* ------------------------------------------------------------------- page */

export default function ChartsMock() {
  return (
    <main className="mx-auto max-w-5xl px-8 py-16 tracking-tight text-zinc-900">
      {/* The charts run the full width of the window; nothing else should. */}
      <h1 className="mb-1 text-xl font-semibold tracking-tighter">Charts</h1>
      <p className="mb-16 text-[13px] text-zinc-500">
        Every kind of chart the app is expected to need, with made-up data from
        one robot arm&apos;s day. The live traces are on the main screen.
      </p>

      <Section
        title="Session"
        about="How today compares with yesterday, with what happened pinned to when it happened."
        action={<Select>Today</Select>}
      >
        <SessionChart />
      </Section>

      <Section
        title="Processor use"
        about="Each program on the robot's computer, sampled every minute."
        action={<Select>Last 15 minutes</Select>}
      >
        <CpuChart />
      </Section>

      <Section
        title="Where the time goes"
        about="Sampled calls in the robot's software. Wider means more time; each row is called by the one above."
        action={<Select>Last 15 minutes</Select>}
      >
        <FlameGraph />
      </Section>

      <Section
        title="Agent run"
        about="Every call an agent made, on the same clock as the robot's signals."
      >
        <AgentTimeline />
      </Section>

      <Section
        title="Control loop timing"
        about="How long each cycle of the arm's control loop took. Red cycles were late."
      >
        <LoopTiming />
      </Section>
    </main>
  );
}
