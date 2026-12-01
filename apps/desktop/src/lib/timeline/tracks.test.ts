import { describe, expect, it } from "vitest";
import {
  askFor,
  clipsOf,
  drawAs,
  heightOf,
  levelsPerPixel,
  MOST_COLUMNS,
  msOf,
  nsOf,
  onlyInside,
  perPixel,
  rates,
  rateWindow,
  runningTotals,
  stillGood,
  usualRate,
} from "./tracks";

describe("msOf and nsOf", () => {
  it("should keep times past what a number holds exact to the nanosecond", () => {
    const origin = 1_700_000_000_123_456_789n;
    expect(msOf(origin + 2_500_000n, origin)).toBe(2.5);
    expect(nsOf(2.5, origin)).toBe(origin + 2_500_000n);
  });
});

describe("askFor", () => {
  it("should ask for the view and as much again on each side, a column a pixel", () => {
    expect(askFor({ startMs: 1000, spanMs: 500 }, 800)).toEqual({
      startMs: 500,
      endMs: 2000,
      columns: 2400,
    });
  });

  it("should ask for less on each side rather than more columns than allowed", () => {
    const asked = askFor({ startMs: 0, spanMs: 1000 }, 4000);
    expect(asked.columns).toBeLessThanOrEqual(MOST_COLUMNS);
    expect(asked.startMs).toBeLessThan(0);
    // Still one column a pixel.
    expect((asked.endMs - asked.startMs) / asked.columns).toBeCloseTo(0.25);
  });
});

describe("stillGood", () => {
  const asked = askFor({ startMs: 1000, spanMs: 500 }, 800);

  it("should hold while the view is panned within what was asked", () => {
    expect(stillGood(asked, { startMs: 1400, spanMs: 500 }, 800)).toBe(true);
  });

  it("should not hold once the view leaves what was asked", () => {
    expect(stillGood(asked, { startMs: 1600, spanMs: 500 }, 800)).toBe(false);
  });

  it("should not hold once zoomed in so far its columns are coarse", () => {
    expect(stillGood(asked, { startMs: 1100, spanMs: 200 }, 800)).toBe(false);
  });

  it("should not hold once zoomed out past it", () => {
    expect(stillGood(asked, { startMs: 500, spanMs: 1500 }, 800)).toBe(false);
  });
});

