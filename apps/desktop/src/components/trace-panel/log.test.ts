import { describe, expect, it } from "vitest";
import type { LogEntry } from "@/lib/datalink/client";
import { countWords, fieldsLine, logMarks } from "./log";

const entry = (tNs: bigint, level: LogEntry["level"] = "info"): LogEntry => ({
  tNs,
  level,
  logger: "rdk",
  caller: "a.go:1",
  message: "",
  fields: null,
});

describe("logMarks", () => {
  it("places each entry across the window, keeping its level", () => {
    expect(
      logMarks([entry(100n), entry(150n, "error"), entry(200n)], 100n, 200n),
    ).toEqual([
      { fraction: 0, level: "info" },
      { fraction: 0.5, level: "error" },
      { fraction: 1, level: "info" },
    ]);
  });

  it("leaves out entries outside the window", () => {
    expect(logMarks([entry(99n), entry(201n)], 100n, 200n)).toEqual([]);
  });

  it("marks nothing in a window with no length", () => {
    expect(logMarks([entry(100n)], 100n, 100n)).toEqual([]);
  });
});

describe("fieldsLine", () => {
  it("writes each field as key=value, text unquoted", () => {
    expect(fieldsLine('{"resource":"motor1","attempt":2,"ok":true}')).toBe(
      "resource=motor1 attempt=2 ok=true",
    );
  });

  it("keeps nested values as JSON", () => {
    expect(fieldsLine('{"environment":["HOME=/home/me"]}')).toBe(
      'environment=["HOME=/home/me"]',
    );
  });

  it("shows text that is not a JSON object as it is", () => {
    expect([
      fieldsLine("not json"),
      fieldsLine("[1]"),
      fieldsLine(null),
    ]).toEqual(["not json", "[1]", ""]);
  });
});

describe("countWords", () => {
  it.each([
    [0, 0, "Nothing logged in this stretch"],
    [1, 1, "1 entry"],
    [40, 40, "40 entries"],
    [200, 1234, "1,234 entries, the newest 200 listed"],
  ])("says %d of %d as %j", (shown, total, words) => {
    expect(countWords(shown, total)).toBe(words);
  });
});
