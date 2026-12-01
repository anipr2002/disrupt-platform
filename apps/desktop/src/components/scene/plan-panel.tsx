"use client";

import { clsx } from "clsx";
import { type FormEvent, useState, useSyncExternalStore } from "react";
import { MorphLabel } from "@/components/ui/morph-label";
import type { DataLink } from "@/lib/datalink/client";
import type { FrameSystem, PlacedScene } from "@/lib/scene/frame-system";
import { moveLimits, speedText } from "@/lib/scene/move-limit";
import {
  armsOf,
  FINE,
  GOAL_FIELDS,
  type GoalFields,
  goalFields,
  goalFromFields,
  JOINT_WIDTH,
  jointsAt,
  jointText,
  lastPosition,
  type Plan,
  plannedHow,
  scrubKey,
  stepWords,
  touchingLine,
  travelText,
  uncheckedLine,
} from "@/lib/scene/plan";
import { type PlanPreview, planPreview } from "@/lib/scene/plan-preview";
import { planRuns } from "@/lib/scene/plan-run";
import { fixed } from "@/lib/scene/pose-text";
import { whoLine } from "@/lib/scene/recorded-plans";
import { errorSentence } from "@/lib/workbench/sentence";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../ui/select";
import { FLOATING, FOCUS, NUMBER, PILL_BUTTON, PRESS } from "../ui/styles";

const none = () => null;
const zero = () => 0;

/**
 * "Plan a move", at the top left of the Scene, and the goal typed as numbers in the
 * world's frame once it is summoned. Not offered for a recording, whose machine cannot
 * be planned for, nor for a machine with no arm.
 */
export function PlanStart({
  link,
  system,
  placedRef,
  playback,
  readOnly = [],
}: {
  link: DataLink;
  system: FrameSystem;
  /** Arms whose drivers refuse every move, which are not offered. */
  readOnly?: readonly string[];
  /** The scene as it stands now, to start a goal from where the arm's end is. */
  placedRef: React.RefObject<PlacedScene | null>;
  playback: boolean;
}) {
  const arms = armsOf(system, readOnly);
  const [planning, setPlanning] = useState(false);
  if (playback || arms.length === 0) return null;
  return (
    <div className="absolute top-16 left-3 flex w-[20rem] max-w-[calc(100%-2rem)] flex-col items-start">
      {planning ? (
        <GoalForm
          link={link}
          arms={arms}
          placedRef={placedRef}
          onDone={() => setPlanning(false)}
        />
      ) : (
        <button
          type="button"
          data-testid="plan-a-move"
          onClick={() => setPlanning(true)}
          className={`bg-white/90 px-3 text-zinc-600 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`}
        >
          Plan a move
        </button>
      )}
    </div>
  );
}

/**
 * The plan shown in the Scene, as numbers, kept small at the bottom of the view so the
 * arm stays in sight: where it goes, how far the end moves, what the planner does not
 * keep the arm from, and each joint at the point shown and over the whole move. Keys
 * step along it. An agent's plan is allowed or refused in its request; the operator's
 * own is run from here. A recording's plan, from `store`, is only looked at: it says
 * what had become of it by the moment shown, and offers nothing to run.
 */
export function PlanShown({
  link,
  store = planPreview,
  machine = null,
  paced = [],
}: {
  link: DataLink;
  store?: PlanPreview;
  /** The machine the operator's own plan runs on, by its address; null for none. */
  machine?: string | null;
  /** Arms this app sends small steps, since their drivers ignore the speed limit. */
  paced?: readonly string[];
}) {
  const preview = useSyncExternalStore(
    store.subscribe,
    () => store.current(),
    none,
  );
  const at = useSyncExternalStore(store.subscribe, () => store.at(), zero);
  if (!preview) return null;
  return (
    <PlanCard
      key={preview.plan.plan}
      link={link}
      store={store}
      plan={preview.plan}
      agent={preview.agent}
      recorded={preview.recorded ?? null}
      at={at}
      machine={machine}
      paced={paced.includes(preview.plan.component)}
    />
  );
}

