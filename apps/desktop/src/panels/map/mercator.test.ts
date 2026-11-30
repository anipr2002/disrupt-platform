import { describe, expect, it } from "vitest";
import {
  clampView,
  DEEPEST_ZOOM,
  fitView,
  fromScreen,
  lengthText,
  MOST_LATITUDE,
  metresPerPixel,
  panBy,
  project,
  regionFor,
  regionHolds,
  roundLength,
  toScreen,
  unproject,
  type View,
  visibleTiles,
  WIDEST_ZOOM,
  worldPixels,
  zoomAbout,
} from "./mercator";

describe("project", () => {
  it("should put latitude 0, longitude 0 at the middle of the square", () => {
    expect(project(0, 0)).toEqual([0.5, 0.5]);
  });

  it("should put a place in the tile web maps draw it in", () => {
    // San Francisco's City Hall is in OpenStreetMap's tile 10/163/395.
    const [x, y] = project(37.7793, -122.4193);

    expect([Math.floor(x * 1024), Math.floor(y * 1024)]).toEqual([163, 395]);
  });

  it("should hold a latitude past Mercator's limit at the square's edge", () => {
    expect(project(89.9, -180)).toEqual(project(MOST_LATITUDE, -180));
    expect(project(MOST_LATITUDE, -180)[1]).toBeCloseTo(0, 12);
  });
});

describe("unproject", () => {
  it("should give back the place a point was projected from", () => {
    const [x, y] = project(49.7913, 9.9534);

    const { lat, lon } = unproject(x, y);

    expect(lat).toBeCloseTo(49.7913, 10);
    expect(lon).toBeCloseTo(9.9534, 10);
  });
});

describe("metresPerPixel", () => {
  it("should span the equator's 40,075 km in 256 pixels at zoom 0", () => {
    expect(metresPerPixel(0, 0)).toBeCloseTo(156_543.034, 3);
  });

  it("should halve with each zoom level and with the cosine of the latitude", () => {
    expect(metresPerPixel(60, 1)).toBeCloseTo(metresPerPixel(0, 0) / 4, 6);
  });
});

describe("clampView", () => {
  it("should keep the zoom between the widest and the deepest", () => {
    expect(clampView({ x: 0.5, y: 0.5, zoom: 40 }).zoom).toBe(DEEPEST_ZOOM);
    expect(clampView({ x: 0.5, y: 0.5, zoom: -3 }).zoom).toBe(WIDEST_ZOOM);
  });

  it("should wrap the longitude round the world", () => {
    expect(clampView({ x: 1.25, y: 0.5, zoom: 3 }).x).toBeCloseTo(0.25, 12);
    expect(clampView({ x: -0.25, y: 0.5, zoom: 3 }).x).toBeCloseTo(0.75, 12);
  });

  it("should stop the latitude at the square's top and bottom", () => {
    expect(clampView({ x: 0.5, y: 1.4, zoom: 3 }).y).toBe(1);
    expect(clampView({ x: 0.5, y: -0.1, zoom: 3 }).y).toBe(0);
  });
});

describe("panBy", () => {
  it("should move the view against the drag, by the world's pixels at its zoom", () => {
    const view = panBy({ x: 0.5, y: 0.5, zoom: 2 }, 256, -128);

    expect(view).toEqual({ x: 0.25, y: 0.625, zoom: 2 });
  });
});

describe("zoomAbout", () => {
  it("should keep the place under the pointer under it", () => {
    const before: View = { x: 0.5, y: 0.5, zoom: 5 };
    const under = fromScreen(before, 400, 400, 100, 300);

    const after = zoomAbout(before, 1.5, 100, 300, 400, 400);

    expect(toScreen(after, 400, 400, ...under)).toEqual([
      expect.closeTo(100, 9),
      expect.closeTo(300, 9),
    ]);
    expect(after.zoom).toBe(6.5);
  });

  it("should zoom no deeper than the deepest", () => {
    expect(
      zoomAbout({ x: 0.5, y: 0.5, zoom: 23 }, 4, 0, 0, 400, 400).zoom,
    ).toBe(DEEPEST_ZOOM);
  });
});

describe("toScreen and fromScreen", () => {
  it("should put the view's centre at the middle of the map", () => {
    expect(toScreen({ x: 0.3, y: 0.6, zoom: 4 }, 640, 480, 0.3, 0.6)).toEqual([
      320, 240,
    ]);
  });

  it("should undo each other", () => {
    const view: View = { x: 0.3, y: 0.6, zoom: 4.25 };

    const point = fromScreen(view, 640, 480, 17, 401);

    expect(toScreen(view, 640, 480, ...point)).toEqual([
      expect.closeTo(17, 9),
      expect.closeTo(401, 9),
    ]);
  });
});

