"use client";

import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import { startTopicDrag } from "@/lib/dashboard/topic-drag";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeTopic, SourceKind } from "@/lib/live/bridge";
import { type Connection, serverName } from "@/lib/live/connection";
import { findTopics, listTakes, rateTitle, rowFigure } from "@/lib/live/topics";
import { MagnifierIcon } from "../icons/bulk/magnifier";
import { FOCUS, NUMBER } from "../ui/styles";

const ROW_HEIGHT = 44;
/** How often the topics and their rates are asked for while the list is open. */
const ASK_EVERY_MS = 1000;

/** The name the list says what it wants under, as a panel says its own. */
const LIST_WANTS = "topics-list";

/** The list's element id, for the button that shows and hides it. */
export const TOPICS_ID = "bridge-topics";

/**
 * Every topic the bridge offers, summoned from the left as in Foxglove: its name,
 * schema and rate, and why it cannot be read when it cannot. Searchable by name or
 * schema. While it is open every readable light topic is taken, so each one's rate is
 * known; pictures, video, clouds and other heavy topics show theirs only while a panel
 * takes them, so counting them never takes bandwidth from what is shown. Pressing a
 * topic shows its latest message.
 *
 * Only the rows on screen exist in the page, so a robot with hundreds of topics lists
 * as quickly as one with three.
 */
export function TopicsPanel({
  link,
  connection,
  kind,
  sinceNs,
  open,
  shown,
  onShow,
}: {
  link: DataLink;
  /** How the source stands: no rates are shown while it is not connected. */
  connection: Connection;
  kind: SourceKind | null;
  /** Since when it has stood so, to tell asking for topics from offering none. */
  sinceNs: bigint | null;
  open: boolean;
  /** Topics with a Raw Messages panel now, marked in the list. */
  shown: ReadonlySet<string>;
  /** Shows the topic's latest message. */
  onShow: (topic: string) => void;
}) {
  const [topics, setTopics] = useState<BridgeTopic[] | null>(null);
  const [query, setQuery] = useState("");
  const scroller = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    let current = true;
    const ask = () => {
      link
        .sourceTopics()
        .then((next) => {
          if (current) setTopics(next);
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

  // While open, the list takes every readable light topic, as a panel takes its own, so
  // each one's rate is known; a heavy one only shows its rate while a panel takes it. A
  // recording has no rates, only counts, so nothing is taken.
  const taken = useMemo(() => listTakes(topics ?? []).join("\n"), [topics]);
  const takes = open && kind !== "files";
  useEffect(() => {
    if (!takes) return;
    link.sourceWant(LIST_WANTS, taken ? taken.split("\n") : []).catch(() => {});
  }, [link, takes, taken]);
  useEffect(() => {
    if (!takes) return;
    return () => {
      link.sourceWant(LIST_WANTS, []).catch(() => {});
    };
  }, [link, takes]);

  const found = useMemo(
    () => (topics ? findTopics(topics, query) : []),
    [topics, query],
  );
  const rows = useVirtualizer({
    count: found.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 10,
  });

  return (
    <aside
      id={TOPICS_ID}
      aria-label="Topics"
      data-testid="bridge-topics"
      className="flex h-full w-80 flex-col border-r border-zinc-100"
    >
      <div className="flex items-baseline gap-2 px-4 pt-3 pb-2">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Topics
        </h2>
        <span
          data-testid="topic-count"
          className="text-xs tabular-nums text-zinc-400"
        >
          {topics?.length ?? ""}
        </span>
      </div>

      <label className="relative mx-3 mb-2 block">
        <MagnifierIcon className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-zinc-400" />
        <input
          type="search"
          aria-label="Search topics"
          placeholder="Search by topic or schema"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          className={`h-8 w-full rounded-full bg-zinc-100 pr-3 pl-8 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
      </label>

      {topics === null ? (
        <p className="px-4 py-2 text-[13px] text-zinc-500">Listing topics…</p>
      ) : found.length === 0 ? (
        <p className="px-4 py-2 text-[13px] text-zinc-500">
          {topics.length === 0
            ? emptyWords(connection, kind, sinceNs)
            : `No topic matches “${query.trim()}”`}
        </p>
      ) : (
        <div
          ref={scroller}
          className="min-h-0 flex-1 overflow-y-auto px-2 pb-2"
        >
          <ul
            aria-label="Topics"
            className="relative"
            style={{ height: rows.getTotalSize() }}
          >
            {rows.getVirtualItems().map((row) => {
              const topic = found[row.index];
              const readable = topic.problem === null;
              const on = shown.has(topic.topic);
              return (
                <li
                  key={topic.topic}
                  className="absolute inset-x-0"
                  style={{ height: ROW_HEIGHT, top: row.start }}
                >
                  <button
                    tabIndex={0}
                    type="button"
                    data-testid="topic-row"
                    data-topic={topic.topic}
                    disabled={!readable}
                    title={
                      readable
                        ? `Show the latest message on ${topic.topic}, or drag it onto a panel`
                        : undefined
                    }
                    onClick={() => onShow(topic.topic)}
                    onPointerDown={(event) =>
                      readable &&
                      startTopicDrag(event.nativeEvent, {
                        topic: topic.topic,
                        schema: topic.schema,
                      })
                    }
                    className={clsx(
                      "flex size-full min-w-0 flex-col justify-center gap-0.5 rounded-lg px-2 text-left",
                      FOCUS,
                      on ? "bg-zinc-100" : "hover:bg-zinc-50",
                    )}
                  >
                    <span className="flex min-w-0 items-baseline gap-2 text-[13px]">
                      <span
                        className={clsx(
                          "truncate",
                          readable ? "text-zinc-900" : "text-zinc-400",
                        )}
                      >
                        {topic.topic}
                      </span>
                      <span
                        data-testid="topic-rate"
                        title={rateTitle(topic, kind === "files")}
                        className={clsx(
                          "ml-auto w-[76px] shrink-0 text-right text-[12px]",
                          NUMBER,
                          topic.rateHz !== null
                            ? "text-zinc-900"
                            : "text-zinc-400",
                        )}
                      >
                        {readable
                          ? rowFigure(
                              topic,
                              kind === "files",
                              connection.at === "connected",
                            )
                          : ""}
                      </span>
                    </span>
                    <span className="truncate text-[11px] text-zinc-400">
                      {readable
                        ? `${topic.schema || "no schema"} · ${topic.encoding}`
                        : `Cannot be read: ${topic.problem}`}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </aside>
  );
}

/** How long after connecting rosbridge is taken to be still answering its first rosapi call. */
const ROSAPI_FIRST_MS = 6_000;

/** Why the list is empty, in words that are true for how the source stands. */
function emptyWords(
  connection: Connection,
  kind: SourceKind | null,
  sinceNs: bigint | null,
): string {
  if (connection.at === "reaching" || connection.at === "unreached")
    return `Nothing to list until ${connection.address} answers.`;
  if (connection.at === "lost") return "Nothing to list while it is lost.";
  if (kind === "files") return "The recording holds no topics.";
  // rosbridge lists topics only once rosapi answers, a second or more after connecting.
  const fresh =
    sinceNs !== null &&
    Date.now() - Number(sinceNs / 1_000_000n) < ROSAPI_FIRST_MS;
  if (kind === "rosbridge" && fresh) return "Asking rosbridge for its topics…";
  return `${serverName(kind)} offers no topics yet.`;
}