/** The goal of a move, typed as numbers in the world's frame. */
function GoalForm({
  link,
  arms,
  placedRef,
  onDone,
}: {
  link: DataLink;
  arms: string[];
  placedRef: React.RefObject<PlacedScene | null>;
  onDone: () => void;
}) {
  const [arm, setArm] = useState(arms[0] ?? "");
  const startFrom = (name: string): GoalFields => {
    const end = placedRef.current?.frames.find((f) => f.name === name)?.world;
    return end
      ? goalFields(end)
      : { x: "", y: "", z: "", o_x: "0", o_y: "0", o_z: "1", theta: "0" };
  };
  const [fields, setFields] = useState<GoalFields>(() => startFrom(arm));
  const [problem, setProblem] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const goal = goalFromFields(fields, "world");
    if (typeof goal === "string") {
      setProblem(`${goal}.`);
      return;
    }
    setAsking(true);
    setProblem(null);
    link
      .plan(arm, goal)
      .then((plan) => {
        planPreview.setOwn({ plan, agent: null, call: null });
        onDone();
      })
      .catch((error: unknown) => setProblem(errorSentence(error)))
      .finally(() => setAsking(false));
  };

  return (
    <form
      data-testid="plan-form"
      onSubmit={submit}
      onKeyDown={(event) => {
        if (event.key === "Escape") onDone();
      }}
      className={`flex w-full flex-col gap-2 rounded-2xl bg-white p-3 text-[13px] ${FLOATING}`}
    >
      <div className="flex items-baseline gap-2">
        <h2 className="font-semibold tracking-tighter text-zinc-900">
          Move the end of
        </h2>
        {arms.length > 1 ? (
          <Select
            value={arm}
            onValueChange={(next) => {
              if (!next) return;
              setArm(next);
              setFields(startFrom(next));
            }}
          >
            <SelectTrigger aria-label="Arm" variant="inline">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {arms.map((name) => (
                <SelectItem key={name} value={name}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        ) : (
          <span className="font-semibold tracking-tighter text-zinc-900">
            {arm}
          </span>
        )}
        <span className="text-zinc-500">to, in world</span>
      </div>
      <div className="grid grid-cols-[auto_1fr_auto] items-center gap-x-2 gap-y-1">
        {GOAL_FIELDS.map(({ name, unit }, i) => (
          <div key={name} className="contents">
            <label htmlFor={`goal-${name}`} className="text-zinc-500">
              {name}
            </label>
            <input
              id={`goal-${name}`}
              // The first field takes the keyboard as the form opens.
              // biome-ignore lint/a11y/noAutofocus: the form was summoned to type into
              autoFocus={i === 0}
              inputMode="decimal"
              autoComplete="off"
              spellCheck={false}
              value={fields[name]}
              onChange={(event) =>
                setFields((now) => ({ ...now, [name]: event.target.value }))
              }
              className={`h-7 rounded-lg bg-zinc-100 px-2.5 text-right text-zinc-900 tabular-nums ${NUMBER} ${FOCUS}`}
            />
            <span className="w-6 text-zinc-400">{unit}</span>
          </div>
        ))}
      </div>
      <p className="text-xs text-pretty text-zinc-500">
        Planned around every part with a shape and every obstacle the machine
        reports. Nothing moves until you run it.
      </p>
      {problem && (
        <p
          data-testid="plan-problem"
          className="text-xs text-pretty text-zinc-700"
        >
          {problem}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={onDone}
          className={`bg-zinc-100 px-3.5 text-zinc-700 hover:bg-zinc-200 ${PILL_BUTTON}`}
        >
          Cancel
        </button>
        <button
          type="submit"
          disabled={asking}
          className={`bg-zinc-900 px-3.5 font-medium text-white hover:bg-zinc-700 disabled:opacity-40 ${PILL_BUTTON}`}
        >
          <MorphLabel>{asking ? "Planning" : "Plan"}</MorphLabel>
        </button>
      </div>
    </form>
  );
}

/** A time of day as the scene writes one, to split out of a sentence. */
const CLOCK = /(\d{2}:\d{2}:\d{2}\.\d{3})/;

/** A number someone reads, in the mono face, keeping its width as it changes. */
function Num({ children, width }: { children: string; width?: number }) {
  return (
    <span
      className={`text-zinc-900 tabular-nums ${NUMBER}`}
      style={width ? { minWidth: `${width}ch`, display: "inline-block" } : {}}
    >
      {children}
    </span>
  );
}

function PlanCard({
  link,
  store,
  plan,
  agent,
  recorded,
  at,
  machine,
  paced,
}: {
  link: DataLink;
  store: PlanPreview;
  plan: Plan;
  /** Whether this app sends the arm small steps, its driver ignoring the limit. */
  paced: boolean;
  agent: string | null;
  /** What had become of a recorded plan by the moment shown; null for a live one. */
  recorded: string | null;
  at: number;
  machine: string | null;
}) {
  // Shared with the Scene's Enter key, so both are the same run.
  const run = useSyncExternalStore(planRuns.subscribe, planRuns.current, none);
  const confirming = useSyncExternalStore(
    planRuns.subscribe,
    planRuns.confirming,
    none,
  );
  const { limit } = useSyncExternalStore(
    moveLimits.subscribe,
    moveLimits.current,
    moveLimits.current,
  );
  const own = !agent && recorded === null;
  const asking =
    confirming?.plan === plan.plan && confirming.machine === machine;
  const speed = limit ? speedText(limit.speedDegS) : null;
  const running = run?.plan === plan.plan && run.running;
  const outcome = run?.plan === plan.plan ? run.outcome : null;
  const joints = jointsAt(plan, at);
  const last = lastPosition(plan);
  const touching = touchingLine(plan);
  const unchecked = uncheckedLine(plan);
  const { x, y, z } = plan.goal.pose;

  const runIt = () => {
    if (machine === null) return;
    // The first run on this machine only asks; pressed again, it runs.
    const at = limit?.speedDegS;
    void planRuns.request(plan.plan, machine, () =>
      link.runPlan(plan.plan, at),
    );
  };

  const along = (event: React.PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const fraction = (event.clientX - box.left) / Math.max(box.width, 1);
    store.moveTo(Math.round((fraction * last) / FINE) * FINE);
  };
  const across = (n: number) =>
    `calc(0.375rem + (100% - 0.75rem) * ${last === 0 ? 0 : n / last})`;

  return (
    <section
      aria-label={`${recorded === null ? "Plan" : "Recorded plan"} ${plan.plan}`}
      data-testid="plan-panel"
      data-plan={plan.plan}
      data-recorded={recorded !== null}
      className={`flex w-[27rem] max-w-full flex-col gap-1.5 rounded-2xl bg-white/95 px-3 py-2.5 text-[13px] ${FLOATING}`}
    >
      <div className="flex items-center gap-2">
        <h2 className="font-semibold tracking-tighter text-zinc-900">
          {recorded === null ? "Plan" : "Recorded plan"} {plan.plan}
        </h2>
        <span className="min-w-0 flex-1 truncate text-zinc-500">
          {plan.component}
          {recorded !== null
            ? whoLine(plan) && `, ${whoLine(plan)}`
            : agent
              ? `, asked by ${agent}`
              : ""}
        </span>
        {own && machine !== null && (
          <>
            <button
              type="button"
              onClick={() => {
                planRuns.cancel();
                planPreview.setOwn(null);
              }}
              className={`px-2 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 ${PILL_BUTTON}`}
            >
              Discard
            </button>
            <button
              type="button"
              data-testid="plan-run"
              disabled={running}
              onClick={runIt}
              className={clsx(
                "h-7 shrink-0 rounded-full bg-zinc-900 px-3 text-[13px] font-medium text-white hover:bg-zinc-700 disabled:opacity-40",
                PRESS,
                FOCUS,
              )}
            >
              <MorphLabel>
                {running
                  ? "Running"
                  : asking && speed
                    ? `Run at ${speed} °/s`
                    : `Run plan ${plan.plan}`}
              </MorphLabel>
            </button>
          </>
        )}
      </div>
      {recorded !== null && (
        <p data-testid="plan-recorded" className="text-pretty text-zinc-700">
          {/* Times of day are readings: set as numbers, the words between them not. */}
          {recorded.split(CLOCK).map((part, i) =>
            i % 2 === 1 ? (
              // biome-ignore lint/suspicious/noArrayIndexKey: a part is its place in the sentence
              <Num key={i}>{part}</Num>
            ) : (
              part
            ),
          )}
        </p>
      )}
      <p data-testid="plan-line" className="text-zinc-500">
        {plan.goal.part ? `${plan.goal.part} to` : "End to"}{" "}
        <Num>{fixed(x, 2)}</Num>, <Num>{fixed(y, 2)}</Num>,{" "}
        <Num>{fixed(z, 2)}</Num> mm in{" "}
        {plan.goal.frame ?? `${plan.component}'s base`}.{" "}
        <Num>{String(plan.steps.length)}</Num>{" "}
        {plan.steps.length === 1 ? "step" : "steps"}, {plan.goal.part ?? "end"}{" "}
        moves <Num>{fixed(plan.pathMm, 1)}</Num> mm, {plannedHow(plan)}{" "}
        <Num>{String(Math.round(plan.plannedMs))}</Num> ms.
        {plan.solved && (
          <span data-testid="plan-solved">
            {" "}
            The arm goes straight to them, checked against what it would touch
            on the way.
          </span>
        )}
        {own && machine !== null && speed && (
          <span data-testid="plan-limit">
            {" "}
            Runs at up to <Num>{speed}</Num> °/s a joint.
          </span>
        )}
      </p>
      {own && asking && (
        <p
          data-testid="plan-confirm"
          className="text-pretty text-zinc-700"
          title={
            paced
              ? "This arm's driver ignores speed limits, so Disrupt sends the plan as setpoints a fiftieth of a second apart, never further apart than the limit allows. Stop ends them before the next."
              : "The limit is sent to the arm's driver with the run. viam-server's own fake and simulated arms ignore it; check what your arm's driver does."
          }
        >
          First run on this machine since Disrupt opened: no joint will go
          faster than{" "}
          {speed ? (
            <>
              <Num>{speed}</Num> °/s
            </>
          ) : (
            "the machine's speed limit"
          )}
          {paced
            ? ": Disrupt sends it in small steps, as its driver ignores speed limits."
            : ", if the arm's driver honours it."}{" "}
          Run, or Enter, again to start.
        </p>
      )}
      {touching && (
        <p
          data-testid="plan-touching"
          className="flex gap-1.5 text-pretty text-red-700"
        >
          <span
            aria-hidden
            className="mt-[0.45rem] size-1.5 shrink-0 rounded-full bg-red-500"
          />
          {touching}
        </p>
      )}
      {unchecked && (
        <p className="text-xs text-pretty text-zinc-500">{unchecked}</p>
      )}

      {/* Where along the plan the arm is shown: the keys step along it. */}
      <div className="flex items-center gap-3">
        <div
          role="slider"
          tabIndex={0}
          aria-label="Point along the plan"
          aria-valuemin={0}
          aria-valuemax={last}
          aria-valuenow={at}
          aria-valuetext={stepWords(at, plan)}
          data-testid="plan-scrub"
          title="← → step, Shift for a twentieth, Home and End for either end"
          onKeyDown={(event) => {
            const next = scrubKey(event, at, plan);
            if (next === null) return;
            event.preventDefault();
            store.moveTo(next);
          }}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            along(event);
          }}
          onPointerMove={(event) => {
            if (event.currentTarget.hasPointerCapture(event.pointerId))
              along(event);
          }}
          className={clsx(
            // Takes presses from 40 pixels of height, though it looks 24.
            "relative h-6 flex-1 cursor-pointer touch-none rounded-full after:absolute after:inset-x-0 after:-inset-y-2",
            FOCUS,
          )}
        >
          <div className="absolute inset-x-1.5 top-1/2 h-px -translate-y-1/2 bg-zinc-200" />
          {plan.steps.map((step, i) => (
            <span
              key={`${i}-${step.length}`}
              aria-hidden
              className="absolute top-1/2 size-1.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-zinc-300"
              style={{ left: across(i) }}
            />
          ))}
          <span
            aria-hidden
            className="absolute top-1/2 size-3 -translate-x-1/2 -translate-y-1/2 rounded-full bg-indigo-500 shadow-[0_0_0_2px_white]"
            style={{ left: across(at) }}
          />
        </div>
        <p
          data-testid="plan-step"
          className="w-40 shrink-0 text-right text-xs text-zinc-500"
        >
          Shown at {stepWords(at, plan)}
        </p>
      </div>

      {/* A narrow scene scrolls the joints sideways rather than run them together. */}
      <div className="-mx-1 overflow-x-auto px-1">
        <table
          data-testid="plan-joints"
          className="w-full border-separate border-spacing-x-1 text-[11px]"
        >
          <thead>
            <tr className="text-zinc-400">
              <th className="w-10 pl-0 text-left font-normal">
                <span className="sr-only">Joint</span>
              </th>
              {joints.map((_, joint) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: a joint is its place in the arm
                <th key={joint} className="text-right font-normal">
                  joint{joint}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            <tr data-row="here">
              <th className="text-left font-normal text-zinc-500">here</th>
              {joints.map((value, joint) => (
                <td
                  // biome-ignore lint/suspicious/noArrayIndexKey: a joint is its place in the arm
                  key={joint}
                  data-joint={joint}
                  className="text-right"
                >
                  <Num width={JOINT_WIDTH}>
                    {jointText(value, plan.units[joint] ?? "deg")}
                  </Num>
                </td>
              ))}
            </tr>
            <tr data-row="moves">
              <th className="text-left font-normal text-zinc-500">moves</th>
              {joints.map((_, joint) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: a joint is its place in the arm
                <td key={joint} className="text-right">
                  <Num width={JOINT_WIDTH}>
                    {travelText(
                      plan.travel[joint] ?? 0,
                      plan.units[joint] ?? "deg",
                    )}
                  </Num>
                </td>
              ))}
            </tr>
          </tbody>
        </table>
      </div>

      {outcome && (
        <p
          data-testid="plan-outcome"
          className="text-xs text-pretty text-zinc-700"
        >
          {outcome}
        </p>
      )}
      {agent && (
        <p className="text-xs text-zinc-500">
          Allow or refuse it in {agent}'s request.
        </p>
      )}
    </section>
  );
}
