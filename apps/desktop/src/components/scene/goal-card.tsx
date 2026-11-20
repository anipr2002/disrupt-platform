"use client";

import { useSyncExternalStore } from "react";
import type { GoalState } from "@/lib/scene/goal-planner";
import { type MoveTarget, movedFrame } from "@/lib/scene/move-goal";
import { GOAL_FIELDS, type GoalFields } from "@/lib/scene/plan";
import { planRuns } from "@/lib/scene/plan-run";
import { POSE_WIDTH } from "@/lib/scene/pose-text";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

const none = () => null;

interface Props {
  target: MoveTarget;
  /** Whether numbers are in the arm's base, rather than the world. */
  inBase: boolean;
  state: GoalState;
  /** Whether a goal is set, dragged or typed. */
  proposing: boolean;
  /** The goal's numbers, written in place by the drawing loop while not being typed in. */
  fieldsRef: React.Ref<HTMLDivElement>;
  /** A goal typed, once Enter is pressed in one of its numbers. */
  onTyped: (fields: GoalFields) => void;
  onPlan: () => void;
  onDrop: () => void;
}

/**
 * Move mode's part of the inspector: the goal for the arm's end, or the part on it, as
 * numbers that can be typed over, and what the planner made of it. The plan itself, and
 * its Run, are on the plan card at the bottom of the view, as for any plan.
 */
export function GoalCard({
  target,
  inBase,
  state,
  proposing,
  fieldsRef,
  onTyped,
  onPlan,
  onDrop,
}: Props) {
  const run = useSyncExternalStore(planRuns.subscribe, planRuns.current, none);
  const planned = state.kind === "planned" ? state.plan.plan : null;
  const running = run?.running && run.plan === planned;
  const set = proposing || state.kind !== "none";

  const typed = (event: React.KeyboardEvent<HTMLInputElement>) => {
    const box = event.currentTarget.closest<HTMLElement>("[data-goal-fields]");
    if (!box) return;
    if (event.key === "Escape") {
      // Back to the goal as it stands; the page's Escape is not wanted here.
      event.preventDefault();
      event.stopPropagation();
      delete box.dataset.editing;
      event.currentTarget.blur();
      return;
    }
    if (event.key !== "Enter") return;
    event.preventDefault();
    const fields = Object.fromEntries(
      GOAL_FIELDS.map(({ name }) => [
        name,
        box.querySelector<HTMLInputElement>(`input[data-value="${name}"]`)
          ?.value ?? "",
      ]),
    ) as GoalFields;
    delete box.dataset.editing;
    onTyped(fields);
  };

  return (
    <div
      data-testid="move-goal"
      data-state={state.kind}
      className="flex flex-col gap-1 pt-1"
    >
      <p className="flex items-baseline gap-2 text-xs text-zinc-500">
        <span className="min-w-0 flex-1 truncate">
          Goal for{" "}
          <span className="text-zinc-900">
            {target.part ?? `${target.arm}'s end`}
          </span>
          , in {inBase ? `${target.arm}'s base` : "the world"}
        </span>
        {set && (
          <button
            type="button"
            data-testid="move-goal-drop"
            onClick={onDrop}
            aria-keyshortcuts="Escape"
            title="Drop the goal (Escape)"
            className={`px-2 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`}
          >
            Drop
          </button>
        )}
      </p>
      <div
        ref={fieldsRef}
        data-goal-fields
        data-testid="move-goal-pose"
        data-moved={movedFrame(target)}
        className="grid grid-cols-[auto_1fr_auto] items-center gap-x-2 gap-y-0.5"
      >
        {GOAL_FIELDS.map(({ name, unit }) => (
          <div key={name} className="contents">
            <label htmlFor={`move-goal-${name}`} className="text-zinc-500">
              {name}
            </label>
            <input
              id={`move-goal-${name}`}
              data-value={name}
              inputMode="decimal"
              autoComplete="off"
              spellCheck={false}
              onInput={(event) => {
                const box =
                  event.currentTarget.closest<HTMLElement>(
                    "[data-goal-fields]",
                  );
                if (box) box.dataset.editing = "true";
              }}
              onKeyDown={typed}
              title="Type a number, then Enter to plan"
              className={`h-6 rounded-md bg-transparent px-1.5 text-right text-zinc-900 tabular-nums hover:bg-zinc-100 focus:bg-zinc-100 ${NUMBER} ${FOCUS}`}
              style={{ minWidth: `${POSE_WIDTH}ch` }}
            />
            <span className="w-6 text-zinc-500">{unit}</span>
          </div>
        ))}
      </div>
      <p
        data-testid="move-goal-said"
        className={`flex items-baseline gap-2 pt-1 text-xs text-pretty ${state.kind === "failed" ? "text-zinc-700" : "text-zinc-500"}`}
      >
        <span className="min-w-0 flex-1">
          {running
            ? `Running plan ${planned}.`
            : state.kind === "planning"
              ? "Planning…"
              : state.kind === "planned"
                ? `Plan ${state.plan.plan}, made in ${Math.round(state.answered - state.since)} ms. Enter runs it.`
                : state.kind === "failed"
                  ? state.problem
                  : proposing
                    ? "Enter plans it."
                    : "Drag a handle, or type a pose and press Enter, to set a goal."}
        </span>
        {proposing && (state.kind === "none" || state.kind === "failed") && (
          <button
            type="button"
            data-testid="move-goal-plan"
            onClick={onPlan}
            aria-keyshortcuts="Enter"
            title="Plan the move to the goal (Enter)"
            className={`bg-zinc-900 px-3 font-medium text-white hover:bg-zinc-700 ${PILL_BUTTON}`}
          >
            Plan
          </button>
        )}
      </p>
    </div>
  );
}
