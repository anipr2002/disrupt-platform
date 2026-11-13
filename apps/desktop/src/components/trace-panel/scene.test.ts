import { describe, expect, it } from "vitest";
import {
  clip,
  LANE_FILL,
  signalsInView,
  toDevice,
  valueFraction,
} from "./scene";

describe("toDevice", () => {
  it("scales a rectangle from CSS pixels to device pixels", () => {
    expect(toDevice({ top: 10, height: 100 }, 2)).toEqual({
      top: 20,
      rows: 200,
    });
  });

  it("rounds both edges to whole device pixels", () => {
    expect(toDevice({ top: 10.4, height: 100 }, 2)).toEqual({
      top: 21,
      rows: 200,
    });
  });

  it("leaves no gap and no overlap between rectangles that touch", () => {
    // Rounding the height on its own would make the first of these zero rows tall
    // and leave a one-row hole before the second.
    const first = toDevice({ top: 0.4, height: 0.3 }, 1);
    const second = toDevice({ top: 0.7, height: 0.6 }, 1);

    expect([first, second.top]).toEqual([{ top: 0, rows: 1 }, 1]);
  });
});

describe("clip", () => {
  it("leaves a lane that is wholly on the canvas as it is", () => {
    expect(clip({ top: 50, rows: 100 }, 400)).toEqual({ top: 50, rows: 100 });
  });

  it("cuts off the part scrolled above the canvas", () => {
    expect(clip({ top: -50, rows: 200 }, 400)).toEqual({ top: 0, rows: 150 });
  });

  it("cuts off the part below the canvas", () => {
    expect(clip({ top: 350, rows: 200 }, 400)).toEqual({ top: 350, rows: 50 });
  });

  it("returns nothing for a lane wholly above the canvas", () => {
    expect(clip({ top: -300, rows: 200 }, 400)).toBeNull();
  });

  it("returns nothing for a lane wholly below the canvas", () => {
    expect(clip({ top: 400, rows: 200 }, 400)).toBeNull();
  });
});

describe("signalsInView", () => {
  const plot = (top: number | null, ...signalIds: number[]) => ({
    rect: top === null ? null : { top, height: 100 },
    signalIds,
  });

  it("lists the signals of plots that are on screen", () => {
    expect(signalsInView([plot(0, 4), plot(150, 7, 2)], 400)).toEqual([
      4, 7, 2,
    ]);
  });

  it("leaves out plots scrolled above the view", () => {
    expect(signalsInView([plot(-200, 4), plot(0, 7)], 400)).toEqual([7]);
  });

  it("leaves out plots below the view", () => {
    expect(signalsInView([plot(0, 4), plot(400, 7)], 400)).toEqual([4]);
  });

  it("includes a plot that is only partly on screen", () => {
    expect(signalsInView([plot(-99, 4), plot(399, 7)], 400)).toEqual([4, 7]);
  });

  it("lists a signal once even when several plots show it", () => {
    expect(signalsInView([plot(0, 4, 5), plot(150, 5, 4)], 400)).toEqual([
      4, 5,
    ]);
  });

  it("leaves out plots that have not been measured yet", () => {
    expect(signalsInView([plot(null, 4), plot(0, 7)], 400)).toEqual([7]);
  });
});

describe("valueFraction", () => {
  it("puts the middle of the range halfway down the plot", () => {
    expect(valueFraction(5, 0, 10)).toBe(0.5);
  });

  it("puts the top of the range near the top, leaving a margin", () => {
    expect(valueFraction(10, 0, 10)).toBeCloseTo((1 - LANE_FILL) / 2);
  });

  it("puts the bottom of the range near the bottom, leaving the same margin", () => {
    expect(valueFraction(0, 0, 10)).toBeCloseTo(1 - (1 - LANE_FILL) / 2);
  });

  it("puts every value of a range with no height halfway down", () => {
    expect(valueFraction(3, 3, 3)).toBe(0.5);
  });
});
