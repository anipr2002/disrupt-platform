import { describe, expect, it } from "vitest";
import type { PlacedScene } from "./frame-system";
import {
  builtKey,
  isDrawnShape,
  lookOf,
  MOST_LISTED,
  type Obstacle,
  obstacleKind,
  obstaclesNote,
  placeObstacle,
  QUIET_OPACITY,
  type StoreState,
  storeGroups,
  troubleLines,
} from "./obstacles";
import { aboutAxis, ORIGIN } from "./pose";

const sphere = (parent: string, x = 100): Obstacle => ({
  service: "world",
  uuid: "6261",
  name: "ball",
  parent,
  placement: { ...ORIGIN, x },
  geometry: {
    label: "",
    center: ORIGIN,
    shape: { kind: "sphere", radius: 50 },
  },
  colour: null,
  opacity: null,
  invisible: false,
});

const scene: PlacedScene = {
  frames: [
    {
      name: "cam1",
      parent: "world",
      world: { x: 500, y: 0, z: 800, rotation: aboutAxis([0, 0, 1], 90) },
      depth: 1,
      unknown: false,
    },
  ],
  geometries: [],
  unplaced: [],
};

describe("placeObstacle", () => {
  it("places an obstacle in the world where it says", () => {
    expect(placeObstacle(sphere("world"), scene)?.x).toBe(100);
  });

  it("places an obstacle in a part's frame relative to that part", () => {
    const placed = placeObstacle(sphere("cam1"), scene);
    // 100 mm along the camera's x, which is turned to the world's y.
    expect(placed?.x).toBeCloseTo(500, 9);
    expect(placed?.y).toBeCloseTo(100, 9);
    expect(placed?.z).toBeCloseTo(800, 9);
  });

  it("places nothing in a frame the scene does not have", () => {
    expect(placeObstacle(sphere("nowhere"), scene)).toBeNull();
  });

  it("places nothing for an obstacle with no shape", () => {
    expect(
      placeObstacle({ ...sphere("world"), geometry: null }, scene),
    ).toBeNull();
  });
});

describe("obstaclesNote", () => {
  it("says nothing when nothing is reported", () => {
    expect(obstaclesNote([])).toBeNull();
  });

  it("counts the obstacles each store reports", () => {
    expect(obstaclesNote([sphere("world"), sphere("world")])).toBe(
      "2 obstacles reported by world",
    );
  });

  it("says one obstacle in the singular", () => {
    expect(obstaclesNote([sphere("world")])).toBe(
      "1 obstacle reported by world",
    );
  });
});

describe("lookOf", () => {
  it("is the scene's quiet grey, seen through, when the store gives no colour", () => {
    expect(lookOf(sphere("world"))).toEqual({
      colour: null,
      opacity: QUIET_OPACITY,
    });
  });

  it("is the store's colour and opacity when it gives them", () => {
    expect(
      lookOf({ ...sphere("world"), colour: [79, 70, 229], opacity: 0.3 }),
    ).toEqual({ colour: [79, 70, 229], opacity: 0.3 });
  });

  it("is solid in the store's colour when it gives no opacity", () => {
    expect(lookOf({ ...sphere("world"), colour: [255, 0, 0] }).opacity).toBe(1);
  });

  it("keeps an opacity out of range within 0 and 1", () => {
    expect(lookOf({ ...sphere("world"), opacity: 1.5 }).opacity).toBe(1);
  });
});

describe("builtKey", () => {
  it("stays the same when a thing only moves", () => {
    expect(builtKey(sphere("world", 1))).toBe(builtKey(sphere("world", 2)));
  });

  it("changes when a thing is recoloured", () => {
    expect(builtKey({ ...sphere("world"), colour: [1, 2, 3] })).not.toBe(
      builtKey(sphere("world")),
    );
  });

  it("changes when a thing is resized", () => {
    const larger: Obstacle = {
      ...sphere("world"),
      geometry: {
        label: "",
        center: ORIGIN,
        shape: { kind: "sphere", radius: 60 },
      },
    };
    expect(builtKey(larger)).not.toBe(builtKey(sphere("world")));
  });
});

