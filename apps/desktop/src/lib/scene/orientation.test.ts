import { describe, expect, it } from "vitest";
import frames from "./fixtures/scene-machine.frames.json";
import {
  ORIENTATION_FIELDS,
  type OrientationType,
  orientationAs,
  rotationOf,
  tidy,
  turnBetween,
} from "./orientation";
import { aboutAxis, multiply, NO_TURN, type Rotation, rotate } from "./pose";

/** The turn viam-server reported for `name` in the scene machine's frame system. */
const reported = (name: string): Rotation => {
  const frame = frames.frames.find((f) => f.name === name);
  if (!frame) throw new Error(`no ${name}`);
  return frame.offset.rotation;
};

const TYPES = Object.keys(ORIENTATION_FIELDS) as OrientationType[];

/** Turns away from the poles, on them, and close to them. */
const TURNS: Rotation[] = [
  NO_TURN,
  aboutAxis([0, 0, 1], 90),
  aboutAxis([1, 0, 0], 180),
  aboutAxis([0, 1, 0], -179.5),
  multiply(aboutAxis([0, 0, 1], 37), aboutAxis([1, 1, 0], 61)),
  multiply(aboutAxis([0, 1, 0], 0.003), aboutAxis([0, 0, 1], 120)),
  aboutAxis([0.2, -0.7, 0.4], 133),
];

describe("rotationOf", () => {
  it("reads Euler angles in radians as viam-server does", () => {
    // The scene machine's table: yaw 0.3 rad.
    const turn = rotationOf({
      type: "euler_angles",
      value: { roll: 0, pitch: 0, yaw: 0.3 },
    });

    expect(turnBetween(turn, reported("table"))).toBeLessThan(1e-9);
  });

  it("reads an orientation vector in degrees as viam-server does", () => {
    const arm = rotationOf({
      type: "ov_degrees",
      value: { x: 0, y: 0, z: 1, th: 90 },
    });
    const camera = rotationOf({
      type: "ov_degrees",
      value: { x: 0, y: 0, z: -1, th: 0 },
    });

    expect(turnBetween(arm, reported("arm1"))).toBeLessThan(1e-9);
    expect(turnBetween(camera, reported("cam1"))).toBeLessThan(1e-9);
  });

  it("turns roll about x, pitch about y and yaw about z, yaw first", () => {
    const turn = rotationOf({
      type: "euler_angles",
      value: { roll: 0.4, pitch: -0.2, yaw: 1.1 },
    });
    const expected = multiply(
      multiply(
        aboutAxis([0, 0, 1], (1.1 * 180) / Math.PI),
        aboutAxis([0, 1, 0], (-0.2 * 180) / Math.PI),
      ),
      aboutAxis([1, 0, 0], (0.4 * 180) / Math.PI),
    );

    expect(turnBetween(turn, expected)).toBeLessThan(1e-9);
  });

  it("reads a quaternion's keys whatever their case", () => {
    const turn = rotationOf({
      type: "quaternion",
      value: { W: Math.SQRT1_2, X: 0, Y: 0, Z: Math.SQRT1_2 },
    });

    expect(turnBetween(turn, aboutAxis([0, 0, 1], 90))).toBeLessThan(1e-9);
  });

  it("reads an axis and angle in radians", () => {
    const turn = rotationOf({
      type: "axis_angles",
      value: { x: 0, y: 2, z: 0, th: Math.PI / 2 },
    });

    expect(turnBetween(turn, aboutAxis([0, 1, 0], 90))).toBeLessThan(1e-9);
  });

  it("reads an orientation vector in radians", () => {
    const turn = rotationOf({
      type: "ov_radians",
      value: { x: 0, y: 0, z: 1, th: Math.PI },
    });

    expect(turnBetween(turn, aboutAxis([0, 0, 1], 180))).toBeLessThan(1e-9);
  });

  it("keeps the direction's longitude within the pole radius, as RDK 1.16 does", () => {
    // Half a degree from straight down, leaning towards -x.
    const lean = (0.5 * Math.PI) / 180;
    const turn = rotationOf({
      type: "ov_degrees",
      value: { x: -Math.sin(lean), y: 0, z: -Math.cos(lean), th: 0 },
    });

    const [x] = rotate(turn, [0, 0, 1]);
    expect(x).toBeCloseTo(-Math.sin(lean), 12);
  });

  it("gives no turn for none, or for a form viam-server does not read", () => {
    expect(rotationOf(null)).toEqual(NO_TURN);
    expect(rotationOf({ type: "nonsense", value: { x: 1 } })).toEqual(NO_TURN);
  });
});

describe("orientationAs", () => {
  for (const type of TYPES) {
    it(`writes ${type} that reads back as the same turn`, () => {
      for (const turn of TURNS) {
        const written = orientationAs(type, turn);

        expect(turnBetween(rotationOf(written), turn)).toBeLessThan(1e-5);
        expect(Object.keys(written.value)).toEqual(
          ORIENTATION_FIELDS[type].map((f) => f.key),
        );
      }
    });
  }

  it("keeps the keys of the quaternion it writes over", () => {
    const written = orientationAs("quaternion", NO_TURN, {
      type: "quaternion",
      value: { W: 1, X: 0, Y: 0, Z: 0 },
    });

    expect(written.value).toEqual({ W: 1, X: 0, Y: 0, Z: 0 });
  });

  it("writes no negative zero and nothing below a millionth of a degree", () => {
    const written = orientationAs("ov_degrees", aboutAxis([0, 0, 1], 1e-12));

    expect(written.value).toEqual({ x: 0, y: 0, z: 1, th: 0 });
    expect(Object.is(written.value.x, -0)).toBe(false);
  });
});

describe("tidy", () => {
  it("rounds to the places asked and never gives negative zero", () => {
    expect(tidy(412.345678, 4)).toBe(412.3457);
    expect(Object.is(tidy(-0.00001, 4), 0)).toBe(true);
  });
});
