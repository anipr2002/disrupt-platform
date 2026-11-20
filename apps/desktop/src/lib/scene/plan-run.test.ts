import { describe, expect, it } from "vitest";
import type { Plan } from "./plan";
import { PlanPreview } from "./plan-preview";
import { PlanRuns } from "./plan-run";

const plan = (number: number): Plan => ({
  plan: number,
  component: "arm1",
  goal: {
    frame: null,
    pose: { x: 0, y: 0, z: 0, o_x: 0, o_y: 0, o_z: 1, theta: 0 },
  },
  steps: [[0], [1]],
  units: ["deg"],
  travel: [1],
  pathMm: 1,
  touching: [],
  unchecked: [],
  plannedMs: 1,
  tNs: 0n,
  by: "operator",
});

function rig() {
  const preview = new PlanPreview();
  const runs = new PlanRuns((error) => `${String(error)}.`, preview);
  preview.setOwn({ plan: plan(4), agent: null, call: null });
  return { preview, runs };
}

describe("PlanRuns", () => {
  it("should let go of the plan once the arm has gone through it", async () => {
    const { preview, runs } = rig();
    const ran = runs.run(4, () => Promise.resolve());
    expect(runs.current()).toEqual({ plan: 4, running: true, outcome: null });

    expect(await ran).toBe(true);
    expect(runs.current()).toEqual({ plan: 4, running: false, outcome: null });
    expect(preview.current()).toBeNull();
  });

  it("should keep the plan and say why when the run is refused", async () => {
    const { preview, runs } = rig();

    const ran = await runs.run(4, () =>
      Promise.reject(new Error("arm1 has moved since the plan was made")),
    );

    expect(ran).toBe(false);
    expect(runs.current()?.outcome).toBe(
      "Error: arm1 has moved since the plan was made.",
    );
    expect(preview.current()?.plan.plan).toBe(4);
  });

  it("should not start a second run while one is going", async () => {
    const { runs } = rig();
    let finish = () => {};
    const first = runs.run(
      4,
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    let started = false;

    const second = await runs.run(4, () => {
      started = true;
      return Promise.resolve();
    });

    expect(second).toBe(false);
    expect(started).toBe(false);
    finish();
    expect(await first).toBe(true);
  });

  it("should leave a newer plan shown once an older one has run", async () => {
    const { preview, runs } = rig();
    let finish = () => {};
    const ran = runs.run(
      4,
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    preview.setOwn({ plan: plan(5), agent: null, call: null });
    finish();
    await ran;
    expect(preview.current()?.plan.plan).toBe(5);
  });
});
