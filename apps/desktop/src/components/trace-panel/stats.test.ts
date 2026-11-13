import { describe, expect, it } from "vitest";
import { Rolling } from "./stats";

const filled = (size: number, values: number[]) => {
  const rolling = new Rolling(size);
  for (const value of values) rolling.add(value);
  return rolling;
};

describe("Rolling", () => {
  it("has no percentiles before anything is added", () => {
    expect(new Rolling(10).percentile(50)).toBeNull();
  });

  it("gives the median of what was added", () => {
    expect(filled(10, [5, 1, 3]).percentile(50)).toBe(3);
  });

  it("gives a high percentile by nearest rank", () => {
    const hundred = Array.from({ length: 100 }, (_, i) => i + 1);

    expect(filled(100, hundred).percentile(95)).toBe(95);
  });

  it("gives the largest value as the hundredth percentile", () => {
    expect(filled(10, [2, 9, 4]).percentile(100)).toBe(9);
  });

  it("gives the smallest value as the zeroth percentile", () => {
    expect(filled(10, [2, 9, 4]).percentile(0)).toBe(2);
  });

  it("forgets the oldest values once full", () => {
    // 100 was added first and has been pushed out by the three after it.
    expect(filled(3, [100, 1, 2, 3]).percentile(100)).toBe(3);
  });

  it("counts how many values it holds, up to its size", () => {
    expect([filled(3, [1]).count, filled(3, [1, 2, 3, 4]).count]).toEqual([
      1, 3,
    ]);
  });

  it("empties when cleared", () => {
    const rolling = filled(3, [1, 2]);

    rolling.clear();

    expect([rolling.count, rolling.percentile(50)]).toEqual([0, null]);
  });
});
