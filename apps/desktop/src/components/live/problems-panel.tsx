"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeProblem } from "@/lib/live/bridge";
import { LEVEL_WORDS, problemWhen } from "@/lib/live/topics";
import { LEVEL_LOOK } from "../trace-panel/log-look";
import { NUMBER } from "../ui/styles";

/** How often the problems are asked for while the list is open. */
const ASK_EVERY_MS = 1000;

/** The list's element id, for the button that shows and hides it. */
export const PROBLEMS_ID = "bridge-problems";

/** A problem's level as the log's look names it. */
const LOOK = {
  error: LEVEL_LOOK.error,
  warning: LEVEL_LOOK.warn,
  info: LEVEL_LOOK.info,
} as const;

const utcOffsetMinutes = () => -new Date().getTimezoneOffset();

/**
 * Problems, summoned from the right as in Foxglove: what the app knows is wrong with
 * the bridge. The bridge's own statuses, channels that cannot be read, messages that
 * would not decode, the stretches without a connection or with the bridge held back,
 * and a bridge set up to drop bursts, each with its reason. Nothing here is a count of
 * what the bridge dropped: it does not say, and the app does not guess.
 */
export function ProblemsPanel({
  link,
  open,
}: {
  link: DataLink;
  open: boolean;
}) {
  const [problems, setProblems] = useState<BridgeProblem[] | null>(null);

  useEffect(() => {
    if (!open) return;
    let current = true;
    const ask = () => {
      link
        .sourceProblems()
        .then((next) => {
          if (current) setProblems(next);
        })
        .catch(() => {});
    };
    ask();
    const timer = setInterval(ask, ASK_EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, open]);

  return (
    <aside
      id={PROBLEMS_ID}
      aria-label="Problems"
      data-testid="bridge-problems"
      className="flex h-full w-96 flex-col border-l border-zinc-100"
    >
      <div className="flex items-baseline gap-2 px-4 pt-3 pb-2">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Problems
        </h2>
        <span className="text-xs tabular-nums text-zinc-400">
          {problems?.length ?? ""}
        </span>
      </div>
      {problems !== null && problems.length === 0 && (
        <p className="px-4 py-2 text-[13px] text-pretty text-zinc-500">
          Nothing known to be wrong. A bridge that drops messages without saying
          so shows nothing here.
        </p>
      )}
      <ul className="min-h-0 flex-1 overflow-y-auto pb-3">
        {(problems ?? []).map((problem, index) => {
          const look = LOOK[problem.level];
          const when = problemWhen(problem, utcOffsetMinutes());
          return (
            <li
              // Problems have no id; the list is read again whole each second.
              // biome-ignore lint/suspicious/noArrayIndexKey: as above
              key={index}
              data-testid="problem"
              data-kind={problem.kind}
              data-level={problem.level}
              className={clsx("flex flex-col gap-1 px-4 py-2.5", look.row)}
            >
              <div className="flex items-center gap-2">
                <span
                  className={clsx(
                    "inline-flex h-[18px] w-[60px] shrink-0 items-center justify-center rounded-full text-[11px] font-medium ring-1 ring-inset",
                    look.badge,
                  )}
                >
                  {LEVEL_WORDS[problem.level]}
                </span>
                {problem.topic && (
                  <span className="min-w-0 truncate text-[12px] text-zinc-900">
                    {problem.topic}
                  </span>
                )}
                {problem.count !== null && (
                  <span
                    title="How many times"
                    className={`ml-auto shrink-0 text-[12px] text-zinc-500 ${NUMBER}`}
                  >
                    ×{problem.count.toLocaleString("en-US")}
                  </span>
                )}
              </div>
              <p className="text-[13px] text-pretty break-words text-zinc-900">
                {problem.message}
              </p>
              {when && (
                <p className={`text-[11px] text-zinc-400 ${NUMBER}`}>{when}</p>
              )}
            </li>
          );
        })}
      </ul>
    </aside>
  );
}
