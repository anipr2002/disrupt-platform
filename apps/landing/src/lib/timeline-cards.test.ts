import { describe, expect, it } from "vitest";
import {
  CARD,
  columnsOf,
  copiesFor,
  EVENTS,
  GAP,
  OVERCURRENT,
  RANGE,
  ROVER,
  rulerMarks,
  SLIDING,
  slideTo,
  spotlight,
  stackTops,
  xOf,
} from "./timeline-cards";

describe("slideTo", () => {
  it("should put the recording's start under the playhead at its start", () => {
    expect(slideTo(0, 64, 280)).toBe(280);
  });

  it("should move the tracks left as time goes on", () => {
    expect(slideTo(2, 64, 280)).toBe(280 - 128);
  });
});

describe("copiesFor", () => {
  const length = 15.942 * SLIDING.pxPerS;

  it("should leave no part of the card bare at any moment of the recording", () => {
    const copies = copiesFor(length, SLIDING.head, CARD);
    for (let t = 0; t <= 15.942; t += 0.05) {
      const start = slideTo(t, SLIDING.pxPerS, SLIDING.head);
      const spans = copies.map((k) => [
        start + k * length,
        start + (k + 1) * length,
      ]);
      const left = Math.min(...spans.map((s) => s[0] ?? 0));
      const right = Math.max(...spans.map((s) => s[1] ?? 0));
      expect(left).toBeLessThanOrEqual(0);
      expect(right).toBeGreaterThanOrEqual(CARD);
    }
  });

  it("should need one copy either side for the drive in the card's middle", () => {
    expect(copiesFor(length, SLIDING.head, CARD)).toEqual([-1, 0, 1]);
  });

  it("should need more copies when the recording is shorter than the card", () => {
    expect(copiesFor(100, 280, 560).length).toBeGreaterThan(3);
  });

  it("should give one copy for a recording of no length", () => {
    expect(copiesFor(0, 280, 560)).toEqual([0]);
  });
});

describe("rulerMarks", () => {
  it("should give a mark each second, named every five", () => {
    const marks = rulerMarks(15.942);
    expect(marks).toHaveLength(16);
    expect(marks.filter((m) => m.label).map((m) => m.label)).toEqual([
      "0:00",
      "0:05",
      "0:10",
      "0:15",
    ]);
  });

  it("should write minutes past the first", () => {
    expect(rulerMarks(75, 15).at(-1)?.label).toBe("1:15");
  });
});

describe("xOf", () => {
  it("should place the view's ends at its edges", () => {
    expect(xOf(ROVER.from, ROVER)).toBe(ROVER.left);
    expect(xOf(ROVER.to, ROVER)).toBe(ROVER.left + ROVER.width);
  });

  it("should place the gap inside the card", () => {
    expect(xOf(GAP.from, ROVER)).toBeGreaterThan(0);
    expect(xOf(GAP.to, ROVER)).toBeLessThan(CARD);
  });

  it("should keep the dragged event and the range inside the card", () => {
    expect(xOf(OVERCURRENT.dragged, ROVER)).toBeLessThan(CARD);
    expect(xOf(RANGE.to, ROVER)).toBeLessThan(CARD);
  });
});

describe("columnsOf", () => {
  it("should cover a stretch with the columns it touches", () => {
    expect(columnsOf([[21.4, 25]], ROVER, 120)).toEqual([[42, 50]]);
  });

  it("should keep stretches past the view's ends to its columns", () => {
    expect(columnsOf([[-5, 2]], ROVER, 120)).toEqual([[0, 4]]);
    expect(columnsOf([[58, 70]], ROVER, 120)).toEqual([[116, 120]]);
  });
});

describe("the rover's recording", () => {
  it("should mark the gnss-lost event over the gap in /gps/fix", () => {
    expect(EVENTS[0]).toMatchObject({ from: GAP.from, to: GAP.to });
  });

  it("should drag the overcurrent event's end later", () => {
    expect(OVERCURRENT.dragged).toBeGreaterThan(OVERCURRENT.to);
  });

  it("should measure the gap as the card writes it", () => {
    expect((GAP.to - GAP.from).toFixed(3)).toBe("3.600");
  });
});

describe("spotlight", () => {
  it("should be clear either side of the playhead and dim beyond", () => {
    expect(spotlight(200, { clear: 30, soft: 50, dim: "black" })).toBe(
      "linear-gradient(to right, black 120.0px, transparent 170.0px, transparent 230.0px, black 280.0px)",
    );
  });
});

describe("stackTops", () => {
  it("should put each row under the one before, a gap apart", () => {
    expect(stackTops([10, 30, 20], 28, 12)).toEqual([28, 50, 92]);
  });

  it("should give no tops for no rows", () => {
    expect(stackTops([], 0, 12)).toEqual([]);
  });
});
