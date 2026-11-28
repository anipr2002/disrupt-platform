import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import { type FrameSystem, placeScene } from "./frame-system";
import {
  armsOf,
  ghostInput,
  ghostSystem,
  goalFields,
  goalFromFields,
  goalLine,
  jointsAt,
  jointText,
  movingFrames,
  namesShape,
  PATH_SAMPLES,
  type Plan,
  parentWorld,
  planFromWire,
  planLine,
  scrubKey,
  stepWords,
  toolPath,
  touchingLine,
  uncheckedLine,
} from "./plan";

const system = scene as FrameSystem;

function plan(steps: number[][], extra: Partial<Plan> = {}): Plan {
  return {
    plan: 3,
    component: "arm1",
    goal: {
      frame: "world",
      pose: { x: 412.4, y: -20.1, z: 150, o_x: 0, o_y: 0, o_z: -1, theta: 0 },
    },
    steps,
    units: steps[0]?.map(() => "deg") ?? [],
    travel: [],
    pathMm: 789.44,
    touching: [],
    unchecked: [],
    plannedMs: 21.4,
    tNs: 0n,
    by: "operator",
    ...extra,
  };
}

const twoSteps = plan([
  [0, 0, 0, 0, 0, 0],
  [30, -45, 60, 10, -20, 90],
]);

describe("planFromWire", () => {
  it("reads the plan's time as a whole number of nanoseconds", () => {
    const read = planFromWire({
      plan: 1,
      component: "arm1",
      goal: twoSteps.goal,
      steps: [],
      units: [],
      travel: [],
      path_mm: 12.5,
      touching: [],
      unchecked: [],
      planned_ms: 3,
      t_ns: "1763000000123456789",
    });
    expect(read.tNs).toBe(1763000000123456789n);
    expect(read.pathMm).toBe(12.5);
    expect(read.solved).toBeUndefined();
  });

  it("reads whether the engine worked the joints out itself", () => {
    const read = planFromWire({
      plan: 1,
      component: "arm1",
      goal: twoSteps.goal,
      steps: [],
      units: [],
      travel: [],
      path_mm: 12.5,
      touching: [],
      unchecked: [],
      planned_ms: 3,
      t_ns: "1",
      solved: true,
    });
    expect(read.solved).toBe(true);
  });
});

describe("jointsAt", () => {
  it("gives a step's joints at a whole position", () => {
    expect(jointsAt(twoSteps, 1)).toEqual([30, -45, 60, 10, -20, 90]);
  });

  it("goes straight in joint space between steps", () => {
    expect(jointsAt(twoSteps, 0.5)).toEqual([15, -22.5, 30, 5, -10, 45]);
  });

  it("keeps to the plan's ends", () => {
    expect(jointsAt(twoSteps, -2)).toEqual(twoSteps.steps[0]);
    expect(jointsAt(twoSteps, 9)).toEqual(twoSteps.steps[1]);
  });

  it("places a later segment between its own two steps", () => {
    const three = plan([[0], [10], [30]]);
    expect(jointsAt(three, 1.5)).toEqual([20]);
  });
});

describe("scrubKey", () => {
  const four = plan([[0], [1], [2], [3]]);
  const key = (k: string, shiftKey = false) => ({ key: k, shiftKey });

  it("steps to the next and the previous step", () => {
    expect(scrubKey(key("ArrowRight"), 1, four)).toBe(2);
    expect(scrubKey(key("ArrowLeft"), 1, four)).toBe(0);
  });

  it("steps from between two steps to the nearer one in that direction", () => {
    expect(scrubKey(key("ArrowRight"), 1.35, four)).toBe(2);
    expect(scrubKey(key("ArrowLeft"), 1.35, four)).toBe(1);
  });

  it("moves a twentieth of a step with Shift", () => {
    expect(scrubKey(key("ArrowRight", true), 1, four)).toBeCloseTo(1.05, 10);
    expect(scrubKey(key("ArrowLeft", true), 1.05, four)).toBeCloseTo(1, 10);
  });

  it("goes to either end with Home and End", () => {
    expect(scrubKey(key("Home"), 2.4, four)).toBe(0);
    expect(scrubKey(key("End"), 0, four)).toBe(3);
  });

  it("stays within the plan", () => {
    expect(scrubKey(key("ArrowRight"), 3, four)).toBe(3);
    expect(scrubKey(key("ArrowLeft", true), 0, four)).toBe(0);
  });

  it("ignores other keys", () => {
    expect(scrubKey(key("a"), 1, four)).toBeNull();
  });
});

