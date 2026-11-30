"use client";

import { clsx } from "clsx";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type { DataLink } from "@/lib/datalink/client";
import { type PathCheck, readPath, type WirePath } from "@/lib/live/bridge";
import { problemSpan } from "@/lib/live/path-input";
import {
  type Choice,
  choiceRows,
  firstSteps,
  fits,
  leadOf,
  nextUsable,
  type PathAsk,
  problemFor,
  type Row,
  rowsOf,
  taking,
  typingTopic,
  type Wants,
} from "@/lib/live/path-leads";
import { XIcon } from "../icons/bulk.generated";
import { FLOATING, FOCUS, PILL_BUTTON } from "../ui/styles";

export type { Choice, PathAsk, Wants } from "@/lib/live/path-leads";

/** Checks paths through the data link, for a field outside any panel (settings). */
export const askThrough =
  (link: DataLink): PathAsk =>
  (text) =>
    link
      .sourceAsk("path-field", "plot", { check: text })
      .then(({ body }) => readPath(body as WirePath));

/** Checks paths through a panel's own data: Plot's processor answers any panel. */
export const askThroughPanel =
  (data: {
    ask: (processor: string, body: unknown) => Promise<unknown>;
  }): PathAsk =>
  (text) =>
    data
      .ask("plot", { check: text })
      .then((body) => readPath(body as WirePath));

/** The source's topics as choices, only those of `schemas` when it is given. */
export function topicChoices(
  topics: readonly { name: string; schemaName: string }[],
  schemas?: readonly string[],
): Choice[] {
  return topics
    .filter((t) => !schemas || schemas.includes(t.schemaName))
    .map((t) => ({ text: t.name, detail: t.schemaName }));
}

export interface PathFieldProps {
  /** What the field holds now; shown, and edited in place. */
  value: string;
  /** Keeps a new value: on Enter, on a suggestion taken, on leaving the field; `""` cleared. */
  onCommit: (value: string) => void;
  /** What it must end up holding. */
  wants: Wants;
  /** Checks message paths; without it a path is typed as plain text. */
  ask?: PathAsk | null;
  /** For `topic`: what may be chosen (topics of the right schemas, frames). */
  choices?: readonly Choice[];
  /** For `topic`: a name not among the choices may be kept, said as `newWords`. */
  newWords?: string;
  /** Adds rather than edits: empties after each value kept, and keeps only what fits. */
  adds?: boolean;
  autoFocus?: boolean;
  /** Draws the suggestions in place rather than over the page, as inside a popover. */
  inline?: boolean;
  id?: string;
  placeholder?: string;
  label?: string;
  testId?: string;
  /** Marks the field as where the keyboard goes when its panel is focused. */
  panelFocus?: boolean;
  /** Called with the input once it is on the page, as to focus it later. */
  inputRef?: (input: HTMLInputElement | null) => void;
}

/**
 * The one field every panel asks for a message path or a topic in, in its settings and
 * in its empty body. It holds the value and is edited in place. Suggestions lead from a
 * topic to its fields: the first is highlighted, Enter takes it (and keeps it once the
 * panel can use it, going on into a topic or message otherwise), Tab only completes,
 * Escape puts the list away and then undoes what was typed. A topic that holds a single
 * value is offered as the whole path, as `/demo/sine.data`. Fields the panel cannot use
 * are greyed with the reason. Rust checks paths against the source's definitions.
 */
