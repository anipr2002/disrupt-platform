"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useId, useState } from "react";
import type { Plot, ValueRange } from "@/lib/workbench/layout";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import {
  ArrowDown1Icon,
  ArrowUp1Icon,
  Filter2Icon,
  XIcon,
} from "../icons/bulk.generated";
import { FLOATING, FOCUS, ICON_BUTTON, NUMBER, PRESS } from "../ui/styles";

interface Props {
  plot: Plot;
  /** Position among the plots, starting at 0, and how many there are. */
  index: number;
  count: number;
  active: boolean;
  /** Signal names the engine does not have right now. */
  missing: ReadonlySet<string>;
  /** Hands over the element the traces are drawn behind, or null when it goes away. */
  bodyRef: (element: HTMLDivElement | null) => void;
  /** Hands over the element the value axis labels are written into. */
  axisRef: (element: HTMLDivElement | null) => void;
  onActivate: () => void;
  onRemoveSignal: (name: string) => void;
  onRange: (range: ValueRange) => void;
  onMove: (by: -1 | 1) => void;
  onRemove: () => void;
}

/**
 * One plot: a line naming its signals, and the area its traces are drawn behind.
 *
 * The traces themselves are not here. One canvas sits behind every plot, and this
 * component only reserves the space and labels it.
 */
export function PlotCard({
  plot,
  index,
  count,
  active,
  missing,
  bodyRef,
  axisRef,
  onActivate,
  onRemoveSignal,
  onRange,
  onMove,
  onRemove,
}: Props) {
  return (
    <article
      data-testid="plot"
      data-active={active}
      aria-label={`Plot ${index + 1}`}
      className="group/plot relative"
    >
      <header className="flex min-h-9 items-center gap-3 bg-white pr-4 pl-6">
        <span
          aria-hidden
          className={clsx(
            "absolute top-2.5 left-2.5 h-4 w-0.5 rounded-full",
            active ? "bg-indigo-400" : "bg-transparent",
          )}
        />
        {plot.signals.length === 0 ? (
          <p className="text-[13px] text-zinc-400">
            Pick a signal from the list
          </p>
        ) : (
          <ul className="flex flex-wrap items-center gap-x-4 gap-y-0.5">
            {plot.signals.map((signal) => (
              <li
                key={signal.name}
                className="group/signal flex items-center gap-1.5 text-[13px] text-zinc-500"
              >
                <span
                  aria-hidden
                  className="size-2 rounded-full"
                  style={{ backgroundColor: SERIES_COLORS[signal.slot] }}
                />
                <span data-testid="plot-signal">{signal.name}</span>
                {missing.has(signal.name) ? (
                  <span className="text-zinc-400">not available</span>
                ) : (
                  // Written by the trace panel's loop, not by React: it changes as
                  // the pointer moves and as data arrives.
                  <span
                    data-testid="plot-readout"
                    data-signal={signal.name}
                    className={`text-xs whitespace-nowrap text-zinc-900 ${NUMBER}`}
                  />
                )}
                <button
                  type="button"
                  aria-label={`Remove ${signal.name} from this plot`}
                  onClick={() => onRemoveSignal(signal.name)}
                  className={`relative grid size-4 place-items-center rounded text-zinc-300 opacity-0 after:absolute after:-inset-x-1 after:-inset-y-3 hover:bg-zinc-100 hover:text-zinc-600 focus-visible:opacity-100 group-hover/signal:opacity-100 ${PRESS} ${FOCUS}`}
                >
                  <XIcon className="size-3" />
                </button>
              </li>
            ))}
          </ul>
        )}

        <div
          className={clsx(
            "ml-auto flex items-center gap-1 transition-opacity duration-150 ease-out focus-within:opacity-100 group-hover/plot:opacity-100",
            active ? "opacity-100" : "opacity-0",
          )}
        >
          <RangeControl range={plot.range} onRange={onRange} />
          <button
            type="button"
            aria-label="Move plot up"
            disabled={index === 0}
            onClick={() => onMove(-1)}
            className={ICON_BUTTON}
          >
            <ArrowUp1Icon className="size-4" />
          </button>
          <button
            type="button"
            aria-label="Move plot down"
            disabled={index === count - 1}
            onClick={() => onMove(1)}
            className={ICON_BUTTON}
          >
            <ArrowDown1Icon className="size-4" />
          </button>
          <button
            type="button"
            aria-label="Remove plot"
            onClick={onRemove}
            className={ICON_BUTTON}
          >
            <XIcon className="size-4" />
          </button>
        </div>
      </header>

      {/* biome-ignore lint/a11y/noStaticElementInteractions: clicking anywhere on a plot selects it; the same is reachable by keyboard through the signal list and the plot's own buttons */}
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: see above */}
      <div
        ref={bodyRef}
        data-testid="plot-body"
        onClick={onActivate}
        className="relative h-30"
      >
        <div
          ref={axisRef}
          data-testid="value-axis"
          className="pointer-events-none absolute inset-y-0 left-6 text-[11px] tabular-nums text-zinc-400"
        />
      </div>
    </article>
  );
}