describe("perPixel", () => {
  const asked = { startMs: 0, endMs: 100, columns: 10 };
  const sums = runningTotals([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

  it("should give each pixel its column's count when they line up", () => {
    expect([...perPixel(sums, asked, { startMs: 20, spanMs: 30 }, 3)]).toEqual([
      3, 4, 5,
    ]);
  });

  it("should add whole columns into a pixel that covers several", () => {
    expect([...perPixel(sums, asked, { startMs: 0, spanMs: 100 }, 2)]).toEqual([
      15, 40,
    ]);
  });

  it("should share a column between the pixels that cut it", () => {
    const shown = perPixel(sums, asked, { startMs: 0, spanMs: 10 }, 2);
    expect([...shown]).toEqual([0.5, 0.5]);
  });

  it("should leave pixels outside what was asked unknown", () => {
    const shown = perPixel(sums, asked, { startMs: 90, spanMs: 20 }, 2);
    expect(shown[0]).toBe(10);
    expect(shown[1]).toBeNaN();
  });

  it("should lose no messages across the pixels of what was asked", () => {
    const shown = perPixel(sums, asked, { startMs: 0, spanMs: 100 }, 7);
    expect(shown.reduce((a, b) => a + b, 0)).toBeCloseTo(55);
  });
});

describe("rates", () => {
  it("should be messages a second averaged over the window", () => {
    // A pixel is 10 ms: 1 message a pixel is 100 a second.
    const out = rates(new Float32Array([1, 1, 4, 1, 1]), 10, 3);
    expect([...out].map((r) => Math.round(r))).toEqual([
      100, 200, 200, 200, 100,
    ]);
  });

  it("should leave unknown pixels unknown and not count them", () => {
    const out = rates(new Float32Array([2, Number.NaN, 2]), 10, 3);
    expect(out[0]).toBeCloseTo(200);
    expect(out[1]).toBeNaN();
  });
});

describe("clipsOf", () => {
  it("should run from the first message to the last, cut at each gap", () => {
    expect(
      clipsOf(0, 100, [
        { startMs: 60, endMs: 70 },
        { startMs: 20, endMs: 30 },
      ]),
    ).toEqual([
      { startMs: 0, endMs: 20 },
      { startMs: 30, endMs: 60 },
      { startMs: 70, endMs: 100 },
    ]);
  });

  it("should be one clip with no gaps", () => {
    expect(clipsOf(5, 9, [])).toEqual([{ startMs: 5, endMs: 9 }]);
  });

  it("should be none for a track with no messages", () => {
    expect(clipsOf(Number.NaN, Number.NaN, [])).toEqual([]);
  });

  it("should merge gaps that overlap", () => {
    expect(
      clipsOf(0, 100, [
        { startMs: 20, endMs: 50 },
        { startMs: 40, endMs: 60 },
      ]),
    ).toEqual([
      { startMs: 0, endMs: 20 },
      { startMs: 60, endMs: 100 },
    ]);
  });
});

describe("usualRate", () => {
  it("should leave out the time a topic was quiet", () => {
    // 101 messages over 10 s, quiet for 5 of them.
    expect(usualRate(101, 0, 10_000, [{ startMs: 2_000, endMs: 7_000 }])).toBe(
      20,
    );
  });

  it("should be unknown for fewer than two messages", () => {
    expect(usualRate(1, 0, 0, [])).toBeNull();
  });
});

describe("drawAs", () => {
  it("should draw each message once they are eight pixels apart", () => {
    // 10 Hz is 100 ms apart; at 10 ms a pixel, 10 px; at 20 ms, 5 px.
    expect(drawAs(10, 10)).toBe("ticks");
    expect(drawAs(10, 20)).toBe("rate");
  });

  it("should draw the rate while messages are closer than that", () => {
    expect(drawAs(1000, 10)).toBe("rate");
  });
});

describe("rateWindow", () => {
  it("should be sixteen usual periods, and at least three pixels", () => {
    expect(rateWindow(100, 1)).toBe(160);
    expect(rateWindow(100_000, 1)).toBe(3);
  });
});

describe("heightOf", () => {
  it("should be full a little over the usual rate and never over the top", () => {
    expect(heightOf(100, 100)).toBeCloseTo(1 / 1.15);
    expect(heightOf(1000, 100)).toBe(1);
    expect(heightOf(0, 100)).toBe(0);
  });
});

describe("onlyInside", () => {
  it("should make pixels outside every clip unknown", () => {
    const shown = onlyInside(
      new Float32Array([1, 1, 1, 1, 1]),
      [
        { startMs: 10, endMs: 20 },
        { startMs: 40, endMs: 50 },
      ],
      { startMs: 0, spanMs: 50 },
      5,
    );
    expect([...shown].map((v) => (Number.isNaN(v) ? null : v))).toEqual([
      null,
      1,
      null,
      null,
      1,
    ]);
  });
});

describe("levelsPerPixel", () => {
  const asked = { startMs: 0, endMs: 100, columns: 10 };

  it("should take the most severe of the columns a pixel covers", () => {
    const levels = [2, 0, 4, 0, 0, 3, 1, 0, 0, 2];

    // Five pixels, two columns each.
    expect([
      ...levelsPerPixel(levels, asked, { startMs: 0, spanMs: 100 }, 5),
    ]).toEqual([2, 4, 3, 1, 2]);
  });

  it("should repeat a column across the pixels inside it when zoomed in", () => {
    const levels = [2, 0, 4, 0, 0, 3, 1, 0, 0, 2];

    expect([
      ...levelsPerPixel(levels, asked, { startMs: 20, spanMs: 10 }, 4),
    ]).toEqual([4, 4, 4, 4]);
  });

  it("should say nothing outside what was asked", () => {
    expect([
      ...levelsPerPixel(
        [5, 5],
        { startMs: 0, endMs: 10, columns: 2 },
        {
          startMs: 20,
          spanMs: 10,
        },
        2,
      ),
    ]).toEqual([0, 0]);
  });
});
