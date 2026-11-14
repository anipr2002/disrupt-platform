"use client";

import { clsx } from "clsx";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DataLink, LogEntry, LogLevel } from "@/lib/datalink/client";
import { FOCUS, NUMBER } from "../ui/styles";
import { clockTime } from "./axis";
import { countWords, fieldsLine, logMarks } from "./log";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  onError: (message: string) => void;
}

/** How many entries are listed, the newest of the stretch on screen. */
const LISTED = 200;
/** How often the log is asked for again while the plots follow new data. */
const LIVE_EVERY_MS = 250;
const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

const MARK: Record<LogLevel, string> = {
  debug: "bg-zinc-200",
  info: "bg-zinc-300",
  warn: "bg-zinc-700",
  error: "bg-red-500",
};

interface Shown {
  entries: LogEntry[];
  total: number;
  t0Ns: bigint;
  t1Ns: bigint;
}

/**
 * The machine's log over the stretch of time the plots show, under the time axis, so
 * what was logged is read straight down from the moment it happened. A strip marks
 * where each entry falls, errors in red. Pressing an entry shows all of it.
 */
export function LogPanel({ link, windowRef, onError }: Props) {
  const [shown, setShown] = useState<Shown | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const list = useRef<HTMLOListElement>(null);
  // Whether the list was scrolled to its end, so new entries keep it there.
  const atEnd = useRef(true);

  useEffect(() => {
    let current = true;
    let asking = false;
    let asked = "";
    const check = () => {
      const window = windowRef.current;
      if (!window || asking) return;
      const key = window.following
        ? `live|${Math.floor(Date.now() / LIVE_EVERY_MS)}`
        : `${window.t0Ns}|${window.t1Ns}`;
      if (key === asked) return;
      asked = key;
      asking = true;
      const { t0Ns, t1Ns } = window;
      link
        .logs({ t0Ns, t1Ns, limit: LISTED })
        .then(({ entries, total }) => {
          if (current) setShown({ entries, total, t0Ns, t1Ns });
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    check();
    const timer = setInterval(check, 100);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, windowRef, onError]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the entries change
  useLayoutEffect(() => {
    const element = list.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [shown]);

  const entries = shown?.entries ?? [];
  const marks = shown ? logMarks(entries, shown.t0Ns, shown.t1Ns) : [];

  return (
    <section
      aria-label="Log"
      data-testid="log-panel"
      className="flex h-56 shrink-0 flex-col border-t border-zinc-100"
    >
      <div
        data-testid="log-marks"
        aria-hidden
        className="relative h-2.5 shrink-0 overflow-hidden"
      >
        {marks.map((mark, i) => (
          <span
            // biome-ignore lint/suspicious/noArrayIndexKey: marks have no identity beyond their place
            key={i}
            data-level={mark.level}
            className={clsx("absolute inset-y-0 w-px", MARK[mark.level])}
            style={{ left: `${mark.fraction * 100}%` }}
          />
        ))}
      </div>
      <header className="flex items-baseline gap-2 px-6 pt-1 pb-1.5">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Log
        </h2>
        <span data-testid="log-count" className="text-xs text-zinc-400">
          {shown ? countWords(entries.length, shown.total) : "Reading…"}
        </span>
      </header>
      <ol
        ref={list}
        aria-label="Log entries"
        onScroll={(event) => {
          const element = event.currentTarget;
          atEnd.current =
            element.scrollTop + element.clientHeight >=
            element.scrollHeight - 4;
        }}
        className="min-h-0 flex-1 overflow-y-auto pb-2"
      >
        {entries.map((entry, i) => {
          const id = `${entry.tNs}|${i}`;
          const expanded = open === id;
          const fields = fieldsLine(entry.fields);
          return (
            <li key={id} data-level={entry.level}>
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setOpen(expanded ? null : id)}
                className={clsx(
                  "flex h-6 w-full items-baseline gap-3 px-6 text-left text-[12px] hover:bg-zinc-50",
                  expanded && "bg-zinc-50",
                  FOCUS,
                )}
              >
                <time
                  className={`shrink-0 text-zinc-400 ${NUMBER}`}
                  dateTime={new Date(
                    Number(entry.tNs / 1_000_000n),
                  ).toISOString()}
                >
                  {clockTime(entry.tNs, MILLISECOND, utcOffsetNs())}
                </time>
                <span
                  className={clsx(
                    "w-12 shrink-0",
                    entry.level === "error"
                      ? "text-red-600"
                      : entry.level === "warn"
                        ? "font-medium text-zinc-900"
                        : "text-zinc-400",
                  )}
                >
                  {entry.level === "warn" ? "warning" : entry.level}
                </span>
                <span className="min-w-0 flex-1 truncate text-zinc-900">
                  {entry.message.split("\n")[0]}
                  {fields && <span className="text-zinc-400"> {fields}</span>}
                </span>
                <span className="max-w-48 shrink-0 truncate text-zinc-400">
                  {entry.logger}
                </span>
              </button>
              {expanded && (
                <div className="bg-zinc-50 px-6 pb-2 text-[12px]">
                  <pre
                    className={`whitespace-pre-wrap break-words text-zinc-900 ${NUMBER}`}
                  >
                    {entry.message}
                  </pre>
                  {fields && (
                    <p className="mt-1 break-words text-zinc-500">{fields}</p>
                  )}
                  <p className="mt-1 text-zinc-400">
                    {entry.logger}, {entry.caller}
                  </p>
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </section>
  );
}
