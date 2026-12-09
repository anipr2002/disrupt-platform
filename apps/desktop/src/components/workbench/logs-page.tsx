"use client";

import { clsx } from "clsx";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { DataLink, LogEntry, LogLevel } from "@/lib/datalink/client";
import { isDebug, setDebug } from "@/lib/workbench/config-parts";
import {
  isNarrowed,
  LEVEL_CHOICES,
  LISTED,
  type LogSearch,
  logQuery,
  searchCountWords,
  WHOLE_LOG,
} from "@/lib/workbench/log-search";
import { MagnifierIcon } from "../icons/bulk/magnifier";
import { LogEntryRow } from "../trace-panel/log-entry";
import { LEVEL_LOOK } from "../trace-panel/log-look";
import { PILL_BUTTON } from "../ui/styles";

/** How often the log is read again, to show what was written since. */
const EVERY_MS = 1_000;

interface Shown {
  entries: LogEntry[];
  total: number;
  narrowed: boolean;
}

/** Whether two answers show the same thing, so the list need not be drawn again. */
const same = (a: Shown | null, b: Shown) =>
  a !== null &&
  a.total === b.total &&
  a.narrowed === b.narrowed &&
  a.entries.length === b.entries.length &&
  a.entries.at(-1)?.tNs === b.entries.at(-1)?.tNs &&
  a.entries[0]?.tNs === b.entries[0]?.tNs;

/**
 * The machine's whole log, newest at the bottom, kept up to date as it grows. Narrowed
 * by how serious an entry is and by text it mentions; the engine does the narrowing,
 * so a search covers every entry it holds, not only those listed.
 */
