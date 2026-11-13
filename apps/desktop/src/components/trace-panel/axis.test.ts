import { describe, expect, it } from "vitest";
import { clockTime, timeTicks } from "./axis";

const SECOND = BigInt(1e9);
const HOUR = BigInt(3600) * SECOND;
/** Midnight UTC on some day, so times of day are easy to read off. */
const MIDNIGHT = BigInt(20_000) * BigInt(24) * HOUR;

const at = (hours: number, seconds = 0, nanos = 0) =>
  MIDNIGHT + BigInt(hours) * HOUR + BigInt(seconds) * SECOND + BigInt(nanos);

function labels(t0: bigint, t1: bigint, maxTicks: number, utcOffsetNs = 0) {
  return timeTicks(t0, t1, maxTicks, utcOffsetNs).map((tick) => tick.label);
}

describe("timeTicks", () => {
  it("puts ticks on whole seconds for a window of a few seconds", () => {
    expect(labels(at(12, 0, 5e8), at(12, 4, 5e8), 5)).toEqual([
      "12:00:01",
      "12:00:02",
      "12:00:03",
      "12:00:04",
    ]);
  });

  it("places each tick by its share of the way across the window", () => {
    const ticks = timeTicks(at(12, 0), at(12, 4), 5, 0);

    expect(ticks.map((tick) => tick.x)).toEqual([0, 0.25, 0.5, 0.75]);
  });

  it("never returns more ticks than asked for", () => {
    const ticks = timeTicks(at(12, 0), at(12, 59), 6, 0);

    expect(ticks.length).toBeLessThanOrEqual(6);
  });

  it("uses round steps: ten seconds when one second would be too many", () => {
    expect(labels(at(12, 0), at(12, 59), 6)).toEqual([
      "12:00:00",
      "12:00:10",
      "12:00:20",
      "12:00:30",
      "12:00:40",
      "12:00:50",
    ]);
  });

  it("drops the seconds once ticks are a minute or more apart", () => {
    expect(labels(at(12, 0), at(12, 600), 5)).toEqual([
      "12:00",
      "12:02",
      "12:04",
      "12:06",
      "12:08",
    ]);
  });

  it("drops the seconds when ticks are exactly a minute apart", () => {
    expect(labels(at(12, 0), at(12, 240), 4)).toEqual([
      "12:00",
      "12:01",
      "12:02",
      "12:03",
    ]);
  });

  it("stops at milliseconds when ticks are exactly a millisecond apart", () => {
    expect(labels(at(12, 1), at(12, 1, 3e6), 3)).toEqual([
      "12:00:01.000",
      "12:00:01.001",
      "12:00:01.002",
    ]);
  });

  it("shows nanoseconds when ticks are closer than a microsecond", () => {
    expect(labels(at(12, 1, 100), at(12, 1, 400), 3)).toEqual([
      "12:00:01.000000100",
      "12:00:01.000000200",
      "12:00:01.000000300",
    ]);
  });

  it("shows milliseconds when ticks are closer than a second", () => {
    expect(labels(at(12, 1), at(12, 1, 4e8), 4)).toEqual([
      "12:00:01.000",
      "12:00:01.100",
      "12:00:01.200",
      "12:00:01.300",
    ]);
  });

  it("shows microseconds when ticks are closer than a millisecond", () => {
    expect(labels(at(12, 1, 2e5), at(12, 1, 5e5), 3)).toEqual([
      "12:00:01.000200",
      "12:00:01.000300",
      "12:00:01.000400",
    ]);
  });

  it("shows the time of day where the viewer is, not in UTC", () => {
    const fiveAndAHalfHours = 5.5 * 3600e9;

    expect(labels(at(12, 0), at(12, 3), 3, fiveAndAHalfHours)).toEqual([
      "17:30:00",
      "17:30:01",
      "17:30:02",
    ]);
  });

  it("puts hour ticks on the viewer's whole hours, not UTC's", () => {
    const fiveAndAHalfHours = 5.5 * 3600e9;

    // 12:00 to 16:00 UTC is 17:30 to 21:30 at this offset.
    expect(labels(at(12, 0), at(16, 0), 4, fiveAndAHalfHours)).toEqual([
      "18:00",
      "19:00",
      "20:00",
      "21:00",
    ]);
  });

  it("carries on past midnight", () => {
    expect(labels(at(23, 3599), at(24, 2), 3)).toEqual([
      "23:59:59",
      "00:00:00",
      "00:00:01",
    ]);
  });

  it("returns nothing for a window with no length", () => {
    expect(timeTicks(at(12, 0), at(12, 0), 5, 0)).toEqual([]);
  });

  it("returns nothing when there is no room for a tick", () => {
    expect(timeTicks(at(12, 0), at(12, 5), 0, 0)).toEqual([]);
  });
});

describe("clockTime", () => {
  // 11:48:21.437512345 on 13 November 2025, in UTC.
  const at = BigInt("1763034501437512345");

  it("gives the time to the millisecond when a pixel spans milliseconds", () => {
    expect(clockTime(at, 3_500_000, 0)).toBe("11:48:21.437");
  });

  it("gives it to the microsecond when a pixel spans microseconds", () => {
    expect(clockTime(at, 2_000, 0)).toBe("11:48:21.437512");
  });

  it("gives it to the nanosecond when a pixel spans nanoseconds", () => {
    expect(clockTime(at, 10, 0)).toBe("11:48:21.437512345");
  });

  it("still gives milliseconds when a pixel spans minutes", () => {
    expect(clockTime(at, 120e9, 0)).toBe("11:48:21.437");
  });

  it("gives the viewer's own time of day", () => {
    expect(clockTime(at, 3_500_000, 5.5 * 3600e9)).toBe("17:18:21.437");
  });
});
