"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { AgentCall, DataLink } from "@/lib/datalink/client";
import { type Plan, touchingLine } from "@/lib/scene/plan";
import { planPreview } from "@/lib/scene/plan-preview";
import { fixed } from "@/lib/scene/pose-text";
import {
  clock,
  commandText,
  secondsLeft,
  stoppedAt,
} from "@/lib/workbench/agents";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";

interface Props {
  asking: readonly AgentCall[];
  onDecide: (call: number, allow: boolean) => Promise<void>;
  /** When the operator's Stop began holding agents' moves, or null to show no hold. */
  heldSinceNs: bigint | null;
  onAllowAgents: () => Promise<void>;
  /** The live engine, to fetch the plans moves were planned with. */
  link: DataLink | null;
  /** Opens the Scene, where a plan is drawn; absent when it is open or there is none. */
  onShowPlan?: () => void;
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
  link,
  onShowPlan,
}: Props) {
  // One clock for every countdown.
  const [now, setNow] = useState(nowNs);
  useEffect(() => {
    if (asking.length === 0) return;
    setNow(nowNs());
    const timer = setInterval(() => setNow(nowNs()), 1_000);
    return () => clearInterval(timer);
  }, [asking.length]);

  // The plans moves waiting here were planned with, by plan number, fetched once each.
  const [plans, setPlans] = useState<ReadonlyMap<number, Plan>>(new Map());
  const wanted = asking
    .map((call) => call.plan)
    .filter((plan): plan is number => plan !== null);
  const wantedKey = wanted.join(",");
  // biome-ignore lint/correctness/useExhaustiveDependencies: the plans wanted are named by their key
  useEffect(() => {
    if (!link) return;
    let current = true;
    for (const number of wanted) {
      if (plans.has(number)) continue;
      link
        .planned(number)
        .then((plan) => {
          if (current) setPlans((known) => new Map(known).set(plan.plan, plan));
        })
        .catch(() => {
          // A plan the engine no longer keeps is shown as words only.
        });
    }
    return () => {
      current = false;
    };
  }, [link, wantedKey]);

  // The Scene draws the plans waiting here, the oldest first.
  useEffect(() => {
    planPreview.setAsked(
      asking.flatMap((call) => {
        const plan = call.plan === null ? undefined : plans.get(call.plan);
        return plan ? [{ plan, agent: call.agent, call: call.call }] : [];
      }),
    );
  }, [asking, plans]);
  useEffect(() => () => planPreview.setAsked([]), []);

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
        <Request
          key={call.call}
          call={call}
          now={now}
          onDecide={onDecide}
          plan={call.plan === null ? null : (plans.get(call.plan) ?? null)}
          onShowPlan={onShowPlan}
        />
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
  plan,
  onShowPlan,
}: {
  call: AgentCall;
  now: bigint;
  onDecide: Props["onDecide"];
  /** The plan this move was planned with, once fetched. */
  plan: Plan | null;
  onShowPlan: Props["onShowPlan"];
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
      {call.outcome && (
        // Why it is asked though the rule allows it: an agent's first run of a plan
        // on this machine.
        <p
          data-testid="agent-request-why"
          className="mt-0.5 text-xs text-pretty text-zinc-500"
        >
          {call.outcome}
        </p>
      )}
      {exact && (
        <p
          className={`mt-1 text-[11px] leading-4 break-all text-zinc-500 ${NUMBER}`}
        >
          {component && <span className="text-zinc-700">{component} </span>}
          {exact}
        </p>
      )}
      {plan && <PlanSummary plan={plan} onShowPlan={onShowPlan} />}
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

/** What a planned move will do, in numbers, with what the planner ignores. */
function PlanSummary({
  plan,
  onShowPlan,
}: {
  plan: Plan;
  onShowPlan: Props["onShowPlan"];
}) {
  const touching = touchingLine(plan);
  const num = `text-zinc-900 tabular-nums ${NUMBER}`;
  return (
    <div data-testid="agent-request-plan" className="mt-2 flex flex-col gap-1">
      <p className="text-zinc-500">
        Plan {plan.plan}: <span className={num}>{plan.steps.length}</span>{" "}
        {plan.steps.length === 1 ? "step" : "steps"}, end moves{" "}
        <span className={num}>{fixed(plan.pathMm, 1)}</span> mm
      </p>
      {touching && (
        <p className="flex gap-1.5 text-pretty text-red-700">
          <span
            aria-hidden
            className="mt-[0.45rem] size-1.5 shrink-0 rounded-full bg-red-500"
          />
          {touching}
        </p>
      )}
      {onShowPlan && (
        <button
          type="button"
          onClick={onShowPlan}
          className={`self-start px-2.5 text-indigo-600 hover:bg-indigo-50 ${PILL_BUTTON}`}
        >
          Show in Scene
        </button>
      )}
    </div>
  );
}
