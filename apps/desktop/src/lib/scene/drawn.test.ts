import { describe, expect, it } from "vitest";
import {
  clearedLine,
  coloursEach,
  type DrawnEntity,
  drawnKind,
  drawnList,
  firstColour,
  isDrawn,
  listeningLine,
  MOST_LISTED,
  placeDrawn,
  placementOf,
  type ViamPose,
} from "./drawn";
import type { PlacedScene } from "./frame-system";
import { aboutAxis } from "./pose";

const AT_ORIGIN: ViamPose = {
  x: 0,
  y: 0,
  z: 0,
  o_x: 0,
  o_y: 0,
  o_z: 1,
  theta: 0,
};

const along = (x: number, y = 0, z = 0): ViamPose => ({
  ...AT_ORIGIN,
  x,
  y,
  z,
});

function entity(over: Partial<DrawnEntity> = {}): DrawnEntity {
  return {
    uuid: "aa",
    name: "bench box",
    parent: "world",
    pose: AT_ORIGIN,
    center: AT_ORIGIN,
    shape: { kind: "box", x: 200, y: 100, z: 50 },
    colours: [255, 0, 255],
    opacity: 255,
    invisible: false,
    axes: true,
    revision: 1,
    t_ns: "0",
    ...over,
  };
}

/** A machine with an arm whose end is 500 mm up, turned a quarter about z. */
const scene: PlacedScene = {
  frames: [
    {
      name: "arm1",
      parent: "world",
      world: { x: 0, y: 0, z: 500, rotation: aboutAxis([0, 0, 1], 90) },
      depth: 1,
      unknown: false,
    },
  ],
  geometries: [],
  unplaced: [],
};

describe("placementOf", () => {
  it("turns a Viam orientation vector into the same turn the frame system uses", () => {
    const placed = placementOf({ ...AT_ORIGIN, theta: 90 });

    expect(placed.rotation.z).toBeCloseTo(Math.SQRT1_2, 9);
    expect(placed.rotation.w).toBeCloseTo(Math.SQRT1_2, 9);
  });
});

describe("placeDrawn", () => {
  it("places a thing in the world at its pose, its shape at its centre", () => {
    const placed = placeDrawn(
      [entity({ pose: along(100), center: along(0, 0, 25) })],
      scene,
    ).get("aa");

    expect([placed?.shape.x, placed?.shape.z]).toEqual([100, 25]);
    expect(placed?.lost).toBe(false);
  });

  it("places a thing in a machine's frame where that frame is at the moment shown", () => {
    const placed = placeDrawn(
      [entity({ parent: "arm1", center: along(100, 0, 50) })],
      scene,
    ).get("aa");

    // 100 mm along the arm's x, which is turned to the world's y.
    expect(placed?.shape.x).toBeCloseTo(0, 9);
    expect(placed?.shape.y).toBeCloseTo(100, 9);
    expect(placed?.shape.z).toBeCloseTo(550, 9);
  });

  it("hangs a thing from another drawn thing of its parent's name", () => {
    const placed = placeDrawn(
      [
        entity({ uuid: "base", name: "base", pose: along(0, 0, 100) }),
        entity({ uuid: "tip", name: "tip", parent: "base", pose: along(10) }),
      ],
      null,
    ).get("tip");

    expect([placed?.frame.x, placed?.frame.z, placed?.lost]).toEqual([
      10,
      100,
      false,
    ]);
  });

  it("puts a thing whose parent is nowhere in the world, and says so", () => {
    const placed = placeDrawn([entity({ parent: "gripper" })], scene).get("aa");

    expect([placed?.frame.x, placed?.lost]).toEqual([0, true]);
  });

  it("puts a thing that names itself as its parent in the world", () => {
    const placed = placeDrawn(
      [entity({ name: "loop", parent: "loop", pose: along(10) })],
      null,
    ).get("aa");

    expect([placed?.frame.x, placed?.lost]).toEqual([10, true]);
  });

  it("puts things that hang from each other in a ring in the world", () => {
    const placed = placeDrawn(
      [
        entity({ uuid: "a", name: "a", parent: "b", pose: along(1) }),
        entity({ uuid: "b", name: "b", parent: "a", pose: along(1) }),
      ],
      null,
    );

    expect([...placed.values()].every((p) => Number.isFinite(p.frame.x))).toBe(
      true,
    );
    expect([...placed.values()].some((p) => p.lost)).toBe(true);
  });
});

describe("colours", () => {
  it("takes the caller's first colour for the whole thing", () => {
    expect(firstColour(entity({ colours: [1, 2, 3, 4, 5, 6] }))).toEqual([
      1, 2, 3,
    ]);
  });

  it("uses the scene's own when the caller gave none", () => {
    expect(firstColour(entity({ colours: [] }))).toBeNull();
  });

  it("colours each point of a line only when given one for each", () => {
    expect(coloursEach(entity({ colours: [0, 0, 0, 1, 1, 1] }), 2)).toBe(true);
    expect(coloursEach(entity({ colours: [0, 0, 0] }), 2)).toBe(false);
  });
});

describe("what the scene says", () => {
  it("names what each thing is, with a point count in figures", () => {
    expect(
      drawnKind(
        entity({
          shape: { kind: "points", count: 1500, total: 1500, size: null },
        }),
      ),
    ).toBe("1,500 points");
  });

  it("says how much of a cloud sent in chunks has arrived", () => {
    expect(
      drawnKind(
        entity({
          shape: { kind: "points", count: 500, total: 2500, size: 10 },
        }),
      ),
    ).toBe("500 of 2,500 points");
  });

  it("says plainly what it does not draw", () => {
    expect(drawnKind(entity({ shape: { kind: "model" } }))).toBe(
      "3D model, not drawn",
    );
    expect(isDrawn(entity({ shape: { kind: "model" } }))).toBe(false);
    expect(isDrawn(entity({ invisible: true }))).toBe(false);
  });

  it("lists what is drawn, says where a thing went when its frame is not here, and counts the rest", () => {
    const entities = Array.from({ length: MOST_LISTED + 2 }, (_, i) =>
      entity({ uuid: `e${i}`, name: `thing ${i}`, parent: "gripper" }),
    );

    const list = drawnList(entities, placeDrawn(entities, scene));

    expect(list?.heading).toBe("10 drawn by programs");
    expect(list?.rows).toHaveLength(MOST_LISTED);
    expect(list?.rows[0]).toEqual({
      uuid: "e0",
      name: "thing 0",
      kind: "box",
      where: "in the world: no frame gripper",
    });
    expect(list?.more).toBe(2);
  });

  it("lists nothing when nothing is drawn", () => {
    expect(drawnList([], new Map())).toBeNull();
  });

  it("says why programs cannot draw when the port is taken, and nothing otherwise", () => {
    expect(
      listeningLine({
        state: "failed",
        port: 3030,
        problem: "port 3030 is taken by another program",
      }),
    ).toBe("Programs cannot draw here: port 3030 is taken by another program.");
    expect(listeningLine({ state: "on", port: 3030 })).toBeNull();
    expect(listeningLine({ state: "off" })).toBeNull();
  });

  it("says when the operator cleared everything, while nothing is drawn since", () => {
    const time = (tNs: bigint) => `${tNs} ns`;

    expect([
      clearedLine(40n, 0, time),
      clearedLine(40n, 2, time),
      clearedLine(null, 0, time),
    ]).toEqual(["Drawings cleared at 40 ns.", null, null]);
  });
});
