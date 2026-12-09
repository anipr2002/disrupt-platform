"use client";

import NumberFlow from "@number-flow/react";
import { BorderBeam } from "border-beam";
import { BotAvatar } from "bot-avatars";
import { clsx } from "clsx";
import { type ReactNode, useContext, useRef } from "react";
import { type OrbState, ThinkingOrb } from "thinking-orbs";
import { Playing, useReducedMotion, useScene } from "~/lib/motion";
import { linePath, window } from "~/lib/signals";
import { REMOTE } from "~/lib/ticks";
import {
  clock,
  OPENING,
  readAfter,
  shownFor,
  waterfallAt,
} from "~/lib/yours-cards";
import { Icon } from "../brand/icons";
import { Cursor } from "../cursor";
import {
  Button,
  Floating,
  LiveDot,
  Measured,
  Num,
  Pill,
  Stat,
  Topic,
} from "./kit";

/* ------------------------------------------------------------------------------------ */
/* Pieces shared by the cards.                                                           */

/** A card's top line: what it is in grey, what it shows in ink, and anything aside. */
function Head({
  kind,
  title,
  aside,
}: {
  kind: ReactNode;
  title?: ReactNode;
  aside?: ReactNode;
}) {
  return (
    <div className="absolute top-7 right-7 left-7 flex h-7 items-center gap-2 text-[12.5px]">
      <span className="text-zinc-400">{kind}</span>
      {title && <span className="truncate text-zinc-900">{title}</span>}
      {aside && (
        <span className="ml-auto flex shrink-0 items-center gap-1.5 text-zinc-400">
          {aside}
        </span>
      )}
    </div>
  );
}

/** Someone's initials in a small grey circle, as the platform's member list shows them. */
function Initials({ who, className }: { who: string; className?: string }) {
  const letters = who
    .split(" ")
    .map((word) => word[0])
    .join("")
    .slice(0, 2)
    .toUpperCase();
  return (
    <span
      aria-hidden="true"
      className={clsx(
        "grid size-5 shrink-0 place-items-center rounded-full bg-zinc-200 text-[9px] font-medium text-zinc-700",
        className,
      )}
    >
      {letters}
    </span>
  );
}

/** A row that opens to its height when `open`, and folds away when not. */
function Unfold({
  open,
  className,
  children,
}: {
  open: boolean;
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "grid transition-[grid-template-rows,opacity] duration-300 ease-[var(--ease-out)]",
        open ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
        className,
      )}
    >
      <div className="min-h-0 overflow-hidden">{children}</div>
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Your own data platform.                                                               */

type Recording = readonly [
  name: string,
  device: string,
  size: string,
  at: string,
];

const DAYS: readonly (readonly [string, readonly Recording[]])[] = [
  [
    "Today",
    [
      ["rover_2026-12-09-12-30-11.mcap", "rover-02", "12.4 GB", "12:30"],
      ["cell_2026-12-09-10-02-37.db3", "arm-cell-1", "812 MB", "10:02"],
      ["rover_2026-12-09-09-12-48.mcap", "rover-02", "6.1 GB", "09:12"],
    ],
  ],
  [
    "Yesterday",
    [
      ["cell_2026-12-08-16-44-02.db3", "arm-cell-1", "1.3 GB", "16:44"],
      ["rover_2026-12-08-11-03-27.mcap", "rover-01", "9.8 GB", "11:03"],
      ["rover_2026-12-08-08-51-10.mcap", "rover-02", "4.4 GB", "08:51"],
    ],
  ],
  [
    "7 Dec",
    [
      ["flight_17.ulg", "drone-07", "96 MB", "14:21"],
      ["rover_2026-12-07-10-15-42.mcap", "rover-02", "8.0 GB", "10:15"],
    ],
  ],
];

const DEVICES = ["Every device", "rover-02", "arm-cell-1", "drone-07"] as const;

