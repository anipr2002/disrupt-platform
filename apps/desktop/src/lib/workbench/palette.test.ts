import { describe, expect, it } from "vitest";
import {
  MAX_SIGNALS_PER_PLOT,
  rgb,
  SERIES_COLORS,
  towardsWhite,
} from "./palette";

describe("SERIES_COLORS", () => {
  it("holds eight distinct colours, each a six-digit hex", () => {
    expect({
      count: new Set(SERIES_COLORS).size,
      valid: SERIES_COLORS.every((hex) => /^#[0-9a-f]{6}$/.test(hex)),
    }).toEqual({ count: 8, valid: true });
  });

  it("allows as many signals in a plot as there are colours", () => {
    expect(MAX_SIGNALS_PER_PLOT).toBe(SERIES_COLORS.length);
  });
});

describe("rgb", () => {
  it("turns white into three ones", () => {
    expect(rgb("#ffffff")).toEqual([1, 1, 1]);
  });

  it("turns black into three zeros", () => {
    expect(rgb("#000000")).toEqual([0, 0, 0]);
  });

  it("reads red, green and blue in that order", () => {
    expect(rgb("#ff8000")).toEqual([1, 128 / 255, 0]);
  });
});

describe("towardsWhite", () => {
  it("leaves a colour as it is at none", () => {
    expect(towardsWhite("#6d74f2", 0)).toBe("rgb(109 116 242)");
  });

  it("gives white at all the way", () => {
    expect(towardsWhite("#6d74f2", 1)).toBe("rgb(255 255 255)");
  });

  it("goes part of the way", () => {
    expect(towardsWhite("#000000", 0.5)).toBe("rgb(128 128 128)");
  });
});
