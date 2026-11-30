import { describe, expect, it } from "vitest";
import {
  clampView,
  fitAll,
  type Limits,
  msPerPixel,
  orderedRange,
  panBy,
  reveal,
  timeAt,
  type View,
  wheelGesture,
  xAt,
  zoomAround,
} from "./view";

const LIMITS: Limits = { minMs: -2_000, maxMs: 92_000, minSpanMs: 50 };
const VIEW: View = { startMs: 10_000, spanMs: 20_000 };

describe("time and pixels", () => {
  it("xAt should put the start of the view at the left edge and its end at the right", () => {
    expect(xAt(VIEW, 1000, 10_000)).toBe(0);
    expect(xAt(VIEW, 1000, 30_000)).toBe(1000);
    expect(xAt(VIEW, 1000, 20_000)).toBe(500);
  });

  it("timeAt should undo xAt", () => {
    for (const t of [10_000, 12_345.678, 29_999]) {
      expect(timeAt(VIEW, 1234, xAt(VIEW, 1234, t))).toBeCloseTo(t, 6);
    }
  });

  it("msPerPixel should divide the span by the width", () => {
    expect(msPerPixel(VIEW, 800)).toBe(25);
  });
});

describe("clampView", () => {
  it("should leave a view inside its limits alone", () => {
    expect(clampView(VIEW, LIMITS)).toEqual(VIEW);
  });

  it("should hold the start at the left limit", () => {
    expect(clampView({ startMs: -9_000, spanMs: 1_000 }, LIMITS)).toEqual({
      startMs: -2_000,
      spanMs: 1_000,
    });
  });

  it("should hold the end at the right limit", () => {
    expect(clampView({ startMs: 91_500, spanMs: 1_000 }, LIMITS)).toEqual({
      startMs: 91_000,
      spanMs: 1_000,
    });
  });

  it("should not zoom in past the narrowest view", () => {
    expect(clampView({ startMs: 0, spanMs: 1 }, LIMITS).spanMs).toBe(50);
  });

  it("should not zoom out past the whole session", () => {
    expect(clampView({ startMs: 0, spanMs: 1e9 }, LIMITS)).toEqual({
      startMs: -2_000,
      spanMs: 94_000,
    });
  });
});

describe("zoomAround", () => {
  it("should keep the time under the anchor where it was", () => {
    const anchor = 0.3;
    const before = VIEW.startMs + anchor * VIEW.spanMs;
    const zoomed = zoomAround(VIEW, 0.5, anchor, LIMITS);
    expect(zoomed.spanMs).toBe(10_000);
    expect(zoomed.startMs + anchor * zoomed.spanMs).toBeCloseTo(before, 9);
  });

  it("should keep the anchor when zooming out too", () => {
    const zoomed = zoomAround(VIEW, 1.5, 0.8, LIMITS);
    expect(zoomed.startMs + 0.8 * zoomed.spanMs).toBeCloseTo(26_000, 9);
  });

  it("should stop at the narrowest view", () => {
    expect(zoomAround({ startMs: 0, spanMs: 60 }, 0.1, 0.5, LIMITS)).toEqual({
      startMs: 5,
      spanMs: 50,
    });
  });

  it("should stay inside the session when zooming out near its start", () => {
    const zoomed = zoomAround(
      { startMs: -1_500, spanMs: 4_000 },
      2,
      0.5,
      LIMITS,
    );
    expect(zoomed).toEqual({ startMs: -2_000, spanMs: 8_000 });
  });
});

describe("panBy", () => {
  it("should move the view later by a positive amount", () => {
    expect(panBy(VIEW, 1_500, LIMITS)).toEqual({
      startMs: 11_500,
      spanMs: 20_000,
    });
  });

  it("should stop at the end of the session", () => {
    expect(panBy(VIEW, 1e9, LIMITS).startMs).toBe(72_000);
  });
});

describe("reveal", () => {
  it("should leave the view alone while the time is in it", () => {
    expect(reveal(VIEW, 25_000, LIMITS)).toBe(VIEW);
  });

  it("should turn a page forward with the time near the left", () => {
    expect(reveal(VIEW, 31_000, LIMITS)).toEqual({
      startMs: 29_000,
      spanMs: 20_000,
    });
  });

  it("should turn a page back with the time near the right", () => {
    expect(reveal(VIEW, 9_000, LIMITS)).toEqual({
      startMs: -2_000,
      spanMs: 20_000,
    });
    expect(reveal({ startMs: 50_000, spanMs: 10_000 }, 45_000, LIMITS)).toEqual(
      { startMs: 36_000, spanMs: 10_000 },
    );
  });
});

describe("fitAll", () => {
  it("should show the whole session", () => {
    expect(fitAll(LIMITS)).toEqual({ startMs: -2_000, spanMs: 94_000 });
  });
});

describe("wheelGesture", () => {
  const wheel = (
    deltaX: number,
    deltaY: number,
    ctrlKey = false,
    metaKey = false,
  ) => ({
    deltaX,
    deltaY,
    ctrlKey,
    metaKey,
  });

  it("should zoom around the pointer when Command is held", () => {
    const gesture = wheelGesture(wheel(0, -100, false, true), 250, 1000);
    expect(gesture?.kind).toBe("zoom");
    if (gesture?.kind !== "zoom") return;
    expect(gesture.anchor).toBe(0.25);
    expect(gesture.factor).toBeLessThan(1);
  });

  it("should zoom out for a pinch that opens", () => {
    const gesture = wheelGesture(wheel(0, 30, true), 500, 1000);
    expect(gesture?.kind === "zoom" && gesture.factor > 1).toBe(true);
  });

  it("should never more than halve or double the span in one movement", () => {
    const zoomIn = wheelGesture(wheel(0, -10_000, true), 0, 1000);
    const zoomOut = wheelGesture(wheel(0, 10_000, true), 0, 1000);
    expect(zoomIn).toMatchObject({ factor: 0.5 });
    expect(zoomOut).toMatchObject({ factor: 2 });
  });

  it("should pan later for a swipe to the right", () => {
    expect(wheelGesture(wheel(50, 4), 0, 1000)).toEqual({
      kind: "pan",
      fraction: 0.05,
    });
  });

  it("should leave a plain scroll to the list of tracks", () => {
    expect(wheelGesture(wheel(2, 40), 0, 1000)).toBeNull();
  });
});

describe("orderedRange", () => {
  it("should put the ends in order whichever way it was dragged", () => {
    expect(orderedRange(5, 2)).toEqual({ startMs: 2, endMs: 5 });
    expect(orderedRange(2, 5)).toEqual({ startMs: 2, endMs: 5 });
  });
});
