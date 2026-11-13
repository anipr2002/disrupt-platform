import { describe, expect, it } from "vitest";
import type { Reading } from "@/lib/datalink/client";
import {
  columnAt,
  describeAt,
  formatDuration,
  formatNumber,
  fractionAt,
  measure,
  placeReading,
  sharedCount,
  timeAt,
} from "./readout";

const reading = (overrides: Partial<Reading> = {}): Reading => ({
  signalId: 0,
  atStart: null,
  atEnd: null,
  summary: null,
  ...overrides,
});

describe("timeAt", () => {
  it("gives the start of the window at its left edge", () => {
    expect(timeAt(1000n, 2000n, 0)).toBe(1000n);
  });

  it("gives the time a fraction of the way across", () => {
    expect(timeAt(1000n, 2000n, 0.25)).toBe(1250n);
  });

  it("keeps nanoseconds exact for times far from 1970", () => {
    const t0 = BigInt("1763000000000000000");

    expect(timeAt(t0, t0 + 10_000_000_000n, 0.5)).toBe(t0 + 5_000_000_000n);
  });
});

describe("fractionAt", () => {
  it("places a time inside the window between 0 and 1", () => {
    expect(fractionAt(1000n, 2000n, 1750n)).toBe(0.75);
  });

  it("places a time before the window below 0", () => {
    expect(fractionAt(1000n, 2000n, 500n)).toBe(-0.5);
  });

  it("undoes timeAt", () => {
    const t0 = BigInt("1763000000000000000");
    const t1 = t0 + 10_000_000_000n;

    expect(fractionAt(t0, t1, timeAt(t0, t1, 0.3))).toBeCloseTo(0.3, 9);
  });
});

describe("columnAt", () => {
  it("gives the stretch of time one column covers, both ends included", () => {
    // Ten columns of 100 ns: the fourth runs from 300 to 399.
    expect(columnAt(0n, 1000n, 10, 0.35)).toEqual({ t0Ns: 300n, t1Ns: 399n });
  });

  it("leaves no time between neighbouring columns", () => {
    const left = columnAt(0n, 1000n, 3, 0.1);
    const right = columnAt(0n, 1000n, 3, 0.5);

    expect(right.t0Ns).toBe(left.t1Ns + 1n);
  });

  it("keeps the right edge in the last column", () => {
    expect(columnAt(0n, 1000n, 10, 1)).toEqual({ t0Ns: 900n, t1Ns: 999n });
  });

  it("keeps a position left of the window in the first column", () => {
    expect(columnAt(0n, 1000n, 10, -0.2)).toEqual({ t0Ns: 0n, t1Ns: 99n });
  });

  it("covers one instant when a column is narrower than a nanosecond", () => {
    const column = columnAt(0n, 4n, 8, 0.5);

    expect(column.t1Ns).toBe(column.t0Ns);
  });
});

describe("formatNumber", () => {
  it.each([
    [0.841470984807896, "0.841471"],
    [-12.5, "-12.5000"],
    [1234.5678, "1,234.57"],
    [0, "0.00000"],
  ])("writes %d to six significant figures as %s", (value, text) => {
    expect(formatNumber(value)).toBe(text);
  });

  it.each([
    [123456789, "1.23457E8"],
    [0.0000123456, "1.23456E-5"],
  ])("writes %d, too big or small for plain digits, as %s", (value, text) => {
    expect(formatNumber(value)).toBe(text);
  });
});

describe("describeAt", () => {
  it("gives the value of the one sample a column holds", () => {
    const one = reading({
      atEnd: { tNs: 5n, value: 2.5 },
      summary: { count: 1, min: 2.5, max: 2.5, mean: 2.5 },
    });

    expect(describeAt(one)).toBe("2.50000");
  });

  it("gives the range where a column holds several samples", () => {
    const many = reading({
      atEnd: { tNs: 5n, value: 1 },
      summary: { count: 40, min: -1, max: 3, mean: 0 },
    });

    expect(describeAt(many)).toBe("-1.00000 to 3.00000");
  });

  it("gives one value where several samples in a column are all the same", () => {
    const flat = reading({
      atEnd: { tNs: 5n, value: 1 },
      summary: { count: 40, min: 1, max: 1, mean: 1 },
    });

    expect(describeAt(flat)).toBe("1.00000");
  });

  it("holds the last value before an empty column", () => {
    const held = reading({ atEnd: { tNs: 1n, value: 7 } });

    expect(describeAt(held)).toBe("7.00000");
  });

  it("says so where the signal has a gap", () => {
    const gap = reading({ atEnd: { tNs: 1n, value: Number.NaN } });

    expect(describeAt(gap)).toBe("gap");
  });

  it("gives nothing where there is no sample yet", () => {
    expect(describeAt(reading())).toBe("");
  });
});

