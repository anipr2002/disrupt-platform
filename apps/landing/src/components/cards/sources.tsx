"use client";

import { BorderBeam } from "border-beam";
import { clsx } from "clsx";
import { type ReactNode, useContext, useEffect, useId, useRef } from "react";
import { clock as clockText } from "~/lib/drive";
import { Playing, useFrame, useScene } from "~/lib/motion";
import { linePath, wave } from "~/lib/signals";
import {
  arrivals,
  hex,
  logStamp,
  messageBytes,
  type StartPhase,
  sample,
  startLine,
  startSummary,
  topicRate,
  wheelSpeed,
} from "~/lib/sources";
import { Icon } from "../brand/icons";
import { MakerMark } from "../brand/maker-marks";
import { Cursor } from "../cursor";
import { CameraVideo } from "../drive/camera";
import { RecordingClock, useClock } from "../drive/clock";
import { LENGTH } from "../drive/data";
import {
  Button,
  FLOATING,
  LiveDot,
  Measured,
  Num,
  Pill,
  Rolling,
  SERIES,
  Segmented,
  Topic,
} from "./kit";

/*
 * The cards of the sources' row, drawn as Linear draws its own: one part in focus,
 * sharp and lit, and what it opens onto larger than the card, cut by its edge and
 * fading into the ground (`.fade-*` in globals.css) rather than boxed in.
 */

/* ------------------------------------------------------------------ pieces */

/**
 * A topic's last few seconds of messages as ticks sliding left, the newest at the right
 * edge: a 50 Hz topic is nearly a solid bar, a 0.4 Hz one a lone mark. Drawn straight
 * into its path on each frame, so live data never goes through React.
 */
function ArrivalStrip({
  rate,
  seed,
  width,
  height = 16,
  seconds = 3,
  live = true,
}: {
  rate: number;
  seed: number;
  width: number;
  height?: number;
  seconds?: number;
  live?: boolean;
}) {
  const root = useRef<SVGSVGElement>(null);
  const path = useRef<SVGPathElement>(null);
  const id = useId();
  const draw = (t: number) =>
    arrivals(rate, seed, t, seconds)
      .map((age) => {
        const x = width - 1 - (age / seconds) * (width - 2);
        return `M${x.toFixed(1)} 0v${height}`;
      })
      .join("");
  useFrame(root, (t) => {
    path.current?.setAttribute("d", live ? draw(t) : "");
  });
  return (
    <svg
      ref={root}
      width={width}
      height={height}
      viewBox={`0 0 ${width} ${height}`}
      aria-hidden="true"
      className="block"
    >
      <defs>
        <linearGradient id={id} x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stopColor="#818cf8" stopOpacity="0" />
          <stop offset="0.7" stopColor="#818cf8" stopOpacity="0.55" />
          <stop offset="1" stopColor="#a5b4fc" stopOpacity="1" />
        </linearGradient>
      </defs>
      <path
        ref={path}
        d={live ? draw(12) : ""}
        stroke={`url(#${id})`}
        strokeWidth={1}
        shapeRendering="crispEdges"
      />
    </svg>
  );
}

/** Messages per column of a track: steady, with nothing where `gaps` say. */
function density(
  seed: number,
  columns: number,
  gaps: readonly (readonly [number, number])[] = [],
) {
  return Array.from({ length: columns }, (_, i) =>
    gaps.some(([a, b]) => i >= a && i < b)
      ? 0
      : 0.6 + 0.22 * wave(seed, i * 0.35) + 0.1 * wave(seed + 7, i * 1.7),
  );
}

/** A track of the timeline: a grey tick per column, as tall as its count. */
function Track({ values, height = 16 }: { values: number[]; height?: number }) {
  return (
    <div className="flex flex-1 items-end gap-px" style={{ height }}>
      {values.map((v, i) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: a track's columns keep their order
          key={i}
          className="flex-1 rounded-[1px] bg-zinc-300"
          style={{
            height: `${v ? Math.max(18, v * 100).toFixed(1) : 0}%`,
            opacity: Number((0.45 + v * 0.55).toFixed(3)),
          }}
        />
      ))}
    </div>
  );
}

/** Which recording a row is of, when two are open: A or B. */
function Run({ run }: { run: "A" | "B" }) {
  return (
    <span className="flex size-[18px] shrink-0 items-center justify-center rounded-[5px] bg-zinc-100 text-[10.5px] font-medium text-zinc-500">
      {run}
    </span>
  );
}

/** A file's format as a small mono tag, in the place an icon would take. */
function Format({ children }: { children: string }) {
  return (
    <span className="flex h-7 w-[46px] shrink-0 items-center justify-center rounded-[8px] bg-zinc-100 font-mono text-[10px] tracking-normal text-zinc-500 shadow-[inset_0_0_0_1px_rgb(255_255_255/0.04)]">
      {children}
    </span>
  );
}

/* ------------------------------------------------------------ foxglove_bridge */

const BRIDGE_TOPICS = [
  ["/tf", "foxglove.FrameTransform", "protobuf", 50],
  ["/wheels/speed", "rover.WheelSpeeds", "json", 10],
  ["/gps/fix", "foxglove.LocationFix", "protobuf", 5],
  ["/mode", "rover.Mode", "json", 2],
  ["/battery", "rover.Battery", "json", 1],
  ["/rosout", "foxglove.Log", "protobuf", 0.4],
] as const;

/**
 * Connecting to foxglove_bridge: the address in focus, and once it answers, every topic
 * with its schema, its messages arriving and its rate, running off the card's foot.
 */
