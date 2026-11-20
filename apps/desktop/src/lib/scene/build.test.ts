import { describe, expect, it } from "vitest";
import {
  type Build,
  builtSystem,
  changesOf,
  discarded,
  frameJson,
  freeName,
  OBSTACLE_MODEL,
  parentsFor,
  partOf,
  placed,
  placementOf,
  readBuild,
  removable,
  reparented,
  reshaped,
  unsaved,
  unsavedCount,
  withGeometry,
  withObstacle,
  withOrientationType,
  withOrientationValue,
  withoutObstacle,
  withTranslation,
} from "./build";
import frames from "./fixtures/scene-machine.frames.json";
import type { FrameSystem } from "./frame-system";
import { placeScene } from "./frame-system";
import { relativeTo } from "./inspect";
import { rotationOf, turnBetween } from "./orientation";
import { aboutAxis, compose, ORIGIN, type Placement } from "./pose";

/** The scene machine's configuration, as `e2e/fixtures/scene-page-machine.json` has it. */
const CONFIG = JSON.stringify(
  {
    network: { bind_address: "localhost:18111" },
    services: [
      {
        name: "world",
        api: "rdk:service:world_state_store",
        model: "rdk:builtin:fake",
      },
    ],
    components: [
      {
        name: "table",
        api: "rdk:component:generic",
        model: "rdk:builtin:fake",
        frame: {
          parent: "world",
          translation: { x: 400, y: 0, z: -20 },
          orientation: {
            type: "euler_angles",
            value: { roll: 0, pitch: 0, yaw: 0.3 },
          },
          geometry: { type: "box", x: 800, y: 600, z: 40, label: "table top" },
        },
      },
      {
        name: "arm1",
        api: "rdk:component:arm",
        model: "rdk:builtin:fake",
        attributes: { "arm-model": "ur5e" },
        frame: {
          parent: "table",
          translation: { x: -300, y: 100, z: 20 },
          orientation: {
            type: "ov_degrees",
            value: { x: 0, y: 0, z: 1, th: 90 },
          },
        },
      },
      {
        name: "ball",
        api: "rdk:component:sensor",
        model: "rdk:builtin:fake",
        frame: {
          parent: "table",
          translation: { x: 100, y: 100, z: 70 },
          geometry: { type: "sphere", r: 50 },
        },
      },
      {
        name: "crate",
        api: "rdk:component:generic",
        model: OBSTACLE_MODEL,
        attributes: {
          geometries: [
            { type: "box", x: 100, y: 200, z: 300, label: "lid" },
            { type: "sphere", r: 10 },
          ],
        },
        frame: { parent: "world", translation: { x: 0, y: 500, z: 0 } },
      },
      { name: "motor1", api: "rdk:component:motor", model: "rdk:builtin:fake" },
    ],
  },
  null,
  2,
);

const SYSTEM = frames as FrameSystem;

function read(text = CONFIG): Build {
  const build = readBuild(text);
  if ("problem" in build) throw new Error(build.problem);
  return build;
}

const at = (x: number, y: number, z: number, rotation = ORIGIN.rotation) => ({
  x,
  y,
  z,
  rotation,
});