/** One recording's line: its file, its device, its size and when it was made. */
function RecordingLine({
  recording: [name, device, size, at],
  fresh = false,
  children,
}: {
  recording: Recording;
  fresh?: boolean;
  children?: ReactNode;
}) {
  return (
    <div
      className={clsx(
        "relative grid h-10 grid-cols-[1fr_84px_64px_44px] items-center gap-4 px-7 text-[12px] transition-colors duration-700",
        fresh && "bg-indigo-50",
      )}
    >
      <Topic className="truncate text-zinc-900">{name}</Topic>
      <span className="text-zinc-500">{device}</span>
      <Num className="text-right text-zinc-500">{size}</Num>
      <span className="text-right">
        {children ?? <Num className="text-zinc-400">{at}</Num>}
      </span>
    </div>
  );
}

const ARRIVING: Recording = [
  "rover_2026-12-09-14-02-55.mcap",
  "rover-02",
  "7.2 GB",
  "14:02",
];

/** The platform's recordings by device and day, a new one arriving from a robot. */
export function PlatformCard() {
  const root = useRef<HTMLDivElement>(null);
  // Listed; a recording arrives; it lands; the list narrows to its robot.
  const step = useScene(root, [900, 2000, 1400, 900, 3600], 2);
  const arrived = step >= 1;
  const uploading = step === 1;
  const chosen = step >= 4 ? "rover-02" : null;
  const chip = step >= 4 ? 1 : 0;
  return (
    <div ref={root} className="absolute inset-0 overflow-hidden">
      <Head
        kind="Platform"
        title={
          <Topic className="text-[12.5px] text-zinc-900">
            s3://lab-robot-logs
          </Topic>
        }
        aside="PostgreSQL"
      />

      <div className="absolute top-[68px] left-7 flex h-8 items-center gap-1 text-[12px]">
        {DEVICES.map((device, i) => (
          <span
            key={device}
            className={clsx(
              "flex h-full items-center rounded-full px-3 transition-[background-color,color] duration-200",
              i === chip ? "bg-zinc-200 text-zinc-900" : "text-zinc-500",
            )}
          >
            {device}
          </span>
        ))}
      </div>

      <div className="fade-b absolute inset-x-0 top-[116px] -bottom-2">
        {DAYS.map(([day, recordings], d) => (
          <section key={day}>
            <h3 className="flex h-8 items-end px-7 pb-1.5 text-[11.5px] text-zinc-400">
              {day}
            </h3>
            {d === 0 && (
              <Unfold open={arrived}>
                <RecordingLine recording={ARRIVING} fresh={uploading}>
                  {uploading ? (
                    <span className="text-[11.5px] text-indigo-600">
                      Uploading
                    </span>
                  ) : (
                    <Num className="text-zinc-900">{ARRIVING[3]}</Num>
                  )}
                </RecordingLine>
                <span className="block h-px">
                  <span
                    className="block h-full bg-indigo-500 transition-[width,opacity] ease-linear"
                    style={{
                      width: uploading ? "100%" : "0%",
                      opacity: uploading ? 1 : 0,
                      transitionDuration: uploading ? "1900ms" : "0ms",
                    }}
                  />
                </span>
              </Unfold>
            )}
            {recordings.map((recording) => (
              <Unfold key={recording[0]} open={shownFor(recording[1], chosen)}>
                <RecordingLine recording={recording} />
              </Unfold>
            ))}
          </section>
        ))}
      </div>

      <Cursor x={28 + 112 + 30} y={84} pressed={step === 3} hidden={step < 3} />
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Read where it lies.                                                                   */

/** The waterfall's columns: number, what it read, how much, and when. */
const ROW = "grid grid-cols-[16px_1fr_64px_240px] items-center gap-x-3 px-7";
const WATERFALL = {
  width: 240,
  span: 0.8,
  left: 28 + 16 + 12 + 148 + 12 + 64 + 12,
} as const;
const SECONDS = [0, 0.25, 0.5, 0.75] as const;
const TWO_PLACES = {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
} as const;

/** A request's size as the network tab writes it, in kilobytes below a megabyte. */
function size(megabytes: number): string {
  return megabytes < 1
    ? `${Math.round(megabytes * 1000)} KB`
    : `${megabytes} MB`;
}

/**
 * A recording on the platform opened where it lies, as a browser's network tab would
 * show it: the summary from the end of the file, then each stretch's indexes, by
 * range, and the megabytes read counting up as each comes back.
 */
export function ReadInPlaceCard() {
  const root = useRef<HTMLDivElement>(null);
  // Nothing yet; each request back in turn; then held whole.
  const step = useScene(root, [900, ...OPENING.map(() => 340), 4200]);
  const done = Math.min(OPENING.length, step);
  const at = (seconds: number) =>
    waterfallAt(seconds, WATERFALL.span, WATERFALL.width);
  return (
    <div ref={root} className="absolute inset-0 overflow-hidden">
      <Head
        kind="Platform"
        title={
          <Topic className="text-[12.5px] text-zinc-900">
            rover_…14-02-55.mcap
          </Topic>
        }
        aside={
          <>
            <Num className="text-zinc-600">
              {(REMOTE.fileMegabytes / 1000).toFixed(2)}
            </Num>
            GB at <Num className="text-zinc-600">20</Num> Mbps
          </>
        }
      />

      <Stat
        className="absolute top-[72px] left-7"
        size={72}
        value={<NumberFlow value={readAfter(done)} format={TWO_PLACES} />}
        unit="MB"
        label={
          <>
            read to open it, in{" "}
            <span className="font-mono text-zinc-900 tabular-nums">
              <NumberFlow
                value={OPENING[done - 1]?.end ?? 0}
                format={TWO_PLACES}
              />
            </span>{" "}
            s
          </>
        }
      />

      <div
        className={clsx(
          ROW,
          "absolute inset-x-0 top-[222px] h-6 text-[11px] text-zinc-400",
        )}
      >
        <span />
        <span>Request</span>
        <span className="text-right">Size</span>
        <span className="relative h-full">
          {SECONDS.map((seconds) => (
            <span
              key={seconds}
              className={clsx(
                "absolute top-1/2 -translate-y-1/2 whitespace-nowrap tabular-nums",
                seconds > 0 && "-translate-x-1/2",
              )}
              style={{ left: at(seconds) }}
            >
              {seconds === 0 ? "0" : `${seconds} s`}
            </span>
          ))}
        </span>
      </div>

      <svg
        aria-hidden="true"
        className="absolute top-[246px]"
        style={{ left: WATERFALL.left }}
        width={WATERFALL.width}
        height={OPENING.length * 26}
      >
        {SECONDS.map((seconds) => (
          <line
            key={seconds}
            x1={at(seconds) + 0.5}
            x2={at(seconds) + 0.5}
            y1={0}
            y2={OPENING.length * 26}
            strokeDasharray="2 4"
            className="stroke-zinc-200"
          />
        ))}
      </svg>

      <ol className="absolute inset-x-0 top-[246px] text-[12px]">
        {OPENING.map((request, i) => {
          const back = i < done;
          return (
            <li key={request.from} className={clsx(ROW, "h-[26px]")}>
              <Num className="text-[11px] text-zinc-400">{i + 1}</Num>
              <span className="flex min-w-0 items-baseline gap-2">
                <span
                  className={clsx(
                    "transition-colors duration-200",
                    back ? "text-zinc-900" : "text-zinc-500",
                  )}
                >
                  {request.what}
                </span>
                <Num className="truncate text-[11px] text-zinc-400">
                  {i === 0
                    ? "end of file"
                    : `${Math.round(request.from)}–${Math.round(request.to)} MB`}
                </Num>
              </span>
              <Num
                className={clsx(
                  "text-right text-[11.5px] transition-colors duration-200",
                  back ? "text-zinc-700" : "text-zinc-400",
                )}
              >
                {size(request.megabytes)}
              </Num>
              <span className="relative h-full">
                <span
                  className="absolute top-1/2 h-1.5 -translate-y-1/2 rounded-full bg-indigo-500 transition-[width,opacity] duration-300 ease-[var(--ease-out)]"
                  style={{
                    left: at(request.start),
                    width: back ? at(request.end) - at(request.start) : 0,
                    opacity: back ? 1 : 0,
                  }}
                />
              </span>
            </li>
          );
        })}
      </ol>

      <div className="absolute right-7 bottom-7 left-7 flex flex-col gap-3 text-[12.5px]">
        <span className="text-zinc-500">
          Every chunk read instead:{" "}
          <Num className="text-zinc-700">{REMOTE.before.megabytes}</Num> MB in{" "}
          <Num className="text-zinc-700">{REMOTE.before.seconds}</Num> s, over{" "}
          <Num className="text-zinc-700">{REMOTE.before.requests}</Num> requests
        </span>
        <Measured>Measured on loopback held to 20 Mbps</Measured>
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Teams, roles, a record.                                                               */

const ROLES = [
  ["Admin", ["Ana Reyes"], [true, true, true]],
  ["Member", ["Jonas Berg", "Priya Nair"], [true, true, false]],
  ["Viewer", ["Field laptop"], [true, false, false]],
] as const;

const AUDIT = [
  ["12:41:37", "Ana Reyes", "added device", "rover-02"],
  ["11:22:04", "Field laptop", "was refused deleting", "flight_17.ulg"],
  ["11:09:15", "Priya Nair", "read", "rover_…09-12-48.mcap"],
  ["10:52:40", "Ana Reyes", "made a member", "Jonas Berg"],
  ["09:30:12", "Field laptop", "read", "flight_17.ulg"],
  ["09:12:48", "Jonas Berg", "uploaded", "rover_…09-12-48.mcap"],
] as const;

const NEWEST = [
  "14:02:55",
  "Jonas Berg",
  "uploaded",
  "rover_…14-02-55.mcap",
] as const;

function AuditLine({
  entry: [time, who, did, what],
  fresh = false,
}: {
  entry: readonly [string, string, string, string];
  fresh?: boolean;
}) {
  return (
    <div
      className={clsx(
        "flex h-10 items-center gap-2.5 px-7 text-[12px] transition-colors duration-700",
        fresh && "bg-indigo-50",
      )}
    >
      <Num className="w-[62px] shrink-0 text-zinc-400">{time}</Num>
      <Initials who={who} />
      <span className="shrink-0 text-zinc-900">{who}</span>
      <span className="shrink-0 text-zinc-500">{did}</span>
      <Topic className="truncate text-[11.5px] text-zinc-600">{what}</Topic>
    </div>
  );
}

/** Who may do what, and the audit log, which is only ever added to. */
export function TeamCard() {
  const root = useRef<HTMLDivElement>(null);
  const step = useScene(root, [1400, 1600, 3600]);
  return (
    <div ref={root} className="absolute inset-0 overflow-hidden">
      <Head kind="Organisation" title="Lab robots" aside="Sign-up closed" />

      <Floating className="absolute top-[72px] right-7 left-7 overflow-hidden rounded-[14px] text-[12.5px]">
        <div className="grid h-9 grid-cols-[1fr_repeat(3,64px)] items-center px-4 text-[11.5px] text-zinc-400">
          <span>Role</span>
          <span className="text-center">Read</span>
          <span className="text-center">Upload</span>
          <span className="text-center">Delete</span>
        </div>
        {ROLES.map(([role, people, may]) => (
          <div
            key={role}
            className="grid h-11 grid-cols-[1fr_repeat(3,64px)] items-center border-t border-zinc-100 px-4"
          >
            <span className="flex items-center gap-2.5">
              <span className="w-[54px] text-zinc-900">{role}</span>
              <span className="flex -space-x-1">
                {people.map((who) => (
                  <Initials key={who} who={who} className="ring-2 ring-white" />
                ))}
              </span>
            </span>
            {may.map((allowed, i) => (
              <span
                // biome-ignore lint/suspicious/noArrayIndexKey: the columns keep their order
                key={i}
                className="grid place-items-center"
              >
                {allowed ? (
                  <Icon name="check" className="size-3.5 text-zinc-900" />
                ) : (
                  <span className="h-px w-2.5 bg-zinc-300" />
                )}
              </span>
            ))}
          </div>
        ))}
      </Floating>

      <div className="absolute top-[278px] right-7 left-7 flex h-7 items-center text-[12.5px]">
        <span className="text-zinc-400">Audit log</span>
        <span className="ml-auto flex items-center gap-1.5 text-zinc-400">
          <Icon name="lock" className="size-3.5" />
          Only added to
        </span>
      </div>

      <div className="fade-b absolute inset-x-0 top-[312px] -bottom-2">
        <Unfold open={step >= 1}>
          <AuditLine entry={NEWEST} fresh={step === 1} />
        </Unfold>
        {AUDIT.map((entry) => (
          <AuditLine key={entry[0]} entry={entry} />
        ))}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------------------------ */
/* The assistant you already pay for.                                                    */

const CALLS: readonly (readonly [tool: string, what: string, orb: OrbState])[] =
  [
    ["source", "topics and rates of ws://robot.local:8765", "searching"],
    ["message", "/rosout from 01:53:22 to 01:53:56", "searching"],
    ["message", "/wheels/speed from 01:53:40 to 01:54:02", "searching"],
  ];

/** The wheels' speed around the moment asked about: steady, held down for 5 s, back. */
const SPEED = (() => {
  const noise = window(5, 30, 66, 0.33, 0.03);
  return noise.map((n, i) => {
    const t = i / 3;
    const held =
      t > 11 && t < 16
        ? 1
        : t > 10 && t <= 11
          ? t - 10
          : t >= 16 && t < 17
            ? 17 - t
            : 0;
    return 1.4 - 0.6 * held + n;
  });
})();
const SPEED_BOX = { width: 464, height: 72, min: 0.6, max: 1.6 } as const;
/** Where second `t` of the speed's 22 falls across the plot. */
const SPEED_AT = (t: number) => (t / 22) * SPEED_BOX.width;
/** Where `value` m/s falls down the plot. */
const SPEED_Y = (value: number) =>
  SPEED_BOX.height -
  ((value - SPEED_BOX.min) / (SPEED_BOX.max - SPEED_BOX.min)) *
    SPEED_BOX.height;

/** The assistant, the person's own Claude Code, looking at the source that is open. */
export function AssistantCard() {
  const root = useRef<HTMLDivElement>(null);
  // Thinking; each call in turn; the answer.
  const step = useScene(root, [1300, 1100, 1100, 1300, 4400]);
  const playing = useContext(Playing);
  const reduced = useReducedMotion();
  const answered = step === 4;
  const answering = !answered && playing && !reduced;
  return (
    <div ref={root} className="absolute inset-0 overflow-hidden">
      <div className="absolute top-7 right-7 left-7 flex h-7 items-center gap-2.5 text-[12.5px]">
        <BotAvatar
          type="mech"
          size={28}
          theme="dark"
          state={answering ? "working" : "default"}
          paused={!playing}
          aria-hidden
        />
        <span className="text-zinc-900">Claude Code</span>
        <span className="text-zinc-400">
          {answering ? "Answering" : "Assistant"}
        </span>
        <Pill className="ml-auto h-6 px-2.5 text-[11px]">Opus 5.5</Pill>
      </div>

      <div className="absolute top-[76px] right-7 max-w-[340px] rounded-[16px] rounded-br-[6px] bg-zinc-100 px-3.5 py-2.5 text-[13px] text-zinc-900">
        Why did the rover slow down at <Num>01:53:51</Num>?
      </div>

      <ul className="absolute top-[140px] right-7 left-7 flex flex-col text-[12px]">
        {step === 0 && (
          <li className="flex h-7 items-center gap-2">
            <Orb state="breathing" playing={playing} />
            <span className="shimmer">Thinking</span>
          </li>
        )}
        {CALLS.map(([tool, what, orb], i) =>
          step > i ? (
            <li key={what} className="swap-in flex h-7 items-center gap-2">
              {step === i + 1 ? (
                <Orb state={orb} playing={playing} />
              ) : (
                <Icon name="check" className="size-4 shrink-0 text-zinc-400" />
              )}
              <Topic className="text-[11.5px] text-zinc-500">{tool}</Topic>
              <span className="truncate text-zinc-400">{what}</span>
            </li>
          ) : null,
        )}
      </ul>

      <div
        className={clsx(
          "absolute top-[236px] right-7 left-7 transition-opacity duration-500",
          answered ? "opacity-100" : "opacity-0",
        )}
      >
        <div className="mb-2 flex items-baseline gap-2 text-[11.5px]">
          <Topic className="text-[11.5px] text-zinc-500">/wheels/speed</Topic>
          <span className="text-zinc-400">m/s</span>
        </div>
        <svg
          aria-hidden="true"
          width={504}
          height={SPEED_BOX.height + 20}
          className="fade-l overflow-visible"
        >
          <rect
            x={SPEED_AT(11)}
            width={SPEED_AT(16) - SPEED_AT(11)}
            height={SPEED_BOX.height}
            className="fill-indigo-50 opacity-60"
          />
          {[1.4, 0.8].map((value) => (
            <g key={value}>
              <line
                x1={0}
                x2={SPEED_BOX.width}
                y1={SPEED_Y(value)}
                y2={SPEED_Y(value)}
                strokeDasharray="2 4"
                className="stroke-zinc-200"
              />
              <text
                x={SPEED_BOX.width + 10}
                y={SPEED_Y(value)}
                dominantBaseline="middle"
                className="fill-zinc-400 text-[10.5px]"
              >
                {value.toFixed(1)}
              </text>
            </g>
          ))}
          <path
            d={linePath(SPEED, SPEED_BOX)}
            fill="none"
            strokeWidth={1.5}
            strokeLinejoin="round"
            className="stroke-indigo-500"
          />
          <text
            x={SPEED_AT(11)}
            y={SPEED_BOX.height + 15}
            className="fill-zinc-500 font-mono text-[10.5px]"
          >
            01:53:51
          </text>
        </svg>
        <p className="mt-4 text-[13.5px] leading-[1.6] text-zinc-800">
          <Topic className="text-[12.5px]">/motor_driver</Topic> limited the
          speed to <Num>0.8</Num> m/s for <Num>5</Num> s: the left wheel drew{" "}
          <Num>18.2</Num> A, over its <Num>15.0</Num> A limit, at{" "}
          <Num>01:53:51.000</Num>. Both wheels drop together, so look at the
          left motor first.
        </p>
      </div>

      <div className="absolute right-7 bottom-7 left-7">
        <BorderBeam
          size="md"
          colorVariant="ocean"
          theme="dark"
          strength={0.85}
          active={answering}
        >
          <div className="flex h-12 items-center gap-2 rounded-[22px] bg-white pr-2 pl-4 text-[12.5px] text-zinc-400 shadow-[0_0_0_1px_rgb(255_255_255/0.08)]">
            Ask about this source
            <span
              className={clsx(
                "ml-auto grid size-8 place-items-center rounded-full transition-colors duration-200",
                answering
                  ? "bg-zinc-200 text-zinc-900"
                  : "bg-zinc-900 text-white",
              )}
            >
              {answering ? (
                <span className="size-2.5 rounded-[2px] bg-current" />
              ) : (
                <Icon name="send" className="size-3.5" />
              )}
            </span>
          </div>
        </BorderBeam>
      </div>
    </div>
  );
}

/** The assistant's orb at the size of a line of text, as the app shows it. */
function Orb({ state, playing }: { state: OrbState; playing: boolean }) {
  return (
    <span
      aria-hidden="true"
      className="-my-0.5 grid size-4 shrink-0 place-items-center"
    >
      <ThinkingOrb
        state={state}
        size={20}
        theme="dark"
        paused={!playing}
        aria-hidden
      />
    </span>
  );
}

/* ------------------------------------------------------------------------------------ */
/* Agents, on your terms.                                                                */

const RULES = [
  ["Look at the source", "Runs at once, on the record", 0],
  ["Arrange dashboards", "Runs at once, on the record", 0],
  ["Move its components", "Put to you first", 1],
] as const;

const RECORD = [
  ["12:44:07.412", "message", "/joint_states at 12:44:05", "Allowed"],
  ["12:44:03.981", "source", "topics of ws://arm.local:8765", "Allowed"],
  ["12:41:52.006", "write_dashboard", "Arm, 4 panels", "Allowed"],
  ["12:39:10.270", "move", "gripper to 0.04 m", "Refused by you"],
] as const;

const ASK_SECONDS = 120;

/** The operator's rules for agents, a move put to the person, and the record. */
export function AgentsCard() {
  const root = useRef<HTMLDivElement>(null);
  // The rules; a move is asked; it is allowed; it is on the record.
  const step = useScene(root, [1400, 2400, 400, 3600], 3);
  const asked = step === 1 || step === 2;
  const done = step === 3;
  return (
    <div ref={root} className="absolute inset-0 overflow-hidden">
      <Head
        kind="Agents"
        title="What they may do"
        aside={
          <>
            <span className="size-1.5 rounded-full bg-red-500" />
            Stop is always allowed
          </>
        }
      />

      <ul className="absolute inset-x-0 top-[68px]">
        {RULES.map(([group, note, choice]) => (
          <li key={group} className="flex h-[52px] items-center gap-3 px-7">
            <span className="min-w-0 flex-1">
              <span className="block text-[12.5px] text-zinc-900">{group}</span>
              <span className="block text-[11.5px] text-zinc-400">{note}</span>
            </span>
            <span className="inline-flex h-8 items-center rounded-full bg-zinc-100 p-[3px] text-[12px]">
              {["Allow", "Ask", "Refuse"].map((option, i) => (
                <span
                  key={option}
                  className={clsx(
                    "flex h-full items-center rounded-full px-3",
                    i === choice
                      ? "bg-zinc-200 font-medium text-zinc-900 shadow-[0_1px_2px_rgb(0_0_0/0.3)]"
                      : "text-zinc-500",
                  )}
                >
                  {option}
                </span>
              ))}
            </span>
          </li>
        ))}
      </ul>

      <div className="absolute top-[248px] right-7 left-7 flex h-7 items-center text-[12.5px] text-zinc-400">
        On the record
      </div>

      <div className="fade-b absolute inset-x-0 top-[280px] -bottom-2 text-[12px]">
        <Unfold open={done}>
          <RecordLine
            entry={[
              "12:44:19.006",
              "move",
              "arm to 0, -90, 45, -45, -90, 0",
              "Allowed once by you",
            ]}
            fresh
          />
        </Unfold>
        {RECORD.map((entry) => (
          <RecordLine key={entry[0]} entry={entry} />
        ))}
      </div>

      <Floating
        className={clsx(
          "absolute top-[288px] right-7 left-7 rounded-[16px] p-4 transition-[opacity,translate,scale] duration-200 ease-out",
          asked
            ? "translate-y-0 scale-100 opacity-100"
            : "pointer-events-none translate-y-1 scale-[0.98] opacity-0",
        )}
      >
        <div className="flex items-center gap-2 text-[13px]">
          <LiveDot />
          <span className="font-medium text-zinc-900">
            Claude Code asks to move
          </span>
          <Topic className="text-[12px]">arm</Topic>
          <span className="ml-auto text-[12px] text-zinc-400">
            refused in{" "}
            <Num className="text-zinc-600">{clock(ASK_SECONDS - 8)}</Num>
          </span>
        </div>
        <div className="mt-3 flex items-baseline gap-3 font-mono text-[12px] tracking-normal">
          <span className="text-zinc-400">joints (deg)</span>
          <span className="text-zinc-900">0, -90, 45, -45, -90, 0</span>
        </div>
        <div className="mt-4 flex gap-2">
          <Button primary pressed={step === 2}>
            Allow once
          </Button>
          <Button>Refuse</Button>
        </div>
      </Floating>

      <Cursor
        x={step === 0 ? 360 : 76}
        y={step === 0 ? 200 : 382}
        pressed={step === 2}
        hidden={done}
      />
    </div>
  );
}

function RecordLine({
  entry: [time, tool, what, outcome],
  fresh = false,
}: {
  entry: readonly [string, string, string, string];
  fresh?: boolean;
}) {
  return (
    <div
      className={clsx(
        "flex h-10 items-center gap-3 px-7 transition-colors duration-700",
        fresh && "bg-indigo-50",
      )}
    >
      <Num className="w-[92px] shrink-0 text-zinc-400">{time}</Num>
      <Topic className="shrink-0 text-[11.5px] text-zinc-700">{tool}</Topic>
      <span className="min-w-0 truncate text-zinc-500">{what}</span>
      <span
        className={clsx(
          "ml-auto shrink-0",
          fresh ? "text-zinc-900" : "text-zinc-400",
        )}
      >
        {outcome}
      </span>
    </div>
  );
}