export function BridgeCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1500, 450, 6500]);
  const playing = useContext(Playing);
  const rates = useRef<(HTMLSpanElement | null)[]>([]);
  useFrame(root, (t) => {
    const at = Math.floor(t * 2) / 2;
    BRIDGE_TOPICS.forEach(([, , , nominal], i) => {
      const el = rates.current[i];
      if (el) el.textContent = topicRate(nominal, i, at);
    });
  });
  const connected = step === 2;
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-[52px] left-1/2 w-[452px] -translate-x-1/2">
        <BorderBeam
          size="pulse-inner"
          colorVariant="ocean"
          theme="dark"
          strength={0.8}
          active={connected && playing}
        >
          <div className="flex h-[52px] items-center gap-2.5 rounded-full bg-white py-1.5 pr-1.5 pl-5 shadow-[0_0_0_1px_rgb(255_255_255/0.09),inset_0_1px_0_rgb(255_255_255/0.06),0_12px_32px_rgb(0_0_0/0.5)]">
            {connected ? (
              <LiveDot />
            ) : (
              <Icon name="link" className="size-3.5 shrink-0 text-zinc-400" />
            )}
            <Num className="flex-1 text-[13.5px] text-zinc-900">
              ws://robot.local:8765
              {!connected && (
                <span className="caret ml-0.5 inline-block h-4 w-px translate-y-[3px] bg-zinc-900" />
              )}
            </Num>
            <Button
              primary={!connected}
              pressed={step === 1}
              className="h-10 w-[108px]"
            >
              {connected ? "Connected" : "Connect"}
            </Button>
          </div>
        </BorderBeam>
      </div>

      <p
        className="absolute inset-x-0 top-[118px] flex items-center justify-center gap-2 text-[12px] text-zinc-500 transition-opacity duration-500"
        style={{ opacity: connected ? 1 : 0 }}
      >
        foxglove_bridge
        <span className="size-0.5 rounded-full bg-zinc-400" />
        <Num className="text-[11.5px]">foxglove.sdk.v1</Num>
        <span className="size-0.5 rounded-full bg-zinc-400" />
        <span>
          <Num className="text-zinc-800">{BRIDGE_TOPICS.length}</Num> topics
        </span>
      </p>

      <div className="fade-b absolute top-[164px] -right-6 -bottom-10 left-7">
        <div
          className={clsx(
            "h-full rounded-tl-[18px] rounded-tr-[18px] bg-white pr-12 pl-4",
            FLOATING,
          )}
        >
          <div className="flex h-10 items-center gap-3 text-[11.5px] text-zinc-400">
            <span className="flex-1">Topic</span>
            <span className="w-[148px]">Last 3 s</span>
            <span className="w-[68px] text-right">Rate</span>
          </div>
          <ul>
            {BRIDGE_TOPICS.map(([name, schema, encoding, nominal], i) => (
              <li
                key={name}
                className="flex h-[50px] items-center gap-3 border-t border-zinc-100"
                style={{
                  transition:
                    "opacity 500ms var(--ease-out), translate 500ms var(--ease-out)",
                  transitionDelay: connected ? `${i * 55}ms` : "0ms",
                  opacity: connected ? 1 : 0,
                  translate: connected ? "0 0" : "0 6px",
                }}
              >
                <div className="min-w-0 flex-1 leading-tight">
                  <Topic className="block truncate text-[12.5px]">{name}</Topic>
                  <span className="block truncate text-[11px] text-zinc-400">
                    {schema} · {encoding}
                  </span>
                </div>
                <ArrivalStrip
                  rate={nominal}
                  seed={i + 1}
                  width={148}
                  live={connected}
                />
                <span className="flex w-[68px] items-baseline justify-end gap-1">
                  <Num className="text-[12.5px] text-zinc-900">
                    <span
                      ref={(el) => {
                        rates.current[i] = el;
                      }}
                    >
                      {nominal.toFixed(1)}
                    </span>
                  </Num>
                  <span className="text-[11px] text-zinc-400">Hz</span>
                </span>
              </li>
            ))}
          </ul>
        </div>
      </div>

      <Cursor
        x={step === 0 ? 300 : 448}
        y={step === 0 ? 150 : 78}
        pressed={step === 1}
        hidden={connected}
      />
    </div>
  );
}

/* ------------------------------------------------------------------ rosbridge */

const DEFINITIONS = {
  "/battery": {
    type: "sensor_msgs/msg/BatteryState",
    bytes: 140,
    lines: [
      "std_msgs/Header header",
      "float32 voltage",
      "float32 temperature",
      "float32 current",
      "float32 charge",
      "float32 capacity",
      "float32 design_capacity",
      "float32 percentage",
      "uint8 power_supply_status",
      "uint8 power_supply_health",
      "uint8 power_supply_technology",
      "bool present",
      "float32[] cell_voltage",
      "float32[] cell_temperature",
      "string location",
      "string serial_number",
    ],
  },
  "/cmd_vel": {
    type: "geometry_msgs/msg/Twist",
    bytes: 52,
    lines: [
      "geometry_msgs/Vector3 linear",
      "  float64 x",
      "  float64 y",
      "  float64 z",
      "geometry_msgs/Vector3 angular",
      "  float64 x",
      "  float64 y",
      "  float64 z",
    ],
  },
  "/imu": {
    type: "sensor_msgs/msg/Imu",
    bytes: 328,
    lines: [
      "std_msgs/Header header",
      "geometry_msgs/Quaternion orientation",
      "float64[9] orientation_covariance",
      "geometry_msgs/Vector3 angular_velocity",
      "float64[9] angular_velocity_covariance",
      "geometry_msgs/Vector3 linear_acceleration",
      "float64[9] linear_acceleration_covariance",
    ],
  },
} as const;

const SHOWN = ["/battery", "/imu", "/cmd_vel"] as const;
const ROS_TOPICS = ["/battery", "/cmd_vel", "/imu", "/odom", "/scan", "/tf"];
/** Bytes on each line of the dump, and its lines. */
const DUMP_WIDTH = 22;
const DUMP_LINES = 3;

/**
 * rosbridge's topics behind, the definition rosapi gives for the chosen one in front,
 * and under them the first bytes of its message as ROS sent them, header first.
 */