describe("readBuild", () => {
  it("reads each frame as configured, its turn in the form written", () => {
    const build = read();

    const table = partOf(build, "table");
    expect(table?.parent).toBe("world");
    expect(table?.translation).toEqual({ x: 400, y: 0, z: -20 });
    expect(table?.orientation).toEqual({
      type: "euler_angles",
      value: { roll: 0, pitch: 0, yaw: 0.3 },
    });
    expect(table?.geometry).toEqual({
      shape: { type: "box", x: 800, y: 600, z: 40 },
      offset: { x: 0, y: 0, z: 0 },
    });
    expect(partOf(build, "ball")?.orientation).toBeNull();
  });

  it("reads an obstacle's shape from its first geometry", () => {
    const crate = partOf(read(), "crate");

    expect(crate?.obstacle).toBe(true);
    expect(crate?.geometry?.shape).toEqual({
      type: "box",
      x: 100,
      y: 200,
      z: 300,
    });
  });

  it("leaves out a part with no frame, and says an arm moves its children", () => {
    const build = read();

    expect(partOf(build, "motor1")).toBeNull();
    expect(partOf(build, "arm1")?.jointed).toBe(true);
    expect(build.names.has("motor1")).toBe(true);
    expect(build.names.has("world")).toBe(true);
  });

  it("says what is wrong with text that is not a configuration", () => {
    expect(readBuild("{ nope")).toHaveProperty("problem");
    expect(readBuild("[]")).toHaveProperty("problem");
  });

  it("agrees with where viam-server places each frame", () => {
    const build = read();

    for (const name of ["table", "arm1", "ball"]) {
      const part = partOf(build, name);
      const frame = SYSTEM.frames.find((f) => f.name === name);
      if (!part || !frame) throw new Error(name);
      const mine = placementOf(part);
      expect(mine.x).toBeCloseTo(frame.offset.x, 9);
      expect(mine.y).toBeCloseTo(frame.offset.y, 9);
      expect(turnBetween(mine.rotation, frame.offset.rotation)).toBeLessThan(
        1e-9,
      );
    }
  });
});

describe("editing a frame", () => {
  it("places a frame and keeps its turn in the form it was written in", () => {
    const turn = aboutAxis([0, 0, 1], 30);

    const build = placed(read(), "table", at(450.123456789, 0, -20, turn));

    const table = partOf(build, "table");
    expect(table?.translation).toEqual({ x: 450.1235, y: 0, z: -20 });
    expect(table?.orientation?.type).toBe("euler_angles");
    expect(table?.orientation?.value.yaw).toBeCloseTo(Math.PI / 6, 9);
  });

  it("gives a frame with no turn written one only once it is turned", () => {
    const still = placed(read(), "ball", at(110, 100, 70));
    const turned = placed(
      read(),
      "ball",
      at(110, 100, 70, aboutAxis([1, 0, 0], 90)),
    );

    expect(partOf(still, "ball")?.orientation).toBeNull();
    expect(partOf(turned, "ball")?.orientation?.type).toBe("ov_degrees");
    expect(frameJson(partOf(still, "ball") ?? fail())).not.toHaveProperty(
      "orientation",
    );
  });

  it("takes a typed number along one axis", () => {
    const build = withTranslation(read(), "ball", "z", 95.5);

    expect(partOf(build, "ball")?.translation).toEqual({
      x: 100,
      y: 100,
      z: 95.5,
    });
  });

  it("takes a typed number of the turn in the form written", () => {
    const build = withOrientationValue(read(), "arm1", "th", 45);

    expect(partOf(build, "arm1")?.orientation).toEqual({
      type: "ov_degrees",
      value: { x: 0, y: 0, z: 1, th: 45 },
    });
  });

  it("writes the turn in another form without turning the frame", () => {
    const before = partOf(read(), "table");
    const build = withOrientationType(read(), "table", "quaternion");
    const after = partOf(build, "table");

    expect(after?.orientation?.type).toBe("quaternion");
    expect(
      turnBetween(
        rotationOf(after?.orientation),
        rotationOf(before?.orientation),
      ),
    ).toBeLessThan(1e-6);
  });

  it("hangs a frame from another parent and keeps it where it is in the world", () => {
    const build = read();
    const scene = placeScene(builtSystem(SYSTEM, build), () => 0);
    const world = (name: string) =>
      scene.frames.find((f) => f.name === name)?.world ?? fail();

    const moved = reparented(build, "ball", "world", world("ball"), ORIGIN);

    const ball = partOf(moved, "ball") ?? fail();
    expect(ball.parent).toBe("world");
    const now = placeScene(builtSystem(SYSTEM, moved), () => 0);
    const after = now.frames.find((f) => f.name === "ball")?.world ?? fail();
    expect(after.x).toBeCloseTo(world("ball").x, 3);
    expect(after.y).toBeCloseTo(world("ball").y, 3);
    expect(after.z).toBeCloseTo(world("ball").z, 3);
  });

  it("offers every frame as a parent but those that hang from it", () => {
    expect(parentsFor(SYSTEM, "table")).toEqual(["world", "cam1"]);
    expect(parentsFor(SYSTEM, "gripper1")).toEqual([
      "world",
      "arm1",
      "ball",
      "cam1",
      "table",
    ]);
  });

  it("changes a frame's shape and where it sits from the frame", () => {
    const build = withGeometry(read(), "ball", {
      shape: { type: "capsule", r: 20, l: 120 },
      offset: { x: 0, y: 0, z: 60 },
    });

    expect(frameJson(partOf(build, "ball") ?? fail()).geometry).toEqual({
      type: "capsule",
      r: 20,
      l: 120,
      translation: { x: 0, y: 0, z: 60 },
    });
  });

  it("gives an arm no shape of its own, since its links are its shape", () => {
    const build = withGeometry(read(), "arm1", {
      shape: { type: "sphere", r: 5 },
      offset: { x: 0, y: 0, z: 0 },
    });

    expect(unsavedCount(build)).toBe(0);
  });

  it("keeps a shape's label and makes a new shape from the old one's size", () => {
    const build = withGeometry(read(), "table", {
      shape: reshaped({ type: "box", x: 800, y: 600, z: 40 }, "sphere"),
      offset: { x: 0, y: 0, z: 0 },
    });

    expect(frameJson(partOf(build, "table") ?? fail()).geometry).toEqual({
      type: "sphere",
      label: "table top",
      r: 20,
    });
  });
});

