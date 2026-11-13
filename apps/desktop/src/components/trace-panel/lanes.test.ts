import { describe, expect, it } from "vitest";
import { LaneRanges } from "./lanes";
import { Extent } from "./strokes";

function extent(lo: number, hi: number): Extent {
  const seen = new Extent();
  seen.see(lo);
  seen.see(hi);
  return seen;
}

describe("LaneRanges.ease", () => {
  it("takes the first range it sees as it is", () => {
    const ranges = new LaneRanges();

    expect(ranges.ease("lane-1", extent(-2, 5))).toEqual({ lo: -2, hi: 5 });
  });

  it("grows at once when a value goes beyond the range", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 10));

    expect(ranges.ease("lane-1", extent(-4, 30))).toEqual({ lo: -4, hi: 30 });
  });

  it("shrinks by a fiftieth of the difference each time", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));

    const range = ranges.ease("lane-1", extent(50, 50));

    expect(range).toEqual({ lo: expect.closeTo(1), hi: expect.closeTo(99) });
  });

  it("settles on a smaller range if it keeps seeing it", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));

    let range = ranges.ease("lane-1", extent(40, 60));
    for (let frame = 0; frame < 1_000; frame++) {
      range = ranges.ease("lane-1", extent(40, 60));
    }

    expect(range).toEqual({
      lo: expect.closeTo(40, 3),
      hi: expect.closeTo(60, 3),
    });
  });

  it("keeps the range it had when nothing is in view", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(2, 8));

    expect(ranges.ease("lane-1", new Extent())).toEqual({ lo: 2, hi: 8 });
  });

  it("offers a stand-in range for a signal it has never seen data for", () => {
    const ranges = new LaneRanges();

    expect(ranges.ease("lane-1", new Extent())).toEqual({ lo: -1, hi: 1 });
  });

  it("does not remember the stand-in range once real data arrives", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", new Extent());

    expect(ranges.ease("lane-1", extent(100, 200))).toEqual({
      lo: 100,
      hi: 200,
    });
  });

  it("keeps a separate range for each signal", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 1));

    expect(ranges.ease("lane-2", extent(500, 600))).toEqual({
      lo: 500,
      hi: 600,
    });
  });
});

describe("LaneRanges.settled", () => {
  it("is settled when every range already matches what is in view", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 10));

    ranges.startFrame();
    ranges.ease("lane-1", extent(0, 10));

    expect(ranges.settled).toBe(true);
  });

  it("is not settled while a range is still shrinking", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));

    ranges.startFrame();
    ranges.ease("lane-1", extent(40, 60));

    expect(ranges.settled).toBe(false);
  });

  it("is not settled if any one of several ranges is still shrinking", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));
    ranges.ease("lane-2", extent(0, 100));

    ranges.startFrame();
    ranges.ease("lane-1", extent(40, 60));
    ranges.ease("lane-2", extent(0, 100));

    expect(ranges.settled).toBe(false);
  });

  it("lands exactly on the range in view and reports settled, in the end", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));

    let frames = 0;
    let range = { lo: 0, hi: 100 };
    do {
      ranges.startFrame();
      range = ranges.ease("lane-1", extent(40, 60));
      frames++;
    } while (!ranges.settled && frames < 10_000);

    expect({ range, finished: frames < 10_000 }).toEqual({
      range: { lo: 40, hi: 60 },
      finished: true,
    });
  });

  it("is settled again at the start of each frame", () => {
    const ranges = new LaneRanges();
    ranges.ease("lane-1", extent(0, 100));
    ranges.ease("lane-1", extent(40, 60));

    ranges.startFrame();

    expect(ranges.settled).toBe(true);
  });
});

describe("LaneRanges.forget", () => {
  it("takes the next range as it is, as if the lane were new", () => {
    const ranges = new LaneRanges();
    ranges.ease("a", extent(0, 100));

    ranges.forget("a");

    expect(ranges.ease("a", extent(40, 60))).toEqual({ lo: 40, hi: 60 });
  });

  it("leaves other lanes alone", () => {
    const ranges = new LaneRanges();
    ranges.ease("a", extent(0, 100));
    ranges.ease("b", extent(0, 100));

    ranges.forget("a");

    expect(ranges.ease("b", extent(50, 50))).toEqual({
      lo: expect.closeTo(1),
      hi: expect.closeTo(99),
    });
  });
});
