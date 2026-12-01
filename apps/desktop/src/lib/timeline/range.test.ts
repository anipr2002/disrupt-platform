import { describe, expect, it } from "vitest";
import {
  draggedMs,
  EDGE_PX,
  edgeAt,
  endingAt,
  nsAtMs,
  rangeBetween,
  rangeCopy,
  rangeMs,
  rangeWords,
  secondsText,
  startingAt,
  viewOfRange,
} from "./range";

const S = 1_000_000_000n;
/** A recording from 1,763,400,000 s to 20 s later: past what a double holds in ns. */
const START = 1_763_400_000n * S;
const END = START + 20n * S;

describe("rangeBetween", () => {
  it("orders the ends whichever way it was dragged", () => {
    expect(rangeBetween(START + 5n * S, START + 2n * S, START, END)).toEqual({
      fromNs: START + 2n * S,
      toNs: START + 5n * S,
    });
  });

  it("keeps the range within the recording", () => {
    expect(rangeBetween(START - S, END + S, START, END)).toEqual({
      fromNs: START,
      toNs: END,
    });
  });

  it("gives none for a range of no length", () => {
    expect(rangeBetween(START + S, START + S, START, END)).toBeNull();
    expect(rangeBetween(END + S, END + 2n * S, START, END)).toBeNull();
  });
});

describe("I and O", () => {
  it("I starts a range at the playhead, running to the end when there was none", () => {
    expect(startingAt(null, START + 3n * S, START, END)).toEqual({
      fromNs: START + 3n * S,
      toNs: END,
    });
  });

  it("I keeps the range's end when it comes after the playhead", () => {
    const range = { fromNs: START + S, toNs: START + 9n * S };
    expect(startingAt(range, START + 4n * S, START, END)).toEqual({
      fromNs: START + 4n * S,
      toNs: START + 9n * S,
    });
    expect(startingAt(range, START + 12n * S, START, END)?.toNs).toBe(END);
  });

  it("O ends a range at the playhead, from the start when there was none", () => {
    expect(endingAt(null, START + 3n * S, START, END)).toEqual({
      fromNs: START,
      toNs: START + 3n * S,
    });
    const range = { fromNs: START + 2n * S, toNs: START + 9n * S };
    expect(endingAt(range, START + 5n * S, START, END)).toEqual({
      fromNs: START + 2n * S,
      toNs: START + 5n * S,
    });
    expect(endingAt(range, START + S, START, END)?.fromNs).toBe(START);
  });
});

describe("the range on the canvas", () => {
  it("lands a dragged end on the whole millisecond from the origin", () => {
    expect(nsAtMs(1234.4999, START + 7n)).toBe(START + 7n + 1_234_000_000n);
    expect(draggedMs({ startMs: 0, spanMs: 1000 }, 1000, 250.6)).toBe(251);
  });

  it("is drawn in ms from the origin", () => {
    expect(
      rangeMs({ fromNs: START + 1_500_000n, toNs: START + 3n * S }, START),
    ).toEqual({ startMs: 1.5, endMs: 3000 });
  });

  it("takes hold of the nearer end within a few pixels, and of neither further off", () => {
    const view = { startMs: 0, spanMs: 1000 };
    const range = { startMs: 200, endMs: 600 };
    expect(edgeAt(range, view, 1000, 203)).toBe("from");
    expect(edgeAt(range, view, 1000, 600 - EDGE_PX)).toBe("to");
    expect(edgeAt(range, view, 1000, 400)).toBeNull();
    // Ends a pixel apart: the nearer one.
    expect(edgeAt({ startMs: 500, endMs: 501 }, view, 1000, 502)).toBe("to");
  });
});

describe("viewOfRange", () => {
  const limits = { minMs: -400, maxMs: 20_400, minSpanMs: 5 };

  it("shows the range whole with a little room either side", () => {
    const view = viewOfRange({ startMs: 5000, endMs: 8000 }, limits);
    expect(view.spanMs).toBeCloseTo(3300, 6);
    expect(view.startMs).toBeCloseTo(4850, 6);
  });

  it("stays within the limits at the recording's ends", () => {
    const view = viewOfRange({ startMs: 0, endMs: 20_000 }, limits);
    expect(view).toEqual({ startMs: -400, spanMs: 20_800 });
    const tiny = viewOfRange({ startMs: 100, endMs: 100.5 }, limits);
    expect(tiny.spanMs).toBeGreaterThanOrEqual(5);
  });
});

describe("what is said of a range", () => {
  it("gives its start, end and length to the millisecond, as the bar writes times", () => {
    const range = {
      fromNs: START + 5_200_000_000n,
      toNs: START + 7_900_000_000n,
    };
    expect(rangeWords(range, START, "s")).toEqual({
      from: "5.200",
      to: "7.900",
      length: "2.700",
    });
    expect(rangeWords(range, START, "m").length).toBe("0:02.700");
  });

  it("copies its ends as seconds since the epoch, to the nanosecond", () => {
    const range = { fromNs: START + 250_000_001n, toNs: START + 2n * S };
    expect(rangeCopy(range)).toBe("1763400000.250000001 1763400002.000000000");
    expect(secondsText(42n)).toBe("0.000000042");
  });
});
