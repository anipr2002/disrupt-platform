import { describe, expect, it } from "vitest";
import { formatValue, valueTicks } from "./ticks";

describe("valueTicks", () => {
  it("puts ticks on round values inside the range", () => {
    expect(valueTicks(0, 100, 6)).toEqual([0, 20, 40, 60, 80, 100]);
  });

  it("uses steps of 1, 2 or 5 times a power of ten", () => {
    expect(valueTicks(0, 1, 6)).toEqual([0, 0.2, 0.4, 0.6, 0.8, 1]);
  });

  it("leaves out round values that fall outside the range", () => {
    expect(valueTicks(-1.3, 1.3, 5)).toEqual([-1, -0.5, 0, 0.5, 1]);
  });

  it("uses wider steps when there is room for fewer ticks", () => {
    expect(valueTicks(0, 100, 3)).toEqual([0, 50, 100]);
  });

  it("never returns more ticks than there is room for", () => {
    const counts = [2, 3, 4, 5, 6, 7].map(
      (room) => valueTicks(-3.7, 12.9, room).length <= room,
    );

    expect(counts).toEqual([true, true, true, true, true, true]);
  });

  it("handles a range that does not include zero", () => {
    expect(valueTicks(1003, 1012, 5)).toEqual([1004, 1006, 1008, 1010, 1012]);
  });

  it("returns exact decimals for a small range, with no rounding noise", () => {
    expect(valueTicks(0.1, 0.4, 4)).toEqual([0.1, 0.2, 0.3, 0.4]);
  });

  it("returns the one value when the range has no height", () => {
    expect(valueTicks(5, 5, 4)).toEqual([5]);
  });

  it("returns nothing when a limit is not finite", () => {
    expect(valueTicks(Number.NaN, 1, 4)).toEqual([]);
  });

  it("returns nothing when there is no room for a tick", () => {
    expect(valueTicks(0, 1, 0)).toEqual([]);
  });
});

describe("formatValue", () => {
  it.each([
    [20, 20, "20"],
    [0.2, 0.2, "0.2"],
    [0.5, 0.25, "0.50"],
    [-1.5, 0.5, "-1.5"],
    [0, 0.5, "0"],
    [1004, 2, "1,004"],
    [2_500_000, 500_000, "2.5M"],
    [12_000, 2_000, "12k"],
    [0.0002, 0.0001, "2e-4"],
  ])("writes %d with ticks %d apart as %s", (value, step, text) => {
    expect(formatValue(value, step)).toBe(text);
  });

  it("writes zero as plain zero, never negative zero", () => {
    expect(formatValue(-0, 0.5)).toBe("0");
  });
});
