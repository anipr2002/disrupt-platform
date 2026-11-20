import { describe, expect, it, vi } from "vitest";
import type { Plan } from "./plan";
import { chosen, PlanPreview, type Preview } from "./plan-preview";

function plan(number: number, steps = 3): Plan {
  return {
    plan: number,
    component: "arm1",
    goal: {
      frame: null,
      pose: { x: 0, y: 0, z: 0, o_x: 0, o_y: 0, o_z: 1, theta: 0 },
    },
    steps: Array.from({ length: steps }, (_, i) => [i]),
    units: ["deg"],
    travel: [],
    pathMm: 0,
    touching: [],
    unchecked: [],
    unplanned: [],
    plannedMs: 0,
    tNs: 0n,
    by: "operator",
  };
}

const asked = (number: number, call: number): Preview => ({
  plan: plan(number),
  agent: "Claude Code",
  call,
});
const own = (number: number): Preview => ({
  plan: plan(number),
  agent: null,
  call: null,
});

describe("chosen", () => {
  it("shows the oldest plan an agent waits on before the operator's own", () => {
    expect(chosen([asked(9, 12), asked(7, 10)], own(2))?.plan.plan).toBe(7);
  });

  it("shows the operator's own plan when no agent waits", () => {
    expect(chosen([], own(2))?.plan.plan).toBe(2);
  });

  it("shows nothing when there is nothing to show", () => {
    expect(chosen([], null)).toBeNull();
  });
});

describe("PlanPreview", () => {
  it("shows a plan first at its last step, where the arm would end up", () => {
    const preview = new PlanPreview();
    preview.setOwn(own(2));
    expect(preview.at()).toBe(2);
  });

  it("keeps the position while the same plan stays shown", () => {
    const preview = new PlanPreview();
    preview.setOwn(own(2));
    preview.moveTo(0.5);
    preview.setAsked([]);
    expect(preview.at()).toBe(0.5);
  });

  it("goes to the new plan's last step when an agent's plan takes over", () => {
    const preview = new PlanPreview();
    preview.setOwn(own(2));
    preview.moveTo(1);
    preview.setAsked([{ ...asked(5, 1), plan: plan(5, 6) }]);
    expect(preview.current()?.plan.plan).toBe(5);
    expect(preview.at()).toBe(5);
  });

  it("comes back to the operator's own plan once the agent's is decided", () => {
    const preview = new PlanPreview();
    preview.setOwn(own(2));
    preview.setAsked([asked(5, 1)]);
    preview.setAsked([]);
    expect(preview.current()?.plan.plan).toBe(2);
  });

  it("keeps the position within the plan", () => {
    const preview = new PlanPreview();
    preview.setOwn(own(2));
    preview.moveTo(40);
    expect(preview.at()).toBe(2);
  });

  it("tells listeners when what is shown changes, and stops once let go", () => {
    const preview = new PlanPreview();
    const listener = vi.fn();
    const stop = preview.subscribe(listener);
    preview.setOwn(own(2));
    preview.moveTo(1);
    stop();
    preview.moveTo(0);
    expect(listener).toHaveBeenCalledTimes(2);
  });

  it("does not tell anyone when the same plans are asked about again", () => {
    const preview = new PlanPreview();
    preview.setAsked([asked(5, 1)]);
    const listener = vi.fn();
    preview.subscribe(listener);
    preview.setAsked([asked(5, 1)]);
    expect(listener).not.toHaveBeenCalled();
  });
});
