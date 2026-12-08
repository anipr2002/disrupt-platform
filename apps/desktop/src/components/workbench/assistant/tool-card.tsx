"use client";

import { clsx } from "clsx";
import { memo, useState } from "react";
import type { AgentCall } from "@/lib/datalink/client";
import {
  argumentWords,
  type ToolPart,
  toolAnswerWords,
} from "@/lib/workbench/assistant";
import {
  ageWords,
  bandPath,
  type ReadRow,
  readingWords,
  type ToolView,
  toolOrb,
  toolView,
  toolWords,
} from "@/lib/workbench/assistant-tools";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { ArrowRight2Icon } from "../../icons/bulk/arrow-right-2";
import { LEVEL_LOOK } from "../../trace-panel/log-look";
import { InlineCode } from "../../ui/inline-code";
import { FOCUS, NUMBER, PILL_BUTTON } from "../../ui/styles";
import { Orb } from "./orb";

interface Props {
  part: ToolPart;
  /** The question this call put to the operator, while it waits on them. */
  asking: AgentCall | null;
  onDecide: (call: number, allow: boolean) => void;
}

/**
 * A tool the assistant called: a line saying what it is doing or did and with what,
 * and under it what the tool answered, drawn for what it is. Readings come with their
 * units and their shape, a machine with what is failing, the log with each entry's
 * level, a camera with its picture. A move waiting on the operator can be allowed or
 * refused here.
 */
export const ToolCard = memo(function ToolCard({
  part,
  asking,
  onDecide,
}: Props) {
  const state = part.done ? (part.done.ok ? "done" : "failed") : "running";
  const view = part.done?.ok ? toolView(part.name, part.done.data) : null;
  const pictures = part.done?.pictures ?? [];
  const words = part.done ? toolAnswerWords(part.done.text) : null;
  // What the person needs to read is open; the rest is a click away.
  const worthOpening =
    pictures.length > 0 ||
    view?.kind === "read" ||
    (view?.kind === "machine" && view.failing.length > 0);
  const [open, setOpen] = useState<boolean | null>(null);
  const shown = open ?? worthOpening;
  const hasBody =
    state === "failed" ||
    view !== null ||
    pictures.length > 0 ||
    words !== null;
  const args = argumentWords(part.arguments);
  const stop = part.name === "stop";

  return (
    <div
      data-testid="assistant-tool"
      data-tool={part.name}
      data-state={asking ? "asking" : state}
      className="text-[12.5px]"
    >
      <button
        type="button"
        tabIndex={0}
        aria-expanded={hasBody ? shown : undefined}
        disabled={!hasBody}
        onClick={() => setOpen(!shown)}
        className={clsx(
          "group flex h-5 w-full min-w-0 items-center gap-1.5 rounded-lg text-left disabled:cursor-default",
          FOCUS,
        )}
      >
        {state === "running" && !asking && !stop ? (
          <Orb state={toolOrb(part.name)} />
        ) : (
          <Mark state={asking ? "asking" : state} stop={stop} />
        )}
        <span
          className={clsx(
            "shrink-0",
            stop ? "text-red-600" : "text-zinc-700",
            state === "running" && !asking && "thinking-shimmer",
          )}
        >
          {asking ? "Waiting for you" : toolWords(part.name, state)}
        </span>
        {args && <span className="min-w-0 truncate text-zinc-400">{args}</span>}
        {hasBody && (
          <ArrowRight2Icon
            className={clsx(
              "ml-auto size-3 shrink-0 text-zinc-300 transition-transform duration-150 group-hover:text-zinc-500",
              shown && "rotate-90",
            )}
          />
        )}
      </button>

      {asking && (
        <div
          data-testid="assistant-asking"
          className="mt-1.5 ml-[22px] flex flex-col gap-2 rounded-xl bg-zinc-50 p-2.5 shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.05)]"
        >
          <p className="text-pretty text-zinc-900">
            <InlineCode>{asking.words}</InlineCode>
          </p>
          <div className="flex gap-1.5">
            <button
              type="button"
              tabIndex={0}
              onClick={() => onDecide(asking.call, true)}
              className={clsx(
                PILL_BUTTON,
                "bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700",
              )}
            >
              Allow
            </button>
            <button
              type="button"
              tabIndex={0}
              onClick={() => onDecide(asking.call, false)}
              className={clsx(
                PILL_BUTTON,
                "bg-white px-3 text-zinc-700 shadow-[0_0_0_1px_rgb(var(--ink,0_0_0)/0.08)] hover:bg-zinc-100",
              )}
            >
              Refuse
            </button>
          </div>
        </div>
      )}

      {shown && hasBody && (
        <div className="mt-1.5 ml-[22px] flex flex-col gap-2">
          {state === "failed" && part.done && (
            <p className="text-pretty text-zinc-500">
              <InlineCode>{part.done.text}</InlineCode>
            </p>
          )}
          {pictures.map((picture, index) => (
            // biome-ignore lint/performance/noImgElement: a picture the tool sent as data
            <img
              // biome-ignore lint/suspicious/noArrayIndexKey: a call's pictures never change
              key={index}
              data-testid="assistant-picture"
              alt={`What ${part.name} gave back`}
              src={`data:${picture.mime};base64,${picture.data}`}
              className="max-h-64 w-full rounded-lg object-contain outline outline-1 -outline-offset-1 outline-black/10"
            />
          ))}
          {view && <ViewBody view={view} />}
          {!view && words !== null && state !== "failed" && (
            <p className="line-clamp-3 text-pretty text-zinc-500">
              <InlineCode>{words}</InlineCode>
            </p>
          )}
        </div>
      )}
    </div>
  );
});

