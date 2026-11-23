import { describe, expect, it } from "vitest";
import {
  type Frame,
  type FrameSystem,
  inputSignals,
  placeScene,
} from "./frame-system";
import { aboutAxis, ORIGIN, orientationVector, type Placement } from "./pose";
import {
  baseMotion,
  drivenPlacement,
  mountOf,
  poseSignals,
  trailOf,
} from "./rover";

const frame = (part: Partial<Frame> & { name: string }): Frame => ({
  parent: "world",
  offset: ORIGIN,
  geometry: null,
  model: null,
  inputs: [],
  ...part,
});

const at = (x: number, y: number, z = 0, degrees = 0): Placement => ({
  x,
  y,
  z,
  rotation: aboutAxis([0, 0, 1], degrees),
});

/** A rover started 1 m along x, turned to face -x, with a camera 200 mm ahead on it. */
const rover: FrameSystem = {
  frames: [
    frame({ name: "rover", offset: at(1000, 0, 0, 90), placed_by: "odometry" }),
    frame({ name: "cam", parent: "rover", offset: at(0, 200, 300) }),
  ],
};

const reading =
  (values: Record<string, number>) =>
  (signal: string): number | null =>
    values[signal] ?? null;

describe("drivenPlacement", () => {
  it("turns about z anticlockwise by the heading in degrees", () => {
    const placed = drivenPlacement(10, 20, 90);
    expect(placed?.x).toBe(10);
    expect(placed?.y).toBe(20);
    expect(
      orientationVector(placed?.rotation ?? ORIGIN.rotation).theta,
    ).toBeCloseTo(90, 9);
  });

  it("takes a heading not known as no turn", () => {
    expect(drivenPlacement(1, 2, null)?.rotation).toEqual(ORIGIN.rotation);
  });

  it("has no place while x or y is not known", () => {
    expect(drivenPlacement(null, 2, 0)).toBeNull();
    expect(drivenPlacement(1, Number.NaN, 0)).toBeNull();
  });
});

describe("placeScene, for a base that drives", () => {
  const signals = poseSignals("odometry");

  it("moves the base from where it started by what its source says", () => {
    // Driven 500 mm forwards (its own +y), which from facing -x is towards -x.
    const placed = placeScene(
      rover,
      reading({ [signals.x]: 0, [signals.y]: 500, [signals.theta]: 0 }),
    );
    const base = placed.frames.find((f) => f.name === "rover");
    expect(base?.world.x).toBeCloseTo(500, 9);
    expect(base?.world.y).toBeCloseTo(0, 9);
    expect(base?.unknown).toBe(false);
  });

  it("carries what is mounted on the base with it", () => {
    const placed = placeScene(
      rover,
      reading({ [signals.x]: 0, [signals.y]: 500, [signals.theta]: 0 }),
    );
    const cam = placed.frames.find((f) => f.name === "cam");
    // 200 mm further ahead of the base, so further towards -x.
    expect(cam?.world.x).toBeCloseTo(300, 9);
    expect(cam?.world.z).toBeCloseTo(300, 9);
  });

  it("turns the base by its source's heading", () => {
    const placed = placeScene(
      rover,
      reading({ [signals.x]: 0, [signals.y]: 0, [signals.theta]: 90 }),
    );
    const cam = placed.frames.find((f) => f.name === "cam");
    // Facing -x and turned a further quarter anticlockwise, it faces -y.
    expect(cam?.world.x).toBeCloseTo(1000, 9);
    expect(cam?.world.y).toBeCloseTo(-200, 9);
  });

  it("leaves the base where it started, and says so, while its source has said nothing", () => {
    const placed = placeScene(rover, () => null);
    const base = placed.frames.find((f) => f.name === "rover");
    expect(base?.world.x).toBeCloseTo(1000, 9);
    expect(base?.unknown).toBe(true);
  });

  it("says what drives the base and from where", () => {
    const placed = placeScene(rover, () => null);
    const base = placed.frames.find((f) => f.name === "rover");
    expect(base?.driven?.source).toBe("odometry");
    expect(base?.driven?.origin.x).toBe(1000);
    expect(placed.frames.find((f) => f.name === "cam")?.driven).toBeNull();
  });

  it("reads the source's pose signals among the scene's inputs", () => {
    expect(inputSignals(rover)).toEqual([signals.x, signals.y, signals.theta]);
  });
});

describe("mountOf", () => {
  const system: FrameSystem = {
    frames: [
      frame({ name: "rover", placed_by: "gps" }),
      frame({ name: "mast", parent: "rover", offset: at(0, -100, 500) }),
      frame({ name: "gps", parent: "mast", offset: at(0, 0, 50) }),
      frame({ name: "odometry" }),
    ],
  };

  it("adds up the offsets from the base down to the source", () => {
    const mount = mountOf(system, "rover", "gps");
    expect([mount.x, mount.y, mount.z]).toEqual([0, -100, 550]);
  });

  it("is nothing for a source that does not hang from the base", () => {
    expect(mountOf(system, "rover", "odometry")).toBe(ORIGIN);
    expect(mountOf(system, "rover", "slam")).toBe(ORIGIN);
  });

  it("takes the mounting off, so the base's origin is placed and not the source's", () => {
    // A GPS 100 mm behind the base's origin reading 1 m north: the base is 1.1 m north.
    const motion = baseMotion(at(0, 1000), at(0, -100));
    expect(motion.y).toBeCloseTo(1100, 9);
  });
});

describe("trailOf", () => {
  const sample = (t: number, x: number, y: number, theta = 0) => ({
    tNs: BigInt(t),
    values: [x, y, theta],
  });

  it("places each point as the base's origin would be from where it started", () => {
    const lines = trailOf(
      [sample(0, 0, 0), sample(1, 0, 500)],
      at(1000, 0, 0, 90),
      ORIGIN,
    );
    expect(lines).toHaveLength(1);
    expect(lines[0]?.[1]?.[0]).toBeCloseTo(500, 9);
  });

  it("breaks the line at a gap", () => {
    const lines = trailOf(
      [
        sample(0, 0, 0),
        sample(1, 0, 100),
        sample(2, Number.NaN, Number.NaN),
        sample(3, 0, 300),
        sample(4, 0, 400),
      ],
      ORIGIN,
      ORIGIN,
    );
    expect(lines.map((line) => line.length)).toEqual([2, 2]);
  });

  it("draws no line from a single point", () => {
    expect(trailOf([sample(0, 1, 1)], ORIGIN, ORIGIN)).toEqual([]);
  });

  it("follows a heading not known as no turn", () => {
    const lines = trailOf(
      [
        { tNs: 0n, values: [0, 0, Number.NaN] },
        { tNs: 1n, values: [0, 10, Number.NaN] },
      ],
      ORIGIN,
      at(0, -100),
    );
    expect(lines[0]?.[1]?.[1]).toBeCloseTo(110, 9);
  });
});
