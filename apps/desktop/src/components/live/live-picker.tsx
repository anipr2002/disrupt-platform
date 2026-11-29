"use client";

import { Popover } from "@base-ui/react/popover";
import { useEffect, useMemo, useState } from "react";
import { MOST_SIGNALS, type Panel } from "@/lib/dashboard/layout";
import { KIND_TITLES, KIND_WORDS } from "@/lib/dashboard/panels";
import type { DataLink } from "@/lib/datalink/client";
import type { BridgeTopic } from "@/lib/live/bridge";
import { addPath } from "@/lib/live/path-input";
import { findTopics } from "@/lib/live/topics";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { XIcon } from "../icons/bulk.generated";
import { FLOATING, FOCUS, PRESS } from "../ui/styles";
import { PathField } from "./path-field";

/** A panel of a bridge's dashboard as chosen, before it has an id. */
export type LiveChosen =
  | { kind: "raw_messages"; topic: string }
  | { kind: "plot"; signals: string[] };

export type LivePicking = { kind: "add" } | { kind: "edit"; panel: Panel };

const POPUP = `w-96 origin-(--transform-origin) rounded-[20px] bg-white p-2 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 data-instant:transition-none motion-reduce:transition-none ${FLOATING}`;

const ROW = `flex w-full items-start gap-3 rounded-xl px-2.5 py-2 text-left hover:bg-zinc-50 disabled:pointer-events-none ${FOCUS}`;

const PRIMARY = `h-8 rounded-full bg-zinc-900 px-3.5 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-30 ${PRESS} ${FOCUS}`;

const KINDS = ["raw_messages", "plot"] as const;

/**
 * Chooses a panel for a bridge's dashboard, or what one shows: Raw Messages of a topic,
 * or a Plot of message paths typed with completion from the bridge's own definitions.
 */
export function LivePicker({
  link,
  picking,
  anchor,
  topics,
  onClose,
  onChosen,
  instant,
}: {
  link: DataLink;
  picking: LivePicking | null;
  anchor: Element | null;
  topics: readonly BridgeTopic[];
  onClose: () => void;
  onChosen: (chosen: LiveChosen) => void;
  instant: boolean;
}) {
  const [kind, setKind] = useState<(typeof KINDS)[number] | null>(null);
  const [paths, setPaths] = useState<string[]>([]);
  const [query, setQuery] = useState("");

  useEffect(() => {
    if (!picking) return;
    setQuery("");
    if (picking.kind === "edit") {
      const panel = picking.panel;
      setKind(panel.kind === "raw_messages" ? "raw_messages" : "plot");
      setPaths(panel.kind === "plot" ? panel.signals : []);
    } else {
      setKind(null);
      setPaths([]);
    }
  }, [picking]);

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

  const title =
    picking?.kind === "edit"
      ? `Change ${KIND_TITLES[picking.panel.kind].toLowerCase()}`
      : kind
        ? `Add ${KIND_TITLES[kind].toLowerCase()}`
        : "Add panel";

  return (
    <Popover.Root
      open={picking !== null}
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
          <Popover.Popup
            data-testid="live-picker"
            data-instant={instant || undefined}
            className={POPUP}
          >
            <Popover.Title className="px-2.5 pt-1 pb-2 font-semibold tracking-tighter">
              {title}
            </Popover.Title>

            {kind === null && (
              <ul className="flex flex-col">
                {KINDS.map((each) => (
                  <li key={each}>
                    <button
                      type="button"
                      data-testid="picker-kind"
                      data-kind={each}
                      onClick={() => setKind(each)}
                      className={ROW}
                    >
                      <span className="flex min-w-0 flex-col">
                        <span className="text-zinc-900">
                          {KIND_TITLES[each]}
                        </span>
                        <span className="text-zinc-400">
                          {each === "plot"
                            ? "Numbers from message paths, over time"
                            : KIND_WORDS[each]}
                        </span>
                      </span>
                    </button>
                  </li>
                ))}
              </ul>
            )}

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
                  link={link}
                  full={paths.length >= MOST_SIGNALS}
                  autoFocus
                  onAdd={(path) => setPaths((now) => addPath(now, path))}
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
                    {picking?.kind === "edit" ? "Show these" : "Add plot"}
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
