import { describe, expect, it } from "vitest";
import { GoalPlanner } from "./goal-planner";
import type { Goal, Plan } from "./plan";

const goal = (x: number): Goal => ({
  frame: null,
  part: null,
  pose: { x, y: 0, z: 0, o_x: 0, o_y: 0, o_z: 1, theta: 0 },
});

const planFor = (x: number, number: number): Plan => ({
  plan: number,
  component: "arm1",
  goal: goal(x),
  steps: [
    [0, 0],
    [1, 1],
  ],
  units: ["deg", "deg"],
  travel: [1, 1],
  pathMm: 10,
  touching: [],
  unchecked: [],
  plannedMs: 20,
  tNs: 0n,
  by: "operator",
});

/** A planner whose plans are answered by hand, in any order, and a clock moved by hand. */
function rig() {
  const asked: Array<{
    goal: Goal;
    resolve: (plan: Plan) => void;
    reject: (error: unknown) => void;
  }> = [];
  let clock = 0;
  const planner = new GoalPlanner(
    (_arm, g) =>
      new Promise<Plan>((resolve, reject) => {
        asked.push({ goal: g, resolve, reject });
      }),
    (error) => `Could not plan: ${String(error)}.`,
    () => clock,
  );
  const settle = () => new Promise((resolve) => setTimeout(resolve, 0));
  return {
    planner,
    asked,
    settle,
    tick: (ms: number) => {
      clock += ms;
    },
  };
}

describe("GoalPlanner", () => {
  it("should show the plan made for the goal set, with how long it took", async () => {
    const { planner, asked, settle, tick } = rig();
    planner.plan("arm1", goal(1));
    expect(planner.current()).toMatchObject({ kind: "planning" });

    tick(120);
    asked[0]?.resolve(planFor(1, 7));
    await settle();

    const state = planner.current();
    expect(state).toMatchObject({ kind: "planned", since: 0, answered: 120 });
    expect(state.kind === "planned" && state.plan.plan).toBe(7);
  });

  it("should ask for one plan at a time, and next for the newest goal only", async () => {
    const { planner, asked, settle } = rig();
    planner.plan("arm1", goal(1));
    planner.plan("arm1", goal(2));
    planner.plan("arm1", goal(3));
    expect(asked.map((a) => a.goal.pose.x)).toEqual([1]);

    asked[0]?.resolve(planFor(1, 1));
    await settle();

    // The answer for the first goal is never shown for the third.
    expect(asked.map((a) => a.goal.pose.x)).toEqual([1, 3]);
    const state = planner.current();
    expect(state.kind).toBe("planning");
    expect(state.kind === "planning" && state.goal.pose.x).toBe(3);

    asked[1]?.resolve(planFor(3, 2));
    await settle();
    const done = planner.current();
    expect(done.kind === "planned" && done.plan.plan).toBe(2);
  });

  it("should not show a failure for a goal set again since", async () => {
    const { planner, asked, settle } = rig();
    planner.plan("arm1", goal(1));
    planner.plan("arm1", goal(2));
    asked[0]?.reject(new Error("too far"));
    await settle();
    expect(planner.current().kind).toBe("planning");

    asked[1]?.reject(new Error("still too far"));
    await settle();
    expect(planner.current()).toMatchObject({
      kind: "failed",
      problem: "Could not plan: Error: still too far.",
    });
  });

  it("should forget a plan still being made once the goal is dropped", async () => {
    const { planner, asked, settle } = rig();
    let told = 0;
    planner.subscribe(() => {
      told += 1;
    });
    planner.plan("arm1", goal(1));
    planner.drop();
    expect(planner.current().kind).toBe("none");

    asked[0]?.resolve(planFor(1, 1));
    await settle();

    expect(planner.current().kind).toBe("none");
    expect(told).toBe(2);
    expect(planner.busy).toBe(false);
  });

  it("should ask at once for a goal set after the last answer came", async () => {
    const { planner, asked, settle } = rig();
    planner.plan("arm1", goal(1));
    asked[0]?.resolve(planFor(1, 1));
    await settle();
    planner.plan("arm1", goal(2));
    expect(asked).toHaveLength(2);
    expect(planner.busy).toBe(true);
  });
});
