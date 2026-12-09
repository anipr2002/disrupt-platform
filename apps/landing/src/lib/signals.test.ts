import { describe, expect, it } from "vitest";
import { linePath, wave, window } from "./signals";

describe("wave", () => {
  it("should give the same value for the same signal and time", () => {
    expect(wave(3, 1.25)).toBe(wave(3, 1.25));
  });

  it("should give different signals different values", () => {
    expect(wave(1, 2)).not.toBe(wave(2, 2));
  });

  it("should stay within one", () => {
    for (let t = 0; t < 60; t += 0.37) {
      expect(Math.abs(wave(4, t))).toBeLessThanOrEqual(1);
    }
  });
});

describe("linePath", () => {
  const box = { width: 100, height: 50, min: -1, max: 1 };

  it("should run from the left edge to the right edge", () => {
    expect(linePath([0, 0, 0], box)).toBe("M0.0 25.0L50.0 25.0L100.0 25.0");
  });

  it("should put the range's top at the top and its foot at the foot", () => {
    expect(linePath([1, -1], box)).toBe("M0.0 0.0L100.0 50.0");
  });

  it("should draw values outside the range at its edge", () => {
    expect(linePath([4, -4], box)).toBe("M0.0 0.0L100.0 50.0");
  });

  it("should draw nothing for no values", () => {
    expect(linePath([], box)).toBe("");
  });
});

describe("window", () => {
  it("should end at the time asked", () => {
    const values = window(2, 10, 5, 0.1);
    expect(values).toHaveLength(5);
    expect(values[4]).toBe(wave(2, 10));
    expect(values[0]).toBeCloseTo(wave(2, 9.6));
  });
});