export function RosbridgeCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [2800, 2800, 2800], 0);
  const topic = SHOWN[step] ?? "/battery";
  const definition = DEFINITIONS[topic];
  const row = ROS_TOPICS.indexOf(topic);
  const bytes = messageBytes(topic, DUMP_WIDTH * DUMP_LINES);
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex items-center justify-between">
        <Segmented options={["foxglove_bridge", "rosbridge"]} chosen={1} />
        <Pill className="gap-2">
          <LiveDot className="size-1.5" />
          ROS 2 Jazzy
        </Pill>
      </div>

      <ul className="fade-b-soft absolute top-[84px] left-4 flex w-[168px] flex-col gap-0.5">
        {ROS_TOPICS.map((name) => (
          <li
            key={name}
            className={clsx(
              "flex h-9 items-center rounded-[10px] px-3 transition-colors duration-200",
              name === topic ? "bg-indigo-50" : "bg-transparent",
            )}
          >
            <Topic
              className={clsx(
                "text-[12.5px] transition-colors duration-200",
                name === topic ? "text-indigo-700" : "text-zinc-500",
              )}
            >
              {name}
            </Topic>
          </li>
        ))}
      </ul>

      <div
        className={clsx(
          "absolute top-[78px] right-7 left-[172px] h-[292px] overflow-hidden rounded-[18px] bg-white",
          FLOATING,
        )}
      >
        <div className="flex h-11 items-center justify-between gap-2 border-b border-zinc-100 px-4">
          <Topic className="truncate text-[12px] text-zinc-900">
            {definition.type}
          </Topic>
          <span className="shrink-0 text-[11px] text-zinc-400">
            from rosapi
          </span>
        </div>
        <pre className="fade-b-soft h-[200px] overflow-hidden px-4 pt-3 font-mono text-[11.5px] leading-[1.6] tracking-normal">
          {definition.lines.map((line, i) => {
            const indent = line.length - line.trimStart().length;
            const [type, ...name] = line.trim().split(" ");
            return (
              <span
                // biome-ignore lint/suspicious/noArrayIndexKey: a definition's lines keep their order
                key={`${topic}-${i}`}
                className="block whitespace-pre"
              >
                {" ".repeat(indent)}
                <span className="text-zinc-400">{type}</span>{" "}
                <span className="text-zinc-800">{name.join(" ")}</span>
              </span>
            );
          })}
        </pre>
        <div className="absolute inset-x-0 bottom-0 flex h-11 items-center gap-1.5 border-t border-zinc-100 px-4 text-[11.5px] text-zinc-500">
          <Num className="text-zinc-900">{definition.bytes}</Num> bytes a
          message
        </div>
      </div>

      <div className="absolute top-[398px] right-0 left-7">
        <div className="mb-2.5 flex items-center gap-2 text-[11.5px] text-zinc-400">
          <Pill className="h-5 px-2 font-mono text-[10.5px]">cbor-raw</Pill>
          as ROS sent them, never decoded on the way
        </div>
        <div className="fade-br font-mono text-[11.5px] leading-[1.75] tracking-normal">
          {Array.from({ length: DUMP_LINES }, (_, line) => (
            <div
              // biome-ignore lint/suspicious/noArrayIndexKey: a dump's lines keep their order
              key={line}
              className="flex gap-3 whitespace-nowrap"
            >
              <span className="w-8 text-zinc-300">
                {(line * DUMP_WIDTH).toString(16).padStart(4, "0")}
              </span>
              <span className="flex gap-[7px]">
                {bytes
                  .slice(line * DUMP_WIDTH, (line + 1) * DUMP_WIDTH)
                  .map((byte, i) => {
                    const at = line * DUMP_WIDTH + i;
                    return (
                      <span
                        // biome-ignore lint/suspicious/noArrayIndexKey: a message's bytes keep their order
                        key={i}
                        className={
                          at < 4
                            ? "text-indigo-600"
                            : byte === 0
                              ? "text-zinc-300"
                              : "text-zinc-700"
                        }
                      >
                        {hex(byte)}
                      </span>
                    );
                  })}
              </span>
            </div>
          ))}
        </div>
      </div>

      <Cursor x={84} y={102 + row * 38} />
    </div>
  );
}

/* -------------------------------------------------------------- start a bridge */

/** Each place the app found that could start foxglove_bridge, as its home screen lists them. */
const START_GROUPS = [
  {
    mark: "ros",
    title: "This computer",
    detail: null,
    ways: [{ title: "ROS 2 Jazzy", detail: "/opt/ros/jazzy", distro: false }],
  },
  {
    mark: "docker",
    title: "Docker, OrbStack",
    detail: "Docker context orbstack",
    ways: [
      {
        title: "Beside talker",
        detail: "ROS 2 Jazzy, ros:jazzy, on robot_default",
        distro: false,
      },
      {
        title: "A new container",
        detail:
          "Sees only what runs inside it: Docker here runs in a virtual machine",
        distro: true,
      },
    ],
  },
  {
    mark: "docker",
    title: "pi@robot.local",
    detail: "Docker context robot, Docker Engine",
    ways: [
      {
        title: "A new container",
        detail: "On pi@robot.local's network, so it sees the ROS running there",
        distro: true,
      },
    ],
  },
] as const;

/** The way the pointer starts: the container already running ROS. */
const PRESSED = "Beside talker";