/**
 * The dot before a call: waiting on the operator, done, or failed; and a stop under
 * way, which is red rather than an orb. A call under way shows the orb instead.
 */
function Mark({
  state,
  stop,
}: {
  state: "running" | "asking" | "done" | "failed";
  stop: boolean;
}) {
  return (
    <span aria-hidden className="grid size-4 shrink-0 place-items-center">
      <span
        className={clsx(
          "size-1.5 rounded-full",
          stop
            ? "bg-red-500"
            : state === "running" || state === "asking"
              ? "bg-indigo-500"
              : state === "failed"
                ? "bg-zinc-400 ring-2 ring-zinc-200"
                : "bg-zinc-300",
          (state === "running" || state === "asking") && "ask-live",
        )}
      />
    </span>
  );
}

function ViewBody({ view }: { view: ToolView }) {
  switch (view.kind) {
    case "read":
      return <ReadView rows={view.rows} />;
    case "machine":
      return (
        <div data-testid="assistant-machine" className="flex flex-col gap-2">
          <p className="text-zinc-500">
            <span className="text-zinc-900">{view.state}</span>
            {view.address && (
              <>
                {" · "}
                <span className={NUMBER}>{view.address}</span>
              </>
            )}
            {view.problem && (
              <>
                {" · "}
                <InlineCode>{view.problem}</InlineCode>
              </>
            )}
          </p>
          {view.failing.length > 0 && (
            <ul className="flex flex-col gap-1">
              {view.failing.map((failing) => (
                <li key={failing.name} className="flex gap-2 text-pretty">
                  <span className="mt-[7px] size-1.5 shrink-0 rounded-full bg-red-500" />
                  <span>
                    <code className={`${NUMBER} text-red-700`}>
                      {failing.name}
                    </code>{" "}
                    <span className="text-zinc-500">
                      <InlineCode>{failing.reason}</InlineCode>
                    </span>
                  </span>
                </li>
              ))}
            </ul>
          )}
          {[...view.components, ...view.services].length > 0 && (
            <ul className="flex flex-wrap gap-1">
              {[...view.components, ...view.services].map((part) => (
                <li
                  key={`${part.kind}/${part.name}`}
                  title={part.model ?? undefined}
                  className="rounded-full bg-zinc-100 px-2 py-0.5 text-[11.5px]"
                >
                  <span className={`${NUMBER} text-zinc-800`}>{part.name}</span>
                  <span className="ml-1 text-zinc-400">{part.kind}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      );
    case "log":
      return (
        <ul className="flex max-h-56 flex-col gap-1 overflow-y-auto overscroll-contain">
          {view.entries.map((entry, index) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a call's entries never change
            <li key={index} className="flex items-baseline gap-2">
              <span
                className={clsx(
                  "shrink-0 rounded-md px-1 text-[11px] ring-1 ring-inset",
                  LEVEL_LOOK[entry.level].badge,
                )}
              >
                {entry.level}
              </span>
              <span
                className={clsx(
                  "min-w-0 text-pretty",
                  LEVEL_LOOK[entry.level].message,
                )}
              >
                <InlineCode>{entry.message}</InlineCode>
              </span>
            </li>
          ))}
          {view.entries.length === 0 && (
            <li className="text-zinc-400">No entries.</li>
          )}
        </ul>
      );
    case "signals":
      return (
        <p className="text-pretty text-zinc-500">
          <span className={`${NUMBER} text-zinc-900`}>
            {view.signals.length}
          </span>{" "}
          {view.signals.length === 1 ? "signal" : "signals"}
          {view.signals.some((s) => s.demo) && ", some made up by Disrupt"}:{" "}
          {view.signals.slice(0, 12).map((signal, index) => (
            <span key={signal.name}>
              {index > 0 && ", "}
              <code className={`${NUMBER} text-zinc-700`}>{signal.name}</code>
            </span>
          ))}
          {view.signals.length > 12 && ` and ${view.signals.length - 12} more`}
        </p>
      );
    case "data":
      return (
        <pre
          className={`max-h-48 overflow-auto overscroll-contain rounded-lg bg-zinc-50 p-2 text-[11.5px] leading-[1.55] text-zinc-700 ${NUMBER}`}
        >
          {JSON.stringify(view.value, null, 2)}
        </pre>
      );
  }
}

/** The width and height of a signal's shape beside its value, in pixels. */
const SPARK_W = 72;
const SPARK_H = 18;

/** Each signal read: its latest value and unit, how old, and its shape over the read. */
function ReadView({ rows }: { rows: ReadRow[] }) {
  return (
    <ul data-testid="assistant-read" className="flex flex-col">
      {rows.map((row, index) => {
        const colour = SERIES_COLORS[index % SERIES_COLORS.length];
        return (
          <li
            key={row.name}
            className="grid grid-cols-[minmax(0,1fr)_auto_auto] items-center gap-x-3 py-1 shadow-[inset_0_-1px_0_rgb(var(--ink,0_0_0)/0.04)] last:shadow-none"
          >
            <span className="min-w-0">
              <code className={`block truncate text-zinc-700 ${NUMBER}`}>
                {row.name}
              </code>
              <span className="text-[11.5px] text-zinc-400">
                {row.secondsAgo !== null
                  ? ageWords(row.secondsAgo)
                  : "no samples"}
                {row.min !== null && row.max !== null && (
                  <>
                    {" · "}
                    <span className={`${NUMBER} tabular-nums`}>
                      {readingWords(row.min)} to {readingWords(row.max)}
                    </span>
                  </>
                )}
                {row.demo && " · made up"}
              </span>
            </span>
            {row.points.length > 1 ? (
              // biome-ignore lint/a11y/noSvgWithoutTitle: the shape beside a reading, whose value and range are written out
              <svg
                aria-hidden
                width={SPARK_W}
                height={SPARK_H}
                viewBox={`-1 -1 ${SPARK_W + 2} ${SPARK_H + 2}`}
                className="overflow-visible"
              >
                <path
                  d={bandPath(row.points, SPARK_W, SPARK_H)}
                  fill={colour}
                  fillOpacity={0.22}
                  stroke={colour}
                  strokeWidth={1.25}
                  strokeLinejoin="round"
                />
              </svg>
            ) : (
              <span />
            )}
            <span
              title={row.latest !== null ? String(row.latest) : undefined}
              className="text-right whitespace-nowrap"
            >
              <span className={`${NUMBER} tabular-nums text-zinc-900`}>
                {row.latest !== null ? readingWords(row.latest) : "–"}
              </span>
              {row.unit && (
                <span className="ml-1 text-zinc-400">{row.unit}</span>
              )}
            </span>
          </li>
        );
      })}
    </ul>
  );
}
