"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { type PathCheck, readPath, type WirePath } from "@/lib/live/bridge";
import { applySuggestion, keyAction, problemSpan } from "@/lib/live/path-input";
import { FLOATING, FOCUS } from "../ui/styles";

/**
 * Where a message path is typed for a plot, as `/odom.pose.pose.position.x`. Rust
 * checks it against the source's topics at each key and suggests what can come next:
 * topics, then fields, then functions. The checker's message says what is wrong while
 * it is wrong, with the part it is about underlined; Enter adds the path once it
 * reaches a single number.
 */
export function PathField({
  link,
  onAdd,
  full,
  autoFocus = false,
}: {
  link: DataLink;
  /** Adds the path typed, once it can be plotted. */
  onAdd: (path: string) => void;
  /** The plot shows as many paths as it can. */
  full: boolean;
  autoFocus?: boolean;
}) {
  const [text, setText] = useState("");
  const [check, setCheck] = useState<PathCheck | null>(null);
  const [highlighted, setHighlighted] = useState(-1);
  const [listShown, setListShown] = useState(true);
  // Suggestions show only while the field has the keyboard.
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const asked = useRef(0);

  useEffect(() => {
    const ask = ++asked.current;
    // Plot's processor checks paths; a field is not a panel, so it asks under its own name.
    link
      .sourceAsk("path-field", "plot", { check: text })
      .then(({ body }) => readPath(body as WirePath))
      .then((next) => {
        // Only the answer for the text as it is now.
        if (ask === asked.current) {
          setCheck(next);
          setHighlighted(-1);
        }
      })
      .catch(() => {});
  }, [link, text]);

  const suggestions = check?.suggestions ?? [];
  const shown = focused && listShown && suggestions.length > 0;
  const ok = text.trim() !== "" && check !== null && check.problem === null;
  const wrong =
    text.trim() === "" ? null : problemSpan(text, check?.problem ?? null);

  const take = (index: number) => {
    const suggestion = suggestions[Math.max(0, index)];
    if (!suggestion || !check) return;
    const next = applySuggestion(text, check.replace, suggestion);
    setText(next.text);
    setListShown(true);
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(next.cursor, next.cursor);
    });
  };

  const add = () => {
    if (!ok || full) return;
    onAdd(text.trim());
    setText("");
    // Added: what can come next is asked for again by typing.
    setListShown(false);
  };

  return (
    <div className="relative flex flex-col gap-1">
      <div className="flex gap-2">
        <input
          ref={input}
          data-testid="path-field"
          aria-label="Message path"
          placeholder="/topic.field.subfield"
          value={text}
          // biome-ignore lint/a11y/noAutofocus: opened to type a path into
          autoFocus={autoFocus}
          autoComplete="off"
          spellCheck={false}
          role="combobox"
          aria-expanded={shown}
          aria-controls="path-suggestions"
          aria-activedescendant={
            shown && highlighted >= 0
              ? `path-suggestion-${highlighted}`
              : undefined
          }
          onChange={(event) => {
            setText(event.target.value);
            setListShown(true);
          }}
          onFocus={() => setFocused(true)}
          onBlur={() => setFocused(false)}
          onKeyDown={(event) => {
            const action = keyAction(
              event.key,
              shown,
              suggestions.length,
              highlighted,
            );
            if (action.kind === "move") {
              event.preventDefault();
              setHighlighted(action.to);
            } else if (action.kind === "take") {
              event.preventDefault();
              take(highlighted);
            } else if (action.kind === "close") {
              event.preventDefault();
              event.stopPropagation();
              setListShown(false);
            } else if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
          className={`h-8 min-w-0 flex-1 rounded-lg bg-zinc-100 px-2.5 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
        <button
          type="button"
          data-testid="path-add"
          disabled={!ok || full}
          onClick={add}
          className={`h-8 shrink-0 rounded-full bg-zinc-100 px-3 text-[13px] text-zinc-700 hover:bg-zinc-200 disabled:opacity-40 ${FOCUS}`}
        >
          Add
        </button>
      </div>
      {wrong && check?.problem ? (
        <p
          data-testid="path-problem"
          className="px-1 text-[12px] text-zinc-500"
        >
          <span className="break-all text-zinc-700">
            {wrong.before}
            <span className="underline decoration-amber-500 decoration-wavy underline-offset-2">
              {wrong.at}
            </span>
            {wrong.after}
          </span>
          <br />
          {check.problem.message}
        </p>
      ) : (
        text.trim() !== "" &&
        check?.problem && (
          <p
            data-testid="path-problem"
            className="px-1 text-[12px] text-zinc-500"
          >
            {check.problem.message}
          </p>
        )
      )}
      {ok && check?.typeName && (
        <p className="px-1 text-[12px] text-zinc-400">{check.typeName}</p>
      )}
      {shown && (
        <div
          id="path-suggestions"
          role="listbox"
          aria-label="Suggestions"
          className={`absolute top-9 right-0 left-0 z-10 max-h-56 overflow-y-auto overscroll-contain rounded-2xl bg-white p-1 tracking-tight ${FLOATING}`}
        >
          {suggestions.map((suggestion, index) => (
            <div
              key={`${suggestion.text}\u0000${suggestion.detail}`}
              id={`path-suggestion-${index}`}
              role="option"
              // The field keeps the keyboard; the options follow its active descendant.
              tabIndex={-1}
              aria-selected={index === highlighted}
              data-testid="path-suggestion"
              // Taken before the field loses focus to the click.
              onPointerDown={(event) => {
                event.preventDefault();
                take(index);
              }}
              className={clsx(
                "flex min-h-8 cursor-default items-baseline gap-2 rounded-xl px-2.5 py-1.5 text-[13px] hover:bg-zinc-100",
                index === highlighted && "bg-zinc-100",
              )}
            >
              <span className="truncate text-zinc-900">{suggestion.text}</span>
              <span className="ml-auto shrink-0 truncate text-[12px] text-zinc-400">
                {suggestion.detail}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
