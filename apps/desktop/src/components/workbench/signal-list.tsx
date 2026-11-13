"use client";

import { useVirtualizer } from "@tanstack/react-virtual";
import { clsx } from "clsx";
import { useMemo, useRef, useState } from "react";
import type { SignalInfo } from "@/lib/datalink/client";
import type { Layout } from "@/lib/workbench/layout";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { searchSignals } from "@/lib/workbench/search";
import { MagnifierIcon } from "../icons/bulk.generated";
import { FOCUS } from "../ui/styles";

const ROW_HEIGHT = 32;

/** The list's element id, for the button that shows and hides it. */
export const SIGNAL_LIST_ID = "signal-list";

interface Props {
  signals: SignalInfo[];
  layout: Layout;
  /** Adds the signal to the active plot, or takes it out. */
  onToggle: (name: string) => void;
}

/**
 * Every signal the engine has, searchable. Clicking one adds it to the plot being
 * edited or takes it out again.
 *
 * Only the rows on screen exist in the page, so the list stays quick with thousands
 * of signals.
 */
export function SignalList({ signals, layout, onToggle }: Props) {
  const [query, setQuery] = useState("");
  const scroller = useRef<HTMLDivElement>(null);

  const names = useMemo(() => signals.map((s) => s.name), [signals]);
  const matches = useMemo(() => searchSignals(names, query), [names, query]);

  // Which colour each signal has in the active plot, and which signals are in any plot.
  const { slots, plotted } = useMemo(() => {
    const active = layout.plots.find((plot) => plot.id === layout.active);
    return {
      slots: new Map(active?.signals.map((s) => [s.name, s.slot])),
      plotted: new Set(
        layout.plots.flatMap((plot) => plot.signals.map((s) => s.name)),
      ),
    };
  }, [layout]);

  const rows = useVirtualizer({
    count: matches.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 12,
  });

  return (
    <aside
      id={SIGNAL_LIST_ID}
      className="flex h-full w-64 flex-col border-r border-zinc-100"
    >
      <div className="flex items-baseline gap-2 px-4 pt-3 pb-2">
        <h2 className="text-[13px] font-semibold tracking-tighter text-zinc-900">
          Signals
        </h2>
        <span
          data-testid="signal-count"
          className="text-xs tabular-nums text-zinc-400"
        >
          {signals.length}
        </span>
      </div>

      <label className="relative mx-3 mb-2 block">
        <MagnifierIcon className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-zinc-400" />
        <input
          type="search"
          aria-label="Search signals"
          placeholder="Search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          className={`h-8 w-full rounded-full bg-zinc-100 pr-3 pl-8 text-[13px] text-zinc-900 placeholder:text-zinc-400 ${FOCUS}`}
        />
      </label>

      {matches.length === 0 ? (
        <p className="px-4 py-2 text-[13px] text-zinc-500">
          No signal matches “{query.trim()}”
        </p>
      ) : (
        <div
          ref={scroller}
          className="min-h-0 flex-1 overflow-y-auto px-2 pb-2"
        >
          <div
            role="listbox"
            aria-label="Signals"
            aria-multiselectable
            className="relative"
            style={{ height: rows.getTotalSize() }}
          >
            {rows.getVirtualItems().map((row) => {
              const { name } = signals[matches[row.index]];
              const slot = slots.get(name);
              const selected = slot !== undefined;
              return (
                <div
                  key={name}
                  role="option"
                  aria-selected={selected}
                  tabIndex={0}
                  onClick={() => onToggle(name)}
                  onKeyDown={(event) => {
                    if (event.key !== "Enter" && event.key !== " ") return;
                    event.preventDefault();
                    onToggle(name);
                  }}
                  className={clsx(
                    "absolute inset-x-0 flex cursor-default items-center gap-2.5 rounded-lg px-2 text-[13px] select-none",
                    FOCUS,
                    selected
                      ? "bg-zinc-100 text-zinc-900"
                      : "text-zinc-600 hover:bg-zinc-50",
                  )}
                  style={{ height: ROW_HEIGHT, top: row.start }}
                >
                  <span
                    aria-hidden
                    className={clsx(
                      "size-2 shrink-0 rounded-full",
                      !selected &&
                        (plotted.has(name) ? "bg-zinc-400" : "bg-zinc-200"),
                    )}
                    style={
                      selected
                        ? { backgroundColor: SERIES_COLORS[slot] }
                        : undefined
                    }
                  />
                  <span className="truncate">{name}</span>
                </div>
              );
            })}
          </div>
        </div>
      )}
    </aside>
  );
}