export function PathField({
  value,
  onCommit,
  wants,
  ask = null,
  choices,
  newWords,
  adds = false,
  autoFocus = false,
  inline = false,
  id,
  placeholder,
  label = wants === "topic" ? "Topic" : "Message path",
  testId = "path-field",
  panelFocus = false,
  inputRef,
}: PathFieldProps) {
  const [text, setText] = useState(adds ? "" : value);
  // The answer for the text it was asked for, which may be behind what is typed.
  const [checked, setChecked] = useState<{
    text: string;
    check: PathCheck | null;
  } | null>(null);
  const [leads, setLeads] = useState<ReadonlyMap<string, Choice | null>>(
    () => new Map(),
  );
  const [chosen, setChosen] = useState<{ text: string; at: number } | null>(
    null,
  );
  const [open, setOpen] = useState(false);
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement | null>(null);
  const asked = useRef(0);
  const listId = useId();
  const paths = wants !== "topic" && ask !== null;

  // Changed elsewhere (an undo, a chip, another field): shown as it now is.
  useEffect(() => {
    if (!adds && !focused) setText(value);
  }, [value, adds, focused]);

  useEffect(() => {
    if (!paths || !ask) return;
    const mine = ++asked.current;
    ask(text)
      .then((next) => {
        if (mine === asked.current) setChecked({ text, check: next });
      })
      .catch(() => {
        if (mine === asked.current) setChecked({ text, check: null });
      });
  }, [ask, paths, text]);
  const check = checked?.check ?? null;
  const checkedText = checked?.text ?? "";

  // A topic that holds one field is offered as the path to that field.
  useEffect(() => {
    if (!ask || !check || (wants !== "number" && wants !== "value")) return;
    if (!typingTopic(checkedText)) return;
    const missing = check.suggestions
      .slice(0, 12)
      .filter((s) => !leads.has(s.text));
    if (missing.length === 0) return;
    let live = true;
    Promise.all(
      missing.map((s) =>
        leadOf(ask, s.text, s.detail).then((lead) => [s.text, lead] as const),
      ),
    ).then((found) => {
      if (!live) return;
      setLeads((now) => {
        const next = new Map(now);
        for (const [topic, lead] of found) next.set(topic, lead);
        return next;
      });
    });
    return () => {
      live = false;
    };
  }, [ask, check, checkedText, leads, wants]);

  const rows: Row[] = useMemo(() => {
    if (wants === "topic") return choiceRows(choices ?? [], text);
    if (!check) return [];
    return rowsOf(checkedText, check, wants, leads);
  }, [wants, choices, text, check, checkedText, leads]);

  // Enter acts on the suggestions for what is typed now, with each topic's one field
  // known, so typing a name and Enter at once takes the same as typing it slowly.
  const ready =
    !paths ||
    (checkedText === text &&
      (!(wants === "number" || wants === "value") ||
        !typingTopic(text) ||
        (check?.suggestions ?? [])
          .slice(0, 12)
          .every((s) => leads.has(s.text))));
  const pendingEnter = useRef(false);
  const enterRef = useRef<() => void>(() => {});

  // Nothing to offer once the only suggestion is what is typed already.
  const offering = rows.some((row) => row.next !== text);
  const shown = focused && open && rows.length > 0 && offering;
  // Enter may wait for an answer, by which time the list may have closed.
  const shownNow = () => open && rows.length > 0 && offering;
  const firstUsable = rows.findIndex((row) => row.usable);
  const highlighted =
    chosen && chosen.text === text && rows[chosen.at]?.usable
      ? chosen.at
      : firstUsable;

  const keepFocus = (cursor: number) =>
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(cursor, cursor);
    });

  const commit = (next: string, checked = true) => {
    const kept = next.trim();
    if (adds) {
      if (!checked || kept === "") return;
      onCommit(kept);
      setText("");
      setOpen(false);
      return;
    }
    setText(kept);
    setOpen(false);
    if (kept !== value) onCommit(kept);
  };

  enterRef.current = () => {
    if (shownNow() && highlighted >= 0 && take(highlighted, true)) return;
    commit(text, ok);
  };
  useEffect(() => {
    if (ready && pendingEnter.current) {
      pendingEnter.current = false;
      enterRef.current();
    }
  });

  const take = (index: number, enter: boolean) => {
    const row = rows[index];
    if (!row?.usable) return false;
    const taken = taking(row, wants, enter);
    if (taken.done) {
      commit(taken.text);
    } else {
      setText(taken.text);
      setOpen(true);
      keepFocus(taken.text.length);
    }
    return taken.text !== text || taken.done;
  };

  const ok =
    wants === "topic"
      ? text.trim() !== ""
      : paths
        ? fits(check, wants) && check !== null
        : text.trim() !== "";
  const problem =
    paths && text.trim() !== "" && check?.problem
      ? problemFor(check, wants)
      : null;
  const wrong = problem ? problemSpan(text, problem) : null;
  const suffix =
    wants === "topic"
      ? (choices?.find((c) => c.text === text.trim())?.detail ??
        (text.trim() !== "" && newWords ? newWords : null))
      : ok && check?.typeName
        ? check.typeName
        : null;

  const list = shown ? (
    <Suggestions
      id={listId}
      rows={rows}
      highlighted={highlighted}
      anchor={input.current}
      inline={inline}
      onTake={(index) => take(index, true)}
      onHover={(index) => setChosen({ text, at: index })}
    />
  ) : null;

  return (
    <div className="relative flex min-w-0 flex-col gap-1">
      <div className="flex h-8 min-w-0 items-center rounded-lg bg-zinc-100 pr-1 focus-within:ring-2 focus-within:ring-indigo-300">
        <input
          ref={(node) => {
            input.current = node;
            inputRef?.(node);
          }}
          id={id}
          data-testid={testId}
          data-panel-focus={panelFocus ? "" : undefined}
          aria-label={label}
          placeholder={
            placeholder ??
            (wants === "topic" ? "/topic" : "/topic.field.subfield")
          }
          value={text}
          // biome-ignore lint/a11y/noAutofocus: opened to type a path into
          autoFocus={autoFocus}
          autoComplete="off"
          spellCheck={false}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={shown}
          aria-controls={listId}
          aria-invalid={problem !== null}
          aria-activedescendant={
            shown && highlighted >= 0 ? `${listId}-${highlighted}` : undefined
          }
          onChange={(event) => {
            setText(event.target.value);
            setOpen(true);
          }}
          onFocus={() => {
            setFocused(true);
            // An empty panel offers its first steps as chips; the list waits for a key.
            if (!adds || text !== "") setOpen(true);
          }}
          onBlur={() => {
            setFocused(false);
            setOpen(false);
            if (!adds && text.trim() !== value) commit(text);
          }}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            const count = rows.length;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              if (count === 0) return;
              event.preventDefault();
              if (!shown) {
                setOpen(true);
                return;
              }
              const to = nextUsable(
                rows,
                highlighted,
                event.key === "ArrowDown" ? 1 : -1,
              );
              if (to >= 0) setChosen({ text, at: to });
            } else if (event.key === "Enter") {
              event.preventDefault();
              if (ready) enterRef.current();
              else pendingEnter.current = true;
            } else if (event.key === "Tab" && !event.shiftKey) {
              if (shown && highlighted >= 0) {
                const row = rows[highlighted];
                if (row && taking(row, wants, false).text !== text) {
                  event.preventDefault();
                  take(highlighted, false);
                }
              }
            } else if (event.key === "Escape") {
              if (shown) {
                event.preventDefault();
                event.stopPropagation();
                setOpen(false);
              } else if (!adds && text !== value) {
                event.preventDefault();
                event.stopPropagation();
                setText(value);
              }
            }
          }}
          className="h-full w-full min-w-0 flex-1 bg-transparent pr-1.5 pl-2.5 text-[13px] text-zinc-900 outline-none placeholder:text-zinc-400"
        />
        {(suffix || (!adds && value !== "")) && (
          <span className="flex max-w-[45%] shrink-0 items-center gap-0.5 pl-1.5">
            {suffix && (
              <span className="truncate text-[12px] text-zinc-400">
                {suffix}
              </span>
            )}
            {!adds && value !== "" && (
              <button
                type="button"
                aria-label={`Clear ${label.toLowerCase()}`}
                title="Clear"
                // Kept from taking the keyboard away from the field first.
                onPointerDown={(event) => event.preventDefault()}
                onClick={() => {
                  setText("");
                  onCommit("");
                  setOpen(true);
                  keepFocus(0);
                }}
                className={`grid size-6 shrink-0 place-items-center rounded-md text-zinc-400 hover:bg-zinc-200 hover:text-zinc-700 ${FOCUS}`}
              >
                <XIcon className="size-3" />
              </button>
            )}
          </span>
        )}
      </div>
      {problem && (
        <p
          data-testid="path-problem"
          className="px-1 text-[12px] text-pretty text-zinc-500"
        >
          {wrong && (
            <>
              <span className="break-all text-zinc-700">
                {wrong.before}
                <span className="underline decoration-amber-500 decoration-wavy underline-offset-2">
                  {wrong.at}
                </span>
                {wrong.after}
              </span>
              <br />
            </>
          )}
          {problem.message}
        </p>
      )}
      {list}
    </div>
  );
}

