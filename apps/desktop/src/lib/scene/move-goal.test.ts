import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import { type FrameSystem, placeScene, poseModel } from "./frame-system";
import { beginDrag, dragTo, type Ray } from "./gizmo";
import { relativeTo } from "./inspect";
import {
  baseWorld,
  goalFor,
  goalShapes,
  goalWorld,
  moveTargetOf,
  placementOf,
  poseOf,
  typedGoalWorld,
} from "./move-goal";
import { goalFields } from "./plan";
import {
  aboutAxis,
  compose,
  invert,
  multiply,
  ORIGIN,
  type Placement,
  rotate,
} from "./pose";
import { geometryIds } from "./world-tree";

// A UR5e on a turned table, with a gripper on its end (`scene-machine.json`).
const system = scene as FrameSystem;
const JOINTS = [30, -45, 60, 10, -20, 90];
const input = (signal: string) => {
  const match = /^arm1\/joint(\d+)$/.exec(signal);
  return match ? (JOINTS[Number(match[1])] ?? null) : null;
};
const placed = placeScene(system, input);
const frameWorld = (name: string): Placement => {
  const world = placed.frames.find((f) => f.name === name)?.world;
  if (!world) throw new Error(`no ${name}`);
  return world;
};

function expectSame(a: Placement, b: Placement, digits = 9) {
  expect(a.x).toBeCloseTo(b.x, digits);
  expect(a.y).toBeCloseTo(b.y, digits);
  expect(a.z).toBeCloseTo(b.z, digits);
  // A turn and its negation are the same turn.
  const sign = Math.sign(
    a.rotation.w * b.rotation.w +
      a.rotation.x * b.rotation.x +
      a.rotation.y * b.rotation.y +
      a.rotation.z * b.rotation.z,
  );
  expect(a.rotation.w * sign).toBeCloseTo(b.rotation.w, digits);
  expect(a.rotation.x * sign).toBeCloseTo(b.rotation.x, digits);
  expect(a.rotation.y * sign).toBeCloseTo(b.rotation.y, digits);
  expect(a.rotation.z * sign).toBeCloseTo(b.rotation.z, digits);
}

describe("moveTargetOf", () => {
  it("should move the arm's end for the arm, or a shape of one of its links", () => {
    expect(moveTargetOf(system, "f:arm1")).toEqual({ arm: "arm1", part: null });
    const link = geometryIds(placed.geometries).find((id) =>
      id.startsWith("s:arm1|"),
    );
    expect(moveTargetOf(system, link ?? null)).toEqual({
      arm: "arm1",
      part: null,
    });
  });

  it("should put a part mounted on the arm at the goal, by moving the arm", () => {
    expect(moveTargetOf(system, "f:gripper1")).toEqual({
      arm: "arm1",
      part: "gripper1",
    });
    const shape = geometryIds(placed.geometries).find((id) =>
      id.startsWith("s:gripper1|"),
    );
    expect(moveTargetOf(system, shape ?? null)).toEqual({
      arm: "arm1",
      part: "gripper1",
    });
  });

  it("should move nothing for what is not an arm or on one", () => {
    for (const id of ["f:table", "f:ball", "f:cam1", "f:world", "l:drawn"]) {
      expect(moveTargetOf(system, id)).toBeNull();
    }
    expect(moveTargetOf(system, null)).toBeNull();
    expect(moveTargetOf(null, "f:arm1")).toBeNull();
  });

  it("should move nothing for an arm that refuses every move, nor for what is on it", () => {
    // A humanoid: arms and a camera hung from a body whose driver takes no move.
    const model = { links: [], joints: [] };
    const frame = (name: string, parent: string, inputs: string[]) => ({
      name,
      parent,
      offset: ORIGIN,
      geometry: null,
      model: inputs.length > 0 ? model : null,
      inputs,
    });
    const humanoid: FrameSystem = {
      frames: [
        frame("body", "world", ["body/joint0"]),
        frame("left-arm", "body", ["left-arm/joint0"]),
        frame("hand", "left-arm", []),
        frame("camera", "body", []),
      ],
    };
    const readOnly = ["body"];
    expect(moveTargetOf(humanoid, "f:body", readOnly)).toBeNull();
    expect(moveTargetOf(humanoid, "f:camera", readOnly)).toBeNull();
    expect(moveTargetOf(humanoid, "f:left-arm", readOnly)).toEqual({
      arm: "left-arm",
      part: null,
    });
    expect(moveTargetOf(humanoid, "f:hand", readOnly)).toEqual({
      arm: "left-arm",
      part: "hand",
    });
    // Not known to refuse, the body would be moved like any arm.
    expect(moveTargetOf(humanoid, "f:body")).toEqual({
      arm: "body",
      part: null,
    });
  });
});

