import { describe, expect, it } from "vitest";
import type { WirePlan } from "./plan";
import {
  planAt,
  type RecordedPlan,
  recordedPlanFromWire,
  storyLine,
  whoLine,
} from "./recorded-plans";

function wirePlan(plan: number, by: string, tNs: string): WirePlan {
  return {
    plan,
    component: "arm1",
    goal: {
      frame: "world",
      pose: { x: 1, y: 2, z: 3, o_x: 0, o_y: 0, o_z: 1, theta: 0 },
    },
    steps: [
      [0, 0],
      [10, 20],
    ],
    units: ["deg", "deg"],
    travel: [10, 20],
    path_mm: 12,
    touching: [],
    unchecked: [],
    unplanned: [],
    planned_ms: 20,
    t_ns: tNs,
    by,
  };
}

/** Plans 1 at 100 and 2 at 300, plan 1 started at 150 and ran by 200. */
const PLANS: RecordedPlan[] = [
  recordedPlanFromWire({
    plan: wirePlan(1, "operator", "100"),
    recorded_ns: "100",
    runs: [
      { t_ns: "150", plan: 1, by: "operator", state: "started", reason: null },
      { t_ns: "200", plan: 1, by: "operator", state: "ran", reason: null },
    ],
  }),
  recordedPlanFromWire({
    plan: wirePlan(2, "Claude Code", "300"),
    recorded_ns: "300",
    runs: [
      {
        t_ns: "350",
        plan: 2,
        by: "Claude Code",
        state: "refused",
        reason: "arm1 has moved since the plan was made",
      },
    ],
  }),
];

/** Times as their nanoseconds, to read without a clock. */
const asNs = (tNs: bigint) => `${tNs} ns`;

describe("recordedPlanFromWire", () => {
  it("should read times exactly and keep who asked", () => {
    const read = recordedPlanFromWire({
      plan: wirePlan(4, "Codex", "1763000000023456789"),
      recorded_ns: "1763000000123456789",
      runs: [
        {
          t_ns: "1763000000223456789",
          plan: 4,
          by: "Codex",
          state: "stopped",
          reason: "MoveThroughJointPositions was stopped",
        },
      ],
    });

    expect([read.recordedNs, read.runs[0].tNs, read.plan.by]).toEqual([
      1763000000123456789n,
      1763000000223456789n,
      "Codex",
    ]);
  });
});

describe("planAt", () => {
  it("should show nothing before the first plan was made", () => {
    expect(planAt(PLANS, 99n)).toBeNull();
  });

  it("should show the newest plan made by then, with only the runs by then", () => {
    const at = planAt(PLANS, 160n);

    expect([at?.plan.plan, at?.runs.map((r) => r.state)]).toEqual([
      1,
      ["started"],
    ]);
  });

  it("should move on to a newer plan once it is made", () => {
    expect(planAt(PLANS, 300n)?.plan.plan).toBe(2);
  });

  it("should show nothing with no moment", () => {
    expect(planAt(PLANS, null)).toBeNull();
  });
});

describe("storyLine", () => {
  const story = (tNs: bigint) => {
    const at = planAt(PLANS, tNs);
    return at ? storyLine(at, asNs) : null;
  };

  it("should say a plan not run yet is not run", () => {
    expect(story(120n)).toBe("Made at 100 ns. Not run by this moment.");
  });

  it("should say a plan is running from when it started", () => {
    expect(story(160n)).toBe("Made at 100 ns. Running since 150 ns.");
  });

  it("should say when a plan ran to its end", () => {
    expect(story(250n)).toBe("Made at 100 ns. Ran at 200 ns.");
  });

  it("should say why a plan was refused", () => {
    expect(story(400n)).toBe(
      "Made at 300 ns. Refused at 350 ns: arm1 has moved since the plan was made.",
    );
  });

  it("should say who ran a plan when it was not who asked", () => {
    const plans = [
      recordedPlanFromWire({
        plan: wirePlan(5, "Claude Code", "10"),
        recorded_ns: "10",
        runs: [
          {
            t_ns: "20",
            plan: 5,
            by: "operator",
            state: "started",
            reason: null,
          },
          {
            t_ns: "30",
            plan: 5,
            by: "operator",
            state: "stopped",
            reason: "MoveThroughJointPositions was stopped",
          },
        ],
      }),
    ];
    const at = planAt(plans, 40n);

    expect(at && storyLine(at, asNs)).toBe(
      "Made at 10 ns. Run by the operator, stopped at 30 ns: MoveThroughJointPositions was stopped.",
    );
  });
});

describe("whoLine", () => {
  it("should name the agent that asked", () => {
    expect(whoLine(PLANS[1].plan)).toBe("asked by Claude Code");
  });

  it("should name the operator", () => {
    expect(whoLine(PLANS[0].plan)).toBe("asked by the operator");
  });

  it("should say nothing when who asked is not known", () => {
    expect(whoLine({ ...PLANS[0].plan, by: "" })).toBeNull();
  });
});
