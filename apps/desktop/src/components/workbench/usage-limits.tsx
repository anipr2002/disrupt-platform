"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type {
  AgentUsage,
  CodingAgent,
  UsageWindow,
} from "@/lib/datalink/client";
import {
  AGENT_NAMES,
  type Pace,
  pace,
  percentLeft,
  planWords,
  readAt,
  resetsAt,
  resetsIn,
  timeLeftFraction,
  USAGE_REFRESH_MS,
} from "@/lib/workbench/usage-limits";
import { AgentMark } from "../ui/agent-marks";
import { InlineCode } from "../ui/inline-code";
import { NUMBER } from "../ui/styles";
import { CARD, Section } from "./page";

type Read =
  | { state: "asking" }
  | { state: "read"; agents: AgentUsage[]; atMs: number }
  | { state: "failed"; reason: string };

const ASKED: CodingAgent[] = ["claude", "codex"];

/**
 * How much of their plans Claude Code and Codex have left, read by the engine from
 * each agent's own program with the sign-in it already has. Asked when the page opens
 * and every minute while it is shown.
 */
export function UsageLimits({
  onRead,
}: {
  onRead: () => Promise<AgentUsage[]>;
}) {
  const [read, setRead] = useState<Read>({ state: "asking" });
  useEffect(() => {
    let live = true;
    const ask = () =>
      onRead().then(
        (agents) => {
          if (live) setRead({ state: "read", agents, atMs: Date.now() });
        },
        (error: unknown) => {
          if (live)
            setRead((last) =>
              // A read already shown stays, rather than a failure taking its place.
              last.state === "read"
                ? last
                : { state: "failed", reason: String(error) },
            );
        },
      );
    void ask();
    const every = window.setInterval(() => void ask(), USAGE_REFRESH_MS);
    return () => {
      live = false;
      window.clearInterval(every);
    };
  }, [onRead]);

  return (
    <div data-testid="usage-limits">
      <Section
        title="Usage left"
        aside={
          read.state === "read" && (
            <span className="text-xs text-zinc-400">
              Read at <span className={NUMBER}>{readAt(read.atMs)}</span>
            </span>
          )
        }
      >
        {read.state === "failed" && (
          <p className="mt-3 text-pretty text-zinc-500">
            Could not ask: <InlineCode>{read.reason}</InlineCode>
          </p>
        )}
        <div className="mt-3 flex flex-col gap-3">
          {read.state === "asking" &&
            ASKED.map((agent) => (
              <div key={agent} className={clsx(CARD, "p-4")}>
                <AgentHeading agent={agent} plan={null} />
                <p className="mt-3 text-zinc-500">Asking</p>
              </div>
            ))}
          {read.state === "read" &&
            read.agents.map((usage) => (
              <Agent key={usage.agent} usage={usage} nowMs={read.atMs} />
            ))}
        </div>
        {read.state === "read" &&
          read.agents.some((usage) => usage.windows.length > 0) && <Legend />}
      </Section>
    </div>
  );
}

function AgentHeading({
  agent,
  plan,
}: {
  agent: CodingAgent;
  plan: string | null;
}) {
  return (
    <div className="flex items-center gap-3">
      <AgentMark agent={agent} />
      <p className="font-medium text-zinc-900">{AGENT_NAMES[agent]}</p>
      {plan && (
        <span className="rounded-full bg-zinc-100 px-2 py-0.5 text-xs text-zinc-600">
          {plan}
        </span>
      )}
    </div>
  );
}

function Agent({ usage, nowMs }: { usage: AgentUsage; nowMs: number }) {
  return (
    <div data-testid={`usage-${usage.agent}`} className={clsx(CARD, "p-4")}>
      <AgentHeading agent={usage.agent} plan={planWords(usage.plan)} />
      {usage.problem !== null ? (
        <p className="mt-3 text-pretty text-zinc-500">
          <InlineCode>{usage.problem}</InlineCode>
        </p>
      ) : usage.windows.length === 0 ? (
        <p className="mt-3 text-zinc-500">No limits reported.</p>
      ) : (
        <ul className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-x-4 gap-y-4">
          {usage.windows.map((window) => (
            <WindowGauge key={window.label} window={window} nowMs={nowMs} />
          ))}
        </ul>
      )}
    </div>
  );
}