export function StartCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1500, 400, 2200, 4600]);
  const phase: StartPhase =
    step <= 1 ? "idle" : step === 2 ? "starting" : "running";
  const running = phase === "running";
  return (
    <div ref={root} className="absolute inset-0">
      <div className="fade-b-soft absolute top-16 right-9 -bottom-10 left-9">
        <section
          className={clsx(
            "h-full overflow-hidden rounded-t-[20px] bg-white",
            FLOATING,
          )}
        >
          <header className="flex h-16 items-center gap-3 px-4">
            <span className="flex size-9 shrink-0 items-center justify-center rounded-[10px] bg-zinc-100 shadow-[inset_0_1px_0_rgb(255_255_255/0.06)]">
              <MakerMark mark="docker" className="size-5 text-sky-600" />
            </span>
            <span className="min-w-0 flex-1 leading-tight">
              <span className="flex items-center gap-1.5 text-[13.5px] font-medium text-zinc-900">
                {running && <LiveDot className="size-1.5" />}
                Start foxglove_bridge yourself
              </span>
              <span className="mt-0.5 block truncate text-[11.5px] text-zinc-500">
                {startSummary(phase)}
              </span>
            </span>
          </header>
          {START_GROUPS.map((group) => (
            <div
              key={group.title}
              className="border-t border-zinc-200/70 px-4 pb-2"
            >
              <span className="flex h-9 items-center gap-2 text-[11.5px] text-zinc-500">
                <MakerMark
                  mark={group.mark}
                  className="size-3.5 shrink-0 text-zinc-400"
                />
                <span className="font-medium text-zinc-600">{group.title}</span>
                {group.detail && (
                  <span className="truncate">· {group.detail}</span>
                )}
              </span>
              <ul>
                {group.ways.map((way) => (
                  <StartWay
                    key={way.title}
                    title={way.title}
                    detail={way.detail}
                    distro={way.distro}
                    phase={way.title === PRESSED ? phase : "idle"}
                    pressed={way.title === PRESSED && step === 1}
                    dimmed={phase !== "idle" && way.title !== PRESSED}
                  />
                ))}
              </ul>
            </div>
          ))}
        </section>
      </div>

      <Cursor
        x={step === 0 ? 300 : 478}
        y={step === 0 ? 150 : 294}
        pressed={step === 1}
        hidden={step >= 2}
      />
    </div>
  );
}

/** One way to start it: what and where, and its button, as the app's `WayRow` draws it. */
function StartWay({
  title,
  detail,
  distro,
  phase,
  pressed,
  dimmed,
}: {
  title: string;
  detail: string;
  distro: boolean;
  phase: StartPhase;
  pressed: boolean;
  /** Another way's bridge is starting or running, so this one steps back. */
  dimmed: boolean;
}) {
  const line = startLine(phase);
  const running = phase === "running";
  return (
    <li
      className="flex h-14 items-center gap-3 transition-opacity duration-300"
      style={{ opacity: dimmed ? 0.4 : 1 }}
    >
      <div className="min-w-0 flex-1 leading-tight">
        <span className="flex items-center gap-1.5 text-[13px] text-zinc-900">
          {running && <LiveDot className="size-1.5" />}
          {title}
        </span>
        <span
          className={clsx(
            "mt-0.5 block truncate text-[11.5px]",
            line.words ? "text-zinc-700" : "text-zinc-500",
          )}
        >
          {line.words ?? detail}
        </span>
      </div>
      {distro && (
        <span className="flex h-7 shrink-0 items-center gap-1.5 rounded-full bg-zinc-100 pr-2.5 pl-3 text-[12px] text-zinc-700">
          ROS 2 Jazzy
          <svg
            viewBox="0 0 10 6"
            aria-hidden="true"
            className="w-2 text-zinc-400"
          >
            <path
              d="M1 1l4 4 4-4"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
        </span>
      )}
      <Button pressed={pressed} className="h-7 w-[60px] px-0 text-[12px]">
        {line.action}
      </Button>
    </li>
  );
}

/* ----------------------------------------------------------------- recordings */

const FILES = [
  {
    name: "run_0412_0.mcap",
    kind: "MCAP",
    size: "4.21 GB",
    length: "20:00",
    span: [0, 0.49],
    remote: false,
  },
  {
    name: "lab.example/runs/run_0412_1.mcap",
    kind: "MCAP",
    size: "3.96 GB",
    length: "21:07",
    span: [0.49, 1],
    remote: true,
  },
  {
    name: "arm_0412.bag",
    kind: "BAG",
    size: "1.62 GB",
    length: "18:52",
    span: [0.21, 0.67],
    remote: false,
  },
  {
    name: "rosbag2_0412_0.db3",
    kind: "DB3",
    size: "812 MB",
    length: "06:14",
    span: [0.08, 0.23],
    remote: false,
  },
  {
    name: "flight_0412.ulg",
    kind: "ULOG",
    size: "96 MB",
    length: "11:38",
    span: [0.55, 0.83],
    remote: false,
  },
] as const;

/** How wide the merged time runs, in the card's pixels. */
const LANE = { width: 216 } as const;

/**
 * Recordings dropped on the window, each opened by its index, laid on one clock: the
 * files on the left, and on the right where each falls in the time they share.
 */
