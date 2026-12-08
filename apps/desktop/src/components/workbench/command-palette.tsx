"use client";

import { Dialog } from "@base-ui/react/dialog";
import { clsx } from "clsx";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  arrange,
  GROUP_TITLES,
  isPaletteKey,
  moveHighlight,
  type PaletteItem,
  type PaletteState,
  paletteItems,
  shortcutWords,
} from "@/lib/workbench/command-palette";
import { MagnifierIcon } from "../icons/bulk/magnifier";
import { FLOATING, HAIRLINE, PILL_BUTTON } from "../ui/styles";

interface Props {
  /** What the app is doing, from which the items are made each time it opens. */
  state: PaletteState;
  /** Runs an item, once the palette has closed. */
  onRun: (item: PaletteItem) => void;
}

/**
 * Reaches anything in the app by typing: the machine's components, its signals, and
 * the app's actions. Opens with ⌘K or Ctrl+K, from anywhere, and with the button it
 * draws in the header.
 *
 * Opened from the keyboard many times a day, so nothing about it animates.
 */
export function CommandPalette({ state, onRun }: Props) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  // The item chosen, run once the palette has gone and given the keyboard back to
  // where it was. The item then decides where the keyboard goes: into a popover it
  // opens, or out of a panel it hides.
  const chosen = useRef<PaletteItem | null>(null);
  const listId = useId();
  const rowId = (index: number) => `${listId}-${index}`;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isPaletteKey(event, state.mac)) return;
      event.preventDefault();
      setOpen((shown) => !shown);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [state.mac]);

  // Each opening starts afresh.
  useEffect(() => {
    if (open) {
      setQuery("");
      setHighlight(0);
      chosen.current = null;
    }
  }, [open]);

  const sections = useMemo(
    () => (open ? arrange(paletteItems(state), query) : []),
    [open, state, query],
  );
  const rows = useMemo(
    () => sections.flatMap((section) => section.items),
    [sections],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: scrolls when the highlight moves, not when the rows' ids do
  useEffect(() => {
    document
      .getElementById(rowId(highlight))
      ?.scrollIntoView({ block: "nearest" });
  }, [highlight]);

  const run = (item: PaletteItem | undefined) => {
    if (!item) return;
    chosen.current = item;
    setOpen(false);
  };

  const shortcut = shortcutWords("K", state.mac);
  let index = 0;

  return (
    <Dialog.Root
      open={open}
      onOpenChange={setOpen}
      onOpenChangeComplete={(shown) => {
        const item = chosen.current;
        if (shown || !item) return;
        chosen.current = null;
        // The palette gives the keyboard back in a microtask; this runs after it.
        setTimeout(() => onRun(item), 0);
      }}
    >
      <Dialog.Trigger
        tabIndex={0}
        aria-keyshortcuts={state.mac ? "Meta+K" : "Control+K"}
        title={`Search or run (${shortcut})`}
        className={clsx(
          PILL_BUTTON,
          HAIRLINE,
          "gap-2 pr-1.5 pl-2.5 text-zinc-500 hover:text-zinc-900 data-popup-open:text-zinc-900",
        )}
      >
        <MagnifierIcon className="size-3.5" />
        {/* Only the icon and the keys in a narrow source bar (`live-page.tsx`). */}
        <span className="@max-[72rem]/bar:sr-only">Search or run</span>
        <kbd className="rounded-full bg-zinc-100 px-1.5 py-0.5 font-sans text-[11px] text-zinc-500">
          {shortcut}
        </kbd>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Popup
          aria-label="Search or run"
          className={`fixed top-[12vh] left-1/2 flex max-h-[min(30rem,76vh)] w-[34rem] max-w-[calc(100vw-2rem)] -translate-x-1/2 flex-col overflow-hidden rounded-[20px] bg-white text-[13px] tracking-tight text-zinc-900 outline-none ${FLOATING}`}
        >
          <Dialog.Title className="sr-only">Search or run</Dialog.Title>
          <label className="flex h-12 shrink-0 items-center gap-2.5 border-b border-zinc-100 px-4">
            <MagnifierIcon className="size-4 shrink-0 text-zinc-400" />
            <input
              role="combobox"
              aria-label="Search topics, panels and actions"
              aria-expanded
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={
                rows.length > 0 ? rowId(highlight) : undefined
              }
              placeholder="Search topics, panels and actions"
              autoComplete="off"
              spellCheck={false}
              value={query}
              onChange={(event) => {
                setQuery(event.target.value);
                setHighlight(0);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  if (event.nativeEvent.isComposing) return;
                  event.preventDefault();
                  run(rows[highlight]);
                  return;
                }
                const next = moveHighlight(highlight, rows.length, event.key);
                if (next === null) return;
                event.preventDefault();
                setHighlight(next);
              }}
              className="h-full min-w-0 flex-1 bg-transparent text-[14px] text-zinc-900 outline-none placeholder:text-zinc-400"
            />
          </label>

          {rows.length === 0 ? (
            <p className="px-4 py-3 text-zinc-500">
              Nothing matches “{query.trim()}”
            </p>
          ) : (
            <div
              id={listId}
              role="listbox"
              aria-label="Results"
              className="min-h-0 overflow-y-auto overscroll-contain p-2"
            >
              {sections.map((section) => {
                const headingId = `${listId}-${section.group ?? "found"}`;
                return (
                  // A fieldset is for form controls; a listbox's options group with a role.
                  // biome-ignore lint/a11y/useSemanticElements: see above
                  <div
                    key={section.group ?? "found"}
                    role="group"
                    aria-labelledby={section.group ? headingId : undefined}
                    className="not-first:mt-2"
                  >
                    {section.group && (
                      <h3
                        id={headingId}
                        className="flex h-7 items-center px-2.5 text-xs text-zinc-400"
                      >
                        {GROUP_TITLES[section.group]}
                      </h3>
                    )}
                    {section.items.map((item) => {
                      const at = index++;
                      return (
                        <Row
                          key={item.id}
                          id={rowId(at)}
                          item={item}
                          highlighted={at === highlight}
                          onPoint={() => {
                            if (at !== highlight) setHighlight(at);
                          }}
                          onRun={() => run(item)}
                        />
                      );
                    })}
                  </div>
                );
              })}
            </div>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function Row({
  id,
  item,
  highlighted,
  onPoint,
  onRun,
}: {
  id: string;
  item: PaletteItem;
  highlighted: boolean;
  onPoint: () => void;
  onRun: () => void;
}) {
  return (
    // The keyboard stays in the search field and reaches the rows through it, with
    // aria-activedescendant, so a row takes neither focus nor keys of its own.
    // biome-ignore lint/a11y/useFocusableInteractive: see above
    // biome-ignore lint/a11y/useKeyWithClickEvents: see above
    <div
      id={id}
      role="option"
      aria-selected={highlighted}
      data-command={item.command.kind}
      onPointerMove={onPoint}
      onClick={onRun}
      className={clsx(
        "flex h-8 cursor-default items-center gap-3 rounded-[12px] px-2.5 select-none",
        highlighted ? "bg-indigo-50 text-indigo-700" : "text-zinc-900",
      )}
    >
      <span className="min-w-0 truncate">
        {item.subject ? (
          <>
            <span className={highlighted ? "text-indigo-500" : "text-zinc-500"}>
              {item.verb}
            </span>{" "}
            {item.subject}
          </>
        ) : (
          item.verb
        )}
      </span>
      {item.detail && (
        <span
          className={clsx(
            "ml-auto min-w-0 shrink truncate",
            highlighted ? "text-indigo-400" : "text-zinc-400",
          )}
        >
          {item.detail}
        </span>
      )}
      {item.shortcut && (
        <kbd
          className={clsx(
            "shrink-0 rounded-full px-1.5 py-0.5 font-sans text-[11px]",
            !item.detail && "ml-auto",
            highlighted
              ? "bg-indigo-100 text-indigo-500"
              : "bg-zinc-100 text-zinc-500",
          )}
        >
          {item.shortcut}
        </kbd>
      )}
    </div>
  );
}
