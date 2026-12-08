"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { ElapsedShape } from "@/lib/live/playback-time";
import {
  type Stretch,
  stretchWords,
  type TimeField,
  typedTime,
} from "@/lib/timeline/event-times";
import {
  chosenOf,
  chosenText,
  type EventType,
  type PropertyDef,
  problemsOf,
  TYPE_KEY,
  typeColor,
  typeOf,
} from "@/lib/timeline/event-types";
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FLOATING, FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";

/** Where a popover hangs from: a stretch of the page that is not an element. */
export type Anchor = { getBoundingClientRect: () => DOMRect };

const POPUP = `origin-(--transform-origin) rounded-2xl bg-white text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const FIELD = `h-7 min-w-0 rounded-lg bg-zinc-100 px-2 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;

/** A change to an event, as its card keeps it. */
export interface EventChange {
  startNs: bigint;
  endNs: bigint;
  metadata: Record<string, string>;
}

/** The recording's ends, which an event's typed times stay within, and how times are written. */
export interface Recorded {
  startNs: bigint;
  endNs: bigint;
  shape: ElapsedShape;
}

/** The card's own copy of an event, as typed. */
interface Draft {
  stretch: Stretch;
  times: Record<TimeField, string>;
  /** The field of times typed in and not yet read. */
  typing: TimeField | null;
  timeProblem: string | null;
  type: string | null;
  /** The values of the type's properties, by key. */
  values: Record<string, string>;
  /** Every other property. */
  rows: PropertyRow[];
}

function draftOf(
  event: TimelineEvent,
  types: readonly EventType[],
  recorded: Recorded | null,
): Draft {
  const stretch = { startNs: event.startNs, endNs: event.endNs };
  const typed = typeOf(types, event.metadata);
  const { values, rest } = split(event.metadata, typed);
  return {
    stretch,
    times: timesOf(stretch, recorded),
    typing: null,
    timeProblem: null,
    type: typed?.name ?? null,
    values,
    rows: rowsOf(rest),
  };
}

function timesOf(
  stretch: Stretch,
  recorded: Recorded | null,
): Record<TimeField, string> {
  return recorded
    ? stretchWords(stretch, recorded.startNs, recorded.shape)
    : { start: "", end: "", duration: "" };
}

/**
 * Properties shared out: the type's, and the rest, with the type's own name left out
 * when it names one; a `type` naming none stays a property as any other.
 */
function split(
  metadata: Readonly<Record<string, string>>,
  type: EventType | null,
): { values: Record<string, string>; rest: Record<string, string> } {
  const values: Record<string, string> = {};
  const rest: Record<string, string> = {};
  const keys = new Set(type?.properties.map((p) => p.key) ?? []);
  for (const [key, value] of Object.entries(metadata)) {
    if (type && key === TYPE_KEY) continue;
    if (keys.has(key)) values[key] = value;
    else rest[key] = value;
  }
  return { values, rest };
}

/**
 * An event's card, under it on the events row: its name and exact times, and its
 * properties, which can be changed when it was made here, as Foxglove's editor changes
 * them: its type, chosen from the types kept on this computer, with a field for each of
 * the type's properties in its order, each checked as it is typed; any other
 * properties; and its start, end and length, linked, so the start moves the event and
 * the end or length move its end. Its changes are kept when it closes, whether by
 * Enter, Done or a press elsewhere; anything that cannot be kept holds it open, saying
 * why. Escape closes it without keeping them.
 */