export function RecordingsCard() {
  const root = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLSpanElement>(null);
  const step = useScene(root, [1300, 900, 5600]);
  const dropped = step === 2;
  useFrame(root, (t) => {
    if (head.current)
      head.current.style.left = `${(((t * 0.04) % 1) * 100).toFixed(2)}%`;
  });
  return (
    <div ref={root} className="absolute inset-0">
      <div
        className={clsx(
          "absolute top-7 right-7 left-7 flex h-[88px] flex-col items-center justify-center gap-1.5 rounded-[18px] border border-dashed text-[12.5px] transition-[background-color,border-color,color] duration-300",
          step === 1
            ? "border-indigo-300 bg-indigo-50 text-zinc-900"
            : "border-zinc-200 bg-white/40 text-zinc-500",
        )}
      >
        <span>Drop recordings here, or type where they are</span>
        <span className="font-mono text-[11px] tracking-normal text-zinc-400">
          .mcap · .bag · .db3 · .ulg · http(s)://
        </span>
      </div>

      <div
        className="fade-b absolute top-[140px] right-7 -bottom-4 left-7 transition-opacity duration-500"
        style={{ opacity: dropped ? 1 : 0.35 }}
      >
        <div className="flex h-8 items-center text-[11.5px] text-zinc-400">
          <span className="flex-1">
            <Num className="text-zinc-800">{FILES.length}</Num> recordings,
            merged by time
          </span>
          <span className="flex justify-between" style={{ width: LANE.width }}>
            <Num>12:00</Num>
            <Num>12:41</Num>
          </span>
        </div>
        <div className="relative">
          <ul>
            {FILES.map((file, i) => (
              <li
                key={file.name}
                className="flex h-[58px] items-center gap-3 border-t border-zinc-100"
                style={{
                  transition:
                    "opacity 500ms var(--ease-out), translate 500ms var(--ease-out)",
                  transitionDelay: dropped ? `${i * 70}ms` : "0ms",
                  opacity: dropped ? 1 : 0,
                  translate: dropped ? "0 0" : "0 6px",
                }}
              >
                <Format>{file.kind}</Format>
                <div className="min-w-0 flex-1 leading-tight">
                  <Topic className="flex items-center gap-1 truncate">
                    {file.remote && (
                      <Icon
                        name="link"
                        className="size-3 shrink-0 text-zinc-400"
                      />
                    )}
                    <span className="truncate">{file.name}</span>
                  </Topic>
                  <span className="text-[11px] text-zinc-400">
                    <Num>{file.size}</Num> · <Num>{file.length}</Num>
                  </span>
                </div>
                <div
                  className="relative h-2 shrink-0 rounded-full bg-zinc-100"
                  style={{ width: LANE.width }}
                >
                  <span
                    className="absolute inset-y-0 rounded-full bg-zinc-400"
                    style={{
                      left: `${file.span[0] * 100}%`,
                      width: `${(file.span[1] - file.span[0]) * 100}%`,
                    }}
                  />
                </div>
              </li>
            ))}
          </ul>
          <div
            className="pointer-events-none absolute inset-y-0 right-0"
            style={{ width: LANE.width }}
          >
            <span
              ref={head}
              className="absolute inset-y-0 left-[30%] w-px bg-zinc-900 transition-opacity duration-300"
              style={{ opacity: dropped ? 1 : 0 }}
            />
          </div>
        </div>
      </div>

      {step < 2 && (
        <span
          className="absolute top-0 left-0 flex h-8 items-center gap-1.5 rounded-full bg-[var(--raised)] px-3.5 text-[12px] text-zinc-800 shadow-[0_0_0_1px_rgb(255_255_255/0.08),0_8px_24px_rgb(0_0_0/0.45)] transition-[translate] duration-[900ms] ease-[var(--ease-in-out)]"
          style={{ translate: step === 0 ? "300px 380px" : "220px 58px" }}
        >
          <Icon name="folder" className="size-3.5 text-zinc-400" />
          <Num>5</Num> files
        </span>
      )}
      <Cursor
        x={step === 0 ? 296 : 216}
        y={step === 0 ? 376 : 54}
        hidden={dropped}
      />
    </div>
  );
}

/* ---------------------------------------------------------- opened by index */

/** The file's chunks, drawn as columns running off the card's left edge. */
const CHUNK_COLUMNS = 60;

/**
 * A 3 GB MCAP opened in two reads, the footer and then the summary, as measured on
 * one M1 Pro (docs/learnings.md, 2026-11-29): the time rolls up as the reads land, and
 * the chunks, every one of them, are never touched.
 */
export function IndexCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [900, 900, 1000, 5200]);
  const footer = step >= 1;
  const summary = step >= 2;
  const open = step === 3;
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-9 right-9 left-9">
        <span className="flex items-center gap-2 text-[12.5px] text-zinc-500">
          <Icon name="folder" className="size-3.5 text-zinc-400" />
          <Topic className="text-zinc-700">run_0412_0.mcap</Topic>
          <span className="size-0.5 rounded-full bg-zinc-400" />
          <Num className="text-zinc-700">3.01 GB</Num>
          <span className="size-0.5 rounded-full bg-zinc-400" />
          <span>
            <Num className="text-zinc-700">4,401</Num> chunks
          </span>
        </span>
        <div className="mt-7 flex items-baseline leading-none font-medium text-zinc-900">
          <Rolling
            value="1.7"
            shown={open}
            className="text-[104px] tracking-[-0.05em]"
          />
          <span className="ml-2 text-[40px] tracking-[-0.02em] text-zinc-400">
            ms
          </span>
        </div>
        <span className="mt-3 block text-[13.5px] text-zinc-500">
          to every topic, its count and its time range
        </span>
      </div>

      <div className="absolute top-[292px] right-9 -left-4">
        <div className="relative mb-3 h-11">
          <ReadLabel
            n={2}
            lit={summary}
            right={14}
            label="summary"
            size="605 kB"
          />
          <ReadLabel n={1} lit={footer} right={0} label="footer" size="37 B" />
        </div>
        <div className="flex h-12 items-stretch gap-[2px]">
          <div className="fade-l flex flex-1 gap-[2px]">
            {Array.from({ length: CHUNK_COLUMNS }, (_, i) => (
              <span
                // biome-ignore lint/suspicious/noArrayIndexKey: the file's chunks keep their order
                key={i}
                className="flex-1 rounded-[2px] bg-zinc-100"
              />
            ))}
          </div>
          <span
            className={clsx(
              "w-[26px] rounded-[3px] transition-[background-color,box-shadow] duration-300",
              summary
                ? "bg-indigo-500 shadow-[0_0_18px_rgb(99_102_241/0.55)]"
                : "bg-zinc-200",
            )}
          />
          <span
            className={clsx(
              "w-[5px] rounded-[2px] transition-[background-color,box-shadow] duration-300",
              footer
                ? "bg-indigo-500 shadow-[0_0_18px_rgb(99_102_241/0.55)]"
                : "bg-zinc-200",
            )}
          />
        </div>
        <span className="mt-2 block text-right text-[11.5px] text-zinc-400">
          Chunks, left where they are
        </span>
      </div>

      <dl className="absolute right-9 bottom-[72px] left-9 grid grid-cols-3">
        {[
          { value: "2", unit: "", label: "reads" },
          { value: "605", unit: "kB", label: "summary" },
          { value: "25", unit: "MB", label: "memory at peak" },
        ].map(({ value, unit, label }, i) => (
          <div
            key={label}
            className={clsx(i > 0 && "border-l border-zinc-100 pl-5")}
          >
            <dd className="text-[24px] leading-none font-medium text-zinc-900">
              <Num className="tracking-[-0.03em]">{value}</Num>
              {unit && (
                <span className="ml-1 text-[13px] text-zinc-400">{unit}</span>
              )}
            </dd>
            <dt className="mt-1.5 text-[11.5px] text-zinc-500">{label}</dt>
          </div>
        ))}
      </dl>
      <div className="absolute right-9 bottom-8 left-9">
        <Measured>
          Median of five runs on one M1 Pro, the file in the page cache
        </Measured>
      </div>
    </div>
  );
}