describe("the ghost arm", () => {
  const live = placeScene(system, () => 0);

  it("moves the arm and what hangs from it, and nothing else", () => {
    expect(movingFrames(system, "arm1").map((f) => f.name)).toEqual([
      "arm1",
      "gripper1",
    ]);
  });

  it("is placed where the whole scene would place the arm at the plan's joints", () => {
    const joints = [30, -45, 60, 10, -20, 90];
    const ghost = ghostSystem(
      system,
      "arm1",
      parentWorld(system, "arm1", live),
    );
    const placed = placeScene(ghost, ghostInput(ghost, "arm1", joints));
    const whole = placeScene(system, (signal) => {
      const match = /^arm1\/joint(\d+)$/.exec(signal);
      return match ? (joints[Number(match[1])] ?? null) : 0;
    });
    for (const name of ["arm1", "gripper1"]) {
      const a = placed.frames.find((f) => f.name === name)?.world;
      const b = whole.frames.find((f) => f.name === name)?.world;
      expect(a?.x).toBeCloseTo(b?.x ?? Number.NaN, 9);
      expect(a?.y).toBeCloseTo(b?.y ?? Number.NaN, 9);
      expect(a?.z).toBeCloseTo(b?.z ?? Number.NaN, 9);
    }
  });

  it("draws the end's path through every step, sampled between them", () => {
    const ghost = ghostSystem(
      system,
      "arm1",
      parentWorld(system, "arm1", live),
    );
    const { path, steps } = toolPath(ghost, "arm1", twoSteps);
    expect(path).toHaveLength(PATH_SAMPLES + 1);
    expect(steps).toHaveLength(2);
    expect(path[0]).toEqual(steps[0]);
    expect(path[PATH_SAMPLES]).toEqual(steps[1]);
  });

  it("draws the path of the part a plan puts at its goal, not the arm's end", () => {
    const ghost = ghostSystem(
      system,
      "arm1",
      parentWorld(system, "arm1", live),
    );
    const forGripper = plan(twoSteps.steps, {
      goal: { ...twoSteps.goal, part: "gripper1" },
    });
    const { steps } = toolPath(ghost, "arm1", forGripper);
    const last = placeScene(
      ghost,
      ghostInput(ghost, "arm1", twoSteps.steps[1] ?? []),
    ).frames.find((f) => f.name === "gripper1")?.world;
    expect(steps[1]?.[0]).toBeCloseTo(last?.x ?? Number.NaN, 9);
    expect(steps[1]?.[1]).toBeCloseTo(last?.y ?? Number.NaN, 9);
    expect(steps[1]?.[2]).toBeCloseTo(last?.z ?? Number.NaN, 9);
  });

  it("follows the arc the joints sweep, not a straight line", () => {
    const ghost = ghostSystem(
      system,
      "arm1",
      parentWorld(system, "arm1", live),
    );
    const base = plan([
      [0, -90, 0, -90, 0, 0],
      [180, -90, 0, -90, 0, 0],
    ]);
    const { path, steps } = toolPath(ghost, "arm1", base);
    const [a, b] = steps;
    const middle = path[PATH_SAMPLES / 2];
    if (!a || !b || !middle) throw new Error("no path");
    const straight = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
    // Half a turn of the base sweeps the end round, far from the straight line's middle.
    expect(
      Math.hypot(middle[0] - straight[0], middle[1] - straight[1]),
    ).toBeGreaterThan(50);
  });

  it("hangs from the world when the arm's parent is the world", () => {
    const flat: FrameSystem = {
      frames: system.frames.map((f) =>
        f.name === "arm1" ? { ...f, parent: "world" } : f,
      ),
    };
    expect(parentWorld(flat, "arm1", live)).toEqual({
      x: 0,
      y: 0,
      z: 0,
      rotation: { w: 1, x: 0, y: 0, z: 0 },
    });
  });
});

