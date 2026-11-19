"use client";

import { clsx } from "clsx";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { AgentCall, DataLink } from "@/lib/datalink/client";
import {
  type CallTone,
  callCountWords,
  callMarks,
  callMs,
  stateWords,
  whoWords,
} from "@/lib/workbench/agents";
import { seconds } from "@/lib/workbench/controls";
import { FOCUS, NUMBER } from "../ui/styles";
import { clockTime } from "./axis";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  onError: (message: string) => void;
}

/** How many calls are listed, the newest of the stretch on screen. */
const LISTED = 200;
/** How often calls are asked for again while the plots follow new data. */
const LIVE_EVERY_MS = 250;
const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

const MARK: Record<CallTone, string> = {
  read: "bg-zinc-300",
  move: "bg-zinc-800",
  stop: "bg-red-500",
  allow: "bg-zinc-500",
  refused: "bg-zinc-400",
  trouble: "bg-red-500",
};

interface Shown {
  calls: AgentCall[];
  total: number;
  t0Ns: bigint;
  t1Ns: bigint;
}

/**
 * Every call agents made over the stretch of time the plots show, under the time axis,
 * so what an agent did is read straight down from the moment the robot did something.
 * A strip marks where each call began: moves dark, refusals grey, stops and failures
 * in red. Pressing a call shows its arguments and how it ended. Your Stop holding
 * agents, and your allowing them again, are listed among the calls as yours.
 */
export function AgentPanel({ link, windowRef, onError }: Props) {
  const [shown, setShown] = useState<Shown | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const atEnd = useRef(true);

  useEffect(() => {
    let current = true;
    let asking = false;
    let asked = "";
    const check = () => {
      const window = windowRef.current;
      if (!window || asking) return;
      const key = window.following
        ? `live|${Math.floor(Date.now() / LIVE_EVERY_MS)}`
        : `${window.t0Ns}|${window.t1Ns}`;
      if (key === asked) return;
      asked = key;
      asking = true;
      const { t0Ns, t1Ns } = window;
      link
        .calls({ t0Ns, t1Ns, limit: LISTED })
        .then(({ calls, total }) => {
          if (current) setShown({ calls, total, t0Ns, t1Ns });
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    check();
    const timer = setInterval(check, 100);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, windowRef, onError]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the calls change
  useLayoutEffect(() => {
    const element = list.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [shown]);

  const calls = shown?.calls ?? [];
  const marks = shown ? callMarks(calls, shown.t0Ns, shown.t1Ns) : [];
  const nowNs = BigInt(Date.now()) * 1_000_000n;

  return (
    <section
      aria-label="Agent calls"
      data-testid="agent-panel"
      className="flex h-56 shrink-0 flex-col border-t border-zinc-100"
    >
      <div
        data-testid="agent-marks"
        aria-hidden
        className="relative h-2.5 shrink-0 overflow-hidden"
      >
        {marks.map((mark, i) => (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: marks have no identity beyond their place
            key={i}
            data-tone={mark.tone}
            className={clsx("absolute inset-y-0 w-px", MARK[mark.tone])}
            style={{ left: `${mark.fraction * 100}%` }}
          />
        ))}
      </div>
      <header className="flex items-baseline gap-2 px-6 pt-1 pb-1.5">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Agents
        </h2>
        <span data-testid="agent-count" className="text-xs text-zinc-400">
          {shown ? callCountWords(calls.length, shown.total) : "Reading…"}
        </span>
      </header>
      <ol
        ref={list}
        aria-label="Agent calls"
        onScroll={(event) => {
          const element = event.currentTarget;
          atEnd.current =
            element.scrollTop + element.clientHeight >=
            element.scrollHeight - 4;
        }}
        className="min-h-0 flex-1 overflow-y-auto pb-2"
      >
        {calls.map((call) => {
          const expanded = open === call.call;
          const trouble = call.state === "failed";
          return (
            <li
              key={call.call}
              data-state={call.state}
              data-tool={call.tool}
              data-kind={call.kind}
            >
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setOpen(expanded ? null : call.call)}
                className={clsx(
                  "flex h-6 w-full items-baseline gap-3 px-6 text-left text-[12px] hover:bg-zinc-50",
                  expanded && "bg-zinc-50",
                  FOCUS,
                )}
              >
                <time
                  className={`shrink-0 text-zinc-400 ${NUMBER}`}
                  dateTime={new Date(
                    Number(call.tStartNs / 1_000_000n),
                  ).toISOString()}
                >
                  {clockTime(call.tStartNs, MILLISECOND, utcOffsetNs())}
                </time>
                <span className="w-24 shrink-0 truncate text-zinc-400">
                  {whoWords(call)}
                </span>
                <span
                  className={clsx(
                    "min-w-0 flex-1 truncate",
                    call.group === "move" || call.group === null
                      ? "font-medium text-zinc-900"
                      : "text-zinc-900",
                  )}
                >
                  {call.words}
                </span>
                <span
                  className={clsx(
                    "max-w-40 shrink-0 truncate",
                    trouble ? "text-red-600" : "text-zinc-400",
                  )}
                >
                  {stateWords(call)}
                </span>
              </button>
              {expanded && (
                <div className="bg-zinc-50 px-6 pb-2 text-[12px]">
                  {call.kind === "agent" && (
                    <pre
                      className={`whitespace-pre-wrap break-words text-zinc-900 ${NUMBER}`}
                    >
                      {call.tool} {JSON.stringify(call.arguments)}
                    </pre>
                  )}
                  {call.outcome && (
                    <p
                      className={clsx(
                        "mt-1 break-words",
                        trouble ? "text-red-600" : "text-zinc-500",
                      )}
                    >
                      {call.outcome}
                    </p>
                  )}
                  {call.kind === "agent" && (
                    <p className="mt-1 text-zinc-400">
                      {call.tEndNs === null ? "Running for " : "Took "}
                      <span className={NUMBER}>
                        {seconds(callMs(call, nowNs))}
                      </span>
                    </p>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </section>
  );
}