export function LogsPage({
  link,
  onError,
  changeable = false,
}: {
  link: DataLink;
  onError: (message: string) => void;
  /**
   * Whether the machine's configuration can be changed from here, so its debug
   * logging can be turned on and off.
   */
  changeable?: boolean;
}) {
  const [search, setSearch] = useState<LogSearch>({ level: null, text: "" });
  const [shown, setShown] = useState<Shown | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const list = useRef<HTMLOListElement>(null);
  // Whether the list was scrolled to its end, so new entries keep it there.
  const atEnd = useRef(true);
  const wanted = useRef(search);
  const askNow = useRef<() => void>(() => {});
  const debug = useDebugLogging(link, changeable);

  useEffect(() => {
    let current = true;
    // One question at a time: one asked for while another is out goes right after.
    let asking = false;
    let again = false;
    const ask = () => {
      if (asking) {
        again = true;
        return;
      }
      asking = true;
      const asked = wanted.current;
      link
        .logs({ ...WHOLE_LOG, limit: LISTED, ...logQuery(asked) })
        .then(({ entries, total }) => {
          if (!current) return;
          const next = { entries, total, narrowed: isNarrowed(asked) };
          setShown((before) => (same(before, next) ? before : next));
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
          if (current && again) {
            again = false;
            ask();
          }
        });
    };
    askNow.current = ask;
    ask();
    const timer = setInterval(ask, EVERY_MS);
    return () => {
      current = false;
      clearInterval(timer);
      askNow.current = () => {};
    };
  }, [link, onError]);

  useEffect(() => {
    wanted.current = search;
    askNow.current();
  }, [search]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the entries change
  useLayoutEffect(() => {
    const element = list.current;
    if (element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [shown]);

  const entries = shown?.entries ?? [];

  return (
    <section
      aria-label="Logs"
      className="flex min-h-0 flex-1 flex-col text-[13px]"
    >
      <div className="flex flex-wrap items-center gap-3 px-6 pt-1 pb-3">
        <fieldset className="relative isolate flex rounded-full bg-zinc-100 p-0.5">
          <legend className="sr-only">Least serious level shown</legend>
          <SlidingThumb on={search.level} />
          {LEVEL_CHOICES.map((choice) => (
            <label
              key={choice.label}
              className={clsx(
                "relative flex h-6 cursor-default items-center rounded-full px-2.5 text-xs has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
                choice.level === search.level
                  ? "font-medium text-zinc-900"
                  : "text-zinc-500 hover:text-zinc-900",
              )}
            >
              <input
                type="radio"
                name="log-level"
                value={choice.level ?? "all"}
                checked={choice.level === search.level}
                onChange={() =>
                  setSearch((before) => ({
                    ...before,
                    level: choice.level as LogLevel | null,
                  }))
                }
                className="sr-only"
              />
              {choice.level && choice.level !== "info" && (
                <span
                  aria-hidden
                  className={clsx(
                    "mr-1.5 size-1.5 rounded-full",
                    LEVEL_LOOK[choice.level].mark,
                  )}
                />
              )}
              {choice.label}
            </label>
          ))}
        </fieldset>
        <label className="relative flex h-7 w-64 items-center">
          <MagnifierIcon
            aria-hidden
            className="pointer-events-none absolute left-2.5 size-3.5 text-zinc-400"
          />
          <input
            type="search"
            aria-label="Search the log"
            placeholder="Search"
            autoComplete="off"
            spellCheck={false}
            value={search.text}
            onChange={(event) => {
              const text = event.target.value;
              setSearch((before) => ({ ...before, text }));
            }}
            className="h-7 w-full rounded-full bg-zinc-100 pr-3 pl-8 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400 focus-visible:ring-2 focus-visible:ring-indigo-300"
          />
        </label>
        {debug.on !== null && (
          <button
            type="button"
            aria-pressed={debug.on}
            disabled={debug.switching}
            onClick={() => void debug.toggle()}
            title="viam-server's debug logging, for the whole machine. It is saved in the machine's configuration."
            className={clsx(
              PILL_BUTTON,
              "px-3 text-xs disabled:opacity-60",
              debug.on
                ? "bg-indigo-50 font-medium text-indigo-700 hover:bg-indigo-100"
                : "bg-zinc-100 text-zinc-600 hover:bg-zinc-200",
            )}
          >
            <MorphLabel>
              {debug.switching ? "Saving" : "Debug logging"}
            </MorphLabel>
          </button>
        )}
        <span data-testid="logs-count" className="text-xs text-zinc-400">
          {shown
            ? searchCountWords(entries.length, shown.total, shown.narrowed)
            : "Reading…"}
        </span>
        {debug.problem && (
          <span role="alert" className="text-xs text-red-600">
            {debug.problem}
          </span>
        )}
      </div>
      <ol
        ref={list}
        aria-label="Log entries"
        onScroll={(event) => {
          const element = event.currentTarget;
          atEnd.current =
            element.scrollTop + element.clientHeight >=
            element.scrollHeight - 4;
        }}
        className="min-h-0 flex-1 overflow-y-auto pb-4"
      >
        {entries.map((entry, i) => {
          const id = `${entry.tNs}|${i}`;
          return (
            <LogEntryRow
              key={id}
              entry={entry}
              expanded={open === id}
              onToggle={() => setOpen(open === id ? null : id)}
              onSource={(resource) =>
                setSearch((before) => ({ ...before, text: resource }))
              }
            />
          );
        })}
      </ol>
    </section>
  );
}

/**
 * viam-server's debug logging for the whole machine: whether it is on, read from the
 * configuration, and turning it on or off, which saves the configuration. viam-server
 * applies the change without starting again. `on` is null while unknown, or when the
 * configuration cannot be changed from here.
 */
function useDebugLogging(link: DataLink, changeable: boolean) {
  const [on, setOn] = useState<boolean | null>(null);
  const [switching, setSwitching] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    if (!changeable) {
      setOn(null);
      return;
    }
    let current = true;
    link
      .config()
      .then((config) => {
        if (current) setOn(isDebug(config.text));
      })
      .catch(() => {
        if (current) setOn(null);
      });
    return () => {
      current = false;
    };
  }, [link, changeable]);

  const toggle = async () => {
    setSwitching(true);
    setProblem(null);
    try {
      // Read afresh, so a change saved elsewhere since is kept.
      const { text } = await link.config();
      const changed = setDebug(text, !isDebug(text));
      if ("problem" in changed) throw new Error(changed.problem);
      await link.saveConfig(changed.text);
      setOn(isDebug(changed.text));
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    } finally {
      setSwitching(false);
    }
  };

  return { on, switching, problem, toggle };
}
