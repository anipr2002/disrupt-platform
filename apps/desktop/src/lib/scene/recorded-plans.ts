/**
 * Plans in a recording played back: which one the Scene shows at the moment under the
 * cursor, and what it says had become of it by then.
 *
 * The Scene shows the newest plan made by that moment, with only what had happened to
 * it by then: not run, running, ran, refused by the check before running, stopped, or
 * failed. A plan made before the recording started is in it from when it was first
 * run. A recorded plan is only looked at; nothing offers to run it.
 */

import { type Plan, planFromWire, type WirePlan } from "./plan";

/** What happened to a run of a plan. */
export type RunState = "started" | "ran" | "refused" | "stopped" | "failed";

/** One thing that happened to a run of a recorded plan. */
export interface RecordedRun {
  /** When, nanoseconds since 1970. */
  tNs: bigint;
  /** Who ran it: `operator`, or an agent's name. */
  by: string;
  state: RunState;
  /** Why, for a run refused, stopped or failed. */
  reason: string | null;
}

/** A plan a recording holds, as it was shown, with what became of it. */
export interface RecordedPlan {
  plan: Plan;
  /** When the recording has it from: when it was made, or when it was first run. */
  recordedNs: bigint;
  /** Oldest first. */
  runs: RecordedRun[];
}

/** A recorded plan as the data link sends it. */
export interface WireRecordedPlan {
  plan: WirePlan;
  recorded_ns: string;
  runs: {
    t_ns: string;
    plan: number;
    by: string;
    state: RunState;
    reason: string | null;
  }[];
}

export function recordedPlanFromWire(wire: WireRecordedPlan): RecordedPlan {
  return {
    plan: planFromWire(wire.plan),
    recordedNs: BigInt(wire.recorded_ns),
    runs: wire.runs.map((run) => ({
      tNs: BigInt(run.t_ns),
      by: run.by,
      state: run.state,
      reason: run.reason,
    })),
  };
}

/**
 * The plan to show at `tNs`: the newest recorded by then, with only its runs by then.
 * Null before the first, or with no moment.
 */
export function planAt(
  plans: readonly RecordedPlan[],
  tNs: bigint | null,
): RecordedPlan | null {
  if (tNs === null) return null;
  let newest: RecordedPlan | null = null;
  for (const plan of plans) {
    if (
      plan.recordedNs <= tNs &&
      (!newest || plan.recordedNs >= newest.recordedNs)
    ) {
      newest = plan;
    }
  }
  if (!newest) return null;
  return { ...newest, runs: newest.runs.filter((run) => run.tNs <= tNs) };
}

const ENDED: Record<Exclude<RunState, "started">, string> = {
  ran: "ran",
  refused: "refused",
  stopped: "stopped",
  failed: "failed",
};

/** `operator` as a sentence names them; an agent by its own name. */
function named(by: string): string {
  return by === "operator" ? "the operator" : by;
}

/**
 * What had become of `shown` (from `planAt`) by then, as a sentence or two, with
 * `time` writing each moment.
 */
export function storyLine(
  shown: RecordedPlan,
  time: (tNs: bigint) => string,
): string {
  const made = `Made at ${time(shown.plan.tNs)}.`;
  const last = shown.runs.at(-1);
  if (!last) return `${made} Not run by this moment.`;
  const someoneElse =
    shown.plan.by !== "" && last.by !== shown.plan.by
      ? `Run by ${named(last.by)}, `
      : "";
  if (last.state === "started") {
    return `${made} ${someoneElse ? `${someoneElse}running` : "Running"} since ${time(last.tNs)}.`;
  }
  const verb = ENDED[last.state];
  const what = someoneElse
    ? `${someoneElse}${verb}`
    : `${verb[0].toUpperCase()}${verb.slice(1)}`;
  const why = last.reason ? `: ${last.reason.replace(/\.$/, "")}` : "";
  return `${made} ${what} at ${time(last.tNs)}${why}.`;
}

/** Who asked for `plan`, for beside its arm's name; null when not known. */
export function whoLine(plan: Plan): string | null {
  return plan.by ? `asked by ${named(plan.by)}` : null;
}
