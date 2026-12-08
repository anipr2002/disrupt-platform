import { describe, expect, it } from "vitest";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import {
  axesOf,
  dataBounds,
  fromScreen,
  legendOf,
  lookOf,
  nearestPoint,
  numberOf,
  panned,
  pathOf,
  type Series,
  toScreen,
  zoomed,
} from "./plot2d";

const series = (more: Partial<Series>): Series => ({
  kind: "line",
  label: null,
  order: null,
  backgroundColor: null,
  borderColor: null,
  pointBackgroundColor: null,
  pointBorderColor: null,
  pointStyle: null,
  borderWidth: null,
  pointBorderWidth: null,
  pointRadius: null,
  lineTension: null,
  borderDash: [],
  xy: [],
  ...more,
});

describe("pathOf", () => {
  it("should read the path from Foxglove's `path.value`, trimmed", () => {
    expect(pathOf({ path: { value: " /plot.data " } })).toBe("/plot.data");
    expect(pathOf({ path: { value: "" } })).toBe("");
  });

  it("should read no path from settings of another shape", () => {
    expect(pathOf({} as never)).toBe("");
    expect(pathOf({ path: "/plot" } as never)).toBe("");
  });
});

describe("numberOf", () => {
  it("should read numbers and numeric text, as old and new layouts keep them", () => {
    expect(numberOf(2.5)).toBe(2.5);
    expect(numberOf("-3")).toBe(-3);
    expect(numberOf("")).toBeNull();
    expect(numberOf("  ")).toBeNull();
    expect(numberOf("abc")).toBeNull();
    expect(numberOf(undefined)).toBeNull();
    expect(numberOf(Number.NaN)).toBeNull();
  });
});

describe("dataBounds", () => {
  it("should hold every point of every series", () => {
    expect(
      dataBounds([
        series({ xy: [0, 1, 2, -3] }),
        series({ kind: "points", xy: [-1, 5] }),
      ]),
    ).toEqual({ xMin: -1, xMax: 2, yMin: -3, yMax: 5 });
  });

  it("should be null with no points", () => {
    expect(dataBounds([series({})])).toBeNull();
    expect(dataBounds([])).toBeNull();
  });
});

describe("axesOf", () => {
  const none = { path: { value: "/p" } };

  it("should give the data a little room on each side", () => {
    expect(axesOf(none, { xMin: 0, xMax: 10, yMin: -1, yMax: 1 })).toEqual({
      xMin: -0.5,
      xMax: 10.5,
      yMin: -1.1,
      yMax: 1.1,
    });
  });

  it("should be 0 to 1 with no data and no limits", () => {
    expect(axesOf(none, null)).toEqual({ xMin: 0, xMax: 1, yMin: 0, yMax: 1 });
  });

  it("should take each limit set over the data's, as text or a number", () => {
    const axes = axesOf(
      { ...none, minXVal: "-2", maxXVal: 4, minYVal: 0 },
      { xMin: 0, xMax: 10, yMin: 1, yMax: 3 },
    );
    expect(axes.xMin).toBe(-2);
    expect(axes.xMax).toBe(4);
    expect(axes.yMin).toBe(0);
    expect(axes.yMax).toBeCloseTo(3.1);
  });

  it("should give a single value room around it", () => {
    expect(axesOf(none, { xMin: 5, xMax: 5, yMin: 0, yMax: 0 })).toEqual({
      xMin: 4.5,
      xMax: 5.5,
      yMin: -1,
      yMax: 1,
    });
  });

  it("should swap a minimum set past the maximum", () => {
    const axes = axesOf({ ...none, minXVal: 5, maxXVal: 1 }, null);
    expect([axes.xMin, axes.xMax]).toEqual([1, 5]);
  });

  it("should keep a range when only a minimum past the data is set", () => {
    const axes = axesOf(
      { ...none, minYVal: 10 },
      { xMin: 0, xMax: 1, yMin: 0, yMax: 2 },
    );
    expect(axes.yMin).toBe(10);
    expect(axes.yMax).toBeGreaterThan(10);
  });
});

