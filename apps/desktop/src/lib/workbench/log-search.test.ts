import { describe, expect, it } from "vitest";
import {
  isNarrowed,
  LEVEL_CHOICES,
  logQuery,
  searchCountWords,
  WHOLE_LOG,
} from "./log-search";

describe("LEVEL_CHOICES", () => {
  it("goes from everything to only errors", () => {
    expect(LEVEL_CHOICES.map((choice) => choice.level)).toEqual([
      null,
      "info",
      "warn",
      "error",
    ]);
  });
});

describe("WHOLE_LOG", () => {
  it("ends at the last time the engine's 64-bit times can hold", () => {
    expect(WHOLE_LOG.t1Ns).toBe(2n ** 63n - 1n);
  });
});

describe("logQuery", () => {
  it("asks for everything when nothing narrows it", () => {
    expect(logQuery({ level: null, text: "  " })).toEqual({});
  });

  it("asks for a level and trimmed text", () => {
    expect(logQuery({ level: "warn", text: " motor1 " })).toEqual({
      minLevel: "warn",
      text: "motor1",
    });
  });
});

describe("isNarrowed", () => {
  it("is narrowed by a level or by text, not by spaces", () => {
    expect(isNarrowed({ level: null, text: "" })).toBe(false);
    expect(isNarrowed({ level: null, text: "   " })).toBe(false);
    expect(isNarrowed({ level: "error", text: "" })).toBe(true);
    expect(isNarrowed({ level: null, text: "x" })).toBe(true);
  });
});

describe("searchCountWords", () => {
  it("says when there is nothing yet, or nothing matches", () => {
    expect(searchCountWords(0, 0, false)).toBe("Nothing logged yet");
    expect(searchCountWords(0, 0, true)).toBe("Nothing matches");
  });

  it("counts every entry when all are listed", () => {
    expect(searchCountWords(1, 1, false)).toBe("1 entry");
    expect(searchCountWords(12, 12, false)).toBe("12 entries");
  });

  it("speaks of matches once the log is narrowed", () => {
    expect(searchCountWords(1, 1, true)).toBe("1 entry matches");
    expect(searchCountWords(3, 3, true)).toBe("3 entries match");
  });

  it("says how many of many are listed", () => {
    expect(searchCountWords(500, 12_345, false)).toBe(
      "12,345 entries, the newest 500 listed",
    );
    expect(searchCountWords(500, 2_000, true)).toBe(
      "2,000 entries match, the newest 500 listed",
    );
  });
});
