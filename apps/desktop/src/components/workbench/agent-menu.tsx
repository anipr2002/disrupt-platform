"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import {
  type Ref,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type {
  AgentGroup,
  AgentRule,
  AgentsStatus,
} from "@/lib/datalink/client";
import {
  connectedWords,
  connectLines,
  GROUPS,
  RULES,
} from "@/lib/workbench/agents";
import {
  AiSquareSparkleIcon,
  CheckIcon,
  CopyIcon,
} from "../icons/bulk.generated";
import { FLOATING, ICON_BUTTON, NUMBER } from "../ui/styles";

interface Props {
  status: AgentsStatus | null;
  onRule: (group: AgentGroup, rule: AgentRule) => Promise<void>;
  /** For opening the popover from elsewhere, such as the command palette. */
  ref?: Ref<{ open: () => void }>;
}

/**
 * Agent access, summoned from the toolbar: how to connect an agent, and what agents
 * may do without asking. A dot on the button says an agent is connected.
 */
export function AgentMenu({ status, onRule, ref }: Props) {
  const connected = status?.connected ?? 0;
  const [open, setOpen] = useState(false);
  useImperativeHandle(ref, () => ({ open: () => setOpen(true) }));
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        aria-label="Agent access"
        title={connectedWords(connected)}
        data-testid="agents"
        data-connected={connected}
        className={clsx(ICON_BUTTON, "data-popup-open:bg-zinc-100")}
      >
        <AiSquareSparkleIcon className="size-4" />
        {connected > 0 && (
          <span
            aria-hidden
            className="absolute top-1 right-1 size-1.5 rounded-full bg-indigo-500 ring-2 ring-white"
          />
        )}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="end" sideOffset={6}>
          <Popover.Popup
            aria-label="Agents"
            className={`w-[26rem] origin-(--transform-origin) rounded-[20px] bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            <Popover.Title className="font-semibold tracking-tighter">
              Agents
            </Popover.Title>
            <Popover.Description
              data-testid="agents-connected"
              className="mt-0.5 text-zinc-500"
            >
              {connectedWords(connected)}
            </Popover.Description>

            <h3 className="mt-4 text-xs text-zinc-500">Connect an agent</h3>
            {status?.command ? (
              <ul className="mt-1.5 flex flex-col gap-2">
                {connectLines(status.command).map(({ agent, line }) => (
                  <li key={agent}>
                    <p className="text-zinc-900">{agent}</p>
                    <CopyLine
                      line={line}
                      label={`Copy the line for ${agent}`}
                    />
                  </li>
                ))}
              </ul>
            ) : (
              <p
                data-testid="agents-problem"
                className="mt-1.5 text-pretty text-zinc-500"
              >
                Agents cannot reach this app:{" "}
                {status?.problem ?? "still starting"}.
              </p>
            )}

            <h3 className="mt-4 text-xs text-zinc-500">
              What agents may do without asking
            </h3>
            <div className="mt-1.5 flex flex-col gap-1.5">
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
            <p className="mt-2 text-zinc-500">
              Stop is always allowed, and refuses every move still waiting.
            </p>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/** A line to paste into a terminal, with a button that copies it. */
function CopyLine({ line, label }: { line: string; label: string }) {
  const [copied, setCopied] = useState(false);
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(clear.current), []);

  return (
    <div className="mt-1 flex items-start gap-1 rounded-lg bg-zinc-50 py-1 pr-1 pl-2.5">
      <code
        className={`min-w-0 flex-1 py-1 text-[11px] leading-4 break-all text-zinc-700 select-all ${NUMBER}`}
      >
        {line}
      </code>
      <button
        type="button"
        aria-label={label}
        title="Copy"
        onClick={() => {
          void navigator.clipboard.writeText(line).then(() => {
            setCopied(true);
            clearTimeout(clear.current);
            clear.current = setTimeout(() => setCopied(false), 1_500);
          });
        }}
        className={ICON_BUTTON}
      >
        {copied ? (
          <CheckIcon className="size-3.5 text-zinc-700" />
        ) : (
          <CopyIcon className="size-3.5" />
        )}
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
