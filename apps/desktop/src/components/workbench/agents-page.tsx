"use client";

import { clsx } from "clsx";
import { useId, useState } from "react";
import type {
  AgentGroup,
  AgentRule,
  AgentsStatus,
  AgentUsage,
} from "@/lib/datalink/client";
import {
  connectedWords,
  GROUPS,
  RULES,
  ruleMeaning,
  stoppedAt,
} from "@/lib/workbench/agents";
import { StopCircleIcon } from "../icons/bulk/stop-circle";
import { AgentMark } from "../ui/agent-marks";
import { SEGMENTS, SlidingThumb } from "../ui/sliding-thumb";
import { FOCUS, HAIRLINE, NUMBER, PRESS } from "../ui/styles";
import { CARD, Page, Section } from "./page";
import { UsageLimits } from "./usage-limits";

interface Props {
  status: AgentsStatus | null;
  onRule: (group: AgentGroup, rule: AgentRule) => Promise<void>;
  onAllowAgents: () => Promise<void>;
  /** Whether a ROS source or a recording is open, which agents cannot see. */
  sourceOpen?: boolean;
  /** Reads how much of their plans Claude Code and Codex have left. */
  onUsageLimits?: () => Promise<AgentUsage[]>;
  /** Shows the assistant beside the page. */
  onOpenAssistant?: () => void;
  mac?: boolean;
}

const DARK_BUTTON = clsx(
  "relative flex h-8 shrink-0 items-center gap-2 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white after:absolute after:inset-x-0 after:-inset-y-1 hover:bg-zinc-700 disabled:opacity-40",
  PRESS,
  FOCUS,
);

/**
 * Agents in the app: the built-in assistant, which is the person's own Claude Code or
 * Codex, and what agents may do without asking. What they did shows on each machine's timeline; a move waiting to be
 * let through is put to the person on whatever page they are on. After Stop, the hold
 * on agents' moves is said here whether or not an agent is connected.
 */
export function AgentsPage({
  status,
  onRule,
  onAllowAgents,
  sourceOpen = false,
  onUsageLimits,
  onOpenAssistant,
  mac = true,
}: Props) {
  const connected = status?.connected ?? 0;
  return (
    <Page
      title="Agents"
      action={<Connected count={connected} />}
      description={
        <>
          <p>
            Coding agents work in Disrupt through its tools, under your rules.
            Every call they make shows on the machine’s timeline.
          </p>
          {sourceOpen && (
            <p className="mt-1 text-pretty">
              Agents work with viam-server machines. They cannot see the ROS
              source or recording open on Live.
            </p>
          )}
        </>
      }
    >
      {onOpenAssistant && (
        <section
          aria-label="Assistant"
          className={clsx(CARD, "mt-8 flex items-center gap-4 p-4")}
        >
          <div aria-hidden className="flex shrink-0 -space-x-2">
            <AgentMark agent="claude" size={36} />
            <AgentMark agent="codex" size={36} />
          </div>
          <div className="min-w-0 flex-1">
            <h2 className="font-medium text-zinc-900">Assistant</h2>
            <p className="mt-0.5 text-pretty text-zinc-500">
              Claude Code or Codex, as already signed in on this computer,
              working in the app with the rules below.
            </p>
          </div>
          <button
            type="button"
            tabIndex={0}
            data-testid="open-assistant"
            onClick={onOpenAssistant}
            title={`Open the assistant (${mac ? "⌘I" : "Ctrl+I"})`}
            className={DARK_BUTTON}
          >
            Ask the assistant
            <kbd
              aria-hidden
              className="font-sans text-[12px] font-normal text-white/50"
            >
              {mac ? "⌘I" : "Ctrl+I"}
            </kbd>
          </button>
        </section>
      )}

      <Section title="What agents may do without asking">
        <div className={clsx(CARD, "mt-3 overflow-hidden")}>
          {status?.heldSinceNs != null && (
            <Held since={status.heldSinceNs} onAllowAgents={onAllowAgents} />
          )}
          <div className="divide-y divide-zinc-100">
            {GROUPS.map(({ group, label }) => (
              <RulePicker
                key={group}
                group={group}
                label={label}
                rule={status?.policy[group] ?? null}
                onPick={(rule) => void onRule(group, rule)}
              />
            ))}
          </div>
          <p className="flex gap-2.5 border-t border-zinc-100 bg-zinc-50/70 px-4 py-3 text-pretty text-zinc-500">
            <StopCircleIcon className="mt-px size-4 shrink-0 text-zinc-400" />
            <span>
              Stop is always allowed, and refuses every move still waiting. Your
              Stop also holds agents’ moves until you allow them again.
            </span>
          </p>
        </div>
      </Section>

      {onUsageLimits && <UsageLimits onRead={onUsageLimits} />}
    </Page>
  );
}