export function EventCard({
  event,
  anchor,
  color,
  times,
  types = [],
  recorded = null,
  onSave,
  onDelete,
  onClose,
}: {
  event: TimelineEvent | null;
  anchor: Anchor | null;
  color: string;
  /** Its start and end, and its length, as the playback bar writes times. */
  times: string;
  /** The event types kept on this computer. */
  types?: readonly EventType[];
  /** The recording's ends; without them the times cannot be typed. */
  recorded?: Recorded | null;
  onSave: (change: EventChange) => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** Whether Done was pressed, after which a required property left empty is said. */
  const [tried, setTried] = useState(false);
  const first = useRef<HTMLElement | null>(null);
  const id = event?.id ?? null;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a card is filled once, for the event it opens on
  useEffect(() => {
    setDraft(event ? draftOf(event, types, recorded) : null);
    setProblem(null);
    setTried(false);
  }, [id]);
  const fixed = event ? fixedBecause(event) : null;
  const type = draft?.type
    ? (types.find((t) => t.name === draft.type) ?? null)
    : null;
  const problems = type && draft ? problemsOf(type, draft.values) : {};

  /** The times once the field being typed in is read, or why it cannot be. */
  const readTimes = (was: Draft): Draft => {
    if (!was.typing || !recorded) return was;
    const read = typedTime(
      was.stretch,
      was.typing,
      was.times[was.typing],
      recorded.startNs,
      recorded.endNs,
    );
    if ("problem" in read) return { ...was, timeProblem: read.problem };
    return {
      ...was,
      stretch: read,
      times: timesOf(read, recorded),
      typing: null,
      timeProblem: null,
    };
  };

  /** Keeps what was typed, and says whether the card may close. */
  const keep = (): boolean => {
    if (!event || fixed || !draft) return true;
    const read = readTimes(draft);
    setDraft(read);
    setTried(true);
    if (read.timeProblem) return false;
    if (Object.keys(problems).length > 0) return false;
    const others = propertiesOf(read.rows);
    if ("problem" in others) {
      setProblem(others.problem);
      return false;
    }
    const metadata: Record<string, string> = { ...others.metadata };
    for (const [key, value] of Object.entries(read.values))
      if (value.trim()) metadata[key] = value;
    if (read.type) metadata[TYPE_KEY] = read.type;
    const moved =
      read.stretch.startNs !== event.startNs ||
      read.stretch.endNs !== event.endNs;
    if (moved || !sameProperties(metadata, event.metadata))
      onSave({ ...read.stretch, metadata });
    return true;
  };
  const close = (save: boolean) => {
    if (save && !keep()) return;
    onClose();
  };
  const change = (next: (was: Draft) => Draft) =>
    setDraft((was) => (was ? next(was) : was));
  const setRow = (i: number, row: Partial<PropertyRow>) =>
    change((was) => ({
      ...was,
      rows: was.rows.map((r, at) => (at === i ? { ...r, ...row } : r)),
    }));
  const chooseType = (name: string | null) =>
    change((was) => {
      const all: Record<string, string> = { ...was.values };
      for (const row of was.rows) if (row.key.trim()) all[row.key] = row.value;
      const next = name ? (types.find((t) => t.name === name) ?? null) : null;
      const { values, rest } = split(all, next);
      return { ...was, type: next?.name ?? null, values, rows: rowsOf(rest) };
    });
  const typeItems = [
    { value: null, label: "No type" },
    ...types.map((t) => ({ value: t.name, label: t.name })),
  ];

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
            className={`max-h-[min(36rem,var(--available-height))] w-96 overflow-y-auto overscroll-contain p-3 ${POPUP}`}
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
                {fixed || !draft ? (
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
                    {recorded && (
                      <div className="grid grid-cols-3 gap-1">
                        {TIME_FIELDS.map(({ field, label }) => (
                          <label
                            key={field}
                            className="flex min-w-0 flex-col gap-0.5 text-xs text-zinc-500"
                          >
                            {label}
                            <input
                              data-testid={`timeline-event-${field}`}
                              value={draft.times[field]}
                              spellCheck={false}
                              autoComplete="off"
                              onChange={(e) => {
                                const text = e.target.value;
                                change((was) => ({
                                  ...was,
                                  times: { ...was.times, [field]: text },
                                  typing: field,
                                }));
                              }}
                              onBlur={() => change(readTimes)}
                              className={`${FIELD} ${NUMBER}`}
                            />
                          </label>
                        ))}
                      </div>
                    )}
                    {draft.timeProblem && (
                      <p
                        role="alert"
                        data-testid="timeline-event-time-problem"
                        className="mt-1 text-xs text-red-600"
                      >
                        {draft.timeProblem}
                      </p>
                    )}
                    <div className="mt-2.5 flex items-center gap-2">
                      <span className="w-16 shrink-0 text-xs text-zinc-500">
                        Type
                      </span>
                      <Select
                        value={draft.type}
                        onValueChange={(value) => chooseType(value)}
                        items={typeItems}
                      >
                        <SelectTrigger
                          data-testid="timeline-event-type"
                          aria-label="Type"
                          className="h-7 min-w-0 flex-1"
                        >
                          <span className="flex min-w-0 flex-1 items-center gap-1.5">
                            {type && (
                              <span
                                aria-hidden
                                className="size-1.5 shrink-0 rounded-full"
                                style={{ background: typeColor(type) }}
                              />
                            )}
                            <SelectValue />
                          </span>
                        </SelectTrigger>
                        <SelectContent>
                          {typeItems.map((item) => (
                            <SelectItem
                              key={item.value ?? ""}
                              value={item.value}
                            >
                              {item.label}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    </div>
                    {type && (
                      <div className="mt-1.5 flex flex-col gap-1.5">
                        {type.properties.map((property, i) => (
                          <TypedField
                            key={property.key}
                            property={property}
                            value={draft.values[property.key] ?? ""}
                            problem={
                              // A required one left empty is said once Done is pressed.
                              problems[property.key] &&
                              (tried || draft.values[property.key]?.trim())
                                ? problems[property.key]
                                : null
                            }
                            inputRef={i === 0 ? first : undefined}
                            onChange={(value) =>
                              change((was) => ({
                                ...was,
                                values: {
                                  ...was.values,
                                  [property.key]: value,
                                },
                              }))
                            }
                          />
                        ))}
                      </div>
                    )}
                    <div className="mt-2.5 flex flex-col gap-1">
                      {draft.rows.map((row, i) => (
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
                            ref={
                              i === 0 && !type
                                ? (node) => {
                                    first.current = node;
                                  }
                                : undefined
                            }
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
                              change((was) => ({
                                ...was,
                                rows: was.rows.filter((_, at) => at !== i),
                              }))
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
                        change((was) => ({
                          ...was,
                          rows: [...was.rows, { key: "", value: "" }],
                        }))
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

/** The times of an event, in the order Foxglove's editor gives them. */
const TIME_FIELDS: readonly { field: TimeField; label: string }[] = [
  { field: "start", label: "Start" },
  { field: "end", label: "End" },
  { field: "duration", label: "Length (s)" },
];

/** What a yes or no can be, none first for a property not required. */
const YES_NO = [
  { value: null, label: "Not said" },
  { value: "true", label: "Yes" },
  { value: "false", label: "No" },
];

/** One property of an event's type, typed as its kind is, with what is wrong with it. */
function TypedField({
  property,
  value,
  problem,
  inputRef,
  onChange,
}: {
  property: PropertyDef;
  value: string;
  problem: string | null;
  inputRef?: React.RefObject<HTMLElement | null>;
  onChange: (value: string) => void;
}) {
  const { key, kind, options, required } = property;
  const label = `${key}${required ? ", required" : ""}`;
  const setRef = (node: HTMLElement | null) => {
    if (inputRef) inputRef.current = node;
  };
  const control = (() => {
    switch (kind) {
      case "multiline_text":
        return (
          <textarea
            ref={setRef}
            aria-label={label}
            value={value}
            rows={2}
            onChange={(e) => onChange(e.target.value)}
            className={`${FIELD} h-auto flex-1 resize-none py-1`}
          />
        );
      case "boolean":
      case "select": {
        const items =
          kind === "boolean"
            ? YES_NO
            : [
                { value: null, label: "None" },
                ...options.map((o) => ({ value: o, label: o })),
              ];
        return (
          <Select
            value={value === "" ? null : value}
            onValueChange={(next) => onChange((next as string | null) ?? "")}
            items={items}
          >
            <SelectTrigger
              ref={setRef}
              aria-label={label}
              className="h-7 flex-1"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {items.map((item) => (
                <SelectItem key={item.value ?? ""} value={item.value}>
                  {item.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        );
      }
      case "multi_select": {
        const chosen = chosenOf(value);
        return (
          <fieldset aria-label={label} className="flex flex-1 flex-wrap gap-1">
            {options.map((option, i) => {
              const on = chosen.includes(option);
              return (
                <button
                  key={option}
                  ref={i === 0 ? setRef : undefined}
                  type="button"
                  aria-pressed={on}
                  onClick={() =>
                    onChange(
                      chosenText(
                        on
                          ? chosen.filter((c) => c !== option)
                          : options.filter(
                              (o) => o === option || chosen.includes(o),
                            ),
                      ),
                    )
                  }
                  className={clsx(
                    "h-7 rounded-full px-2.5 text-xs",
                    on
                      ? "bg-indigo-50 text-indigo-700"
                      : "bg-zinc-100 text-zinc-600 hover:bg-zinc-200/60",
                    PRESS,
                    FOCUS,
                  )}
                >
                  {option}
                </button>
              );
            })}
          </fieldset>
        );
      }
      default:
        return (
          <input
            ref={setRef}
            aria-label={label}
            value={value}
            inputMode={kind === "number" ? "decimal" : undefined}
            spellCheck={kind !== "number"}
            autoComplete="off"
            onChange={(e) => onChange(e.target.value)}
            className={`${FIELD} flex-1 ${kind === "number" ? NUMBER : ""}`}
          />
        );
    }
  })();
  return (
    <div data-testid="timeline-event-field" data-key={key}>
      <div className="flex items-start gap-2">
        <span className="flex h-7 w-16 shrink-0 items-center truncate text-xs text-zinc-500">
          {key}
          {required && (
            <span aria-hidden className="text-zinc-400">
              *
            </span>
          )}
        </span>
        {control}
      </div>
      {problem && (
        <p
          role="alert"
          data-testid="timeline-event-field-problem"
          className="mt-0.5 pl-[4.5rem] text-xs text-red-600"
        >
          {problem}
        </p>
      )}
    </div>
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
