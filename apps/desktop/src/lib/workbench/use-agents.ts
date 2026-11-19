"use client";

import { useCallback, useEffect, useState } from "react";
import type {
  AgentGroup,
  AgentRule,
  AgentsStatus,
  DataLink,
} from "@/lib/datalink/client";

/** How often agent access is asked about, so a question shows within a moment. */
const EVERY_MS = 250;

/** What changes in a status that the screen shows; equal keys need no new render. */
export function statusKey(status: AgentsStatus): string {
  return JSON.stringify([
    status.connected,
    status.policy,
    status.command,
    status.problem,
    status.asking.map((call) => call.call),
    status.heldSinceNs?.toString() ?? null,
  ]);
}

export interface Agents {
  /** Null until the engine has answered once. */
  status: AgentsStatus | null;
  /** Answers the question call `call` put to the operator. */
  decide: (call: number, allow: boolean) => Promise<void>;
  setRule: (group: AgentGroup, rule: AgentRule) => Promise<void>;
  /** Lets agents move again after the operator's Stop held them. */
  allowAgents: () => Promise<void>;
  /** Asks again at once, as after a Stop, rather than at the next poll. */
  refresh: () => Promise<void>;
}

/** Agent access as the operator sees it, kept up to date while `link` is open. */
export function useAgents(
  link: DataLink | null,
  onError: (message: string) => void,
): Agents {
  const [status, setStatus] = useState<AgentsStatus | null>(null);

  const take = useCallback((next: AgentsStatus) => {
    setStatus((current) =>
      current && statusKey(current) === statusKey(next) ? current : next,
    );
  }, []);

  useEffect(() => {
    if (!link) return;
    let current = true;
    let asking = false;
    const poll = () => {
      if (asking) return;
      asking = true;
      link
        .agents()
        .then((next) => {
          if (current) take(next);
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    poll();
    const timer = setInterval(poll, EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, onError, take]);

  const decide = useCallback(
    async (call: number, allow: boolean) => {
      if (!link) return;
      await link.decide(call, allow);
      // Show the answer at once rather than at the next poll.
      take(await link.agents());
    },
    [link, take],
  );

  const setRule = useCallback(
    async (group: AgentGroup, rule: AgentRule) => {
      if (!link) return;
      take(await link.setRule(group, rule));
    },
    [link, take],
  );

  const allowAgents = useCallback(async () => {
    if (!link) return;
    take(await link.allowAgents());
  }, [link, take]);

  const refresh = useCallback(async () => {
    if (!link) return;
    take(await link.agents());
  }, [link, take]);

  return { status, decide, setRule, allowAgents, refresh };
}