describe("the plan in words", () => {
  it("says how many steps, how far the end goes and how long planning took", () => {
    expect(planLine(twoSteps)).toBe(
      "2 steps · end moves 789.4 mm · planned in 21 ms",
    );
  });

  it("says when this app worked the joints out rather than the planner", () => {
    expect(planLine(plan(twoSteps.steps, { solved: true }))).toBe(
      "2 steps · end moves 789.4 mm · joints worked out here in 21 ms",
    );
  });

  it("says where the end goes and in which frame", () => {
    expect(goalLine(twoSteps)).toBe("412.40, −20.10, 150.00 mm in world");
    expect(
      goalLine(plan([[0]], { goal: { ...twoSteps.goal, frame: null } })),
    ).toBe("412.40, −20.10, 150.00 mm in arm1's base");
  });

  it("gives joints to a hundredth with their unit", () => {
    expect(jointText(-68.754, "deg")).toBe("−68.75°");
    expect(jointText(120, "mm")).toBe("120.00 mm");
  });

  it("says what the arm touches where it starts", () => {
    const touching = plan([[0]], {
      touching: [{ obstacle: "crate", parts: ["ee_link", "wrist_3_link"] }],
    });
    expect(touchingLine(touching)).toBe(
      "Already touches crate (ee_link, wrist_3_link) where it starts. The planner does not keep it away from it.",
    );
    expect(touchingLine(twoSteps)).toBeNull();
  });

  it("says which shapes were not checked", () => {
    expect(uncheckedLine(plan([[0]], { unchecked: ["scan"] }))).toContain(
      "scan",
    );
    expect(uncheckedLine(twoSteps)).toBeNull();
  });
});

describe("namesShape", () => {
  it("matches a part by its frame and one link by frame and link", () => {
    expect(namesShape("crate", "crate", null)).toBe(true);
    expect(namesShape("arm2 upper_arm_link", "arm2", "upper_arm_link")).toBe(
      true,
    );
    expect(namesShape("arm2", "arm2", "upper_arm_link")).toBe(false);
  });
});

describe("armsOf", () => {
  it("finds the parts whose joints are an arm's", () => {
    expect(armsOf(system)).toEqual(["arm1"]);
  });
});

describe("the goal typed in the Scene", () => {
  const fields = {
    x: "412.4",
    y: "−20.1",
    z: "150",
    o_x: "0",
    o_y: "0",
    o_z: "-1",
    theta: "0",
  };

  it("reads the numbers typed, a typographic minus too", () => {
    expect(goalFromFields(fields, "world")).toEqual({
      frame: "world",
      pose: { x: 412.4, y: -20.1, z: 150, o_x: 0, o_y: 0, o_z: -1, theta: 0 },
    });
  });

  it("says which number is missing", () => {
    expect(goalFromFields({ ...fields, z: "" }, "world")).toBe(
      "z needs a number",
    );
  });

  it("refuses a direction of all zeros", () => {
    expect(goalFromFields({ ...fields, o_z: "0" }, "world")).toBe(
      "The direction the end points cannot be all zeros",
    );
  });

  it("starts from where a part is, as viam writes a pose", () => {
    const placed = placeScene(system, () => 0);
    const arm = placed.frames.find((f) => f.name === "arm1")?.world;
    if (!arm) throw new Error("no arm");
    const typed = goalFields(arm);
    expect(Number(typed.x)).toBeCloseTo(arm.x, 2);
    const back = goalFromFields(typed, "world");
    if (typeof back === "string") throw new Error(back);
    expect(back.pose.z).toBeCloseTo(arm.z, 2);
  });
});

describe("stepWords", () => {
  const four = plan([[0], [1], [2], [3]]);

  it("counts steps from one", () => {
    expect(stepWords(0, four)).toBe("step 1 of 4");
    expect(stepWords(3, four)).toBe("step 4 of 4");
  });

  it("says which two steps the arm is shown between", () => {
    expect(stepWords(1.35, four)).toBe("between steps 2 and 3 of 4");
  });
});
