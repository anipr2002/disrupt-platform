"use client";

import { Popover } from "@base-ui/react/popover";
import { clsx } from "clsx";
import { useId, useState } from "react";
import type { Plot, ValueRange } from "@/lib/workbench/layout";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { ArrowDown1Icon } from "../icons/bulk/arrow-down-1";
import { ArrowUp1Icon } from "../icons/bulk/arrow-up-1";
import { Filter2Icon } from "../icons/bulk/filter-2";
import { XIcon } from "../icons/bulk/x";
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
  const available = plot.signals.filter((s) => !missing.has(s.name));
  const unavailable = plot.signals.filter((s) => missing.has(s.name));
  return (
    // Plots after the first are set apart by a hairline and space on both sides of it,
    // so one plot's traces never run into the next plot's names. A plot grows to share
    // the height there is, and never gets shorter than its body's least height.
    <article
      data-testid="plot"
      data-active={active}
      aria-label={`Plot ${index + 1}`}
      className={clsx(
        "group/plot relative flex flex-[1_0_auto] flex-col pb-4",
        index > 0 && "border-t border-zinc-100",
      )}
    >
      <header className="flex items-start gap-3 bg-white pt-3 pr-4 pb-1 pl-6">
        <span
          aria-hidden
          className={clsx(
            "absolute top-4 left-2.5 h-4 w-0.5 rounded-full",
            active ? "bg-indigo-400" : "bg-transparent",
          )}
        />
        {plot.signals.length === 0 ? (
          <p className="py-0.5 text-[13px] text-zinc-400">
            Pick a signal from the list
          </p>
        ) : (
          // A grid, not a wrapping row: with several rows of names, each reading sits
          // in the same place as the one above it.
          <ul className="grid min-w-0 flex-1 grid-cols-[repeat(auto-fill,minmax(21rem,24rem))] gap-x-6 gap-y-1">
            {available.map((signal) => (
              <li
                key={signal.name}
                className="group/signal grid min-w-0 grid-cols-[auto_minmax(0,1fr)_auto_auto] items-center gap-1.5 text-[13px] text-zinc-500"
              >
                <span
                  aria-hidden
                  className="size-2 rounded-full"
                  style={{ backgroundColor: SERIES_COLORS[signal.slot] }}
                />
                <span
                  data-testid="plot-signal"
                  title={signal.name}
                  className="truncate"
                >
                  {signal.name}
                </span>
                {/* Written by the trace panel's loop, not by React: it changes as the
                    pointer moves and as data arrives. */}
                <span
                  data-testid="plot-readout"
                  data-signal={signal.name}
                  className={`text-xs whitespace-nowrap text-zinc-900 ${NUMBER}`}
                />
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
            {unavailable.length > 0 && (
              // Signals a saved plot names that the engine does not have, such as
              // those of another machine: one quiet line, not one entry each.
              <li className="group/signal flex min-w-0 items-center gap-1.5 text-[13px] text-zinc-400">
                <span aria-hidden className="size-2 rounded-full bg-zinc-200" />
                <span
                  title={unavailable.map((signal) => signal.name).join("\n")}
                >
                  {unavailable.length} not available
                </span>
                <button
                  type="button"
                  aria-label={`Remove ${unavailable.length} unavailable signal${unavailable.length === 1 ? "" : "s"}`}
                  onClick={() => {
                    for (const signal of unavailable)
                      onRemoveSignal(signal.name);
                  }}
                  className={`relative grid size-4 place-items-center rounded text-zinc-300 opacity-0 after:absolute after:-inset-x-1 after:-inset-y-3 hover:bg-zinc-100 hover:text-zinc-600 focus-visible:opacity-100 group-hover/signal:opacity-100 ${PRESS} ${FOCUS}`}
                >
                  <XIcon className="size-3" />
                </button>
              </li>
            )}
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
        className="relative min-h-30 flex-1"
      >
        <div
          ref={axisRef}
          data-testid="value-axis"
          // A white halo, not a box, keeps a label readable where a trace crosses it.
          className="pointer-events-none absolute inset-y-0 left-6 text-[11px] tabular-nums text-zinc-400 [text-shadow:0_0_2px_#fff,0_0_4px_#fff,0_0_6px_#fff]"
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