describe("what is not saved", () => {
  it("names the frames changed, and nothing once they are put back", () => {
    const moved = withTranslation(read(), "ball", "x", 120);
    const back = withTranslation(moved, "ball", "x", 100);

    expect(unsaved(moved)).toEqual({
      changed: ["ball"],
      added: [],
      removed: [],
    });
    expect(unsavedCount(back)).toBe(0);
  });

  it("forgets every change on discarding", () => {
    let build = withTranslation(read(), "ball", "x", 120);
    build = withObstacle(build, "box-1", "world", ORIGIN);

    const dropped = discarded(build);

    expect(unsavedCount(dropped)).toBe(0);
    expect(changesOf(dropped)).toEqual([]);
    expect(partOf(dropped, "ball")?.translation.x).toBe(100);
  });

  it("saves a moved frame as its whole frame, keeping the fields not changed", () => {
    const build = withTranslation(read(), "table", "y", 25);

    expect(changesOf(build)).toEqual([
      {
        kind: "frame",
        component: "table",
        frame: {
          parent: "world",
          translation: { x: 400, y: 25, z: -20 },
          orientation: {
            type: "euler_angles",
            value: { roll: 0, pitch: 0, yaw: 0.3 },
          },
          geometry: { type: "box", x: 800, y: 600, z: 40, label: "table top" },
        },
      },
    ]);
  });
});

