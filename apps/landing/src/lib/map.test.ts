import { describe, expect, it } from "vitest";
import { along, distanceText, offset, scaleBar } from "./map";

describe("along", () => {
  const path = [
    [0, 0],
    [10, 0],
    [10, 30],
  ] as const;

  it("should start at the first point and end at the last", () => {
    expect(along(path, 0)).toEqual([0, 0]);
    expect(along(path, 1)).toEqual([10, 30]);
  });

  it("should measure the share by length, not by point", () => {
    // A quarter of 40 is 10: the corner, not half way along the first leg.
    expect(along(path, 0.25)).toEqual([10, 0]);
    expect(along(path, 0.5)).toEqual([10, 10]);
  });

  it("should hold at the ends outside zero to one", () => {
    expect(along(path, -1)).toEqual([0, 0]);
    expect(along(path, 2)).toEqual([10, 30]);
  });

  it("should give the origin for no points", () => {
    expect(along([], 0.5)).toEqual([0, 0]);
  });
});

describe("offset", () => {
  it("should move north by a degree of latitude every 111.32 km", () => {
    const [lat, lon] = offset([37, -122], 0, 111_320);
    expect(lat).toBeCloseTo(38, 9);
    expect(lon).toBe(-122);
  });

  it("should move further in longitude for a metre east away from the equator", () => {
    const atEquator = offset([0, 0], 100, 0)[1];
    const atSixty = offset([60, 0], 100, 0)[1];
    expect(atSixty).toBeCloseTo(atEquator * 2, 9);
  });
});

describe("scaleBar", () => {
  it("should choose the longest round length that fits", () => {
    expect(scaleBar(0.25, 90)).toEqual({ metres: 20, pixels: 80 });
  });

  it("should step through one, two and five", () => {
    expect(scaleBar(1, 60).metres).toBe(50);
    expect(scaleBar(1, 199).metres).toBe(100);
    expect(scaleBar(1, 200).metres).toBe(200);
  });

  it("should draw nothing for no room", () => {
    expect(scaleBar(1, 0)).toEqual({ metres: 0, pixels: 0 });
  });
});

describe("distanceText", () => {
  it("should write metres below a kilometre and kilometres from one", () => {
    expect(distanceText(20)).toBe("20 m");
    expect(distanceText(2000)).toBe("2 km");
  });
});