const FIELD =
  "h-8 w-full rounded-lg bg-zinc-100 px-2.5 text-[13px] tabular-nums text-zinc-900 outline-none focus-visible:ring-2 focus-visible:ring-indigo-300";

/** The button that says how a plot's value range is chosen, and the form to change it. */
function RangeControl({
  range,
  onRange,
}: {
  range: ValueRange;
  onRange: (range: ValueRange) => void;
}) {
  const [open, setOpen] = useState(false);
  const [lo, setLo] = useState("");
  const [hi, setHi] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const loId = useId();
  const hiId = useId();

  const show = (next: boolean) => {
    if (next) {
      // Start from the current limits each time the form is opened.
      setLo(range.mode === "manual" ? String(range.lo) : "");
      setHi(range.mode === "manual" ? String(range.hi) : "");
      setProblem(null);
    }
    setOpen(next);
  };

  const apply = () => {
    const [low, high] = [Number(lo), Number(hi)];
    if (lo.trim() === "" || hi.trim() === "" || !Number.isFinite(low + high)) {
      setProblem("Enter a number for both values");
    } else if (high <= low) {
      setProblem("The highest value must be above the lowest");
    } else {
      onRange({ mode: "manual", lo: low, hi: high });
      setOpen(false);
    }
  };

  return (
    <Popover.Root open={open} onOpenChange={show}>
      <Popover.Trigger aria-label="Value range" className={ICON_BUTTON}>
        <Filter2Icon className="size-4" />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner side="bottom" align="end" sideOffset={6}>
          {/* Radius 20: the fields inside have radius 8 and sit 12 from the edge. */}
          <Popover.Popup
            className={`w-56 origin-(--transform-origin) rounded-[20px] bg-white p-3 text-[13px] tracking-tight text-zinc-900 outline-none transition-[opacity,scale] duration-150 ease-out data-ending-style:scale-95 data-ending-style:opacity-0 data-starting-style:scale-95 data-starting-style:opacity-0 motion-reduce:transition-none ${FLOATING}`}
          >
            <Popover.Title className="mb-2 font-semibold tracking-tighter">
              Value range
            </Popover.Title>
            <form
              className="grid gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                apply();
              }}
            >
              <label htmlFor={hiId} className="grid gap-1 text-zinc-500">
                Highest value
                <input
                  id={hiId}
                  inputMode="decimal"
                  value={hi}
                  onChange={(event) => setHi(event.target.value)}
                  className={FIELD}
                />
              </label>
              <label htmlFor={loId} className="grid gap-1 text-zinc-500">
                Lowest value
                <input
                  id={loId}
                  inputMode="decimal"
                  value={lo}
                  onChange={(event) => setLo(event.target.value)}
                  className={FIELD}
                />
              </label>
              {problem && (
                <p role="alert" className="text-xs text-red-600">
                  {problem}
                </p>
              )}
              <div className="mt-1 flex gap-2">
                <button
                  type="button"
                  onClick={() => {
                    onRange({ mode: "auto" });
                    setOpen(false);
                  }}
                  className={`h-8 flex-1 rounded-full bg-zinc-100 text-zinc-700 hover:bg-zinc-200 ${PRESS} ${FOCUS}`}
                >
                  Automatic
                </button>
                <button
                  type="submit"
                  className={`h-8 flex-1 rounded-full bg-zinc-900 text-white hover:bg-zinc-700 ${PRESS} ${FOCUS}`}
                >
                  Apply
                </button>
              </div>
            </form>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
