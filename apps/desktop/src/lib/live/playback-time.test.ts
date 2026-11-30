import { describe, expect, it } from "vitest";
import {
  clockText,
  dayText,
  elapsedShape,
  elapsedText,
  isClockTime,
} from "./playback-time";

const S = 1_000_000_000n;
const MS = 1_000_000n;

/** A log time at a local wall-clock moment, so the tests hold in any time zone. */
const at = (
  ...parts: [number, number, number, number, number, number, number]
) => BigInt(new Date(...parts).getTime()) * MS;

describe("elapsedShape", () => {
  it("should tell a recording under a minute in seconds", () => {
    expect(elapsedShape(59n * S + 999n * MS)).toBe("s");
  });

  it("should tell a recording of a minute or more in minutes", () => {
    expect(elapsedShape(60n * S)).toBe("m");
    expect(elapsedShape(3599n * S)).toBe("m");
  });

  it("should tell a recording of an hour or more in hours", () => {
    expect(elapsedShape(3600n * S)).toBe("h");
  });
});

describe("elapsedText", () => {
  const time = 1n * 3600n * S + 23n * 60n * S + 45n * S + 678n * MS;

  it("should give seconds to the millisecond", () => {
    expect(elapsedText(12n * S + 345n * MS, "s")).toBe("12.345");
    expect(elapsedText(5n * MS, "s")).toBe("0.005");
  });

  it("should give minutes and seconds, the seconds in two figures", () => {
    expect(elapsedText(4n * 60n * S + 2n * S + 45n * MS, "m")).toBe("4:02.045");
  });

  it("should give hours, minutes and seconds, each after the first in two figures", () => {
    expect(elapsedText(time, "h")).toBe("1:23:45.678");
    expect(elapsedText(65n * S, "h")).toBe("0:01:05.000");
  });

  it("should count minutes past the hour when told in minutes", () => {
    expect(elapsedText(time, "m")).toBe("83:45.678");
  });

  it("should drop what is under a millisecond", () => {
    expect(elapsedText(999_999n, "s")).toBe("0.000");
  });

  it("should show a time before the start as the start", () => {
    expect(elapsedText(-3n * S, "m")).toBe("0:00.000");
  });
});

describe("isClockTime", () => {
  it("should take log times from 2000 on as clock times", () => {
    expect(isClockTime(946_684_800n * S)).toBe(true);
    expect(isClockTime(at(2026, 10, 30, 13, 14, 0, 358))).toBe(true);
  });

  it("should not take a simulation's or a time since boot as a clock time", () => {
    expect(isClockTime(946_684_800n * S - 1n)).toBe(false);
    expect(isClockTime(120n * S)).toBe(false);
  });
});

describe("dayText", () => {
  it("should give the local day, months and days in two figures", () => {
    expect(dayText(at(2026, 2, 5, 23, 59, 0, 0))).toBe("2026-03-05");
  });
});

describe("clockText", () => {
  it("should give the local time of day to the millisecond", () => {
    expect(clockText(at(2026, 10, 30, 13, 14, 0, 358))).toBe("13:14:00.358");
  });

  it("should give each part of an early time in two figures", () => {
    expect(clockText(at(2026, 0, 1, 1, 2, 3, 4))).toBe("01:02:03.004");
  });
});
