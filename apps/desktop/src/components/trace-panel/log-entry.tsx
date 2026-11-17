"use client";

import { clsx } from "clsx";
import type { LogEntry } from "@/lib/datalink/client";
import { FOCUS, NUMBER } from "../ui/styles";
import { clockTime } from "./axis";
import { fieldsLine } from "./log";

const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * One entry of a machine's log on one line: when, how serious, what it says and who
 * said it. Pressing it shows all of it, with its fields and the line that wrote it.
 * Used under the plots and on the Logs page alike, so an entry reads the same in both.
 */
export function LogEntryRow({
  entry,
  expanded,
  onToggle,
}: {
  entry: LogEntry;
  expanded: boolean;
  onToggle: () => void;
}) {
  const fields = fieldsLine(entry.fields);
  return (
    <li data-level={entry.level}>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={onToggle}
        className={clsx(
          "flex h-6 w-full items-baseline gap-3 px-6 text-left text-[12px] hover:bg-zinc-50",
          expanded && "bg-zinc-50",
          FOCUS,
        )}
      >
        <time
          className={`shrink-0 text-zinc-400 ${NUMBER}`}
          dateTime={new Date(Number(entry.tNs / 1_000_000n)).toISOString()}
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
          {fields && <p className="mt-1 break-words text-zinc-500">{fields}</p>}
          <p className="mt-1 text-zinc-400">
            {entry.logger}, {entry.caller}
          </p>
        </div>
      )}
    </li>
  );
}
