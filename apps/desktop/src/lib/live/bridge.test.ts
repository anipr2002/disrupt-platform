import { describe, expect, it } from "vitest";
import { readProblems, type WireProblems } from "./bridge";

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