/** Which read touched a part of the file, numbered, with a leader down to it. */
function ReadLabel({
  n,
  lit,
  right,
  label,
  size,
}: {
  n: number;
  lit: boolean;
  right: number;
  label: string;
  size: string;
}) {
  return (
    <span
      className={clsx(
        "absolute flex flex-col items-end transition-[color,opacity] duration-300",
        n === 2 ? "bottom-0" : "-top-3",
        lit ? "text-indigo-600 opacity-100" : "text-zinc-400 opacity-60",
      )}
      style={{ right }}
    >
      <span className="flex items-center gap-1.5 text-[11.5px] whitespace-nowrap">
        <span
          className={clsx(
            "flex size-4 items-center justify-center rounded-full font-mono text-[10px] tracking-normal transition-colors duration-300",
            lit ? "bg-indigo-500 text-white" : "bg-zinc-100 text-zinc-500",
          )}
        >
          {n}
        </span>
        {label} <Num className="text-zinc-700">{size}</Num>
      </span>
      <span
        className={clsx(
          "mt-1 mr-[2px] w-px transition-colors duration-300",
          n === 2 ? "h-2" : "h-5",
          lit ? "bg-indigo-400" : "bg-zinc-200",
        )}
      />
    </span>
  );
}

/* -------------------------------------------------------------------- playback */

const SPEEDS = [
  "0.01×",
  "0.02×",
  "0.05×",
  "0.1×",
  "0.2×",
  "0.5×",
  "0.8×",
  "1×",
  "2×",
  "3×",
  "5×",
];

/**
 * Playback as Foxglove plays: the camera running the card's width and fading into its
 * foot, with the time to the nanosecond, the speeds and the loop floating over it.
 */
export function PlaybackCard() {
  const root = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const step = useScene(root, [2600, 600, 900, 500, 4200], 2);
  const fast = step >= 4;
  const menu = step >= 1 && step <= 3;
  useEffect(() => {
    if (video.current) video.current.playbackRate = fast ? 2 : 1;
  }, [fast]);
  return (
    <RecordingClock video={video} speed={fast ? 2 : 1}>
      <div ref={root} className="absolute inset-0">
        <div className="fade-b absolute inset-x-0 top-0 h-[470px]">
          <CameraVideo
            name="ring_front_left"
            videoRef={video}
            className="!outline-0"
          />
        </div>

        <div className="absolute top-5 right-5 left-5 flex items-center justify-between gap-2 text-[12px]">
          <span className="glass flex h-8 items-center gap-2 rounded-full px-3.5">
            <span className="text-zinc-400">Image</span>
            <Topic className="text-[11.5px]">/camera/ring_front_left</Topic>
          </span>
          <span className="glass flex h-8 items-center rounded-full px-3.5 text-zinc-500">
            <Num className="text-[11px]">2048 × 1550 · H.264</Num>
          </span>
        </div>

        <div className="glass absolute right-5 bottom-5 left-5 rounded-[20px] px-4 pt-3.5 pb-3.5">
          <PlaybackBar />
          <div className="mt-2.5 flex items-center gap-2.5">
            <span className="flex size-8 items-center justify-center rounded-full bg-zinc-900 text-white">
              <Icon name="pause" className="size-3.5" />
            </span>
            <PlaybackTime />
            <span className="ml-auto flex h-8 items-center gap-1.5 rounded-full bg-indigo-50 px-3 text-[12px] text-indigo-700">
              <Icon name="rectangle-repeat" className="size-3.5" />
              Loop
            </span>
            <span
              className={clsx(
                "flex h-8 min-w-[52px] items-center justify-center rounded-full px-3 text-[12px] text-zinc-800 transition-[background-color,scale] duration-150",
                menu ? "bg-zinc-200" : "bg-zinc-100",
                step === 1 && "scale-[0.96]",
              )}
            >
              <Num>{fast ? "2×" : "1×"}</Num>
            </span>
          </div>
        </div>

        <div
          className={clsx(
            "glass absolute right-5 bottom-[118px] z-10 w-[112px] origin-bottom-right rounded-[14px] p-1 transition-[opacity,scale] duration-150 ease-out",
            menu ? "scale-100 opacity-100" : "scale-95 opacity-0",
          )}
        >
          <ul>
            {SPEEDS.map((speed) => {
              const hovered = step >= 2 ? speed === "2×" : speed === "1×";
              const chosen = speed === (fast ? "2×" : "1×");
              return (
                <li
                  key={speed}
                  className={clsx(
                    "flex h-[25px] items-center justify-between rounded-[8px] px-2.5 text-[12px]",
                    hovered ? "bg-zinc-100 text-zinc-900" : "text-zinc-600",
                  )}
                >
                  <Num>{speed}</Num>
                  {chosen && (
                    <Icon name="check" className="size-3.5 text-zinc-400" />
                  )}
                </li>
              );
            })}
          </ul>
        </div>

        <Cursor
          x={step === 0 ? 300 : step >= 2 ? 482 : 498}
          y={step === 0 ? 250 : step >= 2 ? 375 : 508}
          pressed={step === 1 || step === 3}
          hidden={step === 4}
        />
      </div>
    </RecordingClock>
  );
}

/** The playhead's time in the recording, and the same instant as its log time. */
function PlaybackTime() {
  const root = useRef<HTMLDivElement>(null);
  const time = useRef<HTMLSpanElement>(null);
  const stamp = useRef<HTMLSpanElement>(null);
  const clock = useClock();
  useFrame(root, () => {
    const t = clock.now();
    if (time.current) time.current.textContent = clockText(t);
    if (stamp.current)
      stamp.current.textContent = logStamp(
        { sec: 1_696_017_212, nsec: 857_428_267 },
        t,
      );
  });
  return (
    <div ref={root} className="leading-tight">
      <Num className="block text-[12.5px] text-zinc-900">
        <span ref={time}>00:00:07.600</span>
        <span className="text-zinc-400"> / {clockText(LENGTH)}</span>
      </Num>
      <Num className="block text-[11px] text-zinc-400">
        <span ref={stamp}>1696017220.457428267</span>
      </Num>
    </div>
  );
}