describe("zooming and panning", () => {
  const view = { xMin: 0, xMax: 10, yMin: 0, yMax: 10 };

  it("should keep the point under the pointer where it is when zooming", () => {
    const nearer = zoomed(view, { x: 2, y: 8 }, 2);
    expect(nearer).toEqual({ xMin: 1, xMax: 6, yMin: 4, yMax: 9 });
    const at = fromScreen(nearer, 100, 100, 20, 20);
    const before = fromScreen(view, 100, 100, 20, 20);
    expect(at.x).toBeCloseTo(before.x);
    expect(at.y).toBeCloseTo(before.y);
  });

  it("should move the view by its own coordinates", () => {
    expect(panned(view, 1, -2)).toEqual({
      xMin: 1,
      xMax: 11,
      yMin: -2,
      yMax: 8,
    });
  });

  it("should put y up and x right on the screen, and back again", () => {
    expect(toScreen(view, 200, 100, 0, 0)).toEqual([0, 100]);
    expect(toScreen(view, 200, 100, 10, 10)).toEqual([200, 0]);
    expect(fromScreen(view, 200, 100, 100, 50)).toEqual({ x: 5, y: 5 });
  });
});

describe("lookOf", () => {
  it("should take the palette's colours in turn for a series with none", () => {
    expect(lookOf(series({}), 0, null).stroke).toBe(SERIES_COLORS[0]);
    expect(lookOf(series({}), 1, null).stroke).toBe(SERIES_COLORS[1]);
  });

  it("should keep a series' own colours, widths and dashes", () => {
    const look = lookOf(
      series({
        borderColor: "red",
        backgroundColor: "rgba(0,0,0,0.5)",
        borderWidth: 4,
        borderDash: [3, 1],
      }),
      0,
      null,
    );
    expect(look.stroke).toBe("red");
    expect(look.fill).toBe("rgba(0,0,0,0.5)");
    expect(look.width).toBe(4);
    expect(look.dash).toEqual([3, 1]);
  });

  it("should draw points at radius 3 on a points series and none on a line or polygon", () => {
    expect(lookOf(series({ kind: "points" }), 0, null).radius).toBe(3);
    expect(lookOf(series({ kind: "line" }), 0, null).radius).toBe(0);
    expect(
      lookOf(series({ kind: "polygon", pointRadius: 5 }), 0, null).radius,
    ).toBe(0);
    expect(
      lookOf(series({ kind: "line", pointRadius: 2 }), 0, null).radius,
    ).toBe(2);
  });

  it("should give every series but polygons the override's radius", () => {
    expect(
      lookOf(series({ kind: "points", pointRadius: 1 }), 0, 6).radius,
    ).toBe(6);
    expect(lookOf(series({ kind: "line" }), 0, 6).radius).toBe(6);
    expect(lookOf(series({ kind: "polygon" }), 0, 6).radius).toBe(0);
  });

  it("should fill a polygon with no colour of its own faintly", () => {
    expect(lookOf(series({ kind: "polygon" }), 0, null).fill).toBe(
      `${SERIES_COLORS[0]}33`,
    );
  });

  it("should draw a shape it does not know as a circle", () => {
    expect(lookOf(series({ pointStyle: "star" }), 0, null).shape).toBe(
      "circle",
    );
    expect(lookOf(series({ pointStyle: "rect" }), 0, null).shape).toBe("rect");
  });
});

describe("nearestPoint", () => {
  const view = { xMin: 0, xMax: 10, yMin: 0, yMax: 10 };

  it("should find the point drawn nearest the pointer within reach", () => {
    const all = [series({ xy: [1, 1, 5, 5] }), series({ xy: [9, 9] })];
    expect(nearestPoint(all, view, 100, 100, 52, 48, 8)).toEqual({
      series: 0,
      x: 5,
      y: 5,
    });
    expect(nearestPoint(all, view, 100, 100, 89, 11, 8)).toEqual({
      series: 1,
      x: 9,
      y: 9,
    });
  });

  it("should find nothing out of reach", () => {
    expect(
      nearestPoint([series({ xy: [1, 1] })], view, 100, 100, 50, 50, 8),
    ).toBeNull();
  });

  it("should prefer the series drawn on top when two points meet", () => {
    const all = [series({ xy: [5, 5] }), series({ xy: [5, 5] })];
    expect(nearestPoint(all, view, 100, 100, 50, 50, 8)?.series).toBe(1);
  });
});

describe("legendOf", () => {
  it("should list each labelled series once, in its colour", () => {
    expect(
      legendOf(
        [
          series({ label: "path", borderColor: "red" }),
          series({}),
          series({ label: "path" }),
          series({ label: "cones" }),
        ],
        null,
      ),
    ).toEqual([
      { label: "path", colour: "red" },
      { label: "cones", colour: SERIES_COLORS[3] },
    ]);
  });
});
