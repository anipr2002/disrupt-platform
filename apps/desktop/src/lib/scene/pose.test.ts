import { describe, expect, it } from "vitest";
import rdk from "./fixtures/orientation-vectors.json";
import {
  aboutAxis,
  along,
  compose,
  distance,
  fromOrientationVector,
  invert,
  NO_TURN,
  ORIGIN,
  orientationVector,
  type Rotation,
  rotate,
} from "./pose";

const CLOSE = 9;

function expectSameTurn(a: Rotation, b: Rotation) {
  // q and -q are the same turn.
  const dot = a.w * b.w + a.x * b.x + a.y * b.y + a.z * b.z;
  expect(Math.abs(dot)).toBeCloseTo(1, CLOSE);
}

describe("rotate", () => {
  it("turns x into y a quarter turn about z", () => {
    const [x, y, z] = rotate(aboutAxis([0, 0, 1], 90), [1, 0, 0]);
    expect(x).toBeCloseTo(0, CLOSE);
    expect(y).toBeCloseTo(1, CLOSE);
    expect(z).toBeCloseTo(0, CLOSE);
  });
});

describe("compose", () => {
  it("moves the inner placement along the outer's turned axes", () => {
    const outer = { x: 10, y: 0, z: 0, rotation: aboutAxis([0, 0, 1], 90) };
    const placed = compose(outer, { ...ORIGIN, x: 5 });
    expect(placed.x).toBeCloseTo(10, CLOSE);
    expect(placed.y).toBeCloseTo(5, CLOSE);
  });

  it("is undone by the inverse", () => {
    const p = { x: 3, y: -4, z: 12, rotation: aboutAxis([1, 2, 3], 37) };
    const back = compose(p, invert(p));
    expect(back.x).toBeCloseTo(0, CLOSE);
    expect(back.y).toBeCloseTo(0, CLOSE);
    expect(back.z).toBeCloseTo(0, CLOSE);
    expectSameTurn(back.rotation, NO_TURN);
  });
});

describe("along", () => {
  it("moves the given distance whatever the axis's length", () => {
    expect(along([0, 0, 2], 7).z).toBeCloseTo(7, CLOSE);
  });

  it("moves nothing along an axis of no length", () => {
    expect(along([0, 0, 0], 7)).toEqual(ORIGIN);
  });
});

describe("distance", () => {
  it("is straight-line millimetres between origins", () => {
    expect(distance(ORIGIN, { ...ORIGIN, x: 3, y: 4 })).toBe(5);
  });
});

describe("orientationVector", () => {
  it("points up with no turn for no turn", () => {
    expect(orientationVector(NO_TURN)).toEqual({
      oX: 0,
      oY: 0,
      oZ: 1,
      theta: 0,
    });
  });

  it("gives theta for a turn about z", () => {
    expect(orientationVector(aboutAxis([0, 0, 1], 30)).theta).toBeCloseTo(
      30,
      CLOSE,
    );
  });

  it("points straight down after a half turn about y", () => {
    const ov = orientationVector(aboutAxis([0, 1, 0], 180));
    expect(ov.oZ).toBeCloseTo(-1, CLOSE);
    expect(ov.theta).toBeCloseTo(0, CLOSE);
  });

  it.each([
    {
      oX: 0.4112046622537327,
      oY: 0.9000098720656606,
      oZ: 0.144543958452599,
      theta: -156.33764670568348,
    },
    {
      oX: 0.0649106312906801,
      oY: 0.9951889138122435,
      oZ: 0.07338689100003827,
      theta: 84.66569435017509,
    },
    { oX: 0, oY: 0, oZ: -1, theta: 45 },
  ])("reads back the orientation vector a turn was made from: %o", (ov) => {
    const back = orientationVector(fromOrientationVector(ov));
    expect(back.oX).toBeCloseTo(ov.oX, CLOSE);
    expect(back.oY).toBeCloseTo(ov.oY, CLOSE);
    expect(back.oZ).toBeCloseTo(ov.oZ, CLOSE);
    expect(back.theta).toBeCloseTo(ov.theta, CLOSE);
  });
});

/** Within float rounding of what RDK computes. */
const EXACT = 1e-12;

function expectTurn(got: Rotation, want: Rotation, name: string) {
  // q and -q are the same turn.
  const sign =
    got.w * want.w + got.x * want.x + got.y * want.y + got.z * want.z < 0
      ? -1
      : 1;
  const off = Math.max(
    Math.abs(got.w - sign * want.w),
    Math.abs(got.x - sign * want.x),
    Math.abs(got.y - sign * want.y),
    Math.abs(got.z - sign * want.z),
  );
  expect(off, name).toBeLessThan(EXACT);
}

/** Degrees between two thetas, the short way round. */
function thetaOff(a: number, b: number): number {
  return Math.abs(((((a - b + 540) % 360) + 360) % 360) - 180);
}

// Made by RDK 1.16 itself (`modules/robot/ovfixture`): orientation vectors at and
// around the poles, inside RDK's pole radius and outside it, the turn RDK reads each
// as and the vector it writes that turn back as.
describe("orientation vectors as RDK reads and writes them near the poles", () => {
  it.each(rdk.map((c) => [c.name, c] as const))("reads %s", (name, c) => {
    const { x, y, z, th } = c.vector;
    expectTurn(
      fromOrientationVector({ oX: x, oY: y, oZ: z, theta: th }),
      c.quaternion,
      name,
    );
  });

  it.each(rdk.map((c) => [c.name, c] as const))("writes %s", (name, c) => {
    const got = orientationVector(c.quaternion);
    expect(Math.abs(got.oX - c.back.x), name).toBeLessThan(EXACT);
    expect(Math.abs(got.oY - c.back.y), name).toBeLessThan(EXACT);
    expect(Math.abs(got.oZ - c.back.z), name).toBeLessThan(EXACT);
    expect(thetaOff(got.theta, c.back.th), name).toBeLessThan(1e-6);
  });

  it.each(
    rdk.map((c) => [c.name, c] as const),
  )("comes back from %s", (name, c) => {
    expectTurn(
      fromOrientationVector(orientationVector(c.quaternion)),
      c.quaternion,
      name,
    );
  });
});