describe("formatDuration", () => {
  it.each([
    [1_500_000_000n, "1.50000 s"],
    [2_345_678n, "2.34568 ms"],
    [12_000n, "12.0000 µs"],
    [42n, "42 ns"],
    [-1_500_000_000n, "-1.50000 s"],
    [125_000_000_000n, "125.000 s"],
  ])("writes %d ns as %s", (ns, text) => {
    expect(formatDuration(ns)).toBe(text);
  });
});

describe("measure", () => {
  it("gives the change from start to end", () => {
    const row = measure(
      reading({
        atStart: { tNs: 0n, value: 1.5 },
        atEnd: { tNs: 9n, value: 4 },
        summary: { count: 10, min: 1, max: 5, mean: 3 },
      }),
    );

    expect(row).toEqual({
      start: "1.50000",
      end: "4.00000",
      change: "+2.50000",
      min: "1.00000",
      max: "5.00000",
      mean: "3.00000",
      count: "10",
      direction: "up",
    });
  });

  it.each([
    [1, 0.5, "down"],
    [2, 2, "flat"],
  ] as const)("says a value going from %d to %d went %s", (from, to, way) => {
    const row = measure(
      reading({
        atStart: { tNs: 0n, value: from },
        atEnd: { tNs: 9n, value: to },
      }),
    );

    expect(row.direction).toBe(way);
  });

  it("gives no direction when there is no change to give", () => {
    const row = measure(
      reading({
        atStart: { tNs: 0n, value: Number.NaN },
        atEnd: { tNs: 9n, value: 4 },
      }),
    );

    expect(row.direction).toBeNull();
  });

  it("gives no change when either end has no value", () => {
    const row = measure(reading({ atEnd: { tNs: 9n, value: 4 } }));

    expect([row.start, row.change]).toEqual(["", ""]);
  });

  it("gives no change across a gap", () => {
    const row = measure(
      reading({
        atStart: { tNs: 0n, value: Number.NaN },
        atEnd: { tNs: 9n, value: 4 },
      }),
    );

    expect([row.start, row.change]).toEqual(["gap", ""]);
  });

  it("says no samples were taken in between when there were none", () => {
    const row = measure(reading());

    expect([row.min, row.max, row.mean, row.count]).toEqual(["", "", "", "0"]);
  });

  it("groups a large sample count", () => {
    const row = measure(
      reading({ summary: { count: 600_000, min: 0, max: 1, mean: 0.5 } }),
    );

    expect(row.count).toBe("600,000");
  });
});

describe("sharedCount", () => {
  const row = (count: string) => ({ ...measure(reading()), count });

  it("gives the count when every signal has the same", () => {
    expect(sharedCount([row("1,000"), row("1,000")])).toBe("1,000");
  });

  it("gives nothing when the counts differ", () => {
    expect(sharedCount([row("1,000"), row("999")])).toBeNull();
  });

  it("gives nothing while a signal is still being read", () => {
    expect(sharedCount([row("1,000"), null])).toBeNull();
  });

  it("gives nothing when there are no signals", () => {
    expect(sharedCount([])).toBeNull();
  });
});

describe("placeReading", () => {
  it("puts a single value in the first slot", () => {
    expect(placeReading("2.50000", 0)).toEqual({
      low: "2.50000",
      high: null,
      width: 12,
    });
  });

  it("splits a range into its two numbers", () => {
    const placed = placeReading("-0.816855 to -0.714369", 0);

    expect([placed.low, placed.high]).toEqual(["-0.816855", "-0.714369"]);
  });

  it.each([
    -0.000123457, -0.0000123457, -1.23457e-10, -0.0123456, 0.841471, -1234.57,
    -1234570, -1.23457e10,
  ])("has room from the start for %d", (value) => {
    expect(formatNumber(value).length).toBeLessThanOrEqual(
      placeReading("", 0).width,
    );
  });

  it("widens for a longer number", () => {
    expect(placeReading("-1.23457E-100", 0).width).toBe(13);
  });

  it("never narrows again once it has widened", () => {
    expect(placeReading("1.50000", 13).width).toBe(13);
  });
});
