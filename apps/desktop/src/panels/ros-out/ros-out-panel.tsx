"use client";

import { Popover } from "@base-ui/react/popover";
import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import { clockTime } from "@/components/trace-panel/axis";
import { LEVEL_LOOK } from "@/components/trace-panel/log-look";
import { FLOATING, FOCUS, NUMBER, PRESS } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import {
  hiddenNames,
  LEVELS,
  type LogAnswer,
  type LogRow,
  levelLook,
  levelWords,
  type RosOutConfig,
  termsOf,
  whereFrom,
} from "./rows";

const ROW_PX = 24;
/** Rows asked for around those shown, and the step the asked window moves by. */
const WINDOW = 300;
const STEP = 100;
/** The least time between two questions, so a busy log redraws ten times a second. */
const LEAST_GAP_MS = 100;
const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

interface Shown {
  total: number;
  start: number;
  rows: LogRow[];
  names: { name: string; count: number }[];
  dropped: number;
}

const NOTHING: Shown = { total: 0, start: 0, rows: [], names: [], dropped: 0 };

/**
 * A log topic, newest at the bottom, following the newest unless scrolled up. Rows are
 * kept and filtered in Rust (`log`); only those on screen, and a few either side, come
 * here.
 */
export default function RosOutPanel({ context }: PanelProps<RosOutConfig>) {
  const { config, setConfig, data } = context;
  const topic = config.topicToRender;
  const hidden = useMemo(() => hiddenNames(config), [config]);
  const [typed, setTyped] = useState(config.searchTerms.join(", "));
  const [following, setFollowing] = useState(true);
  const [windowStart, setWindowStart] = useState(0);
  const [shown, setShown] = useState<Shown>(NOTHING);
  const [problem, setProblem] = useState<string | null>(null);
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    data.want(topic ? [topic] : []);
  }, [data, topic]);

  const terms = config.searchTerms;
  const minLevel = config.minLogLevel;
  const query = useMemo(
    () => ({
      topic,
      min_level: minLevel,
      terms,
      hidden,
      ...(following ? {} : { start: windowStart }),
      count: WINDOW,
    }),
    [topic, minLevel, terms, hidden, following, windowStart],
  );

  useEffect(() => {
    if (!topic) return;
    let alive = true;
    let after: string | undefined;
    (async () => {
      while (alive) {
        const asked = performance.now();
        try {
          const answer = await data.ask<LogAnswer>("log", { ...query, after });
          if (!alive) return;
          if (!(answer instanceof ArrayBuffer)) {
            setProblem(null);
            after = answer.seq;
            if (!answer.unchanged) {
              setShown({
                total: answer.total,
                start: answer.start,
                rows: answer.rows,
                names: answer.names,
                dropped: answer.dropped,
              });
            }
          }
        } catch (error) {
          if (!alive) return;
          setProblem(error instanceof Error ? error.message : String(error));
          after = undefined;
          await new Promise((r) => setTimeout(r, 1000));
        }
        const left = LEAST_GAP_MS - (performance.now() - asked);
        if (left > 0) await new Promise((r) => setTimeout(r, left));
      }
    })();
    return () => {
      alive = false;
    };
  }, [data, topic, query]);

  const virtualizer = useVirtualizer({
    count: shown.total,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_PX,
    overscan: 12,
  });

  // Following: the newest row stays in view as rows come.
  useEffect(() => {
    if (following && shown.total > 0) {
      virtualizer.scrollToIndex(shown.total - 1, { align: "end" });
    }
  }, [following, shown, virtualizer]);

  const onScroll = () => {
    const element = scroller.current;
    if (!element) return;
    const fromBottom =
      element.scrollHeight - element.scrollTop - element.clientHeight;
    const atBottom = fromBottom < ROW_PX * 2;
    if (atBottom !== following) setFollowing(atBottom);
    if (!atBottom) {
      const first = Math.floor(element.scrollTop / ROW_PX);
      const start = Math.max(0, Math.floor(first / STEP) * STEP - STEP);
      if (start !== windowStart) setWindowStart(start);
    }
  };

  const commitTerms = (text: string) => {
    const next = termsOf(text);
    if (JSON.stringify(next) !== JSON.stringify(config.searchTerms)) {
      setConfig((c) => ({ ...c, searchTerms: next }));
    }
  };

  const items = virtualizer.getVirtualItems();

  return (
    <div
      data-testid="ros-out"
      className="flex size-full flex-col overflow-hidden text-[12px]"
    >
      <div className="flex shrink-0 items-center gap-2 px-3 pt-2 pb-1.5">
        <input
          aria-label="Filter by text"
          value={typed}
          placeholder="Filter by node or text, commas between terms"
          onChange={(event) => setTyped(event.target.value)}
          onBlur={(event) => commitTerms(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") commitTerms(event.currentTarget.value);
            if (event.key === "Escape") {
              setTyped("");
              commitTerms("");
            }
          }}
          className={`h-7 min-w-0 flex-1 rounded-full bg-zinc-100 px-3 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
        <select
          aria-label="Lowest level shown"
          value={config.minLogLevel}
          onChange={(event) =>
            setConfig((c) => ({
              ...c,
              minLogLevel: Number(event.target.value),
            }))
          }
          className={`h-7 rounded-full bg-zinc-100 px-2.5 text-zinc-700 ${FOCUS}`}
        >
          {LEVELS.map((level) => (
            <option key={level.value} value={level.value}>
              {level.label} and up
            </option>
          ))}
        </select>
        <Nodes
          names={shown.names}
          hidden={hidden}
          onChange={(name, visible) =>
            setConfig((c) => {
              const nameFilter = { ...(c.nameFilter ?? {}) };
              if (visible) delete nameFilter[name];
              else nameFilter[name] = { visible: false };
              return { ...c, nameFilter };
            })
          }
        />
      </div>
      {problem && (
        <p className="shrink-0 px-3 pb-1 text-red-700" role="alert">
          {problem}
        </p>
      )}
      {!topic ? (
        <p className="px-3 text-zinc-500">Choose a log topic in settings.</p>
      ) : shown.total === 0 ? (
        <p className="px-3 py-1 text-zinc-500">
          {shown.names.length === 0
            ? `Nothing logged on ${topic} yet.`
            : "No message passes the filter."}
        </p>
      ) : null}
      <div
        ref={scroller}
        onScroll={onScroll}
        className="relative min-h-0 flex-1 overflow-y-auto"
      >
        <ol
          className="relative w-full"
          style={{ height: virtualizer.getTotalSize() }}
        >
          {items.map((item) => {
            const row = shown.rows[item.index - shown.start];
            return (
              <li
                key={item.key}
                data-index={item.index}
                ref={virtualizer.measureElement}
                className="absolute left-0 w-full"
                style={{ transform: `translateY(${item.start}px)` }}
              >
                {row ? (
                  <Line
                    row={row}
                    expanded={open.has(row.seq)}
                    onToggle={() =>
                      setOpen((was) => {
                        const next = new Set(was);
                        if (next.has(row.seq)) next.delete(row.seq);
                        else next.add(row.seq);
                        return next;
                      })
                    }
                  />
                ) : (
                  <div style={{ height: ROW_PX }} />
                )}
              </li>
            );
          })}
        </ol>
      </div>
      {!following && shown.total > 0 && (
        <button
          type="button"
          onClick={() => {
            setFollowing(true);
            virtualizer.scrollToIndex(shown.total - 1, { align: "end" });
          }}
          className={`mx-auto my-1.5 h-7 shrink-0 rounded-full bg-indigo-50 px-3 text-indigo-700 ${PRESS} ${FOCUS}`}
        >
          Follow the newest
        </button>
      )}
    </div>
  );
}

function Line({
  row,
  expanded,
  onToggle,
}: {
  row: LogRow;
  expanded: boolean;
  onToggle: () => void;
}) {
  const look = LEVEL_LOOK[levelLook(row.level)];
  const where = whereFrom(row);
  return (
    <div data-testid="ros-out-row" data-level={row.level} className={look.row}>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={onToggle}
        className={clsx(
          "flex h-6 w-full min-w-0 items-center gap-2.5 px-3 text-left hover:bg-zinc-950/[0.03]",
          expanded && "bg-zinc-950/[0.03]",
          FOCUS,
        )}
      >
        <time className={`shrink-0 text-zinc-400 ${NUMBER}`}>
          {clockTime(BigInt(row.stamp_ns), MILLISECOND, utcOffsetNs())}
        </time>
        <span
          className={clsx(
            "inline-flex h-[18px] w-[46px] shrink-0 items-center justify-center rounded-full text-[11px] font-medium ring-1 ring-inset",
            look.badge,
          )}
        >
          {levelWords(row.level)}
        </span>
        <span className="max-w-[30%] shrink-0 truncate text-zinc-400">
          {row.name}
        </span>
        <span className={clsx("min-w-0 flex-1 truncate", look.message)}>
          {row.msg.split("\n")[0]}
        </span>
      </button>
      {expanded && (
        <div className="px-3 pt-0.5 pb-2">
          <pre
            className={`whitespace-pre-wrap break-words ${look.message} ${NUMBER}`}
          >
            {row.msg}
          </pre>
          {where && <p className="mt-1 text-zinc-400">{where}</p>}
        </div>
      )}
    </div>
  );
}

const POPUP = `w-64 origin-(--transform-origin) rounded-[16px] bg-white p-1.5 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

/** Which nodes are shown, from those heard on the topic. */
function Nodes({
  names,
  hidden,
  onChange,
}: {
  names: { name: string; count: number }[];
  hidden: string[];
  onChange: (name: string, visible: boolean) => void;
}) {
  return (
    <Popover.Root>
      <Popover.Trigger
        className={clsx(
          "h-7 shrink-0 rounded-full px-2.5",
          hidden.length > 0
            ? "bg-indigo-50 text-indigo-700"
            : "bg-zinc-100 text-zinc-700",
          PRESS,
          FOCUS,
        )}
      >
        {hidden.length > 0 ? `Nodes, ${hidden.length} hidden` : "Nodes"}
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="end"
          sideOffset={6}
          className="z-50"
        >
          <Popover.Popup className={POPUP}>
            {names.length === 0 ? (
              <p className="px-2 py-1.5 text-zinc-500">No node heard yet.</p>
            ) : (
              <ul className="flex max-h-72 flex-col overflow-y-auto">
                {names.map(({ name, count }) => {
                  const visible = !hidden.includes(name);
                  return (
                    <li key={name}>
                      <label className="flex h-8 cursor-pointer items-center gap-2 rounded-lg px-2 hover:bg-zinc-100">
                        <input
                          type="checkbox"
                          checked={visible}
                          onChange={(event) =>
                            onChange(name, event.target.checked)
                          }
                          className="accent-indigo-600"
                        />
                        <span className="min-w-0 flex-1 truncate">
                          {name || "(no name)"}
                        </span>
                        <span className={`text-zinc-400 ${NUMBER}`}>
                          {count}
                        </span>
                      </label>
                    </li>
                  );
                })}
              </ul>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
