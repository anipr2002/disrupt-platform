import { describe, expect, it } from "vitest";
import type { Reading, SignalInfo } from "@/lib/datalink/client";
import scene from "./fixtures/scene-machine.frames.json";
import type { FrameSystem } from "./frame-system";
import { inputIds, inputsAt } from "./inputs";

const system = scene as FrameSystem;
const signal = (id: number, name: string): SignalInfo => ({
  id,
  name,
  unit: "",
  source: "localhost:18100",
});
const reading = (signalId: number, value: number | null): Reading => ({
  signalId,
  atStart: null,
  atEnd: value === null ? null : { tNs: 10n, value },
  summary: null,
});

describe("inputIds", () => {
  it("finds the engine's id for each joint signal it has", () => {
    const ids = inputIds(system, [
      signal(7, "arm1/joint0"),
      signal(9, "arm1/joint1"),
      signal(3, "motor1/position"),
    ]);
    expect([...ids]).toEqual([
      ["arm1/joint0", 7],
      ["arm1/joint1", 9],
    ]);
  });
});

describe("inputsAt", () => {
  const ids = new Map([
    ["arm1/joint0", 7],
    ["arm1/joint1", 9],
  ]);

  it("gives each joint's value at the moment", () => {
    const value = inputsAt([reading(7, 30), reading(9, -45)], ids);
    expect([value("arm1/joint0"), value("arm1/joint1")]).toEqual([30, -45]);
  });

  it("gives nothing for a joint with no sample by then", () => {
    expect(inputsAt([reading(7, null)], ids)("arm1/joint0")).toBeNull();
  });

  it("gives nothing for a gap", () => {
    expect(inputsAt([reading(7, Number.NaN)], ids)("arm1/joint0")).toBeNull();
  });

  it("gives nothing for a signal the engine does not have", () => {
    expect(inputsAt([], ids)("arm1/joint5")).toBeNull();
  });
});
