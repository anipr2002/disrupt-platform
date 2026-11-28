import { describe, expect, it } from "vitest";
import { clock, elapsed, offset, reading, seconds, speed } from "./format";

describe("clock", () => {
  it("should write a time of day to the millisecond", () => {
    expect(clock(50_551_204)).toBe("14:02:31.204");
  });

  it("should round to the nearest millisecond", () => {
    expect(clock(50_551_204.6)).toBe("14:02:31.205");
  });

  it("should pad every part, so the text keeps its length", () => {
    expect(clock(3_723_004)).toBe("01:02:03.004");
  });

  it("should wrap past midnight", () => {
    expect(clock(86_400_000 + 1)).toBe("00:00:00.001");
  });
});

describe("elapsed", () => {
  it("should write minutes and seconds to the millisecond", () => {
    expect(elapsed(31_204)).toBe("0:31.204");
    expect(elapsed(90_000)).toBe("1:30.000");
  });

  it("should not go below zero", () => {
    expect(elapsed(-5)).toBe("0:00.000");
  });
});

describe("seconds", () => {
  it("should write three decimals and the unit", () => {
    expect(seconds(2_340)).toBe("2.340 s");
    expect(seconds(10)).toBe("0.010 s");
  });
});

describe("offset", () => {
  it("should always show the sign", () => {
    expect(offset(1_500)).toBe("+1.500 s");
    expect(offset(-250)).toBe("-0.250 s");
    expect(offset(0)).toBe("+0.000 s");
  });

  it("should not write minus zero for a fraction that rounds to nothing", () => {
    expect(offset(-0.2)).toBe("+0.000 s");
  });
});

describe("speed", () => {
  it("should write the rate with a times sign", () => {
    expect(speed(1)).toBe("1×");
    expect(speed(0.05)).toBe("0.05×");
  });
});

describe("reading", () => {
  it("should pad at the front to a fixed width", () => {
    expect(reading(0.8, 2, 6)).toBe("  0.80");
    expect(reading(-12.345, 1, 6)).toBe(" -12.3");
  });

  it("should not write minus zero", () => {
    expect(reading(-0.001, 2, 5)).toBe(" 0.00");
  });
});
