"use client";

import { clsx } from "clsx";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { DataLink, LogEntry } from "@/lib/datalink/client";
import { countWords, logMarks } from "./log";
import { LogEntryRow } from "./log-entry";
import { LEVEL_LOOK } from "./log-look";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  onError: (message: string) => void;
  /**
   * Whether it fills the room it is given, as a dashboard's panel, whose tab names it,
   * rather than sitting under the plots with a title of its own.
   */
  fill?: boolean;
}

/** How many entries are listed, the newest of the stretch on screen. */
const LISTED = 200;
/** How often the log is asked for again while the plots follow new data. */
const LIVE_EVERY_MS = 250;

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
export function LogPanel({ link, windowRef, onError, fill = false }: Props) {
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
      className={clsx(
        "flex flex-col",
        fill ? "size-full min-h-0" : "h-56 shrink-0 border-t border-zinc-100",
      )}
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
            className={clsx(
              "absolute inset-y-0 w-px",
              LEVEL_LOOK[mark.level].mark,
            )}
            style={{ left: `${mark.fraction * 100}%` }}
          />
        ))}
      </div>
      <header
        className={clsx(
          "flex items-baseline gap-2 pt-1 pb-1.5",
          fill ? "px-3" : "px-6",
        )}
      >
        <h2
          className={clsx(
            "text-[13px] font-semibold tracking-tighter text-zinc-900",
            fill && "sr-only",
          )}
        >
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
          return (
            <LogEntryRow
              key={id}
              entry={entry}
              expanded={open === id}
              onToggle={() => setOpen(open === id ? null : id)}
            />
          );
        })}
      </ol>
    </section>
  );
}
