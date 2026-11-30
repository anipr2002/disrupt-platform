"use client";

import { clsx } from "clsx";
import { useEffect, useId, useState } from "react";
import { PathField as MessagePathField } from "@/components/live/path-field";
import {
  Autocomplete,
  AutocompleteItem,
  AutocompleteList,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
} from "@/components/ui/combobox";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { FOCUS, NUMBER, PRESS } from "@/components/ui/styles";
import type { DataLink } from "@/lib/datalink/client";
import type { Topic } from "../context";
import { type Field, shownValue, take } from "../settings";

const INPUT = `h-8 w-full min-w-0 rounded-lg bg-zinc-100 px-2.5 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`;

/** What every field is given. */
export interface FieldProps {
  field: Field;
  /** What the settings hold at its key. */
  value: unknown;
  /** Keeps a new value; `undefined` takes the key out. */
  onChange: (value: unknown) => void;
  topics: readonly Topic[];
  /** The data link, to check message paths; none where the source has no topics. */
  link: DataLink | null;
}

/** One field of a panel's settings, its label beside it, drawn for its kind. */
export function SettingsField(props: FieldProps) {
  const { field } = props;
  const id = useId();
  const wide =
    (field.input === "text" && field.multiline) || field.input === "path";
  return (
    <div
      data-testid="settings-field"
      data-key={JSON.stringify(field.key)}
      data-input={field.input}
      className={clsx(
        "gap-x-3 gap-y-1 px-3 py-1.5",
        wide ? "flex flex-col" : "grid grid-cols-[7rem_1fr] items-center",
      )}
    >
      <label htmlFor={id} className="truncate text-[13px] text-zinc-500">
        {field.label}
      </label>
      <div className="min-w-0">
        <Input {...props} id={id} />
        {field.help && (
          <p className="pt-1 text-[12px] text-pretty text-zinc-400">
            {field.help}
          </p>
        )}
      </div>
    </div>
  );
}

function Input(props: FieldProps & { id: string }) {
  switch (props.field.input) {
    case "text":
      return <TextInput {...props} />;
    case "number":
      return <NumberInput {...props} />;
    case "toggle":
      return <ToggleInput {...props} />;
    case "select":
      return <SelectInput {...props} />;
    case "colour":
      return <ColourInput {...props} />;
    case "gradient":
      return <GradientInput {...props} />;
    case "topic":
      return <TopicInput {...props} />;
    case "path":
      return <PathInput {...props} />;
  }
}