/** How many agents are connected, with indigo for live when any are. */
function Connected({ count }: { count: number }) {
  return (
    <span
      className={clsx(
        "flex h-7 shrink-0 items-center gap-2 rounded-full px-3 text-[13px]",
        count > 0
          ? "bg-indigo-50 text-indigo-700"
          : `text-zinc-500 ${HAIRLINE}`,
      )}
    >
      <span
        aria-hidden
        className={clsx(
          "size-1.5 rounded-full",
          count > 0 ? "bg-indigo-500" : "bg-zinc-300",
        )}
      />
      <span data-testid="agents-connected">{connectedWords(count)}</span>
    </span>
  );
}

/** The hold your Stop put on agents' moves, which wins over every rule below it. */
function Held({
  since,
  onAllowAgents,
}: {
  since: bigint;
  onAllowAgents: () => Promise<void>;
}) {
  const [sending, setSending] = useState(false);
  const at = stoppedAt(
    since,
    BigInt(Date.now()) * 1_000_000n,
    -new Date().getTimezoneOffset() * 60e9,
  );
  return (
    <div
      data-testid="agents-held"
      className="flex items-center gap-3 border-b border-zinc-100 bg-red-50/60 px-4 py-3"
    >
      <p className="flex-1 text-pretty">
        You pressed Stop at <time className={NUMBER}>{at}</time>. Agents may
        look but not move.
      </p>
      <button
        type="button"
        disabled={sending}
        onClick={() => {
          setSending(true);
          onAllowAgents().finally(() => setSending(false));
        }}
        className={DARK_BUTTON}
      >
        Allow agents to move
      </button>
    </div>
  );
}

/** Allow, Ask or Refuse for one group of calls, with what the rule chosen does. */
function RulePicker({
  group,
  label,
  rule,
  onPick,
}: {
  group: AgentGroup;
  label: string;
  rule: AgentRule | null;
  onPick: (rule: AgentRule) => void;
}) {
  const meaningId = useId();
  return (
    <fieldset
      aria-describedby={rule ? meaningId : undefined}
      className="flex items-center gap-4 px-4 py-3"
    >
      {/* A legend will not sit in a row; it names the group for screen readers. */}
      <legend className="sr-only">{label}</legend>
      <div aria-hidden className="min-w-0 flex-1">
        <p className="text-zinc-900">{label}</p>
        {rule && (
          <p id={meaningId} className="mt-0.5 text-xs text-zinc-500">
            {ruleMeaning(rule)}
          </p>
        )}
      </div>
      <div className={SEGMENTS}>
        <SlidingThumb on={rule} />
        {RULES.map((option) => (
          <label
            key={option.rule}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 text-xs has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              option.rule === rule
                ? "font-medium text-zinc-900"
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            <input
              type="radio"
              name={`agent-rule-${group}`}
              value={option.rule}
              checked={option.rule === rule}
              onChange={() => onPick(option.rule)}
              className="sr-only"
            />
            {option.label}
          </label>
        ))}
      </div>
    </fieldset>
  );
}
