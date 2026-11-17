import { describe, expect, it } from "vitest";
import { versionWhen } from "./config-history";

describe("versionWhen", () => {
  const now = new Date(2026, 10, 17, 15, 0, 0).getTime();
  const ns = (date: Date) => BigInt(date.getTime()) * 1_000_000n;

  it("gives only the time of day, to the second, for today", () => {
    expect(versionWhen(ns(new Date(2026, 10, 17, 9, 4, 5)), now)).toBe(
      "09:04:05",
    );
  });

  it("gives the day too for an earlier day this year", () => {
    expect(versionWhen(ns(new Date(2026, 10, 3, 14, 30, 0)), now)).toBe(
      "3 Nov 14:30:00",
    );
  });

  it("gives the year for an earlier year", () => {
    expect(versionWhen(ns(new Date(2025, 0, 2, 8, 0, 0)), now)).toBe(
      "2 Jan 2025 08:00:00",
    );
  });
});