/** The suggestions under the field, over the page so a panel's edge does not cut them. */
function Suggestions({
  id,
  rows,
  highlighted,
  anchor,
  inline,
  onTake,
  onHover,
}: {
  id: string;
  rows: readonly Row[];
  highlighted: number;
  anchor: HTMLElement | null;
  inline: boolean;
  onTake: (index: number) => void;
  onHover: (index: number) => void;
}) {
  const [place, setPlace] = useState<{
    left: number;
    top: number;
    width: number;
    up: boolean;
  } | null>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const measure = useCallback(() => {
    if (!anchor || inline) return;
    const box = anchor.getBoundingClientRect();
    const below = window.innerHeight - box.bottom;
    const up = below < 180 && box.top > below;
    // As wide as the field, or wide enough to read a path and its type, within the window.
    const width = Math.min(Math.max(box.width, 320), window.innerWidth - 16);
    setPlace({
      left: Math.max(8, Math.min(box.left, window.innerWidth - width - 8)),
      top: up ? box.top - 4 : box.bottom + 4,
      width,
      up,
    });
  }, [anchor, inline]);

  useLayoutEffect(() => {
    measure();
    if (inline) return;
    window.addEventListener("resize", measure);
    window.addEventListener("scroll", measure, true);
    return () => {
      window.removeEventListener("resize", measure);
      window.removeEventListener("scroll", measure, true);
    };
  }, [measure, inline]);

  // The highlighted row stays in view as the arrows move it.
  useEffect(() => {
    listRef.current
      ?.querySelector(`[data-index="${highlighted}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [highlighted]);

  const body: ReactNode = (
    <div
      ref={listRef}
      id={id}
      role="listbox"
      aria-label="Suggestions"
      className={clsx(
        "z-[60] max-h-56 overflow-y-auto overscroll-contain rounded-2xl bg-white p-1 text-[13px] tracking-tight",
        FLOATING,
        inline ? "absolute top-9 right-0 left-0" : "fixed",
      )}
      style={
        inline || !place
          ? undefined
          : {
              left: place.left,
              width: place.width,
              ...(place.up
                ? { bottom: window.innerHeight - place.top }
                : { top: place.top }),
            }
      }
    >
      {rows.map((row, index) => (
        <div
          key={`${row.label}\u0000${row.detail}`}
          id={`${id}-${index}`}
          data-index={index}
          role="option"
          // The field keeps the keyboard; the options follow its active descendant.
          tabIndex={-1}
          aria-selected={index === highlighted}
          aria-disabled={!row.usable}
          data-testid="path-suggestion"
          data-highlighted={index === highlighted ? "" : undefined}
          // Taken before the field loses focus to the click.
          onPointerDown={(event) => {
            event.preventDefault();
            if (row.usable) onTake(index);
          }}
          onPointerMove={() => {
            if (row.usable && index !== highlighted) onHover(index);
          }}
          className={clsx(
            "flex min-h-8 cursor-default items-baseline gap-2 rounded-xl px-2.5 py-1.5",
            index === highlighted && "bg-zinc-100",
            !row.usable && "text-zinc-400",
          )}
        >
          <span
            className={clsx(
              "max-w-[75%] shrink-0 truncate",
              row.usable ? "text-zinc-900" : "text-zinc-400",
            )}
          >
            {row.label}
          </span>
          <span className="min-w-0 flex-1 truncate text-right text-[12px] text-zinc-400">
            {row.detail}
          </span>
        </div>
      ))}
    </div>
  );
  if (inline) return body;
  if (!place || typeof document === "undefined") return null;
  return createPortal(body, document.body);
}

// ── An empty panel's first step ─────────────────────────────────────────────────────

/** When the person last pressed a key or the pointer, to tell a panel they just added. */
let lastActed = Number.NEGATIVE_INFINITY;
if (typeof window !== "undefined") {
  const note = () => {
    lastActed = performance.now();
  };
  window.addEventListener("pointerdown", note, true);
  window.addEventListener("keydown", note, true);
}

/**
 * Whether a panel shown now was brought by the person just now (added, dropped, an
 * undo) rather than by opening the page, so its field may take the keyboard.
 */
function justBrought(): boolean {
  if (performance.now() - lastActed > 3000) return false;
  const active = document.activeElement;
  return !active?.closest("input, textarea, [contenteditable=true]");
}

/**
 * What an empty panel shows: one line on what it needs, the field to type it in, and a
 * few paths or topics it could show, each one click. The field takes the keyboard when
 * the panel was just added, so typing and Enter, or one click, is the whole first step.
 */
export function PathStart({
  words,
  wants,
  ask: given = null,
  data,
  topics,
  choices,
  newWords,
  onCommit,
  placeholder,
  most = 5,
  testId = "path-start",
  stepTestId = "path-step",
}: {
  /** One line on what the panel needs, such as `Plot a number from a message`. */
  words: string;
  wants: Wants;
  ask?: PathAsk | null;
  /** A panel's own data, to check paths through when `ask` is not given. */
  data?: { ask: (processor: string, body: unknown) => Promise<unknown> };
  /** The source's topics, to suggest from. */
  topics: readonly { name: string; schemaName: string }[];
  /** For `topic`: what may be chosen, when not every topic. */
  choices?: readonly Choice[];
  newWords?: string;
  onCommit: (value: string) => void;
  placeholder?: string;
  most?: number;
  testId?: string;
  stepTestId?: string;
}) {
  const [steps, setSteps] = useState<string[]>([]);
  const [focus] = useState(justBrought);
  const ask = useMemo(
    () => given ?? (data && wants !== "topic" ? askThroughPanel(data) : null),
    [given, data, wants],
  );
  const offered = useMemo(
    () => choices ?? topicChoices(topics),
    [choices, topics],
  );

  useEffect(() => {
    let live = true;
    const from =
      wants === "topic"
        ? offered.map((c) => ({ name: c.text, schemaName: c.detail }))
        : topics;
    firstSteps(ask, from, wants, most).then((found) => {
      if (live) setSteps(found);
    });
    return () => {
      live = false;
    };
  }, [ask, offered, topics, wants, most]);

  return (
    <div
      data-testid={testId}
      // Centred with margins rather than justify, so a panel too short still scrolls to its top.
      className="@container flex size-full min-h-0 overflow-y-auto"
    >
      <div className="m-auto flex w-full max-w-md flex-col items-center gap-3 px-4 py-4 text-center">
        <p className="text-[13px] text-pretty text-zinc-500 @max-3xs:hidden">
          {offered.length === 0 && topics.length === 0
            ? "The source has no topics yet."
            : words}
        </p>
        <div className="w-full max-w-sm text-left">
          <PathField
            value=""
            wants={wants}
            ask={ask}
            choices={wants === "topic" ? offered : undefined}
            newWords={newWords}
            onCommit={(next) => {
              if (next !== "") onCommit(next);
            }}
            adds
            autoFocus={focus}
            panelFocus
            placeholder={placeholder}
          />
        </div>
        {steps.length > 0 && (
          <div className="flex max-w-full flex-wrap justify-center gap-1.5">
            {steps.map((step, index) => (
              <button
                key={step}
                type="button"
                data-testid={stepTestId}
                onClick={() => onCommit(step)}
                className={clsx(
                  `${PILL_BUTTON} max-w-full bg-zinc-100 px-3 text-zinc-700 hover:bg-zinc-200 ${FOCUS}`,
                  // A narrow panel shows the first few, not a wall of them.
                  index >= 3 && "@max-xs:hidden",
                )}
              >
                <span className="truncate">{step}</span>
              </button>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