describe("isDrawnShape", () => {
  it("draws boxes, balls and capsules", () => {
    expect(isDrawnShape(sphere("world"))).toBe(true);
  });

  it("does not draw a thing its store hid", () => {
    expect(isDrawnShape({ ...sphere("world"), invisible: true })).toBe(false);
  });

  it("does not draw a mesh", () => {
    const mesh: Obstacle = {
      ...sphere("world"),
      geometry: {
        label: "",
        center: ORIGIN,
        shape: { kind: "mesh", content_type: "ply" },
      },
    };
    expect(isDrawnShape(mesh)).toBe(false);
  });
});

describe("obstacleKind", () => {
  const shaped = (shape: NonNullable<Obstacle["geometry"]>["shape"]) => ({
    ...sphere("world"),
    geometry: { label: "", center: ORIGIN, shape },
  });

  it("gives a box's size in millimetres", () => {
    expect(obstacleKind(shaped({ kind: "box", x: 300, y: 40, z: 12.5 }))).toBe(
      "box 300 × 40 × 12.5 mm",
    );
  });

  it("gives a ball's and a capsule's size across", () => {
    expect(obstacleKind(sphere("world"))).toBe("ball 100 mm across");
    expect(
      obstacleKind(shaped({ kind: "capsule", radius: 125, length: 1000 })),
    ).toBe("capsule 1,000 mm long, 250 across");
  });

  it("says a cloud of points is not drawn", () => {
    expect(obstacleKind(shaped({ kind: "points" }))).toBe("points, not drawn");
  });

  it("says when its store hid it", () => {
    expect(obstacleKind({ ...sphere("world"), invisible: true })).toBe(
      "ball 100 mm across, hidden by its store",
    );
  });
});

const streaming = (store: string): StoreState => ({
  store,
  state: "streaming",
  since_ns: "0",
});

describe("storeGroups", () => {
  const named = (name: string, service = "world"): Obstacle => ({
    ...sphere("world"),
    name,
    uuid: name,
    service,
  });

  it("names each store with how many things it holds, and each thing", () => {
    const groups = storeGroups(
      [named("a"), named("b"), named("c", "shelf")],
      [streaming("world"), streaming("shelf")],
      () => false,
    );

    expect(groups.map((g) => [g.heading, g.rows.map((r) => r.name)])).toEqual([
      ["world holds 2 things", ["a", "b"]],
      ["shelf holds 1 thing", ["c"]],
    ]);
  });

  it("counts the things past the first few rather than naming them", () => {
    const many = Array.from({ length: MOST_LISTED + 3 }, (_, i) =>
      named(`n${i}`),
    );

    const [group] = storeGroups(many, [streaming("world")], () => false);

    expect([group?.rows.length, group?.more]).toEqual([MOST_LISTED, 3]);
  });

  it("says when a thing's frame is not in the scene", () => {
    const [group] = storeGroups(
      [{ ...named("a"), parent: "gone" }],
      [],
      () => true,
    );

    expect(group?.rows[0]?.where).toBe("not drawn: no frame gone");
  });

  it("says quietly when a store is polled, and why", () => {
    const [group] = storeGroups(
      [named("a")],
      [
        {
          store: "world",
          state: "polling",
          why: "unimplemented",
          since_ns: "0",
        },
      ],
      () => false,
    );

    expect(group?.polled).toEqual({
      line: "Asked twice a second: it cannot stream",
      why: "unimplemented",
    });
  });
});

describe("troubleLines", () => {
  const time = (tNs: bigint) => `t${tNs}`;

  it("names a store that has not answered, since when, and what is kept", () => {
    expect(
      troubleLines(
        [
          {
            store: "world",
            state: "silent",
            reason: "timed out waiting for ListUUIDs (2000 ms)",
            since_ns: "12",
          },
        ],
        [sphere("world")],
        time,
      ),
    ).toEqual([
      "world has not answered since t12: timed out waiting for ListUUIDs (2000 ms). Showing the 1 thing it last held.",
    ]);
  });

  it("names a store viam-server says has failed, with its reason", () => {
    expect(
      troubleLines(
        [
          {
            store: "broken",
            state: "failed",
            reason: 'geometry type "mesh" is not box, sphere or capsule.',
            since_ns: "5",
          },
        ],
        [],
        time,
      ),
    ).toEqual([
      'broken has failed since t5: geometry type "mesh" is not box, sphere or capsule.',
    ]);
  });

  it("says nothing of stores that answer", () => {
    expect(troubleLines([streaming("world")], [], time)).toEqual([]);
  });
});
