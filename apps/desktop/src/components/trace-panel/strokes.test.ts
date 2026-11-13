import { describe, expect, it } from "vitest";
import { bucketStrokes, Extent, pointStrokes, Strokes } from "./strokes";

/** Every stroke as `[x0, value0, x1, value1]`. */
function list(strokes: Strokes): number[][] {
  const out: number[][] = [];
  for (let at = 0; at < strokes.length; at += 4) {
    out.push(Array.from(strokes.data.subarray(at, at + 4)));
  }
  return out;
}

const GAP = [Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY];
const EMPTY = [Number.NaN, Number.NaN];

function buckets(...pairs: number[][]) {
  const lines = new Strokes();
  const extent = new Extent();
  bucketStrokes(new Float32Array(pairs.flat()), lines, extent);
  return { lines: list(lines), extent };
}

function points(plotWidth: number, ...pairs: number[][]) {
  const lines = new Strokes();
  const markers = new Strokes();
  const extent = new Extent();
  pointStrokes(
    new Float32Array(pairs.flat()),
    plotWidth,
    lines,
    markers,
    extent,
  );
  return { lines: list(lines), markers: list(markers), extent };
}

describe("bucketStrokes", () => {
  it("draws one vertical stroke per bucket, at the bucket's centre", () => {
    const { lines } = buckets([1, 2], [1, 2]);

    expect(lines).toEqual([
      [0.25, 1, 0.25, 2],
      [0.75, 1, 0.75, 2],
    ]);
  });

  it("stretches two neighbours to meet halfway when the signal rises between them", () => {
    const { lines } = buckets([0, 1], [3, 4]);

    expect(lines).toEqual([
      [0.25, 0, 0.25, 2],
      [0.75, 2, 0.75, 4],
    ]);
  });

  it("stretches two neighbours to meet halfway when the signal falls between them", () => {
    const { lines } = buckets([3, 4], [0, 1]);

    expect(lines).toEqual([
      [0.25, 2, 0.25, 4],
      [0.75, 0, 0.75, 2],
    ]);
  });

  it("leaves neighbours alone when their ranges already overlap", () => {
    const { lines } = buckets([0, 2], [1, 3]);

    expect(lines).toEqual([
      [0.25, 0, 0.25, 2],
      [0.75, 1, 0.75, 3],
    ]);
  });

  it("joins buckets separated by empty ones between their nearest ends", () => {
    const { lines } = buckets([0, 1], EMPTY, EMPTY, [3, 4]);

    expect(lines).toEqual([
      [0.125, 0, 0.125, 1],
      [0.125, 1, 0.875, 3],
      [0.875, 3, 0.875, 4],
    ]);
  });

  it("joins a falling signal across empty buckets between its nearest ends", () => {
    const { lines } = buckets([3, 4], EMPTY, EMPTY, [0, 1]);

    expect(lines[1]).toEqual([0.125, 3, 0.875, 1]);
  });

  it("joins overlapping ranges across empty buckets with a level stroke", () => {
    const { lines } = buckets([0, 2], EMPTY, [1, 3]);

    expect(lines[1]).toEqual([
      expect.closeTo(1 / 6),
      1.5,
      expect.closeTo(5 / 6),
      1.5,
    ]);
  });

  it("does not join across a bucket the engine marked as an interruption", () => {
    const { lines } = buckets([0, 1], GAP, EMPTY, [3, 4]);

    expect(lines).toEqual([
      [0.125, 0, 0.125, 1],
      [0.875, 3, 0.875, 4],
    ]);
  });

  it("joins again after an interruption has passed", () => {
    const { lines } = buckets([0, 1], GAP, [3, 4], EMPTY, [5, 6]);

    expect(lines).toHaveLength(4);
  });

  it("draws nothing when every bucket is empty", () => {
    const { lines, extent } = buckets(EMPTY, EMPTY);

    expect({ lines, empty: extent.empty }).toEqual({ lines: [], empty: true });
  });

  it("reports the smallest and largest value drawn", () => {
    const { extent } = buckets([-2, 1], EMPTY, [0, 7]);

    expect([extent.lo, extent.hi]).toEqual([-2, 7]);
  });

  it("keeps infinite values out of the reported range", () => {
    const { extent } = buckets(
      [Number.NEGATIVE_INFINITY, 1],
      [2, Number.POSITIVE_INFINITY],
    );

    expect([extent.lo, extent.hi]).toEqual([1, 2]);
  });
});

