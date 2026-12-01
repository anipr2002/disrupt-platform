"use client";

import { Popover } from "@base-ui/react/popover";
import { useEffect, useRef, useState } from "react";
import {
  eventLabel,
  fixedBecause,
  type PropertyRow,
  propertiesOf,
  rowsOf,
  sameProperties,
  type TimelineEvent,
} from "@/lib/timeline/events";
import { XIcon } from "../icons/bulk/x";
import { FLOATING, FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";

/** Where a popover hangs from: a stretch of the page that is not an element. */
export type Anchor = { getBoundingClientRect: () => DOMRect };

const POPUP = `origin-(--transform-origin) rounded-2xl bg-white text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const FIELD = `h-7 min-w-0 rounded-lg bg-zinc-100 px-2 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;

/**
 * An event's card, under it on the events row: its name and exact times, and its
 * properties, which can be changed when it was made here. Its changes are kept when it
 * closes, whether by Enter, Done or a press elsewhere; a property with no name keeps it
 * open, saying why. Escape closes it without keeping them.
 */
export function EventCard({
  event,
  anchor,
  color,
  times,
  onSave,
  onDelete,
  onClose,
}: {
  event: TimelineEvent | null;
  anchor: Anchor | null;
  color: string;
  /** Its start and end, and its length, as the playback bar writes times. */
  times: string;
  onSave: (metadata: Record<string, string>) => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const [rows, setRows] = useState<PropertyRow[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const first = useRef<HTMLInputElement | null>(null);
  const id = event?.id ?? null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a card is filled once, for the event it opens on
  useEffect(() => {
    setRows(event ? rowsOf(event.metadata) : []);
    setProblem(null);
  }, [id]);
  const fixed = event ? fixedBecause(event) : null;

  /** Keeps what was typed, and says whether the card may close. */
  const keep = (): boolean => {
    if (!event || fixed) return true;
    const read = propertiesOf(rows);
    if ("problem" in read) {
      setProblem(read.problem);
      return false;
    }
    if (!sameProperties(read.metadata, event.metadata)) onSave(read.metadata);
    return true;
  };
  const close = (save: boolean) => {
    if (save && !keep()) return;
    onClose();
  };
  const setRow = (i: number, change: Partial<PropertyRow>) =>
    setRows((was) =>
      was.map((row, at) => (at === i ? { ...row, ...change } : row)),
    );

  return (
    <Popover.Root
      open={event !== null && anchor !== null}
      onOpenChange={(open, details) => {
        if (open) return;
        close(details.reason !== "escape-key");
      }}
    >
      <Popover.Portal>
        <Popover.Positioner
          anchor={anchor ?? undefined}
          side="bottom"
          align="start"
          sideOffset={6}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup
            data-testid="timeline-event-card"
            data-event={event?.id}
            initialFocus={() => {
              first.current?.focus({ preventScroll: true });
              return false;
            }}
            className={`w-96 p-3 ${POPUP}`}
          >
            {event && (
              <>
                <div className="flex items-center gap-2">
                  <span
                    aria-hidden
                    className="size-2 shrink-0 rounded-full"
                    style={{ background: color }}
                  />
                  <Popover.Title className="min-w-0 truncate font-medium tracking-tighter">
                    {eventLabel(event)}
                  </Popover.Title>
                  <span
                    data-testid="timeline-event-times"
                    className={`ml-auto shrink-0 text-xs text-zinc-500 ${NUMBER}`}
                  >
                    {times}
                  </span>
                </div>
                {fixed ? (
                  <>
                    <dl className="mt-2.5 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
                      {Object.entries(event.metadata).map(([key, value]) => (
                        <div key={key} className="contents">
                          <dt className="text-zinc-500">{key}</dt>
                          <dd className="min-w-0 break-words">{value}</dd>
                        </div>
                      ))}
                    </dl>
                    <p className="mt-2.5 text-xs text-pretty text-zinc-500">
                      {fixed}
                    </p>
                  </>
                ) : (
                  <form
                    className="mt-2.5"
                    onSubmit={(submitted) => {
                      submitted.preventDefault();
                      close(true);
                    }}
                  >
                    <div className="flex flex-col gap-1">
                      {rows.map((row, i) => (
                        <div
                          // biome-ignore lint/suspicious/noArrayIndexKey: rows have no identity but their place while typed in
                          key={i}
                          className="flex items-center gap-1"
                        >
                          <input
                            data-testid="timeline-event-key"
                            aria-label="Property"
                            value={row.key}
                            placeholder="property"
                            spellCheck={false}
                            autoComplete="off"
                            onChange={(e) => setRow(i, { key: e.target.value })}
                            className={`${FIELD} w-28 shrink-0 text-zinc-500`}
                          />
                          <input
                            // The first value, the name, is what is typed first.
                            ref={i === 0 ? first : undefined}
                            data-testid="timeline-event-value"
                            aria-label={row.key ? `Its ${row.key}` : "Value"}
                            value={row.value}
                            autoComplete="off"
                            onChange={(e) =>
                              setRow(i, { value: e.target.value })
                            }
                            className={`${FIELD} flex-1`}
                          />
                          <button
                            type="button"
                            aria-label={`Take away ${row.key || "this property"}`}
                            onClick={() =>
                              setRows((was) => was.filter((_, at) => at !== i))
                            }
                            className={ICON_BUTTON}
                          >
                            <XIcon className="size-3.5" />
                          </button>
                        </div>
                      ))}
                    </div>
                    <button
                      type="button"
                      data-testid="timeline-event-add"
                      onClick={() =>
                        setRows((was) => [...was, { key: "", value: "" }])
                      }
                      className={`mt-1 rounded-lg px-2 py-1 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`}
                    >
                      Add a property
                    </button>
                    {problem && (
                      <p
                        role="alert"
                        className="mt-1 px-2 text-xs text-red-600"
                      >
                        {problem}
                      </p>
                    )}
                    <div className="mt-2.5 flex items-center gap-2">
                      <button
                        type="button"
                        data-testid="timeline-event-delete"
                        onClick={onDelete}
                        className={`h-7 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
                      >
                        Delete
                      </button>
                      <button
                        type="submit"
                        data-testid="timeline-event-done"
                        className={`ml-auto h-7 rounded-full bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`}
                      >
                        Done
                      </button>
                    </div>
                  </form>
                )}
              </>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}

/**
 * The recording's events as a list, from the events row's button: each with its colour,
 * name, start and length. Choosing one jumps to it.
 */
export function EventsList({
  events,
  color,
  startText,
  lengthText,
  onChoose,
  mac,
}: {
  events: readonly TimelineEvent[];
  color: (event: TimelineEvent) => string;
  startText: (event: TimelineEvent) => string;
  lengthText: (event: TimelineEvent) => string | null;
  onChoose: (event: TimelineEvent) => void;
  mac: boolean;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger
        data-testid="timeline-events"
        data-count={events.length}
        className={`-ml-1.5 flex h-6 items-center gap-1.5 rounded-full px-1.5 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`}
      >
        Events
        <span className={`text-zinc-900 ${NUMBER}`}>{events.length}</span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner
          side="bottom"
          align="start"
          sideOffset={4}
          collisionPadding={8}
          className="z-50"
        >
          <Popover.Popup
            data-testid="timeline-events-list"
            className={`max-h-[min(24rem,var(--available-height))] w-80 overflow-y-auto overscroll-contain p-1 ${POPUP}`}
          >
            <Popover.Title className="sr-only">Events</Popover.Title>
            {events.length === 0 ? (
              <p className="px-2.5 py-2 text-xs text-pretty text-zinc-500">
                None yet. {mac ? "⌘E" : "Ctrl+E"} marks one at the playhead, or
                over the range.
              </p>
            ) : (
              events.map((event) => {
                const length = lengthText(event);
                return (
                  <button
                    key={event.id}
                    type="button"
                    data-testid="timeline-event"
                    data-id={event.id}
                    onClick={() => {
                      setOpen(false);
                      onChoose(event);
                    }}
                    className={`flex min-h-8 w-full items-center gap-2 rounded-xl px-2.5 py-1.5 text-left hover:bg-zinc-100 ${FOCUS}`}
                  >
                    <span
                      aria-hidden
                      className="size-1.5 shrink-0 rounded-full"
                      style={{ background: color(event) }}
                    />
                    <span className="min-w-0 flex-1 truncate">
                      {eventLabel(event)}
                    </span>
                    <span
                      className={`shrink-0 text-xs text-zinc-500 ${NUMBER}`}
                    >
                      {startText(event)}
                    </span>
                    {length && (
                      <span
                        className={`w-14 shrink-0 text-right text-xs text-zinc-400 ${NUMBER}`}
                      >
                        {length}
                      </span>
                    )}
                  </button>
                );
              })
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
