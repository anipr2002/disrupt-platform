"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeProblem } from "@/lib/live/bridge";
import {
  type Checked,
  checked,
  checkLabel,
  LEVEL_WORDS,
  problemWhen,
} from "@/lib/live/topics";
import { LEVEL_LOOK } from "../trace-panel/log-look";
import { InlineCode } from "../ui/inline-code";
import { NUMBER, PILL_BUTTON } from "../ui/styles";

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
        <span className={`text-xs text-zinc-400 ${NUMBER}`}>
          {problems?.length ? problems.length : ""}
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
              <Said problem={problem} />
              {when && (
                <p className={`text-[11px] text-zinc-400 ${NUMBER}`}>{when}</p>
              )}
              {problem.action === "check_bridge" && (
                <CheckBridge
                  link={link}
                  checkedNs={problem.checkedNs}
                  onChecked={setProblems}
                />
              )}
            </li>
          );
        })}
      </ul>
    </aside>
  );
}

/** What a problem says, led by one line when the engine's words run long. */
interface Reading {
  /** One line to read first; null when the message is short enough to lead. */
  headline: string | null;
  /** The rest, in grey under the headline, or the whole message. */
  body: string;
  /** A setting or command that fixes it, to copy. */
  fix: { label: string; text: string } | null;
}

/** A sentence saying how to start the bridge so it stops: `Start it with `x` to …`. */
const START_WITH = /\s*Start it with `([^`]+)`[^.]*\./;

/** Reads a problem into a headline, its explanation and a fix to copy. */
export function readProblem(problem: BridgeProblem): Reading {
  const found = START_WITH.exec(problem.message);
  const body = found
    ? problem.message.replace(START_WITH, "").trim()
    : problem.message;
  const fix = found?.[1]
    ? { label: "Start the bridge with", text: found[1] }
    : null;
  if (problem.kind === "keeps_one")
    return {
      headline: /cannot tell which/.test(problem.message)
        ? "Bursts may be lost: one of the bridges keeps one message per topic"
        : "Bursts are lost: the bridge keeps one message per topic",
      body,
      fix,
    };
  return { headline: null, body, fix };
}

function Said({ problem }: { problem: BridgeProblem }) {
  const { headline, body, fix } = readProblem(problem);
  return (
    <>
      {headline && (
        <p className="text-[13px] font-medium text-pretty text-zinc-900">
          {headline}
        </p>
      )}
      <p
        className={clsx(
          "text-[13px] text-pretty break-words",
          headline ? "text-zinc-500" : "text-zinc-900",
        )}
      >
        <InlineCode>{body}</InlineCode>
      </p>
      {fix && <Fix label={fix.label} text={fix.text} />}
    </>
  );
}

/** A fix to copy, with a button that says when it has been copied. */
function Fix({ label, text }: { label: string; text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <div className="mt-1 flex flex-col gap-1">
      <span className="text-[12px] text-zinc-500">{label}</span>
      <div className="flex items-center gap-2 rounded-lg bg-zinc-100 py-1 pr-1 pl-2.5">
        <code
          data-testid="problem-fix"
          className={`min-w-0 flex-1 truncate text-[12px] text-zinc-900 select-all ${NUMBER}`}
        >
          {text}
        </code>
        <button
          tabIndex={0}
          type="button"
          data-testid="problem-fix-copy"
          onClick={() => {
            navigator.clipboard
              .writeText(text)
              .then(() => setCopied(true))
              .catch(() => {});
          }}
          className={`${PILL_BUTTON} h-6 min-w-14 justify-center bg-white px-2 text-[12px] text-zinc-700 hover:text-zinc-900`}
        >
          <MorphLabel>{copied ? "Copied" : "Copy"}</MorphLabel>
        </button>
      </div>
    </div>
  );
}

/**
 * Asks the bridge again how many messages it keeps per topic. It is asked once, the
 * first time it is connected to, and remembered: while it answers it sends nothing to
 * anyone for about a second, so it is asked again only from here.
 */
function CheckBridge({
  link,
  checkedNs,
  onChecked,
}: {
  link: DataLink;
  checkedNs: bigint | null;
  onChecked: (problems: BridgeProblem[]) => void;
}) {
  const [checking, setChecking] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const check = () => {
    setChecking(true);
    setFailed(null);
    link
      .sourceCheckBridge()
      .then(onChecked)
      .catch((error: unknown) =>
        setFailed(error instanceof Error ? error.message : String(error)),
      )
      .finally(() => setChecking(false));
  };
  const when =
    checkedNs === null
      ? null
      : checked(checkedNs, BigInt(Date.now()) * 1_000_000n, utcOffsetMinutes());
  return (
    <div className="mt-0.5 flex flex-col gap-1">
      <div className="flex items-center gap-2">
        {when && <CheckedWhen when={when} />}
        <button
          tabIndex={0}
          type="button"
          data-testid="problem-check-bridge"
          disabled={checking}
          onClick={check}
          title="Asks the bridge how many messages it keeps per topic. While it answers, it sends nothing to anyone for about a second."
          className={`${PILL_BUTTON} ml-auto h-6 px-2 text-[12px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 disabled:text-zinc-400`}
        >
          <MorphLabel>
            {checking ? "Checking" : checkLabel(checkedNs)}
          </MorphLabel>
        </button>
      </div>
      {failed && (
        <p
          data-testid="problem-check-failed"
          className="text-[12px] text-pretty text-zinc-500"
        >
          <InlineCode>{failed}</InlineCode>
        </p>
      )}
    </div>
  );
}

/** When the bridge was last asked, its numbers in mono and its words in Inter. */
function CheckedWhen({ when }: { when: Checked }) {
  const number = (text: string) => <span className={NUMBER}>{text}</span>;
  return (
    <span
      data-testid="problem-checked"
      className="min-w-0 truncate text-[11px] text-zinc-400"
    >
      Checked {when.day === null ? "today" : <>on {number(when.day)}</>} at{" "}
      {number(when.time)}
    </span>
  );
}
