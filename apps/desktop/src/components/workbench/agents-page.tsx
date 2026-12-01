"use client";

import { clsx } from "clsx";
import { useState } from "react";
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
  stoppedAt,
} from "@/lib/workbench/agents";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";
import { Page, PartTitle } from "./page";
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
      description={
        <>
          <p data-testid="agents-connected">{connectedWords(connected)}</p>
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
        <section className="mt-8">
          <PartTitle>Assistant</PartTitle>
          <div className="mt-2 flex items-center gap-3">
            <p className="flex-1 text-pretty text-zinc-500">
              Claude Code or Codex, as already signed in on this computer,
              working in the app with the rules below.
            </p>
            <button
              type="button"
              tabIndex={0}
              data-testid="open-assistant"
              onClick={onOpenAssistant}
              title={`Open the assistant (${mac ? "⌘I" : "Ctrl+I"})`}
              className={clsx(
                "relative h-7 shrink-0 rounded-full bg-zinc-900 px-3 text-xs font-medium text-white after:absolute after:inset-x-0 after:-inset-y-1.5 hover:bg-zinc-700",
                PRESS,
                FOCUS,
              )}
            >
              Ask the assistant
            </button>
          </div>
        </section>
      )}

      <section className="mt-8">
        <PartTitle>What agents may do without asking</PartTitle>
        {status?.heldSinceNs != null && (
          <Held since={status.heldSinceNs} onAllowAgents={onAllowAgents} />
        )}
        <div className="mt-2 flex flex-col gap-2">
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
        <p className="mt-3 text-pretty text-zinc-500">
          Stop is always allowed, and refuses every move still waiting. Your
          Stop also holds agents’ moves until you allow them again.
        </p>
      </section>

      {onUsageLimits && <UsageLimits onRead={onUsageLimits} />}
    </Page>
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
    <div data-testid="agents-held" className="mt-2 flex items-center gap-3">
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
        className={clsx(
          "relative h-7 shrink-0 rounded-full bg-zinc-900 px-3 text-xs font-medium text-white after:absolute after:inset-x-0 after:-inset-y-1.5 hover:bg-zinc-700 disabled:opacity-40",
          PRESS,
          FOCUS,
        )}
      >
        Allow agents to move
      </button>
    </div>
  );
}

/** Allow, Ask or Refuse for one group of calls. */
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
  return (
    <fieldset className="flex items-center gap-3">
      {/* A legend will not sit in a row; it names the group for screen readers. */}
      <legend className="sr-only">{label}</legend>
      <span aria-hidden className="flex-1">
        {label}
      </span>
      <div className="flex rounded-full bg-zinc-100 p-0.5">
        {RULES.map((option) => (
          <label
            key={option.rule}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 text-xs has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              option.rule === rule
                ? "bg-white font-medium text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.06)]"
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
