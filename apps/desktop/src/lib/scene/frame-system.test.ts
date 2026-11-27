import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import viam from "./fixtures/scene-machine.poses.json";
import {
  type FrameSystem,
  inputSignals,
  jointOrder,
  type Model,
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

  it("gives each shape the place it is centred from: its link's start, or its frame's origin", () => {
    const placed = placeScene(system, inputsOf([10, -20, 30, 0, 45, 0]));
    expect(placed.geometries.length).toBeGreaterThan(0);
    for (const geometry of placed.geometries) {
      const frame = system.frames.find((f) => f.name === geometry.frame);
      const centre =
        geometry.link === null
          ? frame?.geometry?.center
          : frame?.model?.links
              .find((l) => l.id === geometry.link)
              ?.geometries.find((g) => g.label === geometry.label)?.center;
      expect(centre).toBeDefined();
      const world = compose(geometry.start, centre ?? ORIGIN);
      expect(world.x).toBeCloseTo(geometry.world.x, 9);
      expect(world.y).toBeCloseTo(geometry.world.y, 9);
      expect(world.z).toBeCloseTo(geometry.world.z, 9);
      expect(world.rotation.w).toBeCloseTo(geometry.world.rotation.w, 9);
    }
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

  /**
   * A body as a humanoid's: from the pelvis, two legs of two joints and a waist of
   * one, the waist listed first, with the torso after the waist as its output. The
   * same tree as `kinematics.rs`'s tests.
   */
  const along = (x: number) => ({ ...ORIGIN, x });
  const link = (id: string, parent: string, x: number) => ({
    id,
    parent,
    placement: along(x),
    geometries: [],
  });
  const joint = (id: string, parent: string) => ({
    id,
    parent,
    kind: "revolute" as const,
    axis: [0, 0, 1] as [number, number, number],
    min: null,
    max: null,
  });
  const body: Model = {
    links: [
      link("pelvis", "world", 0),
      link("left_thigh", "left_hip", -400),
      link("left_shin", "left_knee", -400),
      link("right_thigh", "right_hip", -400),
      link("right_shin", "right_knee", -400),
      link("torso", "waist", 50),
    ],
    joints: [
      joint("waist", "pelvis"),
      joint("left_hip", "pelvis"),
      joint("left_knee", "left_thigh"),
      joint("right_hip", "pelvis"),
      joint("right_knee", "right_thigh"),
    ],
    output: "torso",
  };

  it("orders a tree's joints a level at a time, each by name, as viam-server does", () => {
    expect(jointOrder(body).map((j) => j.id)).toEqual([
      "left_hip",
      "right_hip",
      "waist",
      "left_knee",
      "right_knee",
    ]);
  });

  it("gives a tree's joints their values in that order", () => {
    // The waist is the third value, though it is listed first.
    const pose = poseModel(body, [0, 0, 90, 0, 0]);
    expect(pose.end.x).toBeCloseTo(0, 9);
    expect(pose.end.y).toBeCloseTo(50, 9);
  });

  it("ends a tree at its output, not its last leaf", () => {
    const pose = poseModel(body, [0, 0, 0, 0, 0]);
    expect(pose.end.x).toBeCloseTo(50, 9);
    expect(pose.end.y).toBeCloseTo(0, 9);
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
