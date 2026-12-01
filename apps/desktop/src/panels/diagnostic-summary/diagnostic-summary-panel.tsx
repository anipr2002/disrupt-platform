"use client";

import { clsx } from "clsx";
import { Fragment, useMemo, useState } from "react";
import { LEVEL_LOOK } from "@/components/trace-panel/log-look";
import { MorphLabel } from "@/components/ui/morph-label";
import { FOCUS, NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import type { DiagnosticSummaryConfig } from ".";
import {
  type DiagnosticStatus,
  levelLook,
  levelWords,
  useStatuses,
} from "./statuses";

/**
 * Every diagnostic status on the topic, one line each: its level, `hardware id: name`
 * and its message; pinned ones first, then worst first. Pressing a line shows its
 * values; the pin keeps it at the top.
 */
export default function DiagnosticSummaryPanel({
  context,
}: PanelProps<DiagnosticSummaryConfig>) {
  const { config, setConfig, data } = context;
  const topic = config.topicToRender.trim();
  const { statuses, problem } = useStatuses(
    data,
    topic,
    config.secondsUntilStale ?? 5,
  );
  const [open, setOpen] = useState<Set<string>>(() => new Set());

  const shown = useMemo(() => {
    if (!statuses) return [];
    const filter = config.hardwareIdFilter.trim().toLowerCase();
    let kept = statuses.filter(
      (s) =>
        s.level >= config.minLevel &&
        (filter === "" || s.hardware_id.toLowerCase().includes(filter)),
    );
    if (config.sortByLevel === false)
      kept = [...kept].sort((a, b) => a.id.localeCompare(b.id));
    const pinned = config.pinnedIds
      .map((id) => kept.find((s) => s.id === id))
      .filter((s): s is DiagnosticStatus => s !== undefined);
    return [...pinned, ...kept.filter((s) => !config.pinnedIds.includes(s.id))];
  }, [statuses, config]);

  const togglePin = (id: string) =>
    setConfig((c) => ({
      ...c,
      pinnedIds: c.pinnedIds.includes(id)
        ? c.pinnedIds.filter((p) => p !== id)
        : [...c.pinnedIds, id],
    }));

  return (
    <div
      data-testid="diagnostic-summary"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      <div className="flex shrink-0 items-center gap-2 px-3 pt-2 pb-1.5">
        <input
          aria-label="Filter by hardware id"
          value={config.hardwareIdFilter}
          placeholder="Filter by hardware id"
          onChange={(event) =>
            setConfig((c) => ({ ...c, hardwareIdFilter: event.target.value }))
          }
          className={`h-7 min-w-0 flex-1 rounded-full bg-zinc-100 px-3 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
        {statuses && (
          <span className={`shrink-0 text-xs text-zinc-400 ${NUMBER}`}>
            {shown.length}/{statuses.length}
          </span>
        )}
      </div>
      {problem && (
        <p className="px-3 pb-1 text-pretty text-red-700" role="alert">
          {problem}
        </p>
      )}
      {!topic ? (
        <p className="px-3 text-[13px] text-zinc-500">
          Choose a diagnostics topic in settings.
        </p>
      ) : statuses?.length === 0 ? (
        <p className="px-3 text-[13px] text-zinc-500">
          Nothing on {topic} yet.
        </p>
      ) : null}
      <ul className="min-h-0 flex-1 overflow-y-auto">
        {shown.map((status) => {
          const look = LEVEL_LOOK[levelLook(status.level)];
          const isOpen = open.has(status.id);
          const pinned = config.pinnedIds.includes(status.id);
          return (
            <li
              key={status.id}
              data-testid="diagnostic-row"
              data-level={status.level}
              className={look.row}
            >
              <div className="flex h-7 items-center hover:bg-zinc-950/[0.03]">
                <button
                  type="button"
                  aria-expanded={isOpen}
                  onClick={() =>
                    setOpen((was) => {
                      const next = new Set(was);
                      if (next.has(status.id)) next.delete(status.id);
                      else next.add(status.id);
                      return next;
                    })
                  }
                  className={`flex h-full min-w-0 flex-1 items-center gap-2.5 pl-3 text-left ${FOCUS}`}
                >
                  <span
                    className={clsx(
                      "inline-flex h-[18px] w-[46px] shrink-0 items-center justify-center rounded-full text-[11px] font-medium ring-1 ring-inset",
                      look.badge,
                    )}
                  >
                    {levelWords(status.level)}
                  </span>
                  <span className="max-w-[45%] shrink-0 truncate text-zinc-900">
                    {status.id}
                  </span>
                  <span
                    className={clsx("min-w-0 flex-1 truncate", look.message)}
                  >
                    {status.message}
                  </span>
                </button>
                <button
                  type="button"
                  aria-pressed={pinned}
                  onClick={() => togglePin(status.id)}
                  className={clsx(
                    "h-full shrink-0 px-3 text-xs",
                    pinned
                      ? "text-indigo-600"
                      : "text-zinc-300 hover:text-zinc-600",
                    FOCUS,
                  )}
                >
                  <MorphLabel>{pinned ? "Pinned" : "Pin"}</MorphLabel>
                </button>
              </div>
              {isOpen && (
                <div className="px-3 pt-0.5 pb-2">
                  {status.stale && (
                    <p className="pb-1 text-zinc-500">
                      Not heard for longer than {config.secondsUntilStale ?? 5}{" "}
                      s; last said {levelWords(status.reported_level)}.
                    </p>
                  )}
                  {status.values.length === 0 ? (
                    <p className="text-zinc-400">No values.</p>
                  ) : (
                    <dl
                      className={`grid grid-cols-[max-content_1fr] gap-x-3 gap-y-0.5 ${NUMBER}`}
                    >
                      {status.values.map(([key, value]) => (
                        <Fragment key={key}>
                          <dt className="text-zinc-400">{key}</dt>
                          <dd className="break-words text-zinc-700">{value}</dd>
                        </Fragment>
                      ))}
                    </dl>
                  )}
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
