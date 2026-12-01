"use client";

import { clsx } from "clsx";
import type { CodingAgent } from "@/lib/datalink/client";
import {
  choiceWords,
  chosenModel,
  type ModelChoice,
  type ModelList,
} from "@/lib/workbench/assistant";
import { AGENT_NAMES } from "@/lib/workbench/usage-limits";
import { ArrowDown2Icon } from "../../icons/bulk/arrow-down-2";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "../../ui/dropdown-menu";
import { PILL_BUTTON } from "../../ui/styles";

const AGENTS: CodingAgent[] = ["claude", "codex"];

interface Props {
  choice: ModelChoice;
  lists: Partial<Record<CodingAgent, ModelList>>;
  /** Whether a conversation is going, which another agent would start afresh. */
  talking: boolean;
  /** Asks each agent's program for its models, as the menu opens. */
  onOpen: () => void;
  onChoose: (choice: ModelChoice) => void;
}

/**
 * The model that answers, chosen in the prompt box from the models the person's own
 * Claude Code and Codex offer, as each program lists them. Another model of the same
 * agent takes over the conversation; another agent starts a new one, and says so.
 */
export function ModelPicker({
  choice,
  lists,
  talking,
  onOpen,
  onChoose,
}: Props) {
  const value = (agent: CodingAgent, id: string) => `${agent}:${id}`;
  const chosen = chosenModel(choice, lists[choice.agent]);
  const current = value(choice.agent, chosen?.id ?? choice.model ?? "");
  return (
    <DropdownMenu
      onOpenChange={(open) => {
        if (open) onOpen();
      }}
    >
      <DropdownMenuTrigger
        data-testid="assistant-model"
        aria-label="Model"
        tabIndex={0}
        className={clsx(
          PILL_BUTTON,
          "max-w-44 gap-1 px-2.5 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 data-popup-open:bg-zinc-100",
        )}
      >
        <span className="truncate">
          {choiceWords(choice, lists[choice.agent], AGENT_NAMES[choice.agent])}
        </span>
        <ArrowDown2Icon className="size-3 shrink-0 text-zinc-400" />
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="end" className="w-64">
        <DropdownMenuRadioGroup
          value={current}
          onValueChange={(next: string) => {
            const [agent, ...id] = next.split(":");
            onChoose({
              agent: agent === "codex" ? "codex" : "claude",
              model: id.join(":") || null,
            });
          }}
        >
          {AGENTS.map((agent, index) => {
            const list = lists[agent];
            const other = agent !== choice.agent;
            return (
              <DropdownMenuGroup key={agent}>
                {index > 0 && <DropdownMenuSeparator />}
                <DropdownMenuLabel className="flex items-baseline gap-2">
                  <span className="text-zinc-500">{AGENT_NAMES[agent]}</span>
                  {other && talking && (
                    <span className="ml-auto text-[11px]">
                      starts a new conversation
                    </span>
                  )}
                </DropdownMenuLabel>
                {(list === undefined || list.state === "asking") && (
                  <DropdownMenuItem disabled>
                    <span className="thinking-shimmer">
                      Asking {AGENT_NAMES[agent]}
                    </span>
                  </DropdownMenuItem>
                )}
                {list?.state === "failed" && (
                  <DropdownMenuItem disabled className="text-pretty">
                    <span className="line-clamp-3 text-[12px] text-zinc-500">
                      {list.problem}
                    </span>
                  </DropdownMenuItem>
                )}
                {list?.state === "listed" &&
                  list.models.map((model) => (
                    <DropdownMenuRadioItem
                      key={model.id}
                      value={value(agent, model.id)}
                      data-testid="assistant-model-option"
                      closeOnClick
                      className="items-start"
                    >
                      <span className="flex min-w-0 flex-col">
                        <span>
                          {model.name}
                          {model.default && (
                            <span className="ml-1.5 text-[11px] text-zinc-400">
                              default
                            </span>
                          )}
                        </span>
                        {model.description && (
                          <span className="truncate text-[12px] text-zinc-400">
                            {model.description}
                          </span>
                        )}
                      </span>
                    </DropdownMenuRadioItem>
                  ))}
              </DropdownMenuGroup>
            );
          })}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
