"use client";

import { useEffect } from "react";
import { PathStart } from "@/components/live/path-field";
import { NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import { useValues, valueText } from "../gauge/values";
import { useResolvedPath } from "../variables";
import type { IndicatorConfig } from ".";
import { matchingRule, textOn } from "./rules";

/**
 * One value's state: the colour and label of the first rule its latest value meets, or
 * the fallback's, as a light beside the label or as the whole panel.
 */
export default function IndicatorPanel({
  context,
}: PanelProps<IndicatorConfig>) {
  const { config, setConfig, data } = context;
  const path = useResolvedPath(context.variables, config.path.trim());
  const { values, problem } = useValues(data, path ? [path] : [], 16);
  const found = values?.[0];
  const value = found?.found ? found.value : undefined;
  const rule = value === undefined ? null : matchingRule(value, config.rules);
  const colour = rule?.color ?? config.fallbackColor;
  const label = rule?.label ?? config.fallbackLabel;
  const shownProblem = problem ?? found?.problem ?? null;

  // Foxglove's first rule, "== true", always reads "False" on a number. While the rules
  // are still that default and the value turns out to be a number, they become "> 0",
  // which says something about it; any rule a person wrote is left alone.
  const numeric = typeof value === "number";
  const untouched =
    config.rules.length === 1 &&
    config.rules[0].operator === "==" &&
    config.rules[0].rawValue === "true" &&
    config.rules[0].label === "True" &&
    config.fallbackLabel === "False";
  useEffect(() => {
    if (!numeric || !untouched) return;
    setConfig((now) => ({
      ...now,
      fallbackLabel: "0 or below",
      rules: [
        { ...now.rules[0], operator: ">", rawValue: "0", label: "Above 0" },
      ],
    }));
  }, [numeric, untouched, setConfig]);

  if (!path) {
    return (
      <PathStart
        words="Show one value's state as a light."
        wants="value"
        data={data}
        topics={context.topics}
        onCommit={(next) =>
          context.setConfig((now) => ({ ...now, path: next }))
        }
      />
    );
  }

  const waiting = values === null || !found?.found;
  const background = config.style === "background" && !waiting;

  return (
    <div
      data-testid="indicator"
      data-label={waiting ? "" : label}
      className="flex size-full flex-col items-center justify-center gap-2 overflow-hidden p-3 text-[13px]"
      style={
        background ? { backgroundColor: colour, color: textOn(colour) } : {}
      }
    >
      <div className="flex items-center gap-3">
        {config.style === "bulb" && (
          <span
            aria-hidden
            className="size-8 shrink-0 rounded-full shadow-[inset_0_-2px_4px_rgba(0,0,0,0.15),0_0_0_1px_rgba(0,0,0,0.06)]"
            style={{ backgroundColor: waiting ? "#e4e4e7" : colour }}
          />
        )}
        <span
          className={
            background
              ? "text-2xl font-medium tracking-tighter"
              : "text-2xl font-medium tracking-tighter text-zinc-900"
          }
        >
          {waiting ? "" : label}
        </span>
      </div>
      <span
        className={background ? "text-xs opacity-75" : "text-xs text-zinc-400"}
      >
        {path}
        {!waiting && (
          <>
            {" = "}
            {/* Room for a long number, so the line does not shift as digits come and go. */}
            <span
              className={`${NUMBER} inline-block text-left ${typeof value === "number" ? "min-w-[20ch]" : ""}`}
            >
              {valueText(value)}
            </span>
          </>
        )}
      </span>
      {waiting && !shownProblem && (
        <span className="text-zinc-500">Waiting for a message</span>
      )}
      {shownProblem && (
        <p className="text-center text-pretty text-red-700">{shownProblem}</p>
      )}
    </div>
  );
}
