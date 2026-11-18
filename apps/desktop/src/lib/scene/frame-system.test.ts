import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import viam from "./fixtures/scene-machine.poses.json";
import {
  type FrameSystem,
  inputSignals,
  placeScene,
  poseModel,
} from "./frame-system";
import {
  compose,
  fromOrientationVector,
  invert,
  ORIGIN,
  orientationVector,
  type Placement,
} from "./pose";

/**
 * The scene machine's frame system as `disrupt_machine` gives it, and viam-server's
 * own answers for where each frame is with the arm's joints in three positions
 * (`e2e/fixtures/capture-scene-poses.py`). Agreeing with viam-server to a micrometre
 * means the scene shows what the machine's own planner believes.
 */
const system = scene as FrameSystem;

/** A micrometre, and a millionth of a degree. */
const MM_PLACES = 3;
const DEG_PLACES = 6;

interface ViamPose {
  x?: number;
  y?: number;
  z?: number;
  oX?: number;
  oY?: number;
  oZ?: number;
  theta?: number;
}

function expectAsViamSays(placement: Placement, pose: ViamPose) {
  expect(placement.x).toBeCloseTo(pose.x ?? 0, MM_PLACES);
  expect(placement.y).toBeCloseTo(pose.y ?? 0, MM_PLACES);
  expect(placement.z).toBeCloseTo(pose.z ?? 0, MM_PLACES);
  const ov = orientationVector(placement.rotation);
  expect(ov.oX).toBeCloseTo(pose.oX ?? 0, DEG_PLACES);
  expect(ov.oY).toBeCloseTo(pose.oY ?? 0, DEG_PLACES);
  expect(ov.oZ).toBeCloseTo(pose.oZ ?? 0, DEG_PLACES);
  // Theta means nothing for a frame pointing straight up or down to within rounding.
  expect(ov.theta).toBeCloseTo(pose.theta ?? 0, DEG_PLACES - 2);
}

const inputsOf = (joints: number[]) => (signal: string) => {
  const match = /^arm1\/joint(\d+)$/.exec(signal);
  return match ? (joints[Number(match[1])] ?? null) : null;
};

describe("placeScene, against viam-server", () => {
  for (const [i, c] of viam.cases.entries()) {
    describe(`with the arm's joints at ${c.joints.map((j) => Math.round(j)).join(", ")}`, () => {
      const placed = placeScene(system, inputsOf(c.joints));
      const frame = (name: string) => {
        const found = placed.frames.find((f) => f.name === name);
        if (!found) throw new Error(`no ${name}`);
        return found;
      };

      for (const name of [
        "table",
        "arm1",
        "gripper1",
        "cam1",
        "ball",
      ] as const) {
        it(`places ${name} where viam-server says it is (case ${i})`, () => {
          expectAsViamSays(frame(name).world, c.poses[name]);
        });
      }

      it(`places each of the arm's link shapes where viam-server says (case ${i})`, () => {
        // viam-server gives the arm's shapes relative to the arm's base.
        const base = fromViam(c.poses.arm1_origin);
        const shapes = placed.geometries.filter((g) => g.frame === "arm1");
        expect(shapes).toHaveLength(c.arm_geometries.length);
        for (const expected of c.arm_geometries) {
          const shape = shapes.find((g) => `arm1:${g.link}` === expected.label);
          if (!shape) throw new Error(`no shape for ${expected.label}`);
          expectAsViamSays(invertedOnto(base, shape.world), expected.center);
        }
      });
    });
  }
});

/** A viam pose as a placement. */
function fromViam(pose: ViamPose): Placement {
  return {
    x: pose.x ?? 0,
    y: pose.y ?? 0,
    z: pose.z ?? 0,
    rotation: fromOrientationVector({
      oX: pose.oX ?? 0,
      oY: pose.oY ?? 0,
      oZ: pose.oZ ?? 0,
      theta: pose.theta ?? 0,
    }),
  };
}

/** Where `world` is relative to `base`. */
function invertedOnto(base: Placement, world: Placement): Placement {
  return compose(invert(base), world);
}

describe("placeScene", () => {
  it("lists frames from the world outwards", () => {
    const placed = placeScene(system, () => 0);
    expect(placed.frames.map((f) => f.name)).toEqual([
      "cam1",
      "table",
      "arm1",
      "ball",
      "gripper1",
    ]);
  });

  it("says a frame's joints are unknown when a signal has no value", () => {
    const placed = placeScene(system, () => null);
    expect(placed.frames.find((f) => f.name === "arm1")?.unknown).toBe(true);
    expect(placed.frames.find((f) => f.name === "table")?.unknown).toBe(false);
  });

  it("draws a model's shapes in place of its frame's own", () => {
    const placed = placeScene(system, () => 0);
    // The gripper's model is one link with the same capsule as its frame.
    expect(
      placed.geometries.filter((g) => g.frame === "gripper1"),
    ).toHaveLength(1);
  });

  it("leaves out a frame whose parent is not in the frame system", () => {
    const orphan: FrameSystem = {
      frames: [
        {
          name: "lost",
          parent: "nowhere",
          offset: ORIGIN,
          geometry: null,
          model: null,
          inputs: [],
        },
      ],
    };
    const placed = placeScene(orphan, () => 0);
    expect(placed.frames).toEqual([]);
    expect(placed.unplaced).toEqual(["lost"]);
  });

  it("leaves out frames that hang from each other", () => {
    const loop: FrameSystem = {
      frames: [
        {
          name: "a",
          parent: "b",
          offset: ORIGIN,
          geometry: null,
          model: null,
          inputs: [],
        },
        {
          name: "b",
          parent: "a",
          offset: ORIGIN,
          geometry: null,
          model: null,
          inputs: [],
        },
      ],
    };
    expect(placeScene(loop, () => 0).frames).toEqual([]);
  });
});

describe("poseModel", () => {
  it("slides a prismatic joint along its axis", () => {
    const pose = poseModel(
      {
        links: [
          { id: "carriage", parent: "x", placement: ORIGIN, geometries: [] },
        ],
        joints: [
          {
            id: "x",
            parent: "world",
            kind: "prismatic",
            axis: [1, 0, 0],
            min: 0,
            max: 500,
          },
        ],
      },
      [120],
    );
    expect(pose.end.x).toBeCloseTo(120, 9);
  });
});

describe("inputSignals", () => {
  it("lists the arm's joints once each", () => {
    expect(inputSignals(system)).toEqual([
      "arm1/joint0",
      "arm1/joint1",
      "arm1/joint2",
      "arm1/joint3",
      "arm1/joint4",
      "arm1/joint5",
    ]);
  });
});
