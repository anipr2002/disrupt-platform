import { describe, expect, it } from "vitest";
import scene from "./fixtures/scene-machine.frames.json";
import { type FrameSystem, placeScene } from "./frame-system";
import {
  applyKey,
  boundsAround,
  boundsOf,
  eyeOf,
  FURTHEST,
  fitFrom,
  fitOrbit,
  grownToHold,
  lookFrom,
  NEAREST,
  type Orbit,
  PAN_STEP,
  panned,
  screenAxes,
  TURN_STEP,
  turned,
  viewKey,
  ZOOM_STEP,
  zoomed,
} from "./view";

const key = (
  k: string,
  shiftKey = false,
  more: Partial<KeyboardEvent> = {},
) => ({
  key: k,
  shiftKey,
  altKey: false,
  ctrlKey: false,
  metaKey: false,
  ...more,
});

const orbit: Orbit = {
  target: [0, 0, 0],
  distance: 1000,
  azimuth: 0,
  elevation: 0,
};

describe("eyeOf", () => {
  it("puts the eye along x at azimuth 0 and level", () => {
    const [x, y, z] = eyeOf(orbit);
    expect([x, y, z].map((n) => Math.round(n))).toEqual([1000, 0, 0]);
  });

  it("puts the eye above at elevation 90", () => {
    const [, , z] = eyeOf({ ...orbit, elevation: 90 });
    expect(z).toBeCloseTo(1000, 6);
  });
});

describe("turned", () => {
  it("keeps the eye short of straight overhead", () => {
    expect(turned(orbit, 0, 200).elevation).toBe(89);
  });

  it("keeps the azimuth within a turn", () => {
    expect(turned({ ...orbit, azimuth: 170 }, 20, 0).azimuth).toBe(-170);
  });
});

describe("panned", () => {
  it("moves the target to the screen's right, which is +y when looking from +x", () => {
    const moved = panned(orbit, 0.1, 0);
    expect(moved.target[1]).toBeCloseTo(100, 6);
    expect(moved.target[0]).toBeCloseTo(0, 6);
  });

  it("moves the target up the screen, which is +z when level", () => {
    expect(panned(orbit, 0, 0.1).target[2]).toBeCloseTo(100, 6);
  });
});

describe("zoomed", () => {
  it("brings the eye closer by the factor", () => {
    expect(zoomed(orbit, 2).distance).toBe(500);
  });

  it("stops at the nearest and furthest", () => {
    expect(zoomed(orbit, 1e9).distance).toBe(NEAREST);
    expect(zoomed(orbit, 1e-9).distance).toBe(FURTHEST);
  });
});

describe("viewKey", () => {
  it("turns the view with the arrows", () => {
    expect(viewKey(key("ArrowLeft"))).toEqual({
      kind: "turn",
      azimuth: TURN_STEP,
      elevation: -0,
    });
    expect(viewKey(key("ArrowUp"))).toEqual({
      kind: "turn",
      azimuth: -0,
      elevation: -TURN_STEP,
    });
  });

  it("moves the view with Shift and the arrows", () => {
    expect(viewKey(key("ArrowRight", true))).toEqual({
      kind: "pan",
      right: PAN_STEP,
      up: 0,
    });
  });

  it("comes closer with plus and goes further with minus", () => {
    expect(viewKey(key("+"))).toEqual({ kind: "zoom", factor: ZOOM_STEP });
    expect(viewKey(key("="))).toEqual({ kind: "zoom", factor: ZOOM_STEP });
    expect(viewKey(key("-"))).toEqual({ kind: "zoom", factor: 1 / ZOOM_STEP });
  });

  it("shows everything again with 0 or Home", () => {
    expect(viewKey(key("0"))).toEqual({ kind: "reset" });
    expect(viewKey(key("Home"))).toEqual({ kind: "reset" });
  });

  it("leaves the app's shortcuts alone", () => {
    expect(viewKey(key("ArrowLeft", false, { metaKey: true }))).toBeNull();
    expect(viewKey(key("k", false, { ctrlKey: true }))).toBeNull();
  });

  it("leaves other keys alone", () => {
    expect(viewKey(key("a"))).toBeNull();
  });
});

describe("applyKey", () => {
  it("goes home on reset", () => {
    const home = { ...orbit, distance: 42 };
    expect(applyKey(orbit, { kind: "reset" }, home)).toBe(home);
  });
});

