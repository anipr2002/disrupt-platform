import { describe, expect, it } from "vitest";
import type { ComparedRecording } from "@/lib/live/compare";
import { lanesOf, shownPaths, wirePaths } from "./runs";

const compared = (slot: string): ComparedRecording => ({
  slot,
  prefix: `//${slot}`,
  paths: [`/data/${slot}.mcap`],
  offsetNs: 1_500_000_000n,
  shiftNs: 0n,
  startNs: 0n,
  endNs: 1n,
});

describe("lanesOf", () => {
  const paths = [
    { value: "/robot.mode", label: "Mode" },
    { value: " /gripper.state " },
  ];

  it("should give each path one lane, named by its label or its path, when nothing is compared", () => {
    expect(lanesOf(paths, [])).toEqual([
      { value: "/robot.mode", label: "Mode", name: "Mode" },
      { value: " /gripper.state ", name: "/gripper.state" },
    ]);
  });

  it("should read each path from every recording compared, the first's lane above the others'", () => {
    const lanes = lanesOf(paths, [compared("B"), compared("C")]);
    expect(lanes.map((l) => [l.slot, l.value.trim(), l.name])).toEqual([
      ["A", "/robot.mode", "Mode"],
      ["B", "//B/robot.mode", "Mode"],
      ["C", "//C/robot.mode", "Mode"],
      ["A", "/gripper.state", "/gripper.state"],
      ["B", "//B/gripper.state", "/gripper.state"],
      ["C", "//C/gripper.state", "/gripper.state"],
    ]);
  });

  it("should keep each lane's timing, so the compared recording is read as the first is", () => {
    const lanes = lanesOf(
      [{ value: "/robot.mode", timestampMethod: "headerStamp" }],
      [compared("B")],
    );
    expect(wirePaths(lanes)).toEqual([
      { value: "/robot.mode", timestamp: "header" },
      { value: "//B/robot.mode", timestamp: "header" },
    ]);
  });
});

describe("shownPaths", () => {
  it("should leave out paths turned off or empty", () => {
    expect(
      shownPaths({
        isSynced: true,
        paths: [
          { value: "/a.x" },
          { value: "/b.x", enabled: false },
          { value: "  " },
        ],
      }).map((p) => p.value),
    ).toEqual(["/a.x"]);
  });
});
