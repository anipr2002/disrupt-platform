"use client";

import { clsx } from "clsx";
import { useRef, useState } from "react";
import type { MachineHealth } from "@/lib/datalink/client";
import {
  addPart,
  COMPONENT_KINDS,
  nextPartName,
  partsOf,
  removePart,
  takenNames,
} from "@/lib/workbench/config-parts";
import { healthOf, partStateWords } from "@/lib/workbench/health";
import { kindOf } from "@/lib/workbench/machine";
import { PlusIcon } from "../icons/bulk/plus";
import { XIcon } from "../icons/bulk/x";
import {
  Autocomplete,
  AutocompleteItem,
  AutocompleteList,
  ComboboxContent,
  ComboboxInput,
} from "../ui/combobox";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FOCUS, PILL_BUTTON } from "../ui/styles";
import { FIELD, PRIMARY, SECONDARY } from "./connect-form";

const FIRST_KIND = "motor";

/** A model as people say it: viam-server's own without their prefix. */
const shortModel = (model: string) => model.replace(/^rdk:builtin:/, "");

/**
 * The components in the configuration being edited, to add one by its kind or take
 * one out. Each change is made to the text below and saved with it, so nothing
 * reaches the machine until the person saves.
 */
export function ConfigComponents({
  text,
  health = null,
  disabled,
  onChange,
}: {
  /** The configuration as it is being edited. */
  text: string;
  /** How each part of the running machine stands, as viam-server last said. */
  health?: MachineHealth | null;
  disabled: boolean;
  onChange: (text: string) => void;
}) {
  const parts = partsOf(text);
  const [adding, setAdding] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);

  const doneAdding = () => {
    setAdding(false);
    // Back where the person started, once the button is there again.
    requestAnimationFrame(() => addButton.current?.focus());
  };

  return (
    <section aria-labelledby="config-components" className="flex flex-col">
      <div className="flex h-7 items-center justify-between">
        <h3 id="config-components" className="text-xs text-zinc-500">
          Components
        </h3>
        {!adding && (
          <button
            ref={addButton}
            type="button"
            disabled={disabled || parts === null}
            onClick={() => setAdding(true)}
            className={`${PILL_BUTTON} -mr-1 gap-1 px-2 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 disabled:opacity-40`}
          >
            <PlusIcon className="size-3 text-zinc-400" />
            Add component
          </button>
        )}
      </div>

      {parts === null ? (
        <p className="text-zinc-500">
          Fix the file below to list its components.
        </p>
      ) : parts.length === 0 ? (
        !adding && <p className="text-zinc-500">None yet.</p>
      ) : (
        <ul
          aria-label="Components in the file"
          // Five and a half rows: the cut row says there is more, and the file below
          // keeps its room however many there are.
          className="-mx-1 flex max-h-[154px] flex-col overflow-y-auto"
        >
          {parts.map((part) => {
            const stands = healthOf(health, part.api, part.name);
            const state = stands ? partStateWords(stands) : null;
            const failed = stands?.state === "unhealthy";
            return (
              <li
                key={part.name}
                data-part={part.name}
                data-state={stands?.state ?? "unknown"}
                className="group/part shrink-0 rounded-lg px-1 hover:bg-zinc-50"
              >
                <div className="flex h-7 items-center gap-2">
                  {/* Red, not marked with a dot, so the names stay in line. */}
                  <span
                    className={clsx(
                      "min-w-0 truncate font-medium tracking-tighter",
                      failed ? "text-red-600" : "text-zinc-900",
                    )}
                  >
                    {part.name}
                  </span>
                  {state && !failed && (
                    <span className="shrink-0 text-zinc-400">{state}</span>
                  )}
                  <span className="ml-auto shrink-0 truncate text-zinc-400">
                    {kindOf(part.api)} · {shortModel(part.model)}
                  </span>
                  <button
                    type="button"
                    aria-label={`Remove ${part.name}`}
                    disabled={disabled}
                    onClick={() => {
                      const removed = removePart(text, part.name);
                      if ("text" in removed) onChange(removed.text);
                    }}
                    className={`grid size-5 shrink-0 place-items-center rounded text-zinc-400 opacity-0 transition-opacity duration-150 group-focus-within/part:opacity-100 group-hover/part:opacity-100 hover:bg-zinc-200 hover:text-zinc-700 motion-reduce:transition-none ${FOCUS}`}
                  >
                    <XIcon className="size-3" />
                  </button>
                </div>
                {failed && (
                  <p className="pb-1.5 text-xs break-words text-red-600 select-text">
                    {stands?.error ?? "Failed, with no reason given"}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
      )}

      {adding && (
        <AddComponent
          text={text}
          onAdd={(changed) => {
            onChange(changed);
            doneAdding();
          }}
          onCancel={doneAdding}
        />
      )}
    </section>
  );
}

/** Picks a kind, a model and a name, and adds the component to the text. */
function AddComponent({
  text,
  onAdd,
  onCancel,
}: {
  text: string;
  onAdd: (text: string) => void;
  onCancel: () => void;
}) {
  const taken = takenNames(text);
  const [kind, setKind] = useState(FIRST_KIND);
  const [model, setModel] = useState(
    COMPONENT_KINDS.find((k) => k.kind === FIRST_KIND)?.model ?? "",
  );
  const [name, setName] = useState(nextPartName(FIRST_KIND, taken));
  // A name typed by the person stays when the kind changes; one offered follows it.
  const [named, setNamed] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const models = COMPONENT_KINDS.find((k) => k.kind === kind)?.models ?? [];

  return (
    <form
      aria-label="Add component"
      className="mt-1 flex flex-col gap-2"
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          onCancel();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const added = addPart(text, { kind, model, name });
        if ("problem" in added) setProblem(added.problem);
        else onAdd(added.text);
      }}
    >
      <div className="flex gap-2">
        <Select
          value={kind}
          onValueChange={(next) => {
            if (!next) return;
            setKind(next);
            setModel(COMPONENT_KINDS.find((k) => k.kind === next)?.model ?? "");
            if (!named) setName(nextPartName(next, taken));
            setProblem(null);
          }}
          items={COMPONENT_KINDS.map((k) => ({
            value: k.kind,
            label: kindOf(`rdk:component:${k.kind}`),
          }))}
        >
          <SelectTrigger aria-label="Kind" autoFocus className="flex-1">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {COMPONENT_KINDS.map((k) => (
              <SelectItem key={k.kind} value={k.kind}>
                {kindOf(`rdk:component:${k.kind}`)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Autocomplete
          items={models}
          value={model}
          onValueChange={(next) => {
            setModel(next);
            setProblem(null);
          }}
          openOnInputClick
        >
          <ComboboxInput
            aria-label="Model"
            placeholder="Model, as namespace:family:name"
            spellCheck={false}
            trigger={models.length > 0}
            className="flex-1"
          />
          <ComboboxContent>
            <AutocompleteList>
              {(m: string) => (
                <AutocompleteItem key={m} value={m}>
                  {m}
                </AutocompleteItem>
              )}
            </AutocompleteList>
          </ComboboxContent>
        </Autocomplete>
      </div>
      <input
        aria-label="Name"
        placeholder="Name"
        autoComplete="off"
        spellCheck={false}
        value={name}
        onChange={(event) => {
          setName(event.target.value);
          setNamed(true);
          setProblem(null);
        }}
        // Its own height in this column: the field grows to share a row, not a column.
        className={`${FIELD} flex-none`}
      />
      {problem && (
        <p role="alert" className="text-xs text-red-600">
          {problem}
        </p>
      )}
      <div className="flex gap-2">
        <button type="submit" className={PRIMARY}>
          Add
        </button>
        <button type="button" onClick={onCancel} className={SECONDARY}>
          Cancel
        </button>
      </div>
    </form>
  );
}
