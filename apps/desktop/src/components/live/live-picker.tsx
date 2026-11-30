"use client";

import { Popover } from "@base-ui/react/popover";
import { useEffect, useMemo, useState } from "react";
import { MOST_SIGNALS, type Panel } from "@/lib/dashboard/layout";
import { KIND_TITLES } from "@/lib/dashboard/panels";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeTopic } from "@/lib/live/bridge";
import { addPath } from "@/lib/live/path-input";
import { findTopics } from "@/lib/live/topics";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { XIcon } from "../icons/bulk.generated";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";
import { askThrough, PathField } from "./path-field";

/** What a bridge's own panel shows, as chosen. */
export type LiveChosen =
  | { kind: "raw_messages"; topic: string }
  | { kind: "plot"; signals: string[] };

const POPUP = `w-96 origin-(--transform-origin) rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

const ROW = `flex w-full items-start gap-3 rounded-xl px-2.5 py-2 text-left hover:bg-zinc-50 disabled:pointer-events-none ${FOCUS}`;

const PRIMARY = `h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-30 ${PRESS} ${FOCUS}`;

/**
 * Changes what one of a bridge's own panels shows, which dashboards made before the
 * registry drew Plot and Raw Messages still hold: the topic of a Raw Messages panel, or
 * the message paths of a Plot, typed with completion from the bridge's own definitions.
 * New panels come from the dashboard's "Add panel" menu.
 */
export function LivePicker({
  link,
  editing,
  anchor,
  topics,
  onClose,
  onChosen,
}: {
  link: DataLink;
  /** The panel being changed; none while the picker is shut. */
  editing: Panel | null;
  anchor: Element | null;
  topics: readonly BridgeTopic[];
  onClose: () => void;
  onChosen: (chosen: LiveChosen) => void;
}) {
  const [paths, setPaths] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const kind = editing?.kind === "raw_messages" ? "raw_messages" : "plot";
  const ask = useMemo(() => askThrough(link), [link]);

  useEffect(() => {
    if (!editing) return;
    setQuery("");
    setPaths(editing.kind === "plot" ? editing.signals : []);
  }, [editing]);

  const readable = useMemo(
    () =>
      findTopics(
        topics.filter((t) => t.problem === null),
        query,
      ),
    [topics, query],
  );

  const pick = (chosen: LiveChosen) => {
    onChosen(chosen);
    onClose();
  };

  const title = editing
    ? `Change ${KIND_TITLES[editing.kind].toLowerCase()}`
    : "";

  return (
    <Popover.Root
      open={editing !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={12}
          className="z-50"
        >
          <Popover.Popup data-testid="live-picker" className={POPUP}>
            <Popover.Title className="px-2.5 pt-1 pb-2 font-semibold tracking-tighter">
              {title}
            </Popover.Title>

            {kind === "raw_messages" && (
              <div className="flex flex-col gap-2">
                <input
                  aria-label="Find topics"
                  placeholder="Find topics"
                  value={query}
                  // biome-ignore lint/a11y/noAutofocus: opened to choose a topic
                  autoFocus
                  onChange={(event) => setQuery(event.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  className={`mx-1 h-8 rounded-lg bg-zinc-100 px-2.5 text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
                />
                <ul className="flex max-h-72 flex-col overflow-y-auto">
                  {readable.map((topic) => (
                    <li key={topic.topic}>
                      <button
                        type="button"
                        data-testid="picker-topic"
                        onClick={() =>
                          pick({ kind: "raw_messages", topic: topic.topic })
                        }
                        className={ROW}
                      >
                        <span className="flex min-w-0 flex-col">
                          <span className="truncate">{topic.topic}</span>
                          <span className="truncate text-zinc-400">
                            {topic.schema}
                          </span>
                        </span>
                      </button>
                    </li>
                  ))}
                  {readable.length === 0 && (
                    <p className="px-2.5 py-1.5 text-zinc-500">
                      No topic that can be read matches.
                    </p>
                  )}
                </ul>
              </div>
            )}

            {kind === "plot" && (
              <form
                className="flex flex-col gap-3 px-1 pb-1"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (paths.length > 0) pick({ kind: "plot", signals: paths });
                }}
              >
                {paths.length > 0 && (
                  <ul className="flex flex-col gap-0.5">
                    {paths.map((path, slot) => (
                      <li
                        key={path}
                        data-testid="picker-path"
                        className="flex min-w-0 items-center gap-2.5 rounded-lg py-1 pr-1 pl-2.5"
                      >
                        <span
                          aria-hidden
                          className="size-2 shrink-0 rounded-full"
                          style={{
                            backgroundColor:
                              SERIES_COLORS[slot % SERIES_COLORS.length],
                          }}
                        />
                        <span className="min-w-0 flex-1 truncate">{path}</span>
                        <button
                          type="button"
                          aria-label={`Leave out ${path}`}
                          onClick={() =>
                            setPaths((now) => now.filter((p) => p !== path))
                          }
                          className={`grid size-6 shrink-0 place-items-center rounded text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 ${FOCUS}`}
                        >
                          <XIcon className="size-3" />
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                <PathField
                  value=""
                  wants="number"
                  ask={ask}
                  adds
                  inline
                  autoFocus
                  onCommit={(path) => setPaths((now) => addPath(now, path))}
                />
                <div className="flex items-center justify-between gap-2">
                  <span className="text-zinc-400">
                    {paths.length} of at most {MOST_SIGNALS}
                  </span>
                  <button
                    type="submit"
                    data-testid="picker-submit"
                    disabled={paths.length === 0}
                    className={PRIMARY}
                  >
                    Show these
                  </button>
                </div>
              </form>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
