"use client";

import { useEffect, useState } from "react";
import type { AgentUsage, UsageWindow } from "@/lib/datalink/client";
import {
  AGENT_NAMES,
  percentLeft,
  planWords,
  resetsAt,
  resetsIn,
  timeLeftFraction,
  USAGE_REFRESH_MS,
} from "@/lib/workbench/usage-limits";
import { InlineCode } from "../ui/inline-code";
import { NUMBER } from "../ui/styles";
import { PartTitle } from "./page";

type Read =
  | { state: "asking" }
  | { state: "read"; agents: AgentUsage[]; atMs: number }
  | { state: "failed"; reason: string };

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
    <section className="mt-8" data-testid="usage-limits">
      <PartTitle>Usage left</PartTitle>
      {read.state === "asking" && (
        <p className="mt-2 text-zinc-500">Asking Claude Code and Codex…</p>
      )}
      {read.state === "failed" && (
        <p className="mt-2 text-pretty text-zinc-500">
          Could not ask: <InlineCode>{read.reason}</InlineCode>
        </p>
      )}
      {read.state === "read" && (
        <div className="mt-2 flex flex-col gap-5">
          {read.agents.map((usage) => (
            <Agent key={usage.agent} usage={usage} nowMs={read.atMs} />
          ))}
        </div>
      )}
    </section>
  );
}

function Agent({ usage, nowMs }: { usage: AgentUsage; nowMs: number }) {
  const name = AGENT_NAMES[usage.agent];
  const plan = planWords(usage.plan);
  return (
    <div data-testid={`usage-${usage.agent}`}>
      <p>
        {name}
        {plan && <span className="ml-2 text-zinc-500">{plan}</span>}
      </p>
      {usage.problem !== null ? (
        <p className="mt-1 text-pretty text-zinc-500">
          <InlineCode>{usage.problem}</InlineCode>
        </p>
      ) : usage.windows.length === 0 ? (
        <p className="mt-1 text-zinc-500">No limits reported.</p>
      ) : (
        <ul className="mt-1.5 flex flex-col gap-1.5">
          {usage.windows.map((window) => (
            <WindowRow key={window.label} window={window} nowMs={nowMs} />
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * One window: what is left of it as a bar, with a tick where the window's time left
 * stands. Usage reaching the tick before the bar ends will run out before the reset.
 */
function WindowRow({ window, nowMs }: { window: UsageWindow; nowMs: number }) {
  const left = percentLeft(window.usedPercent);
  const time = timeLeftFraction(window, nowMs);
  const timeWords =
    time === null ? "" : `, ${Math.round(time * 100)}% of the time`;
  return (
    <li
      data-testid="usage-window"
      className="grid grid-cols-[minmax(0,9rem)_minmax(4rem,1fr)_3rem_8rem] items-center gap-3"
    >
      <span className="truncate text-zinc-500">{window.label}</span>
      <div
        aria-hidden
        title={`${left}% of the usage left${timeWords}`}
        className="relative h-1.5 rounded-full bg-zinc-100"
      >
        <div
          className="h-full rounded-full bg-zinc-700"
          style={{ width: `${left}%` }}
        />
        {time !== null && (
          <div
            className="absolute -top-[3px] h-3 w-px bg-zinc-400"
            style={{ left: `${time * 100}%` }}
          />
        )}
      </div>
      <span className={`${NUMBER} text-right text-zinc-900`}>
        {left}%<span className="sr-only"> left{timeWords}</span>
      </span>
      <span
        className="truncate text-zinc-500"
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
              <span className={NUMBER}>{resetsIn(window.resetsMs, nowMs)}</span>
            </>
          ))}
      </span>
    </li>
  );
}