describe("obstacles", () => {
  it("adds an obstacle as viam-server's own obstacle model, hung from any frame", () => {
    const build = withObstacle(
      read(),
      "obstacle-1",
      "table",
      at(0, 0, 70, aboutAxis([0, 0, 1], 90)),
    );

    expect(changesOf(build)).toEqual([
      {
        kind: "add",
        component: {
          name: "obstacle-1",
          api: "rdk:component:generic",
          model: "rdk:builtin:obstacle",
          attributes: {
            geometries: [{ type: "box", x: 100, y: 100, z: 100 }],
          },
          frame: {
            parent: "table",
            translation: { x: 0, y: 0, z: 70 },
            orientation: {
              type: "ov_degrees",
              value: { x: 0, y: 0, z: 1, th: 90 },
            },
          },
        },
      },
    ]);
  });

  it("draws an added obstacle where it would be, as viam-server would give it", () => {
    const build = withObstacle(read(), "obstacle-1", "table", at(0, 0, 70));

    const scene = placeScene(builtSystem(SYSTEM, build), () => 0);

    const table = scene.frames.find((f) => f.name === "table")?.world ?? fail();
    const shape = scene.geometries.find((g) => g.frame === "obstacle-1");
    expect(shape?.shape).toEqual({ kind: "box", x: 100, y: 100, z: 100 });
    const expected = compose(table, at(0, 0, 70));
    expect(shape?.world.x).toBeCloseTo(expected.x, 9);
    expect(shape?.world.z).toBeCloseTo(expected.z, 9);
  });

  it("reshapes a configured obstacle through its geometries, keeping the rest", () => {
    const build = withGeometry(read(), "crate", {
      shape: { type: "box", x: 100, y: 200, z: 400 },
      offset: { x: 0, y: 0, z: 0 },
    });

    expect(changesOf(build)).toContainEqual({
      kind: "attributes",
      component: "crate",
      set: {
        geometries: [
          { type: "box", x: 100, y: 200, z: 400, label: "lid" },
          { type: "sphere", r: 10 },
        ],
      },
    });
  });

  it("takes out an obstacle, forgetting one added and removing one configured", () => {
    let build = withObstacle(read(), "obstacle-1", "world", ORIGIN);
    build = withoutObstacle(build, "obstacle-1");
    build = withoutObstacle(build, "crate");

    expect(changesOf(build)).toEqual([{ kind: "remove", component: "crate" }]);
    expect(
      placeScene(builtSystem(SYSTEM, build), () => 0).frames.map((f) => f.name),
    ).not.toContain("obstacle-1");
  });

  it("takes out only an obstacle, and only one nothing hangs from", () => {
    const hung = withObstacle(read(), "obstacle-1", "crate", ORIGIN);

    expect(removable(read(), "table")).toBe(false);
    expect(removable(hung, "crate")).toBe(false);
    expect(removable(hung, "obstacle-1")).toBe(true);
  });

  it("names a new obstacle with a name nothing has", () => {
    const build = withObstacle(read(), "obstacle-1", "world", ORIGIN);

    expect(freeName(build)).toBe("obstacle-2");
    expect(withObstacle(build, "motor1", "world", ORIGIN)).toBe(build);
  });
});

describe("builtSystem", () => {
  it("gives the frame system unchanged when nothing is", () => {
    expect(builtSystem(SYSTEM, read())).toBe(SYSTEM);
  });

  it("moves a changed frame and what hangs from it", () => {
    const build = placed(
      read(),
      "table",
      at(
        500,
        0,
        -20,
        rotationOf({
          type: "euler_angles",
          value: { roll: 0, pitch: 0, yaw: 0.3 },
        }),
      ),
    );
    const before = placeScene(SYSTEM, () => 0);
    const after = placeScene(builtSystem(SYSTEM, build), () => 0);
    const where = (scene: typeof before, name: string): Placement =>
      scene.frames.find((f) => f.name === name)?.world ?? fail();

    // The table moved 100 mm along the world's x, and the ball on it with it.
    expect(where(after, "ball").x - where(before, "ball").x).toBeCloseTo(
      100,
      6,
    );
    expect(where(after, "ball").y - where(before, "ball").y).toBeCloseTo(0, 6);
    expect(
      relativeTo(where(after, "table"), where(after, "ball")).x,
    ).toBeCloseTo(
      relativeTo(where(before, "table"), where(before, "ball")).x,
      6,
    );
  });
});

function fail(): never {
  throw new Error("missing");
}