function PlaybackBar() {
  const root = useRef<HTMLDivElement>(null);
  const fill = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLDivElement>(null);
  const clock = useClock();
  useFrame(root, () => {
    const at = `${((clock.now() / LENGTH) * 100).toFixed(2)}%`;
    if (head.current) head.current.style.left = at;
    if (fill.current) fill.current.style.width = at;
  });
  return (
    <div ref={root} className="relative h-4">
      <div className="absolute inset-x-0 top-1/2 h-[5px] -translate-y-1/2 rounded-full bg-zinc-200/70" />
      <div
        ref={fill}
        className="absolute top-1/2 left-0 h-[5px] -translate-y-1/2 rounded-full bg-indigo-500"
        style={{ width: "48%" }}
      />
      <div
        ref={head}
        className="absolute top-1/2 size-3.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-zinc-900 shadow-[0_1px_3px_rgb(0_0_0/0.5)]"
        style={{ left: "48%" }}
      />
    </div>
  );
}

/* ---------------------------------------------------------------------- compare */

/** Seconds of each run the plot shows. */
const RUN = 12;
/** How much sooner the second run met the limit, in seconds. */
const LEAD = 2.5;
const PLOT = { width: 560, height: 176, min: 0.5, max: 2.8 };

const RUNS = [
  { run: "A", lead: 0, colour: SERIES[0] },
  { run: "B", lead: LEAD, colour: SERIES[1] },
] as const;

const COMPARE_TRACKS = [
  ["A", "/wheels/speed", 601, []],
  ["B", "/wheels/speed", 601, []],
  ["A", "/gps/fix", 283, []],
  ["B", "/gps/fix", 282, [[30, 38]]],
  ["A", "/battery", 61, []],
  ["B", "/battery", 68, []],
] as const;

/**
 * Two runs of a rover compared: the same wheel's speed from each across the card's
 * width, the second meeting its limit sooner, and below, each topic of both.
 */
export function CompareCard() {
  const root = useRef<HTMLDivElement>(null);
  const heads = useRef<(HTMLElement | null)[]>([]);
  const readings = useRef<(HTMLSpanElement | null)[]>([]);
  useFrame(root, (now) => {
    const t = (now * 0.9) % RUN;
    const share = t / RUN;
    for (const head of heads.current)
      if (head) head.style.left = `${(share * 100).toFixed(2)}%`;
    RUNS.forEach(({ lead }, i) => {
      const el = readings.current[i];
      if (el) el.textContent = wheelSpeed(t, lead).toFixed(3);
    });
  });
  const paths = RUNS.map(({ lead }) =>
    linePath(
      sample((t) => wheelSpeed(t, lead), 0, RUN, 280).map(([, v]) => v),
      PLOT,
    ),
  );
  return (
    <div ref={root} className="absolute inset-0">
      <div className="absolute top-7 right-7 left-7 flex flex-col gap-1.5 text-[12px]">
        <div className="mb-1 flex items-center gap-2 text-zinc-400">
          <span>Plot</span>
          <span className="text-zinc-800">left wheel (m/s)</span>
          <span className="ml-auto">2 recordings</span>
        </div>
        {RUNS.map(({ run, colour }, i) => (
          <div key={run} className="flex items-center gap-2">
            <Run run={run} />
            <span
              className="h-[2px] w-3 rounded-full"
              style={{ background: colour }}
            />
            <Topic className="text-[11.5px] text-zinc-600">
              {run === "B" ? "//B" : ""}/wheels/speed.left
            </Topic>
            <Num className="ml-auto text-[13px] text-zinc-900">
              <span
                ref={(el) => {
                  readings.current[i] = el;
                }}
              >
                2.450
              </span>
            </Num>
            <span className="w-7 text-zinc-400">m/s</span>
          </div>
        ))}
      </div>

      <div className="absolute inset-x-0 top-[124px]">
        <div className="fade-x relative">
          <svg
            width={PLOT.width}
            height={PLOT.height}
            viewBox={`0 0 ${PLOT.width} ${PLOT.height}`}
            aria-hidden="true"
            className="block overflow-visible"
          >
            {[0.12, 0.5, 0.88].map((y) => (
              <line
                key={y}
                x1={0}
                x2={PLOT.width}
                y1={y * PLOT.height}
                y2={y * PLOT.height}
                strokeDasharray="2 5"
                className="stroke-zinc-200"
              />
            ))}
            {paths.map((d, i) => (
              <path
                key={RUNS[i]?.run}
                d={d}
                fill="none"
                stroke={RUNS[i]?.colour}
                strokeWidth={1.8}
                strokeLinejoin="round"
              />
            ))}
          </svg>
          <span
            ref={(el) => {
              heads.current[0] = el;
            }}
            className="absolute -inset-y-2 left-[40%] w-px -translate-x-1/2 bg-zinc-900"
          />
        </div>
      </div>

      <div className="fade-b absolute top-[326px] right-7 -bottom-6 left-7">
        <div className="mb-1 flex h-7 items-center text-[11.5px] text-zinc-400">
          Timeline
          <span className="ml-1.5">
            <Num className="text-zinc-800">{COMPARE_TRACKS.length}</Num> topics
          </span>
        </div>
        <div className="relative">
          {COMPARE_TRACKS.map(([run, topic, count, gaps], i) => (
            <div
              key={`${run}${topic}`}
              className="flex h-[32px] items-center gap-2 border-t border-zinc-100"
            >
              <Run run={run} />
              <Topic className="w-[100px] truncate text-[11.5px]">
                {topic}
              </Topic>
              <Num className="w-[30px] text-right text-[11px] text-zinc-400">
                {count}
              </Num>
              <div className="ml-2 flex-1">
                <Track values={density(i + 2, 64, gaps)} height={14} />
              </div>
            </div>
          ))}
          <div className="pointer-events-none absolute inset-y-0 right-0 left-[186px]">
            <span
              ref={(el) => {
                heads.current[1] = el;
              }}
              className="absolute inset-y-0 left-[40%] w-px -translate-x-1/2 bg-zinc-900"
            />
          </div>
        </div>
      </div>
    </div>
  );
}

