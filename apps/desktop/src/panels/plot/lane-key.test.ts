import { describe, expect, it } from "vitest";
import { LaneRanges } from "@/components/trace-panel/lanes";
import { Extent } from "@/components/trace-panel/strokes";
import { laneKey } from "./lane-key";

const series = (...ids: number[]) => ids.map((signalId) => ({ signalId }));

function extent(lo: number, hi: number): Extent {
  const seen = new Extent();
  seen.see(lo);
  seen.see(hi);
  return seen;
}

describe("laneKey", () => {
  it("should stay the same while a plot shows the same signals", () => {
    expect(laneKey("plot-1", series(3, 4))).toBe(
      laneKey("plot-1", series(3, 4)),
    );
  });

  it("should change when a plot's signals change", () => {
    expect(laneKey("plot-1", series(3, 4))).not.toBe(
      laneKey("plot-1", series(3, 5)),
    );
  });

  it("should differ between plots showing the same signals", () => {
    expect(laneKey("plot-1", series(3))).not.toBe(laneKey("plot-2", series(3)));
  });

  it("should fit the range at once when the signals change, not ease from the old ones", () => {
    const ranges = new LaneRanges();
    // A wheel joint's angle, then a variable steps the path to an arm joint.
    ranges.ease(laneKey("plot-1", series(1)), extent(0, 3.6e9));

    const range = ranges.ease(laneKey("plot-1", series(2)), extent(0, 1));

    expect(range).toEqual({ lo: 0, hi: 1 });
  });

  it("should ease the range down while the same signals are shown", () => {
    const ranges = new LaneRanges();
    ranges.ease(laneKey("plot-1", series(1)), extent(0, 100));

    const range = ranges.ease(laneKey("plot-1", series(1)), extent(0, 1));

    expect(range.hi).toBeGreaterThan(90);
  });
});
