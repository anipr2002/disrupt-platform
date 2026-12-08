import { describe, expect, it } from "vitest";
import {
  ageWords,
  bandPath,
  readingWords,
  toolOrb,
  toolView,
  toolWords,
} from "./assistant-tools";

describe("toolWords", () => {
  it("says what a call does while it runs, once done and when it fails", () => {
    expect(toolWords("read", "running")).toBe("Reading signals");
    expect(toolWords("read", "done")).toBe("Read signals");
    expect(toolWords("control", "failed")).toBe("Moving failed");
    expect(toolWords("message", "running")).toBe("Reading a message");
    expect(toolWords("source", "done")).toBe("Looked at the source");
  });

  it("names a tool it does not know by its name", () => {
    expect(toolWords("new_tool", "done")).toBe("new_tool");
  });
});

describe("toolOrb", () => {
  it("a tool that looks something up searches", () => {
    expect(toolOrb("message")).toBe("searching");
    expect(toolOrb("source")).toBe("searching");
    expect(toolOrb("read")).toBe("searching");
  });

  it("arranging a dashboard shapes and planning weaves", () => {
    expect(toolOrb("write_dashboard")).toBe("shaping");
    expect(toolOrb("plan")).toBe("weaving");
  });

  it("anything else works", () => {
    expect(toolOrb("control")).toBe("working");
    expect(toolOrb("new_tool")).toBe("working");
  });
});

describe("toolView", () => {
  it("reads a read's signals: latest value, summary and slices", () => {
    // The shape `read` answers with, from the engine's demo signals.
    const view = toolView("read", {
      from: 1,
      to: 11,
      signals: [
        {
          name: "battery/voltage",
          unit: "V",
          source: "demo",
          latest: { value: 24.445, at: 10.4, seconds_ago: 0.55 },
          summary: { count: 10, min: 24.44, max: 24.47, mean: 24.457 },
          points: [
            { at: 1, min: 24.46, max: 24.46 },
            { at: 2, min: 24.45, max: 24.47 },
            { at: 3, min: null, max: 1 },
          ],
        },
      ],
    });
    expect(view).toEqual({
      kind: "read",
      rows: [
        {
          name: "battery/voltage",
          unit: "V",
          demo: true,
          latest: 24.445,
          secondsAgo: 0.55,
          min: 24.44,
          max: 24.47,
          mean: 24.457,
          count: 10,
          points: [
            { min: 24.46, max: 24.46 },
            { min: 24.45, max: 24.47 },
          ],
        },
      ],
    });
  });

  it("reads a signal with no samples yet as having no values", () => {
    const view = toolView("read", {
      signals: [{ name: "a", unit: "", source: "machine", latest: null }],
    });
    expect(view).toMatchObject({
      rows: [{ latest: null, secondsAgo: null, min: null, demo: false }],
    });
  });

  it("reads machine's parts and what is failing, with viam-server's reason", () => {
    const view = toolView("machine", {
      state: "connected",
      address: "localhost:8080",
      problem: null,
      components: [
        { name: "arm", kind: "arm", api: "rdk:component:arm", model: "fake" },
      ],
      services: [{ name: "motion", kind: "motion", api: "rdk:service:motion" }],
      failing: [
        { name: "cam", kind: "camera", error: "no device" },
        { module: "segmenter", error: "exited", failures: 3 },
      ],
    });
    expect(view).toEqual({
      kind: "machine",
      state: "connected",
      address: "localhost:8080",
      problem: null,
      components: [{ name: "arm", kind: "arm", model: "fake" }],
      services: [{ name: "motion", kind: "motion", model: null }],
      failing: [
        { name: "cam", reason: "no device" },
        { name: "segmenter", reason: "exited" },
      ],
    });
  });

  it("reads log entries, taking an unknown level as info", () => {
    const view = toolView("log", {
      total: 7,
      entries: [
        { at: 5, level: "error", logger: "rdk", message: "boom" },
        { at: 6, level: "loud", logger: "rdk", message: "?" },
      ],
    });
    expect(view).toMatchObject({
      kind: "log",
      total: 7,
      entries: [{ level: "error", message: "boom" }, { level: "info" }],
    });
  });

  it("shows anything else as data, and nothing for no data", () => {
    expect(toolView("plan", { steps: 3 })).toEqual({
      kind: "data",
      value: { steps: 3 },
    });
    expect(toolView("read", { other: 1 })).toMatchObject({ kind: "data" });
    expect(toolView("machine", null)).toBeNull();
  });
});

describe("readingWords", () => {
  it("keeps six significant figures, and whole numbers whole", () => {
    expect(readingWords(-0.9894894228879495)).toBe("-0.989489");
    expect(readingWords(24.44505309336486)).toBe("24.4451");
    expect(readingWords(10000)).toBe("10000");
  });
});

describe("ageWords", () => {
  it("says how old a reading is at a precision that fits its age", () => {
    expect(ageWords(0.55391)).toBe("0.55 s ago");
    expect(ageWords(3.21)).toBe("3.2 s ago");
    expect(ageWords(42.4)).toBe("42 s ago");
    expect(ageWords(600)).toBe("10 min ago");
  });
});

describe("bandPath", () => {
  it("goes along the highest values and back along the lowest", () => {
    expect(
      bandPath(
        [
          { min: 0, max: 1 },
          { min: 1, max: 2 },
        ],
        10,
        2,
      ),
    ).toBe("M0,1L10,0L10,1L0,2Z");
  });

  it("draws a flat signal across the middle", () => {
    expect(bandPath([{ min: 5, max: 5 }], 10, 4)).toBe("M5,2L5,2Z");
  });

  it("draws nothing without slices", () => {
    expect(bandPath([], 10, 4)).toBe("");
  });
});
