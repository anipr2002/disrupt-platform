import { describe, expect, it } from "vitest";
import {
  isBridgeReply,
  readPlayback,
  readProblems,
  type WireProblems,
} from "./bridge";

const wire = (
  problem: Partial<WireProblems["problems"][number]>,
): WireProblems => ({
  type: "source_problems",
  id: 1,
  problems: [
    {
      level: "warning",
      kind: "keeps_one",
      topic: null,
      message: "keeps one",
      count: null,
      from_ns: null,
      until_ns: null,
      ...problem,
    },
  ],
});

describe("readProblems", () => {
  it("should read what the person can do and when the bridge was checked, to the nanosecond", () => {
    const [problem] = readProblems(
      wire({ action: "check_bridge", checked_ns: "1764000000000000001" }),
    );

    expect(problem.action).toBe("check_bridge");
    expect(problem.checkedNs).toBe(1_764_000_000_000_000_001n);
  });

  it("should read a problem with nothing to do as having no action", () => {
    const [missing] = readProblems(wire({}));
    const [none] = readProblems(wire({ action: null, checked_ns: null }));

    expect([missing.action, missing.checkedNs]).toEqual([null, null]);
    expect([none.action, none.checkedNs]).toEqual([null, null]);
  });
});

describe("isBridgeReply", () => {
  it("should take the replies about a recording's events, their types and exports as replies about the source", () => {
    for (const type of [
      "source_events",
      "source_event",
      "source_event_deleted",
      "event_types",
      "source_export",
    ])
      expect(isBridgeReply(type)).toBe(true);
    expect(isBridgeReply("episodes")).toBe(false);
  });
});

describe("readPlayback", () => {
  const wire = {
    start_ns: "1",
    end_ns: "1763400000000000009",
    at_ns: "2",
    playing: false,
    speed: 1,
    looping: false,
  };

  it("should read the range playback is held to, to the nanosecond", () => {
    expect(
      readPlayback({ ...wire, range_ns: ["3", "1763400000000000008"] }).rangeNs,
    ).toEqual([3n, 1_763_400_000_000_000_008n]);
  });

  it("should read no range from an engine that sends none", () => {
    expect(readPlayback({ ...wire, range_ns: null }).rangeNs).toBeNull();
    expect(readPlayback(wire).rangeNs).toBeNull();
  });
});