describe("fitOrbit", () => {
  const placed = placeScene(scene as FrameSystem, () => 0);

  it("looks at the middle of everything placed", () => {
    const bounds = boundsOf(placed);
    const fit = fitOrbit(bounds);
    if (!bounds) throw new Error("no bounds");
    expect(fit.target[0]).toBeCloseTo((bounds.min[0] + bounds.max[0]) / 2, 6);
  });

  it("stands far enough back to see all of it", () => {
    const bounds = boundsOf(placed);
    if (!bounds) throw new Error("no bounds");
    const fit = fitOrbit(bounds);
    const [ex, ey, ez] = eyeOf(fit);
    for (const corner of [bounds.min, bounds.max]) {
      const reach = Math.hypot(corner[0] - ex, corner[1] - ey, corner[2] - ez);
      expect(reach).toBeGreaterThan(0);
    }
    const half =
      Math.hypot(
        bounds.max[0] - bounds.min[0],
        bounds.max[1] - bounds.min[1],
        bounds.max[2] - bounds.min[2],
      ) / 2;
    expect(fit.distance).toBeGreaterThan(half);
  });

  it("looks at a metre around the origin when nothing is placed", () => {
    expect(fitOrbit(null).target).toEqual([0, 0, 250]);
  });
});

describe("boundsOf", () => {
  it("is null for an empty scene", () => {
    expect(boundsOf({ frames: [], geometries: [], unplaced: [] })).toBeNull();
  });

  it("reaches as far as a ball's radius past its centre", () => {
    const placed = placeScene(scene as FrameSystem, () => 0);
    const ball = placed.geometries.find((g) => g.frame === "ball");
    if (!ball) throw new Error("no ball");
    const bounds = boundsOf({ frames: [], geometries: [ball], unplaced: [] });
    expect(bounds?.max[2]).toBeCloseTo(ball.world.z + 50, 6);
  });
});

describe("fitFrom", () => {
  it("should fit the box but keep where the eye looks from", () => {
    const from = { ...orbit, azimuth: 30, elevation: 10 };
    const box = boundsAround([100, 200, 300], 50);
    const fitted = fitFrom(from, box);
    expect(fitted.target).toEqual([100, 200, 300]);
    expect(fitted.azimuth).toBe(30);
    expect(fitted.elevation).toBe(10);
    expect(fitted.distance).toBe(fitOrbit(box).distance);
  });
});

describe("screenAxes", () => {
  it("should show x to the right and z up when looking from the front", () => {
    const [x, y, z] = screenAxes(lookFrom(orbit, "front"));
    expect(x[0]).toBeCloseTo(1, 9);
    expect(x[1]).toBeCloseTo(0, 9);
    expect(y[0]).toBeCloseTo(0, 9);
    expect(z[1]).toBeCloseTo(1, 9);
  });

  it("should show y up when looking from above", () => {
    const [, y] = screenAxes(lookFrom(orbit, "top"));
    expect(y[1]).toBeGreaterThan(0.99);
  });
});

describe("lookFrom", () => {
  it("should keep the target and distance, and look from the side along x", () => {
    const side = lookFrom({ ...orbit, target: [1, 2, 3] }, "side");
    expect(side).toMatchObject({ target: [1, 2, 3], azimuth: 0, elevation: 0 });
    const [ex] = eyeOf(side);
    expect(ex).toBeCloseTo(1 + orbit.distance, 9);
  });
});

describe("grownToHold", () => {
  const placedAt = (...xs: number[]) => ({
    frames: xs.map((x, i) => ({
      name: `f${i}`,
      parent: "world",
      world: { x, y: 0, z: 0, rotation: { w: 1, x: 0, y: 0, z: 0 } },
      depth: 1,
      unknown: false,
    })),
    geometries: [],
    unplaced: [],
  });
  const bounds = {
    min: [-100, -100, -100] as const,
    max: [100, 100, 100] as const,
  };

  it("leaves bounds alone while every frame is inside them", () => {
    expect(grownToHold(bounds, placedAt(0, 50))).toBeNull();
  });

  it("grows to hold a frame that has left, with room to spare", () => {
    const grown = grownToHold(bounds, placedAt(0, 900));
    expect(grown?.max[0]).toBeGreaterThan(900);
    expect(grown?.min[0]).toBeLessThan(-100);
    expect(grown?.min[1]).toBeLessThanOrEqual(-100);
  });

  it("has nothing to grow from before the scene has been fitted", () => {
    expect(grownToHold(null, placedAt(900))).toBeNull();
  });
});
