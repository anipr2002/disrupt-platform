"use client";

import { clsx } from "clsx";
import { Fragment } from "react";
import type { LogEntry } from "@/lib/datalink/client";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";
import { clockTime } from "./axis";
import { fieldPairs, LEVEL_WORDS, type LoggerParts, sourceOf } from "./log";
import { LEVEL_LOOK } from "./log-look";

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
  onSource,
}: {
  entry: LogEntry;
  expanded: boolean;
  onToggle: () => void;
  /**
   * Narrows the log to the resource the entry is about, given in full
   * (`rdk:component:motor/motor-1`); without it, the resource is only shown.
   */
  onSource?: (id: string) => void;
}) {
  const look = LEVEL_LOOK[entry.level];
  const pairs = fieldPairs(entry.fields);
  const source = sourceOf(entry.logger, pairs);
  const message = entry.message.split("\n")[0];
  // The resource field is shown as the chip at the end, not again among the fields.
  const shownPairs = source.fromField
    ? (pairs ?? []).filter((pair) => pair.key !== "resource")
    : pairs;
  return (
    <li data-level={entry.level} className={look.row}>
      <div
        className={clsx(
          "flex h-7 items-center gap-3 pr-6 hover:bg-zinc-950/[0.03]",
          expanded && "bg-zinc-950/[0.03]",
        )}
      >
        <button
          type="button"
          aria-expanded={expanded}
          onClick={onToggle}
          className={clsx(
            "flex h-full min-w-0 flex-1 items-center gap-3 pl-6 text-left text-[12px]",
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
            data-testid="log-level"
            className={clsx(
              "inline-flex h-[18px] w-[60px] shrink-0 items-center justify-center rounded-full text-[11px] font-medium ring-1 ring-inset",
              look.badge,
            )}
          >
            {LEVEL_WORDS[entry.level]}
          </span>
          <span className="min-w-0 flex-1 truncate">
            <span className={look.message}>{message}</span>
            {shownPairs === null
              ? entry.fields && (
                  <span className="text-zinc-400"> {entry.fields}</span>
                )
              : shownPairs.map(({ key, value }, at) => (
                  <span
                    key={key}
                    // Space between parts, none before the first on a line with no message.
                    className={at > 0 || message !== "" ? "ml-2" : undefined}
                  >
                    <span className="text-zinc-400">{key}=</span>
                    <span className="text-zinc-600">{value}</span>
                  </span>
                ))}
          </span>
        </button>
        <Source parts={source} onSource={onSource} />
      </div>
      {expanded && (
        <div className="px-6 pb-2 text-[12px]">
          <pre
            className={`whitespace-pre-wrap break-words ${look.message} ${NUMBER}`}
          >
            {entry.message}
          </pre>
          {pairs === null ? (
            entry.fields && (
              <p className="mt-1 break-words text-zinc-500">{entry.fields}</p>
            )
          ) : pairs.length > 0 ? (
            <dl
              className={`mt-1.5 grid grid-cols-[max-content_1fr] gap-x-3 gap-y-0.5 ${NUMBER}`}
            >
              {pairs.map(({ key, value }) => (
                <Fragment key={key}>
                  <dt className="text-zinc-400">{key}</dt>
                  <dd className="break-words text-zinc-700">{value}</dd>
                </Fragment>
              ))}
            </dl>
          ) : null}
          <p className="mt-1.5 text-zinc-400">
            {entry.logger}, {entry.caller}
          </p>
        </div>
      )}
    </li>
  );
}

/**
 * Who wrote the entry: the component or service it is about, as a chip, else the part
 * of viam-server that wrote it.
 */
function Source({
  parts,
  onSource,
}: {
  parts: LoggerParts;
  onSource?: (id: string) => void;
}) {
  if (parts.name === null) {
    return (
      <span className="max-w-48 shrink-0 truncate text-zinc-400">
        {parts.scope}
      </span>
    );
  }
  const chip =
    "inline-flex h-[18px] max-w-56 shrink-0 items-center gap-1 rounded-md bg-zinc-100 px-1.5 text-[11px]";
  const words = (
    <>
      <span className="shrink-0 text-zinc-400">{parts.kind}</span>
      <span className="truncate font-medium text-zinc-700">{parts.name}</span>
    </>
  );
  const id = parts.id;
  if (onSource && id) {
    return (
      <button
        type="button"
        data-testid="log-source"
        aria-label={`Only ${parts.kind} ${parts.name}`}
        title={`Show only the entries about ${parts.name}`}
        onClick={() => onSource(id)}
        className={`${chip} hover:bg-zinc-200 ${PRESS} ${FOCUS}`}
      >
        {words}
      </button>
    );
  }
  return (
    <span
      className={chip}
      title={`${parts.scope}, ${parts.kind} ${parts.name}`}
    >
      {words}
    </span>
  );
}
