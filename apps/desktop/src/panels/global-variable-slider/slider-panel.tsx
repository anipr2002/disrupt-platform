"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { FOCUS, HAIRLINE, NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { useVariable } from "../variables";
import {
  boundsOf,
  decimalsOf,
  fractionOf,
  type SliderConfig,
  snapped,
} from "./slider";

/**
 * Foxglove's Variable Slider: one of the dashboard's variables set by dragging, by a
 * press along the track, or from the keyboard (arrows a step, Page Up and Down ten,
 * Home and End the ends). The variable changes as the slider moves, at most once a
 * frame, so every path that names it is read again while it is dragged.
 */
export default function SliderPanel({ context }: PanelProps<SliderConfig>) {
  const { config, setConfig, variables } = context;
  const name = config.globalVariableName.trim();
  // The name is renamed in place: typed here, kept on Enter or on leaving the field.
  const [typed, setTyped] = useState(config.globalVariableName);
  useEffect(
    () => setTyped(config.globalVariableName),
    [config.globalVariableName],
  );
  const rename = () => {
    const next = typed.trim().replace(/^\$/, "");
    if (next && next !== name)
      setConfig((now) => ({ ...now, globalVariableName: next }));
    else setTyped(config.globalVariableName);
  };
  const bounds = boundsOf(config);
  const held = useVariable(variables, name);
  const value = typeof held === "number" ? held : null;
  const decimals = Math.max(
    decimalsOf(bounds.step),
    value === null ? 0 : decimalsOf(value),
  );
  const width = Math.max(
    bounds.min.toFixed(decimals).length,
    bounds.max.toFixed(decimals).length,
  );

  const track = useRef<HTMLDivElement>(null);
  const pending = useRef<number | null>(null);
  // The value last asked for, until the variable shows it: keys pressed within one
  // frame step on from it rather than from the value shown, so no step is lost.
  const asked = useRef<number | null>(null);
  useEffect(() => {
    if (asked.current === value) asked.current = null;
  }, [value]);
  const frame = useRef(0);
  const set = (next: number) => {
    if (!name) return;
    pending.current = snapped(next, bounds);
    asked.current = pending.current;
    if (frame.current) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = 0;
      if (pending.current !== null) variables.set({ [name]: pending.current });
    });
  };
  const at = (clientX: number) => {
    const box = track.current?.getBoundingClientRect();
    if (!box || box.width === 0) return bounds.min;
    const fraction = Math.min(1, Math.max(0, (clientX - box.left) / box.width));
    return bounds.min + fraction * (bounds.max - bounds.min);
  };

  const fraction = value === null ? 0 : fractionOf(value, bounds);
  const percent = `${(fraction * 100).toFixed(3)}%`;

  if (!name) {
    return (
      <p className="px-3 py-2 text-[13px] text-zinc-500">
        Name the variable it sets in settings.
      </p>
    );
  }

  return (
    <div
      data-testid="variable-slider"
      className="flex size-full max-w-xl flex-col gap-3 px-3 pt-2 pb-3 text-[13px]"
    >
      <div className="flex items-baseline justify-between gap-3">
        <label className="-ml-1 flex min-w-0 items-baseline rounded-md px-1 text-zinc-500 hover:bg-zinc-50 focus-within:bg-zinc-100">
          <span className="text-zinc-400">$</span>
          <input
            aria-label="Variable name"
            data-testid="variable-slider-name"
            value={typed}
            spellCheck={false}
            title="Rename the variable: message paths read it as $name"
            onChange={(event) => setTyped(event.target.value)}
            onBlur={rename}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
              if (event.key === "Escape") {
                setTyped(config.globalVariableName);
                event.currentTarget.blur();
              }
            }}
            className="min-w-0 truncate bg-transparent text-zinc-700 outline-none"
            style={{ width: `${Math.max(4, typed.length + 1)}ch` }}
          />
        </label>
        <span
          data-testid="variable-slider-value"
          className={clsx(
            value === null
              ? "text-zinc-400"
              : `${NUMBER} text-2xl text-zinc-900 tabular-nums`,
          )}
          style={{ minWidth: `${width}ch`, textAlign: "right" }}
        >
          {value === null ? "not set" : value.toFixed(decimals)}
        </span>
      </div>
      <div
        ref={track}
        role="slider"
        tabIndex={0}
        aria-label={`$${name}`}
        aria-valuemin={bounds.min}
        aria-valuemax={bounds.max}
        aria-valuenow={value ?? undefined}
        aria-valuetext={value === null ? "not set" : value.toFixed(decimals)}
        onPointerDown={(event) => {
          if (event.button !== 0) return;
          event.currentTarget.setPointerCapture(event.pointerId);
          event.currentTarget.focus();
          set(at(event.clientX));
        }}
        onPointerMove={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId))
            set(at(event.clientX));
        }}
        onKeyDown={(event) => {
          const now = asked.current ?? value ?? bounds.min;
          const moves: Record<string, number> = {
            ArrowRight: now + bounds.step,
            ArrowUp: now + bounds.step,
            ArrowLeft: now - bounds.step,
            ArrowDown: now - bounds.step,
            PageUp: now + bounds.step * 10,
            PageDown: now - bounds.step * 10,
            Home: bounds.min,
            End: bounds.max,
          };
          if (!(event.key in moves)) return;
          event.preventDefault();
          set(moves[event.key]);
        }}
        className={clsx(
          "relative h-6 cursor-pointer touch-none rounded-full",
          FOCUS,
        )}
      >
        <div className="absolute inset-x-0 top-1/2 h-1 -translate-y-1/2 rounded-full bg-zinc-200" />
        <div
          className="absolute top-1/2 left-0 h-1 -translate-y-1/2 rounded-full bg-zinc-500"
          style={{ width: percent }}
        />
        <div
          className={clsx(
            "absolute top-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full bg-zinc-900 ring-2 ring-white",
            HAIRLINE,
            value === null && "bg-zinc-400",
          )}
          style={{ left: percent }}
        />
      </div>
      <div
        className={clsx(
          NUMBER,
          "flex justify-between text-[12px] text-zinc-400",
        )}
      >
        <span>{bounds.min.toFixed(decimals)}</span>
        <span>{bounds.max.toFixed(decimals)}</span>
      </div>
    </div>
  );
}
