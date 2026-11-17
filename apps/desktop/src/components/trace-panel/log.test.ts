import { describe, expect, it } from "vitest";
import type { LogEntry } from "@/lib/datalink/client";
import {
  countWords,
  fieldPairs,
  fieldsLine,
  LEVEL_WORDS,
  loggerParts,
  logMarks,
  sourceOf,
} from "./log";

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

describe("fieldPairs", () => {
  it("lists each field with text unquoted and anything nested as JSON", () => {
    expect(fieldPairs('{"resource":"motor1","rpm":60,"at":{"x":1}}')).toEqual([
      { key: "resource", value: "motor1" },
      { key: "rpm", value: "60" },
      { key: "at", value: '{"x":1}' },
    ]);
  });

  it("is null for fields that are not a JSON object, which are shown as they are", () => {
    expect(fieldPairs("not json")).toBeNull();
    expect(fieldPairs("[1,2]")).toBeNull();
  });

  it("is empty for no fields", () => {
    expect(fieldPairs(null)).toEqual([]);
  });
});

describe("loggerParts", () => {
  it("picks out the component a resource's logger names", () => {
    expect(
      loggerParts("rdk.resource_manager.rdk:component:motor/motor-1"),
    ).toEqual({
      scope: "rdk.resource_manager",
      kind: "motor",
      name: "motor-1",
      id: "rdk:component:motor/motor-1",
    });
  });

  it("reads a service's kind with spaces for underscores", () => {
    expect(
      loggerParts("rdk.resource_manager.rdk:service:data_manager/dm"),
    ).toEqual({
      scope: "rdk.resource_manager",
      kind: "data manager",
      name: "dm",
      id: "rdk:service:data_manager/dm",
    });
  });

  it("names nothing for a logger that is not about one resource", () => {
    expect(loggerParts("rdk.modmanager")).toEqual({
      scope: "rdk.modmanager",
      kind: null,
      name: null,
      id: null,
    });
  });
});

describe("LEVEL_WORDS", () => {
  it("says each level in sentence case", () => {
    expect(LEVEL_WORDS).toEqual({
      debug: "Debug",
      info: "Info",
      warn: "Warning",
      error: "Error",
    });
  });
});

describe("sourceOf", () => {
  it("takes the resource from the logger when it names one", () => {
    expect(sourceOf("rdk.resource_manager.rdk:component:motor/m1", [])).toEqual(
      {
        scope: "rdk.resource_manager",
        kind: "motor",
        name: "m1",
        id: "rdk:component:motor/m1",
        fromField: false,
      },
    );
  });

  it("takes it from the resource field otherwise", () => {
    expect(
      sourceOf("rdk.resource_manager", [
        { key: "resource", value: "rdk:component:sensor/sensor1" },
      ]),
    ).toEqual({
      scope: "rdk.resource_manager",
      kind: "sensor",
      name: "sensor1",
      id: "rdk:component:sensor/sensor1",
      fromField: true,
    });
  });

  it("names no resource when neither says one", () => {
    expect(sourceOf("rdk.config", [{ key: "resource", value: "x" }])).toEqual({
      scope: "rdk.config",
      kind: null,
      name: null,
      id: null,
      fromField: false,
    });
  });
});
