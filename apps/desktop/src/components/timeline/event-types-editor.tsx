"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useState } from "react";
import {
  type EventType,
  isChoice,
  KINDS,
  optionsOf,
  type PropertyDef,
  type PropertyKind,
  typeColor,
  typeProblem,
} from "@/lib/timeline/event-types";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { XIcon } from "../icons/bulk/x";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FLOATING, FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";

const POPUP = `origin-(--transform-origin) rounded-2xl bg-white text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`;
const FIELD = `h-7 min-w-0 rounded-lg bg-zinc-100 px-2 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;

/** A property as typed, its options still as typed text. */
interface PropertyDraft extends Omit<PropertyDef, "options"> {
  options: string;
}

/** A type as typed, and the name it had (none for a new one). */
interface TypeDraft {
  was: string | null;
  name: string;
  color: number;
  properties: PropertyDraft[];
}

const fresh = (types: readonly EventType[]): TypeDraft => ({
  was: null,
  name: "",
  color: types.length % SERIES_COLORS.length,
  properties: [],
});

const draftOf = (type: EventType): TypeDraft => ({
  was: type.name,
  name: type.name,
  color: type.color,
  properties: type.properties.map((p) => ({
    ...p,
    options: p.options.join(", "),
  })),
});

const typeOfDraft = (draft: TypeDraft): EventType => ({
  name: draft.name.trim(),
  color: draft.color,
  properties: draft.properties.map((p) => ({
    key: p.key.trim(),
    kind: p.kind,
    required: p.required,
    options: isChoice(p.kind) ? optionsOf(p.options) : [],
  })),
});

/**
 * The event types kept on this computer, as Foxglove's settings keep an organisation's:
 * each a name, a colour and an ordered list of typed properties, some required. One is
 * changed at a time; renaming a type takes the events made here with it.
 */
export function EventTypesEditor({
  types,
  onSave,
  onDelete,
}: {
  types: readonly EventType[];
  /** Keeps a type made (`was` null) or changed; rejects with the engine's reason. */
  onSave: (was: string | null, type: EventType) => Promise<unknown>;
  onDelete: (name: string) => Promise<unknown>;
}) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<TypeDraft | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const others = types.filter((t) => t.name !== draft?.was);
  const shown = draft ? typeProblem(typeOfDraft(draft), others) : null;
  const setProperty = (i: number, change: Partial<PropertyDraft>) =>
    setDraft((was) =>
      was
        ? {
            ...was,
            properties: was.properties.map((p, at) =>
              at === i ? { ...p, ...change } : p,
            ),
          }
        : was,
    );
  const run = (doing: Promise<unknown>) => {
    setBusy(true);
    setProblem(null);
    doing
      .then(() => setDraft(null))
      .catch((error: unknown) =>
        setProblem(error instanceof Error ? error.message : String(error)),
      )
      .finally(() => setBusy(false));
  };

  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          setDraft(null);
          setProblem(null);
        }
      }}
    >
      <Popover.Trigger
        data-testid="timeline-event-types"
        data-count={types.length}
        className={`flex h-6 items-center gap-1.5 rounded-full px-1.5 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`}
      >
        Types
        <span className={`text-zinc-900 ${NUMBER}`}>{types.length}</span>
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
            data-testid="timeline-event-types-editor"
            className={`max-h-[min(36rem,var(--available-height))] w-[26rem] overflow-y-auto overscroll-contain p-1 ${POPUP}`}
          >
            <Popover.Title className="sr-only">Event types</Popover.Title>
            {!draft ? (
              <>
                {types.length === 0 && (
                  <p className="px-2.5 py-2 text-xs text-pretty text-zinc-500">
                    None yet. A type gives its events a colour and the
                    properties they should say.
                  </p>
                )}
                {types.map((type) => (
                  <button
                    key={type.name}
                    type="button"
                    data-testid="timeline-event-type-row"
                    data-name={type.name}
                    onClick={() => setDraft(draftOf(type))}
                    className={`flex min-h-8 w-full items-center gap-2 rounded-xl px-2.5 py-1.5 text-left hover:bg-zinc-100 ${FOCUS}`}
                  >
                    <span
                      aria-hidden
                      className="size-1.5 shrink-0 rounded-full"
                      style={{ background: typeColor(type) }}
                    />
                    <span className="min-w-0 flex-1 truncate">{type.name}</span>
                    <span className="shrink-0 text-xs text-zinc-400">
                      <span className={NUMBER}>{type.properties.length}</span>{" "}
                      {type.properties.length === 1 ? "property" : "properties"}
                    </span>
                  </button>
                ))}
                <button
                  type="button"
                  data-testid="timeline-event-type-new"
                  onClick={() => setDraft(fresh(types))}
                  className={`mt-0.5 w-full rounded-xl px-2.5 py-1.5 text-left text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`}
                >
                  New type
                </button>
              </>
            ) : (
              <form
                className="p-2"
                onSubmit={(submitted) => {
                  submitted.preventDefault();
                  if (shown || busy) return;
                  run(onSave(draft.was, typeOfDraft(draft)));
                }}
              >
                <div className="flex items-center gap-2">
                  <input
                    data-testid="timeline-event-type-name"
                    aria-label="Type name"
                    value={draft.name}
                    placeholder="name"
                    autoComplete="off"
                    // biome-ignore lint/a11y/noAutofocus: the editor opens to type the name
                    autoFocus
                    onChange={(e) =>
                      setDraft({ ...draft, name: e.target.value })
                    }
                    className={`${FIELD} flex-1`}
                  />
                  <div
                    role="radiogroup"
                    aria-label="Colour"
                    className="flex shrink-0 items-center gap-0.5"
                  >
                    {SERIES_COLORS.map((color, i) => (
                      // biome-ignore lint/a11y/useSemanticElements: a swatch is a button that acts as a radio
                      <button
                        key={color}
                        type="button"
                        role="radio"
                        aria-checked={draft.color === i}
                        aria-label={`Colour ${i + 1}`}
                        onClick={() => setDraft({ ...draft, color: i })}
                        className={clsx(
                          "relative grid size-5 place-items-center rounded-full after:absolute after:-inset-1",
                          draft.color === i && "ring-2 ring-zinc-900/15",
                          FOCUS,
                        )}
                      >
                        <span
                          aria-hidden
                          className="size-2.5 rounded-full"
                          style={{ background: color }}
                        />
                      </button>
                    ))}
                  </div>
                </div>
                <div className="mt-2.5 flex flex-col gap-1.5">
                  {draft.properties.map((property, i) => (
                    <div
                      // biome-ignore lint/suspicious/noArrayIndexKey: properties have no identity but their place while typed in
                      key={i}
                      data-testid="timeline-event-type-property"
                      className="flex flex-col gap-1"
                    >
                      <div className="flex items-center gap-1">
                        <input
                          data-testid="timeline-event-type-key"
                          aria-label="Property name"
                          value={property.key}
                          placeholder="property"
                          spellCheck={false}
                          autoComplete="off"
                          onChange={(e) =>
                            setProperty(i, { key: e.target.value })
                          }
                          className={`${FIELD} w-28 shrink-0`}
                        />
                        <Select
                          value={property.kind}
                          onValueChange={(kind) =>
                            setProperty(i, { kind: kind as PropertyKind })
                          }
                          items={KINDS.map((k) => ({
                            value: k.kind,
                            label: k.label,
                          }))}
                        >
                          <SelectTrigger
                            data-testid="timeline-event-type-kind"
                            aria-label="Kind of value"
                            className="h-7 flex-1"
                          >
                            <SelectValue />
                          </SelectTrigger>
                          <SelectContent>
                            {KINDS.map((k) => (
                              <SelectItem key={k.kind} value={k.kind}>
                                {k.label}
                              </SelectItem>
                            ))}
                          </SelectContent>
                        </Select>
                        <button
                          type="button"
                          aria-pressed={property.required}
                          data-testid="timeline-event-type-required"
                          title="Whether every event of the type must say it"
                          onClick={() =>
                            setProperty(i, { required: !property.required })
                          }
                          className={clsx(
                            "h-7 shrink-0 rounded-full px-2.5 text-xs",
                            property.required
                              ? "bg-indigo-50 text-indigo-700"
                              : "text-zinc-500 hover:bg-zinc-100",
                            PRESS,
                            FOCUS,
                          )}
                        >
                          Required
                        </button>
                        <button
                          type="button"
                          aria-label={`Take away ${property.key || "this property"}`}
                          onClick={() =>
                            setDraft({
                              ...draft,
                              properties: draft.properties.filter(
                                (_, at) => at !== i,
                              ),
                            })
                          }
                          className={ICON_BUTTON}
                        >
                          <XIcon className="size-3.5" />
                        </button>
                      </div>
                      {isChoice(property.kind) && (
                        <input
                          data-testid="timeline-event-type-options"
                          aria-label={`Options of ${property.key || "the choice"}`}
                          value={property.options}
                          placeholder="options, between commas"
                          autoComplete="off"
                          onChange={(e) =>
                            setProperty(i, { options: e.target.value })
                          }
                          className={`${FIELD} ml-[7.25rem]`}
                        />
                      )}
                    </div>
                  ))}
                </div>
                <button
                  type="button"
                  data-testid="timeline-event-type-add"
                  onClick={() =>
                    setDraft({
                      ...draft,
                      properties: [
                        ...draft.properties,
                        { key: "", kind: "text", required: false, options: "" },
                      ],
                    })
                  }
                  className={`mt-1 rounded-lg px-2 py-1 text-xs text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${FOCUS}`}
                >
                  Add a property
                </button>
                {(problem ?? (draft.name.trim() ? shown : null)) && (
                  <p
                    role="alert"
                    data-testid="timeline-event-type-problem"
                    className="mt-1 px-2 text-xs text-red-600"
                  >
                    {problem ?? shown}
                  </p>
                )}
                <div className="mt-2.5 flex items-center gap-2">
                  {draft.was !== null && (
                    <button
                      type="button"
                      data-testid="timeline-event-type-delete"
                      disabled={busy}
                      onClick={() => draft.was && run(onDelete(draft.was))}
                      className={`h-7 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
                    >
                      Delete
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      setDraft(null);
                      setProblem(null);
                    }}
                    className={`ml-auto h-7 rounded-full px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
                  >
                    Back
                  </button>
                  <button
                    type="submit"
                    data-testid="timeline-event-type-save"
                    disabled={shown !== null || busy}
                    className={`h-7 rounded-full bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 disabled:opacity-40 ${PRESS} ${FOCUS}`}
                  >
                    Save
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