/* --------------------------------------------------------------------- publish */

/**
 * Publishing a message and calling a service, the answers stacking at the foot as the
 * app's toasts do, the newest in front: published, then refused, with the reason.
 */
export function PublishCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1500, 400, 2200, 400, 3600]);
  const published = step >= 2;
  const refused = step === 4;
  const topic = step >= 3 ? "/arm/goal" : "/cmd_vel";
  return (
    <div ref={root} className="absolute inset-0">
      <div
        className={clsx(
          "absolute top-8 right-10 left-10 rounded-[20px] bg-white",
          FLOATING,
        )}
      >
        <div className="flex h-12 items-center gap-2 border-b border-zinc-100 px-4 text-[12.5px]">
          <span className="text-zinc-400">Publish</span>
          <Topic>{topic}</Topic>
          <Pill className="ml-auto h-5 font-mono text-[10.5px]">
            geometry_msgs/msg/Twist
          </Pill>
        </div>
        <pre className="px-4 py-3.5 font-mono text-[12px] leading-[1.65] tracking-normal text-zinc-900">
          {"{\n  "}
          <span className="text-zinc-400">"linear"</span>
          {": { "}
          <span className="text-zinc-400">"x"</span>
          {": 0.5, "}
          <span className="text-zinc-400">"y"</span>
          {": 0, "}
          <span className="text-zinc-400">"z"</span>
          {": 0 },\n  "}
          <span className="text-zinc-400">"angular"</span>
          {": { "}
          <span className="text-zinc-400">"x"</span>
          {": 0, "}
          <span className="text-zinc-400">"y"</span>
          {": 0, "}
          <span className="text-zinc-400">"z"</span>
          {": 0.2 }\n}"}
        </pre>
        <div className="flex items-center gap-2.5 px-4 pb-4">
          <Button primary icon="send" pressed={step === 1 || step === 3}>
            Publish
          </Button>
          <span className="text-[11.5px] text-zinc-400">⌘ Enter</span>
        </div>
      </div>

      <ul className="fade-b absolute top-[276px] right-10 -bottom-4 left-10 text-[12px] opacity-70">
        <li className="flex h-12 items-center gap-3">
          <div className="min-w-0 flex-1 leading-tight">
            <Topic className="block truncate">/rover/reset_odometry</Topic>
            <span className="text-[11px] text-zinc-400">
              std_srvs/srv/Trigger
            </span>
          </div>
          <span className="text-[11.5px] text-zinc-500">
            success <Num className="text-zinc-900">true</Num>
          </span>
          <Button className="h-7 px-3 text-[12px]">Call</Button>
        </li>
        <li className="flex h-12 items-center gap-3 border-t border-zinc-100">
          <div className="min-w-0 flex-1 leading-tight">
            <Topic className="block truncate">/rover.max_speed</Topic>
            <span className="text-[11px] text-zinc-400">parameter</span>
          </div>
          <span className="flex h-7 w-[64px] items-center justify-end rounded-full bg-zinc-100 px-3">
            <Num className="text-[12px] text-zinc-800">1.5</Num>
          </span>
          <Button className="h-7 px-3 text-[12px]">Set</Button>
        </li>
      </ul>

      <div className="absolute right-12 bottom-7 left-12 h-[66px]">
        <Toast shown={published} back={refused}>
          <Icon name="check" className="size-3.5 shrink-0 text-zinc-500" />
          <span className="text-zinc-700">
            Published <Topic className="text-[11.5px]">/cmd_vel</Topic>
          </span>
          <Num className="ml-auto text-[11.5px] text-zinc-400">
            12:41:07.312
          </Num>
        </Toast>
        <Toast shown={refused} tone="danger">
          <Icon
            name="alert-triangle"
            className="mt-px size-3.5 shrink-0 self-start text-red-600"
          />
          <span className="leading-snug text-red-800">
            foxglove_bridge refused{" "}
            <Topic className="text-[11.5px] text-red-800">/arm/goal</Topic>: it
            is not in the bridge&apos;s{" "}
            <Topic className="text-[11.5px] text-red-800">
              client_topic_whitelist
            </Topic>
            .
          </span>
        </Toast>
      </div>

      <Cursor
        x={step === 0 || step === 2 ? 150 : 104}
        y={step === 0 || step === 2 ? 56 : 204}
        pressed={step === 1 || step === 3}
        hidden={refused}
      />
    </div>
  );
}

/**
 * One answer at the foot of the card, as the app's toasts come: it rises into place,
 * and when a newer one arrives it steps back, smaller and dimmer, behind it.
 */
function Toast({
  shown,
  back = false,
  tone = "quiet",
  children,
}: {
  shown: boolean;
  back?: boolean;
  tone?: "quiet" | "danger";
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "absolute inset-x-0 bottom-0 flex min-h-11 items-center gap-2 rounded-[14px] px-3.5 py-2.5 text-[12px] transition-[opacity,translate,scale] duration-300 ease-[var(--ease-out)]",
        tone === "danger"
          ? "bg-[color-mix(in_oklab,var(--color-red-50)_92%,var(--ground))] shadow-[0_0_0_1px_rgb(248_113_113/0.25),0_16px_36px_rgb(0_0_0/0.55)]"
          : "bg-[var(--raised)] shadow-[0_0_0_1px_rgb(255_255_255/0.08),inset_0_1px_0_rgb(255_255_255/0.05),0_16px_36px_rgb(0_0_0/0.55)]",
      )}
      style={{
        opacity: shown ? (back ? 0.55 : 1) : 0,
        translate: shown ? (back ? "0 -22px" : "0 0") : "0 10px",
        scale: back ? "0.94" : "1",
      }}
    >
      {children}
    </div>
  );
}
