import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import { type FrameSystem, placeScene } from "./frame-system";
import {
  length,
  locate,
  measure,
  measureRows,
  poseIn,
  relativeTo,
  shapeSize,
} from "./inspect";
import { aboutAxis, compose, NO_TURN, type Placement } from "./pose";
import { entryId, frameId, shapeId } from "./world-tree";

const at = (
  x: number,
  y: number,
  z: number,
  rotation = NO_TURN,
): Placement => ({
  x,
  y,
  z,
  rotation,
});

describe("relativeTo", () => {
  it("should give where a thing is as seen from a frame turned and moved", () => {
    const frame = at(100, 0, 0, aboutAxis([0, 0, 1], 90));
    const inner = at(10, 0, 5);
    const world = compose(frame, inner);
    const back = relativeTo(frame, world);
    expect(back.x).toBeCloseTo(10, 9);
    expect(back.y).toBeCloseTo(0, 9);
    expect(back.z).toBeCloseTo(5, 9);
    expect(back.rotation.w).toBeCloseTo(1, 9);
  });
});

describe("poseIn", () => {
  const parent = at(100, 50, 0);
  const world = at(110, 50, 20);

  it("should give the world pose in the world", () => {
    expect(poseIn("world", world, parent)).toBe(world);
  });

  it("should give the pose from the parent in the parent", () => {
    expect(poseIn("parent", world, parent)).toMatchObject({
      x: 10,
      y: 0,
      z: 20,
    });
  });

  it("should give the world pose for something with no parent known", () => {
    expect(poseIn("parent", world, null)).toBe(world);
  });
});

describe("shapeSize", () => {
  it("should give each shape's size in exact figures", () => {
    expect(shapeSize({ kind: "box", x: 800, y: 600, z: 40 })).toBe(
      "800 × 600 × 40 mm",
    );
    expect(shapeSize({ kind: "sphere", radius: 50 })).toBe("radius 50 mm");
    expect(shapeSize({ kind: "capsule", radius: 20, length: 100.5 })).toBe(
      "radius 20 mm, 100.5 mm long",
    );
    expect(shapeSize({ kind: "mesh", content_type: "ply" })).toBe(
      "a mesh, not drawn",
    );
  });

  it("should round a length to a hundredth and drop zeros after the point", () => {
    expect(length(12.3456)).toBe("12.35");
    expect(length(12.3)).toBe("12.3");
    expect(length(-0.001)).toBe("0");
    expect(length(100)).toBe("100");
  });
});

describe("measure", () => {
  it("should give the distance and how far apart along the world's axes", () => {
    const m = measure(at(0, 0, 0), at(100, 100, 70), "world");
    expect(m.distance).toBeCloseTo(Math.hypot(100, 100, 70), 9);
    expect(m.along).toEqual([100, 100, 70]);
  });

  it("should give how far apart along the first thing's own axes", () => {
    const turned = at(0, 0, 0, aboutAxis([0, 0, 1], 90));
    const m = measure(turned, at(0, 100, 0), "parent");
    // Turned a quarter about z, the first thing's x points along the world's y.
    expect(m.along[0]).toBeCloseTo(100, 9);
    expect(m.along[1]).toBeCloseTo(0, 9);
    expect(m.distance).toBeCloseTo(100, 9);
  });

  it("should write a measurement as rows of exact figures", () => {
    expect(measureRows(measure(at(0, 0, 0), at(-3, 4, 0), "world"))).toEqual([
      { name: "distance", value: "5.00" },
      { name: "Δx", value: "−3.00" },
      { name: "Δy", value: "4.00" },
      { name: "Δz", value: "0.00" },
    ]);
  });
});

describe("locate", () => {
  const system = scene as FrameSystem;
  const placed = placeScene(system, () => 0);
  const none = () => null;

  it("should place a frame with its parent and its own shape", () => {
    const ball = locate(frameId("ball"), system, placed, none);
    expect(ball).toMatchObject({
      name: "ball",
      kind: "sphere",
      parent: "table",
      shape: { kind: "sphere", radius: 50 },
    });
    const table = placed.frames.find((f) => f.name === "table");
    expect(ball?.parentWorld).toEqual(table?.world);
  });

  it("should place the world at the origin with no parent", () => {
    expect(locate(frameId("world"), system, placed, none)).toMatchObject({
      world: { x: 0, y: 0, z: 0 },
      parent: null,
    });
  });

  it("should give an arm's link shape its pose from the arm's base", () => {
    const link = placed.geometries.find((g) => g.frame === "arm1" && g.link);
    if (!link) throw new Error("no link");
    const located = locate(shapeId("arm1", link.link, 0), system, placed, none);
    const arm = system.frames.find((f) => f.name === "arm1");
    const table = placed.frames.find((f) => f.name === "table");
    if (!arm || !table || !located?.parentWorld) throw new Error("not placed");
    const base = compose(table.world, arm.offset);
    expect(located.parent).toBe("arm1");
    expect(located.parentWorld.x).toBeCloseTo(base.x, 9);
    expect(located.parentWorld.z).toBeCloseTo(base.z, 9);
  });

  it("should place a layer's thing by what the layer says, in its parent", () => {
    const located = locate(entryId("obstacles", "a"), system, placed, () => ({
      name: "crate",
      kind: "obstacle",
      parent: "table",
      world: () => at(1, 2, 3),
    }));
    expect(located).toMatchObject({ name: "crate", world: { x: 1 } });
    expect(located?.parentWorld).toEqual(
      placed.frames.find((f) => f.name === "table")?.world,
    );
  });

  it("should not place a layer's own row, or a thing not placed now", () => {
    expect(locate("l:obstacles", system, placed, none)).toBeNull();
    expect(
      locate(entryId("obstacles", "a"), system, placed, () => ({
        name: "crate",
        kind: "obstacle",
        world: () => null,
      })),
    ).toBeNull();
  });
});
