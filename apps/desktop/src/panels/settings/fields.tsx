"use client";

import { clsx } from "clsx";
import { useEffect, useId, useMemo, useState } from "react";
import {
  askThrough,
  type Choice,
  PathField,
  topicChoices,
} from "@/components/live/path-field";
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
import { TF_SCHEMAS, type Frame as TreeFrame } from "../transform-tree/tree";

/** What a number can be on its way to being typed: a sign, digits, a point, an exponent. */
const NUMBER_SO_FAR = /^\s*[-+]?((\d+\.?\d*|\.\d*)([eE][-+]?\d*)?)?\s*$/;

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
  /** The row of a list the field is in, if it is in one. */
  row?: number;
}

/** One field of a panel's settings, its label beside it, drawn for its kind. */
export function SettingsField(props: FieldProps) {
  const { field } = props;
  const id = useId();
  // Paths, topics and frames take the whole width, their label above, as one field.
  const wide =
    (field.input === "text" && field.multiline) ||
    field.input === "path" ||
    field.input === "topic" ||
    field.input === "frame";
  return (
    <div
      data-testid="settings-field"
      data-key={JSON.stringify(field.key)}
      data-input={field.input}
      className={clsx(
        "gap-x-3 gap-y-1 px-3 py-1.5",
        wide
          ? "flex flex-col"
          : "grid grid-cols-[minmax(0,9fr)_minmax(0,11fr)] items-center",
      )}
    >
      <label
        htmlFor={id}
        className="text-[13px] leading-snug text-pretty text-zinc-500"
      >
        {field.label}
      </label>
      <div className="min-w-0">
        <Input {...props} id={id} />
      </div>
      {field.help && (
        <p className="col-span-2 text-[12px] leading-snug text-pretty text-zinc-400">
          {field.help}
        </p>
      )}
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
    case "frame":
      return <FrameInput {...props} />;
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
      <div className="flex h-8 min-w-0 items-center rounded-lg bg-zinc-100 focus-within:ring-2 focus-within:ring-indigo-300">
        <input
          id={id}
          value={text}
          inputMode="decimal"
          autoComplete="off"
          placeholder={field.input === "number" ? field.placeholder : undefined}
          aria-invalid={problem !== null}
          onChange={(event) => {
            // Only what can become a number is let in, so letters never land here.
            if (!NUMBER_SO_FAR.test(event.target.value)) return;
            setText(event.target.value);
            const taken = take(field, event.target.value);
            if (taken.ok) {
              setProblem(null);
              onChange(taken.value);
            } else {
              setProblem(taken.problem);
            }
          }}
          className={`h-full w-full min-w-0 flex-1 bg-transparent px-2.5 text-[13px] text-zinc-900 outline-none placeholder:font-sans placeholder:tracking-tight placeholder:text-zinc-400 ${NUMBER}`}
        />
        {unit && (
          <span className="shrink-0 pr-2.5 text-[13px] text-zinc-400">
            {unit}
          </span>
        )}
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
  const fallback = field.options.find((o) => o.value === field.fallback);
  return (
    <Select<string | number | boolean>
      value={current ? current.value : null}
      onValueChange={(next) => {
        if (next !== null) onChange(next);
      }}
      items={field.options}
    >
      <SelectTrigger id={id}>
        <SelectValue
          placeholder={fallback ? `${fallback.label} (default)` : "Choose…"}
        />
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
  row,
}: FieldProps & { id: string }) {
  const kept = String(shownValue(field, value));
  const automatic =
    field.input === "colour" ? field.automatic?.(row ?? 0) : undefined;
  return (
    <ColourPair
      id={id}
      label={field.label}
      value={kept}
      automatic={automatic}
      onChange={(next) => onChange(next === "" ? undefined : next)}
    />
  );
}

function ColourPair({
  id,
  label,
  value,
  automatic,
  onChange,
}: {
  id?: string;
  label: string;
  value: string;
  /** The colour in use while none is chosen, shown in the swatch. */
  automatic?: string;
  onChange: (value: string) => void;
}) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const swatch = value.slice(0, 7) || automatic?.slice(0, 7) || "#000000";
  return (
    <div className="flex items-center gap-2">
      <label
        className={clsx(
          "relative size-6 shrink-0 cursor-pointer overflow-hidden rounded-md shadow-[inset_0_0_0_1px_rgba(0,0,0,0.1)]",
          PRESS,
        )}
        style={{ backgroundColor: value || automatic || "transparent" }}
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
        placeholder={automatic ? "Automatic" : "#rrggbb"}
        spellCheck={false}
        autoComplete="off"
        onChange={(event) => {
          setText(event.target.value);
          // Emptied: back to the automatic colour, where there is one.
          if (event.target.value.trim() === "" && automatic) {
            onChange("");
            return;
          }
          const taken = take(
            { input: "colour", key: "", label },
            event.target.value,
          );
          if (taken.ok) onChange(String(taken.value));
        }}
        className={`${INPUT} ${NUMBER} placeholder:font-sans placeholder:tracking-tight`}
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

/** A topic of the source, offered by name from those of the schemas it reads. */
function TopicInput({
  field,
  value,
  onChange,
  topics,
  id,
}: FieldProps & { id: string }) {
  const schemas = field.input === "topic" ? field.schemas : undefined;
  const choices = useMemo(
    () => topicChoices(topics, schemas),
    [topics, schemas],
  );
  if (field.input !== "topic") return null;
  return (
    <PathField
      id={id}
      value={String(shownValue(field, value) ?? "")}
      onCommit={(next) => onChange(next === "" ? undefined : next)}
      wants="topic"
      choices={choices}
      newWords={field.fresh ? "new topic" : "not offered yet"}
      placeholder={field.placeholder}
      label={field.label}
    />
  );
}

/**
 * A message path, edited in place in the one field every panel asks for paths in,
 * which Rust checks at each key where the source can check paths.
 */
function PathInput({
  field,
  value,
  onChange,
  link,
  id,
}: FieldProps & { id: string }) {
  const ask = useMemo(() => (link ? askThrough(link) : null), [link]);
  if (field.input !== "path") return null;
  return (
    <PathField
      id={id}
      value={String(shownValue(field, value) ?? "")}
      onCommit={(next) => onChange(next)}
      wants={field.numeric ? "number" : field.leaf ? "value" : "any"}
      ask={ask}
      placeholder={field.placeholder}
      label={field.label}
    />
  );
}

/** How often the frames offered are asked for again while the field is shown. */
const FRAMES_EVERY_MS = 2000;

/** A coordinate frame, offered from the transforms the source has sent. */
function FrameInput({
  field,
  value,
  onChange,
  topics,
  link,
  id,
}: FieldProps & { id: string }) {
  const [frames, setFrames] = useState<Choice[]>([]);
  const tf = useMemo(
    () =>
      topics
        .filter((t) => TF_SCHEMAS.includes(t.schemaName))
        .map((t) => t.name),
    [topics],
  );
  useEffect(() => {
    if (!link || tf.length === 0) return;
    let live = true;
    const look = () =>
      link
        .sourceAsk("settings-frames", "transform_tree", { topics: tf })
        .then(({ body }) => {
          if (!live) return;
          const heard = ((body as { frames?: TreeFrame[] }).frames ?? []).map(
            (frame) => ({
              text: frame.frame,
              detail: frame.parent ? `under ${frame.parent}` : "root",
            }),
          );
          setFrames(heard);
        })
        .catch(() => {});
    void look();
    const timer = setInterval(look, FRAMES_EVERY_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [link, tf]);
  if (field.input !== "frame") return null;
  return (
    <PathField
      id={id}
      value={String(shownValue(field, value) ?? "")}
      onCommit={(next) => onChange(next === "" ? undefined : next)}
      wants="topic"
      choices={frames}
      newWords={frames.length > 0 ? "not heard yet" : undefined}
      placeholder={field.placeholder}
      label={field.label}
    />
  );
}
