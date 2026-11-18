import { describe, expect, it } from "vitest";
import type { PlacedScene } from "./frame-system";
import { type Obstacle, obstaclesNote, placeObstacle } from "./obstacles";
import { aboutAxis, ORIGIN } from "./pose";

const sphere = (parent: string, x = 100): Obstacle => ({
  service: "world",
  name: "ball",
  parent,
  placement: { ...ORIGIN, x },
  geometry: {
    label: "",
    center: ORIGIN,
    shape: { kind: "sphere", radius: 50 },
  },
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