function TextInput({
  field,
  value,
  onChange,
  id,
}: FieldProps & { id: string }) {
  const text = String(shownValue(field, value) ?? "");
  const placeholder =
    field.input === "text" ? (field.placeholder ?? undefined) : undefined;
  if (field.input === "text" && field.multiline) {
    return (
      <textarea
        id={id}
        value={text}
        placeholder={placeholder}
        spellCheck={false}
        rows={8}
        onChange={(event) => onChange(event.target.value)}
        className={`block w-full resize-y rounded-lg bg-zinc-100 px-2.5 py-2 font-mono text-[12px] leading-relaxed tracking-normal text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
      />
    );
  }
  return (
    <input
      id={id}
      value={text}
      placeholder={placeholder}
      spellCheck={false}
      autoComplete="off"
      onChange={(event) => onChange(event.target.value)}
      className={INPUT}
    />
  );
}

/**
 * A number, typed freely and kept once it is one within bounds; what it is not yet is
 * said under it, and left as typed rather than corrected under the person's fingers.
 */
function NumberInput({
  field,
  value,
  onChange,
  id,
}: FieldProps & { id: string }) {
  const kept = shownValue(field, value);
  const [text, setText] = useState(kept === null ? "" : String(kept));
  const [problem, setProblem] = useState<string | null>(null);
  // Changed elsewhere, as by an undo: shown as it now is.
  useEffect(() => {
    setText((typed) => {
      const now = kept === null ? "" : String(kept);
      return Number(typed) === kept || (typed === "" && kept === null)
        ? typed
        : now;
    });
  }, [kept]);
  const unit = field.input === "number" ? field.unit : undefined;
  return (
    <div>
      <div className="flex items-center gap-1.5">
        <input
          id={id}
          value={text}
          inputMode="decimal"
          autoComplete="off"
          placeholder={field.input === "number" ? field.placeholder : undefined}
          aria-invalid={problem !== null}
          onChange={(event) => {
            setText(event.target.value);
            const taken = take(field, event.target.value);
            if (taken.ok) {
              setProblem(null);
              onChange(taken.value);
            } else {
              setProblem(taken.problem);
            }
          }}
          className={`${INPUT} ${NUMBER}`}
        />
        {unit && <span className="text-[13px] text-zinc-400">{unit}</span>}
      </div>
      {problem && (
        <p
          data-testid="settings-problem"
          className="pt-1 text-[12px] text-zinc-500"
        >
          {problem}
        </p>
      )}
    </div>
  );
}

function ToggleInput({
  field,
  value,
  onChange,
  id,
}: FieldProps & { id: string }) {
  const on = shownValue(field, value) === true;
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={on}
      onClick={() => onChange(!on)}
      className={clsx(
        "relative h-5 w-8 rounded-full transition-colors duration-150 motion-reduce:transition-none",
        on ? "bg-indigo-500" : "bg-zinc-200",
        FOCUS,
      )}
    >
      <span
        aria-hidden
        className={clsx(
          "absolute top-0.5 left-0.5 size-4 rounded-full bg-white shadow-sm transition-transform duration-150 motion-reduce:transition-none",
          on && "translate-x-3",
        )}
      />
    </button>
  );
}

function SelectInput({
  field,
  value,
  onChange,
  id,
}: FieldProps & { id: string }) {
  if (field.input !== "select") return null;
  const current = field.options.find((o) => o.value === value);
  return (
    <Select<string | number | boolean>
      value={current ? current.value : null}
      onValueChange={(next) => {
        if (next !== null) onChange(next);
      }}
      items={field.options}
    >
      <SelectTrigger id={id}>
        <SelectValue placeholder="Choose…" />
      </SelectTrigger>
      <SelectContent>
        {field.options.map((option) => (
          <SelectItem key={String(option.value)} value={option.value}>
            {option.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

/** A colour: a swatch that opens the system's picker, and its hex to type. */
function ColourInput({
  field,
  value,
  onChange,
  id,
}: FieldProps & { id: string }) {
  const kept = String(shownValue(field, value));
  return (
    <ColourPair
      id={id}
      label={field.label}
      value={kept}
      onChange={(next) => onChange(next)}
    />
  );
}

function ColourPair({
  id,
  label,
  value,
  onChange,
}: {
  id?: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const swatch = value.slice(0, 7) || "#000000";
  return (
    <div className="flex items-center gap-2">
      <label
        className={clsx(
          "relative size-6 shrink-0 cursor-pointer overflow-hidden rounded-md shadow-[inset_0_0_0_1px_rgba(0,0,0,0.1)]",
          PRESS,
        )}
        style={{ backgroundColor: value || "transparent" }}
      >
        <input
          type="color"
          aria-label={`${label}: pick`}
          value={swatch}
          onChange={(event) => onChange(event.target.value)}
          className="absolute inset-0 cursor-pointer opacity-0"
        />
      </label>
      <input
        id={id}
        value={text}
        placeholder="#rrggbb"
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => {
          setText(event.target.value);
          const taken = take(
            { input: "colour", key: "", label },
            event.target.value,
          );
          if (taken.ok) onChange(String(taken.value));
        }}
        className={`${INPUT} ${NUMBER}`}
      />
    </div>
  );
}

function GradientInput({
  field,
  value,
  onChange,
}: FieldProps & { id: string }) {
  const [from, to] = shownValue(field, value) as [string, string];
  return (
    <div className="flex flex-col gap-1.5">
      <div
        aria-hidden
        className="h-2 rounded-full"
        style={{ backgroundImage: `linear-gradient(to right, ${from}, ${to})` }}
      />
      <ColourPair
        label={`${field.label}, start`}
        value={from}
        onChange={(next) => onChange([next, to])}
      />
      <ColourPair
        label={`${field.label}, end`}
        value={to}
        onChange={(next) => onChange([from, next])}
      />
    </div>
  );
}

/** A topic of the source, offered by name; one of another schema is not offered. */
function TopicInput({
  field,
  value,
  onChange,
  topics,
  id,
}: FieldProps & { id: string }) {
  if (field.input !== "topic") return null;
  const offered = field.schemas
    ? topics.filter((t) => field.schemas?.includes(t.schemaName))
    : topics;
  return (
    <Autocomplete
      items={offered}
      itemToStringValue={(topic: Topic) => topic.name}
      value={String(shownValue(field, value) ?? "")}
      onValueChange={(next) => onChange(next)}
      openOnInputClick
    >
      <ComboboxInput
        id={id}
        placeholder="/topic"
        spellCheck={false}
        autoComplete="off"
      />
      <ComboboxContent>
        <ComboboxEmpty>No topic of this kind matches.</ComboboxEmpty>
        <AutocompleteList>
          {(topic: Topic) => (
            <AutocompleteItem key={topic.name} value={topic}>
              <span className="min-w-0 flex-1 truncate">{topic.name}</span>
              <span className="shrink-0 truncate text-[12px] text-zinc-400">
                {topic.schemaName}
              </span>
            </AutocompleteItem>
          )}
        </AutocompleteList>
      </ComboboxContent>
    </Autocomplete>
  );
}

/**
 * A message path. Where the source can check paths, it is typed in the same field a
 * plot's paths are, which Rust checks at each key; the path kept is shown above it.
 */
function PathInput({
  field,
  value,
  onChange,
  link,
  id,
}: FieldProps & { id: string }) {
  const kept = String(shownValue(field, value) ?? "");
  if (!link) {
    return (
      <input
        id={id}
        value={kept}
        placeholder="/topic.field"
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => onChange(event.target.value)}
        className={INPUT}
      />
    );
  }
  return (
    <div className="flex flex-col gap-1.5">
      {kept && (
        <div className="flex items-center gap-2">
          <code className="min-w-0 flex-1 truncate font-mono text-[12px] tracking-normal text-zinc-900">
            {kept}
          </code>
          <button
            type="button"
            onClick={() => onChange(undefined)}
            className={`h-7 shrink-0 rounded-full px-2.5 text-[13px] text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
          >
            Clear
          </button>
        </div>
      )}
      <MessagePathField
        link={link}
        onAdd={(path) => onChange(path)}
        full={false}
      />
    </div>
  );
}
