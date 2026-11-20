import { describe, expect, it } from "vitest";
import {
  alongAxis,
  angleAbout,
  axisDirection,
  beginDrag,
  DEFAULT_SNAP,
  dragTo,
  propose,
  type Ray,
  snapTo,
  wrapDegrees,
} from "./gizmo";
import { aboutAxis, NO_TURN, orientationVector, type Placement } from "./pose";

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

/** A ray looking straight down at the ground point (x, y). */
const down = (x: number, y: number): Ray => ({
  origin: [x, y, 1000],
  direction: [0, 0, -1],
});

describe("alongAxis", () => {
  it("should give how far along the axis the ray passes nearest", () => {
    expect(alongAxis(down(250, 40), [100, 0, 0], [1, 0, 0])).toBeCloseTo(
      150,
      9,
    );
    expect(alongAxis(down(-50, 0), [0, 0, 0], [1, 0, 0])).toBeCloseTo(-50, 9);
  });

  it("should give nothing for a ray along the axis", () => {
    expect(alongAxis(down(0, 0), [0, 0, 0], [0, 0, 1])).toBeNull();
  });
});

describe("angleAbout", () => {
  it("should measure a quarter turn round the axis between two rays", () => {
    const a = angleAbout(down(100, 0), [0, 0, 0], [0, 0, 1]) ?? Number.NaN;
    const b = angleAbout(down(0, 100), [0, 0, 0], [0, 0, 1]) ?? Number.NaN;
    expect(wrapDegrees(b - a)).toBeCloseTo(90, 9);
  });

  it("should give nothing for a ray edge-on to the ring", () => {
    expect(
      angleAbout(
        { origin: [-1000, 5, 0], direction: [1, 0, 0] },
        [0, 0, 0],
        [0, 0, 1],
      ),
    ).toBeNull();
  });
});

describe("snapTo and wrapDegrees", () => {
  it("should snap to whole steps with no negative zero", () => {
    expect(snapTo(14, 10)).toBe(10);
    expect(snapTo(15, 10)).toBe(20);
    expect(Object.is(snapTo(-0.4, 10), 0)).toBe(true);
    expect(snapTo(3.3, 0)).toBe(3.3);
  });

  it("should wrap an angle into a half turn either way", () => {
    expect(wrapDegrees(270)).toBe(-90);
    expect(wrapDegrees(-190)).toBe(170);
    expect(wrapDegrees(180)).toBe(180);
  });
});

describe("axisDirection", () => {
  it("should follow the frame's own turn in local space only", () => {
    const turned = at(0, 0, 0, aboutAxis([0, 0, 1], 90));
    const local = axisDirection(turned, 0, "local");
    expect(local[0]).toBeCloseTo(0, 9);
    expect(local[1]).toBeCloseTo(1, 9);
    expect(axisDirection(turned, 0, "world")).toEqual([1, 0, 0]);
  });
});

describe("dragging an arrow", () => {
  const start = at(100, 20, 30);

  it("should move the frame along that axis by as far as the pointer went", () => {
    const drag = beginDrag(start, "translate", 0, "world", down(100, 0));
    if (!drag) throw new Error("no drag");
    const moved = dragTo(drag, down(173.4, 55), null);
    expect(moved.x).toBeCloseTo(173.4, 9);
    expect(moved.y).toBe(20);
    expect(moved.z).toBe(30);
    expect(moved.rotation).toBe(start.rotation);
  });

  it("should land on whole steps of the world's coordinate when snapped", () => {
    const off = at(103, 0, 0);
    const drag = beginDrag(off, "translate", 0, "world", down(103, 0));
    if (!drag) throw new Error("no drag");
    expect(dragTo(drag, down(119, 0), DEFAULT_SNAP).x).toBeCloseTo(120, 9);
    expect(dragTo(drag, down(104, 0), DEFAULT_SNAP).x).toBeCloseTo(100, 9);
  });

  it("should move by whole steps along its own axis when snapped locally", () => {
    const off = at(103, 0, 0);
    const drag = beginDrag(off, "translate", 0, "local", down(103, 0));
    if (!drag) throw new Error("no drag");
    expect(dragTo(drag, down(119, 0), DEFAULT_SNAP).x).toBeCloseTo(123, 9);
  });

  it("should not begin when the eye looks straight along the arrow", () => {
    expect(beginDrag(start, "translate", 2, "world", down(100, 20))).toBeNull();
  });
});

describe("dragging a ring", () => {
  it("should turn the frame about that axis through its origin", () => {
    const start = at(0, 0, 0);
    const drag = beginDrag(start, "rotate", 2, "world", down(100, 0));
    if (!drag) throw new Error("no drag");
    const turned = dragTo(drag, down(0, 100), null);
    expect(turned.x).toBe(0);
    expect(orientationVector(turned.rotation).theta).toBeCloseTo(90, 6);
  });

  it("should turn by whole steps of degrees when snapped", () => {
    const start = at(0, 0, 0);
    const drag = beginDrag(start, "rotate", 2, "world", down(100, 0));
    if (!drag) throw new Error("no drag");
    // 40° round snaps to 45°.
    const r = (40 * Math.PI) / 180;
    const turned = dragTo(
      drag,
      down(100 * Math.cos(r), 100 * Math.sin(r)),
      DEFAULT_SNAP,
    );
    expect(orientationVector(turned.rotation).theta).toBeCloseTo(45, 6);
  });
});

describe("propose", () => {
  it("should give the pose in the world and in the parent's frame", () => {
    const proposal = propose("f:gripper", at(110, 0, 50), at(100, 0, 0));
    expect(proposal.id).toBe("f:gripper");
    expect(proposal.world.x).toBe(110);
    expect(proposal.inParent).toMatchObject({ x: 10, y: 0, z: 50 });
  });
});
