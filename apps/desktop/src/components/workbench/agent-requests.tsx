"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { AgentCall } from "@/lib/datalink/client";
import {
  clock,
  commandText,
  secondsLeft,
  stoppedAt,
} from "@/lib/workbench/agents";
import { FLOATING, FOCUS, NUMBER, PRESS } from "../ui/styles";

interface Props {
  asking: readonly AgentCall[];
  onDecide: (call: number, allow: boolean) => Promise<void>;
  /** When the operator's Stop began holding agents' moves, or null to show no hold. */
  heldSinceNs: bigint | null;
  onAllowAgents: () => Promise<void>;
}

const nowNs = () => BigInt(Date.now()) * 1_000_000n;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * What agents are waiting to be allowed to do, over the top right of the plots, where
 * the robot's data stays in view while the operator decides. Each waits two minutes,
 * then counts as refused. Nothing is allowed by a key press alone. Above them, while
 * the operator's Stop holds agents' moves, the hold and the one way to end it.
 */
export function AgentRequests({
  asking,
  onDecide,
  heldSinceNs,
  onAllowAgents,
}: Props) {
  // One clock for every countdown.
  const [now, setNow] = useState(nowNs);
  useEffect(() => {
    if (asking.length === 0) return;
    setNow(nowNs());
    const timer = setInterval(() => setNow(nowNs()), 1_000);
    return () => clearInterval(timer);
  }, [asking.length]);

  return (
    <section
      aria-label="Agent requests"
      aria-live="polite"
      className="pointer-events-none absolute top-24 right-4 z-30 flex w-80 flex-col gap-2"
    >
      {heldSinceNs !== null && (
        <Hold since={heldSinceNs} onAllowAgents={onAllowAgents} />
      )}
      {asking.map((call) => (
        <Request key={call.call} call={call} now={now} onDecide={onDecide} />
      ))}
    </section>
  );
}

/**
 * The hold Stop put on agents' moves. It appears at once, with no motion: Stop is as
 * often a key press as a click, and the hold is its consequence.
 */
function Hold({
  since,
  onAllowAgents,
}: {
  since: bigint;
  onAllowAgents: Props["onAllowAgents"];
}) {
  const [sending, setSending] = useState(false);
  const allow = () => {
    setSending(true);
    onAllowAgents().finally(() => setSending(false));
  };
  const at = stoppedAt(since, nowNs(), utcOffsetNs());

  return (
    <article
      aria-labelledby="agent-hold-title"
      data-testid="agent-hold"
      className={`pointer-events-auto rounded-[20px] bg-white p-3 text-[13px] ${FLOATING}`}
    >
      <div className="flex items-baseline gap-2">
        <p className="min-w-0 flex-1 truncate text-zinc-500">
          You pressed Stop at
        </p>
        <time
          data-testid="agent-hold-since"
          dateTime={new Date(Number(since / 1_000_000n)).toISOString()}
          className={`text-xs text-zinc-400 ${NUMBER}`}
        >
          {at}
        </time>
      </div>
      <h2
        id="agent-hold-title"
        className="mt-0.5 text-[15px] font-semibold tracking-tighter text-balance text-zinc-900"
      >
        Agents may look but not move
      </h2>
      <div className="mt-3 flex justify-end">
        <button
          type="button"
          disabled={sending}
          onClick={allow}
          className={clsx(
            "relative h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white after:absolute after:inset-x-0 after:-inset-y-1 hover:bg-zinc-700 disabled:opacity-40",
            PRESS,
            FOCUS,
          )}
        >
          Allow agents to move
        </button>
      </div>
    </article>
  );
}

function Request({
  call,
  now,
  onDecide,
}: {
  call: AgentCall;
  now: bigint;
  onDecide: Props["onDecide"];
}) {
  const [sending, setSending] = useState(false);
  const exact = commandText(call);
  const component =
    typeof call.arguments.component === "string"
      ? call.arguments.component
      : null;
  const decide = (allow: boolean) => {
    setSending(true);
    onDecide(call.call, allow).finally(() => setSending(false));
  };
  const titleId = `agent-request-${call.call}`;

  return (
    <article
      aria-labelledby={titleId}
      data-testid="agent-request"
      data-call={call.call}
      className={`pointer-events-auto rounded-[20px] bg-white p-3 text-[13px] transition-[opacity,translate] duration-200 ease-out starting:translate-x-2 starting:opacity-0 motion-reduce:transition-none ${FLOATING}`}
    >
      <div className="flex items-baseline gap-2">
        <p className="min-w-0 flex-1 truncate text-zinc-500">
          {call.agent} asks to
        </p>
        <span
          title="Refused when this reaches 0:00"
          className={`text-xs text-zinc-400 ${NUMBER}`}
        >
          {clock(secondsLeft(call.tStartNs, now))}
        </span>
      </div>
      <h2
        id={titleId}
        className="mt-0.5 text-[15px] font-semibold tracking-tighter text-balance text-zinc-900"
      >
        {call.words}
      </h2>
      {exact && (
        <p
          className={`mt-1 text-[11px] leading-4 break-all text-zinc-500 ${NUMBER}`}
        >
          {component && <span className="text-zinc-700">{component} </span>}
          {exact}
        </p>
      )}
      <div className="mt-3 flex justify-end gap-2">
        <button
          type="button"
          disabled={sending}
          onClick={() => decide(false)}
          className={clsx(
            "h-8 rounded-full bg-zinc-100 px-3.5 text-[13px] text-zinc-700 hover:bg-zinc-200 disabled:opacity-40",
            PRESS,
            FOCUS,
          )}
        >
          Refuse
        </button>
        <button
          type="button"
          disabled={sending}
          onClick={() => decide(true)}
          className={clsx(
            "h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-40",
            PRESS,
            FOCUS,
          )}
        >
          Allow
        </button>
      </div>
    </article>
  );
}