describe("goalFor", () => {
  const target = { arm: "arm1", part: null };
  const base = baseWorld(system, placed, "arm1");

  it("should give the arm's end where it is as the end's pose in the arm's own base", () => {
    const arm = system.frames.find((f) => f.name === "arm1");
    if (!arm?.model) throw new Error("no arm");
    // Placed on its own, with nothing under it, the model's end is the pose in its base.
    const own = poseModel(arm.model, JOINTS).end;

    const goal = goalFor(target, frameWorld("arm1"), base);

    expect(goal.frame).toBeNull();
    expect(goal.part).toBeNull();
    expectSame(placementOf(goal.pose), own);
  });

  it("should turn a drag along the world's x into a move in the arm's turned base", () => {
    const end = frameWorld("arm1");
    // Looking straight down at the end, then 100 mm further along the world's x.
    const ray = (dx: number): Ray => ({
      origin: [end.x + dx, end.y, end.z + 1000],
      direction: [0, 0, -1],
    });
    const drag = beginDrag(end, "translate", 0, "world", ray(0));
    if (!drag) throw new Error("no drag");
    const world = dragTo(drag, ray(100), null);

    const goal = goalFor(target, world, base);

    // The table and the arm on it are turned about z, so the world's x is not the base's.
    const along = rotate(invert(base).rotation, [100, 0, 0]);
    const before = goalFor(target, end, base).pose;
    expect(goal.pose.x).toBeCloseTo(before.x + along[0], 9);
    expect(goal.pose.y).toBeCloseTo(before.y + along[1], 9);
    expect(goal.pose.z).toBeCloseTo(before.z + along[2], 9);
    expect(Math.abs(along[1])).toBeGreaterThan(10);
    expectSame(goalWorld(goal, base), world);
  });

  it("should give back the same goal in the world, pointing straight down too", () => {
    const down: Placement = {
      x: 120,
      y: -40,
      z: 300,
      rotation: multiply(aboutAxis([1, 0, 0], 180), aboutAxis([0, 0, 1], 35)),
    };
    for (const world of [frameWorld("arm1"), down]) {
      expectSame(goalWorld(goalFor(target, world, base), base), world);
    }
    expect(poseOf(down).o_z).toBeCloseTo(-1, 9);
  });

  it("should name the part when a part is put at the goal", () => {
    const goal = goalFor(
      { arm: "arm1", part: "gripper1" },
      frameWorld("gripper1"),
      base,
    );
    expect(goal.part).toBe("gripper1");
  });
});

describe("goalShapes", () => {
  const lower = (p: Placement, by: number): Placement => ({
    ...p,
    z: p.z - by,
  });

  it("should carry the gripper with the arm's end, but not the arm's links", () => {
    const end = frameWorld("arm1");
    const shapes = goalShapes(
      system,
      placed,
      { arm: "arm1", part: null },
      lower(end, 100),
    );
    const gripper = placed.geometries.find((g) => g.frame === "gripper1");
    if (!gripper) throw new Error("no gripper shape");
    expect(shapes).toHaveLength(1);
    expect(shapes[0]?.shape).toEqual(gripper.shape);
    expectSame(shapes[0]?.world ?? end, lower(gripper.world, 100));
  });

  it("should keep the part's shape where it stands on the part, turned with it", () => {
    const now = frameWorld("gripper1");
    const goal = compose(
      { ...now, rotation: aboutAxis([0, 0, 1], 0) },
      { x: 0, y: 0, z: 0, rotation: aboutAxis([1, 0, 0], 90) },
    );
    const shapes = goalShapes(
      system,
      placed,
      { arm: "arm1", part: "gripper1" },
      goal,
    );
    const gripper = placed.geometries.find((g) => g.frame === "gripper1");
    if (!gripper) throw new Error("no gripper shape");
    expect(shapes).toHaveLength(1);
    expectSame(
      shapes[0]?.world ?? now,
      compose(goal, compose(invert(now), gripper.world)),
    );
  });
});

describe("typedGoalWorld", () => {
  const base = baseWorld(system, placed, "arm1");
  const end = frameWorld("arm1");

  it("should read numbers typed in the arm's base or in the world", () => {
    const inBase = goalFields(relativeTo(base, end));
    const inWorld = goalFields(end);
    const fromBase = typedGoalWorld(inBase, true, base);
    const fromWorld = typedGoalWorld(inWorld, false, base);
    if (typeof fromBase === "string" || typeof fromWorld === "string")
      throw new Error("not read");
    // Typed to a hundredth of a millimetre and four places of direction.
    expectSame(fromBase, end, 1);
    expectSame(fromWorld, end, 1);
  });

  it("should say what is wrong with what was typed", () => {
    expect(typedGoalWorld({ ...goalFields(end), z: "up" }, false, base)).toBe(
      "z needs a number",
    );
  });
});