describe("pointStrokes", () => {
  it("joins each sample to the next", () => {
    const { lines } = points(10, [0, 1], [0.5, 2], [1, 3]);

    expect(lines).toEqual([
      [0, 1, 0.5, 2],
      [0.5, 2, 1, 3],
    ]);
  });

  it("does not join across a NaN sample", () => {
    const { lines } = points(
      10,
      [0, 1],
      [0.25, 2],
      [0.5, Number.NaN],
      [0.75, 3],
      [1, 4],
    );

    expect(lines).toEqual([
      [0, 1, 0.25, 2],
      [0.75, 3, 1, 4],
    ]);
  });

  it("treats an infinite sample as an interruption too", () => {
    const { lines } = points(
      10,
      [0, 1],
      [0.25, 2],
      [0.5, Number.POSITIVE_INFINITY],
      [0.75, 3],
      [1, 4],
    );

    expect(lines).toHaveLength(2);
  });

  it("draws a sample with nothing to join to as a dot", () => {
    const { lines } = points(10, [0.25, 5], [0.5, Number.NaN], [0.75, 6]);

    expect(lines).toEqual([
      [0.25, 5, 0.25, 5],
      [0.75, 6, 0.75, 6],
    ]);
  });

  it("draws no dot for a lone sample outside the plot", () => {
    const { lines } = points(10, [-3, 5], [0.5, Number.NaN]);

    expect(lines).toEqual([]);
  });

  it("cuts a stroke from a distant neighbour back to just outside the plot", () => {
    // The line climbs by one per window width, so it passes 99.5 half a width before.
    const { lines } = points(10, [-100, 0], [0.5, 100.5]);

    expect(lines).toEqual([[-0.5, 99.5, 0.5, 100.5]]);
  });

  it("cuts a stroke to a distant neighbour back to just outside the plot", () => {
    const { lines } = points(10, [0.5, 0], [100.5, 100]);

    expect(lines).toEqual([[0.5, 0, 1.5, 1]]);
  });

  it("skips a stroke that lies wholly outside the plot", () => {
    const { lines } = points(10, [-9, 1], [-8, 2], [0.5, 3]);

    expect(lines).toHaveLength(1);
  });

  it("takes the range from the visible part of a stroke, not its distant end", () => {
    const { extent } = points(10, [-100, 0], [0.5, 100.5]);

    expect([extent.lo, extent.hi]).toEqual([100, 100.5]);
  });

  it("marks each sample when they are far enough apart to tell apart", () => {
    const { markers } = points(100, [0.1, 1], [0.5, 2], [0.9, 3]);

    expect(markers).toEqual(
      [
        [0.1, 1, 0.1, 1],
        [0.5, 2, 0.5, 2],
        [0.9, 3, 0.9, 3],
      ].map((stroke) => stroke.map((value) => expect.closeTo(value))),
    );
  });

  it("marks nothing when samples are closer together than a marker is wide", () => {
    const { markers } = points(10, [0.1, 1], [0.5, 2], [0.9, 3]);

    expect(markers).toEqual([]);
  });

  it("marks only samples inside the plot", () => {
    const { markers } = points(100, [-2, 0], [0.5, 1], [3, 2]);

    expect(markers).toHaveLength(1);
  });

  it("draws nothing for an empty list", () => {
    const { lines, markers, extent } = points(100);

    expect({ lines, markers, empty: extent.empty }).toEqual({
      lines: [],
      markers: [],
      empty: true,
    });
  });
});

describe("Extent", () => {
  it("has seen nothing after a reset", () => {
    const extent = new Extent();
    extent.see(3);

    extent.reset();

    expect(extent.empty).toBe(true);
  });

  it("ignores NaN", () => {
    const extent = new Extent();

    extent.see(Number.NaN);

    expect(extent.empty).toBe(true);
  });
});

describe("Strokes", () => {
  it("starts again from nothing when reset", () => {
    const strokes = new Strokes();
    strokes.reset(2);
    strokes.add(0, 0, 1, 1);

    strokes.reset(2);

    expect(strokes.length).toBe(0);
  });

  it("grows to hold as many strokes as it is reset for", () => {
    const strokes = new Strokes();

    strokes.reset(3);

    expect(strokes.data.length).toBeGreaterThanOrEqual(12);
  });
});