describe("fitView", () => {
  it("should zoom so the bounds fill the map, centred on them", () => {
    // Half the world across in 512 pixels: the world is 1024 pixels, zoom 2.
    expect(
      fitView([0.25, 0.25, 0.75, 0.75], 512, 512, 0, DEEPEST_ZOOM),
    ).toEqual({ x: 0.5, y: 0.5, zoom: 2 });
  });

  it("should leave the margin around the bounds", () => {
    // Wider than tall, so the width decides.
    const view = fitView([0.25, 0.4, 0.75, 0.6], 532, 532, 10, DEEPEST_ZOOM);

    expect(view.zoom).toBeCloseTo(2, 12);
  });

  it("should zoom no deeper than asked for a single point", () => {
    expect(fitView([0.5, 0.5, 0.5, 0.5], 512, 512, 10, 18).zoom).toBe(18);
  });
});

describe("visibleTiles", () => {
  it("should cover a map with whole tiles where it shows them exactly", () => {
    const tiles = visibleTiles({ x: 0.5, y: 0.5, zoom: 1 }, 512, 512, 1);

    expect(tiles.map((t) => [t.tile.x, t.tile.y, t.left, t.top])).toEqual(
      expect.arrayContaining([
        [0, 0, 0, 0],
        [1, 0, 256, 0],
        [0, 1, 0, 256],
        [1, 1, 256, 256],
      ]),
    );
  });

  it("should fetch no tile beyond a map whose edge falls on a tile's edge", () => {
    expect(visibleTiles({ x: 0.5, y: 0.5, zoom: 1 }, 512, 512, 1)).toHaveLength(
      4,
    );
  });

  it("should wrap columns round the world", () => {
    const tiles = visibleTiles({ x: 0.01, y: 0.5, zoom: 2 }, 512, 256, 2);

    expect(new Set(tiles.map((t) => t.tile.x))).toEqual(new Set([3, 0, 1]));
  });

  it("should stop rows at the top of the world", () => {
    const tiles = visibleTiles({ x: 0.5, y: 0, zoom: 2 }, 256, 512, 2);

    expect(Math.min(...tiles.map((t) => t.tile.y))).toBe(0);
  });

  it("should list the tile under the middle first", () => {
    const tiles = visibleTiles({ x: 0.3, y: 0.3, zoom: 3 }, 800, 600, 3);
    const first = tiles[0];

    expect(first.left <= 400 && first.left + first.size >= 400).toBe(true);
    expect(first.top <= 300 && first.top + first.size >= 300).toBe(true);
  });

  it("should draw a tile of a shallower zoom larger, by the zooms between", () => {
    const tiles = visibleTiles({ x: 0.5, y: 0.5, zoom: 3.5 }, 400, 400, 2);

    expect(tiles[0].size).toBeCloseTo(256 * 2 ** 1.5, 9);
  });
});

describe("regionFor and regionHolds", () => {
  it("should ask for what is shown and half as much again on each side, in whole tiles", () => {
    // The centre is 131,072 px across at zoom 10; 800 × 600 shown, so 800 and 600 either
    // side, out to the tile edges.
    expect(regionFor({ x: 0.5, y: 0.5, zoom: 10 }, 800, 600, 10)).toEqual([
      130_048, 130_304, 132_096, 131_840,
    ]);
  });

  it("should ask for the same region after a small pan", () => {
    const view: View = { x: 0.5, y: 0.5, zoom: 10 };

    expect(regionFor(panBy(view, 3, -2), 800, 600, 10)).toEqual(
      regionFor(view, 800, 600, 10),
    );
  });

  it("should hold what is shown of the view it was made for", () => {
    const view: View = { x: 0.5, y: 0.5, zoom: 10.5 };

    expect(regionHolds(regionFor(view, 800, 600, 10), view, 800, 600, 10)).toBe(
      true,
    );
  });

  it("should not hold a view panned past it", () => {
    const view: View = { x: 0.5, y: 0.5, zoom: 10 };
    const region = regionFor(view, 800, 600, 10);

    expect(regionHolds(region, panBy(view, -2000, 0), 800, 600, 10)).toBe(
      false,
    );
  });
});

describe("worldPixels", () => {
  it("should be 256 pixels at zoom 0, doubling each level", () => {
    expect([0, 1, 17].map(worldPixels)).toEqual([256, 512, 256 * 2 ** 17]);
  });
});

describe("roundLength and lengthText", () => {
  it("should take the round length of 1, 2 or 5 a power of ten no longer than asked", () => {
    expect([7, 23, 150, 999, 1000].map(roundLength)).toEqual([
      5, 20, 100, 500, 1000,
    ]);
  });

  it("should give no length for nothing", () => {
    expect([0, -1, Number.NaN].map(roundLength)).toEqual([0, 0, 0]);
  });

  it("should write a length in metres below a kilometre, in kilometres from one", () => {
    expect([500, 1000, 2000].map(lengthText)).toEqual([
      "500 m",
      "1 km",
      "2 km",
    ]);
  });
});