/** The ring's colour for each pace: amber only when usage will run out before the reset. */
const ARC: Record<Pace, string> = {
  enough: "stroke-zinc-800",
  short: "stroke-amber-500",
  spent: "stroke-zinc-800",
};

const SIZE = 52;
const STROKE = 5;
const RADIUS = (SIZE - STROKE) / 2;
const ROUND = 2 * Math.PI * RADIUS;

/**
 * One window: what is left of its usage as a ring, from the top and clockwise, with a
 * tick where its time left stands. The ring turns amber when it falls short of the
 * tick, as usage then runs out before the window resets.
 */
function WindowGauge({
  window,
  nowMs,
}: {
  window: UsageWindow;
  nowMs: number;
}) {
  const left = percentLeft(window.usedPercent);
  const time = timeLeftFraction(window, nowMs);
  const timeWords =
    time === null ? "" : `, ${Math.round(time * 100)}% of the time`;
  const tone = pace(left, time);
  // The tick crosses the ring at the time left, measured from the top.
  const angle = time === null ? 0 : time * 2 * Math.PI;
  const inner = RADIUS - STROKE / 2 - 2;
  const outer = RADIUS + STROKE / 2 + 2;
  const c = SIZE / 2;
  return (
    <li
      data-testid="usage-window"
      data-pace={tone}
      className="flex min-w-0 items-center gap-3"
    >
      <div
        className="relative shrink-0"
        title={`${left}% of the usage left${timeWords}`}
      >
        {/* biome-ignore lint/a11y/noSvgWithoutTitle: the share left is written over it, and in words for screen readers */}
        <svg
          aria-hidden
          width={SIZE}
          height={SIZE}
          viewBox={`0 0 ${SIZE} ${SIZE}`}
          className="-rotate-90 overflow-visible"
        >
          <circle
            cx={c}
            cy={c}
            r={RADIUS}
            fill="none"
            strokeWidth={STROKE}
            className="stroke-zinc-100"
          />
          {left > 0 && (
            <circle
              cx={c}
              cy={c}
              r={RADIUS}
              fill="none"
              strokeWidth={STROKE}
              strokeLinecap="round"
              strokeDasharray={`${(left / 100) * ROUND} ${ROUND}`}
              className={clsx(
                ARC[tone],
                "transition-[stroke-dasharray] duration-200 ease-out motion-reduce:transition-none",
              )}
            />
          )}
          {time !== null &&
            // A white halo under the tick keeps it seen where it crosses the arc.
            ["stroke-white", "stroke-zinc-500"].map((stroke, i) => (
              <line
                key={stroke}
                x1={c + inner * Math.cos(angle)}
                y1={c + inner * Math.sin(angle)}
                x2={c + outer * Math.cos(angle)}
                y2={c + outer * Math.sin(angle)}
                strokeWidth={i === 0 ? 4 : 1.5}
                strokeLinecap="round"
                className={stroke}
              />
            ))}
        </svg>
        <span
          className={clsx(
            NUMBER,
            "absolute inset-0 grid place-items-center text-[12px] font-medium text-zinc-900",
          )}
        >
          {left}%<span className="sr-only"> left{timeWords}</span>
        </span>
      </div>
      <div className="min-w-0">
        <p className="truncate text-zinc-900">{window.label}</p>
        <p
          className="truncate text-xs text-zinc-500"
          title={
            window.resetsMs === null
              ? undefined
              : `Resets ${resetsAt(window.resetsMs)}`
          }
        >
          {window.resetsMs !== null &&
            (window.resetsMs <= nowMs ? (
              "resets now"
            ) : (
              <>
                resets in{" "}
                <span className={NUMBER}>
                  {resetsIn(window.resetsMs, nowMs)}
                </span>
              </>
            ))}
        </p>
      </div>
    </li>
  );
}

/** What the ring and its tick mean, said once under the cards. */
function Legend() {
  return (
    <p className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-zinc-400">
      <span className="flex items-center gap-1.5">
        <span aria-hidden className="h-1.5 w-3 rounded-full bg-zinc-800" />
        Usage left
      </span>
      <span className="flex items-center gap-1.5">
        <span aria-hidden className="h-3 w-px bg-zinc-400" />
        Time left in the window
      </span>
      <span className="flex items-center gap-1.5">
        <span aria-hidden className="h-1.5 w-3 rounded-full bg-amber-500" />
        Runs out before it resets
      </span>
    </p>
  );
}
