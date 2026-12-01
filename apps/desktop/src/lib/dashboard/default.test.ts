import { describe, expect, it } from "vitest";
import type { MachineResource, SignalInfo } from "@/lib/datalink/client";
import {
  FRAMES_WAIT_MS,
  OFFER_WAIT_MS,
  offeredDashboard,
  offeredPanels,
  offerNow,
} from "./default";
import { panelsOf } from "./layout";

const component = (kind: string, name: string): MachineResource => ({
  api: `rdk:component:${kind}`,
  name,
  plotted: true,
  problem: null,
});
const signal = (name: string, id = 0): SignalInfo => ({
  id,
  name,
  unit: "",
  source: "localhost:8080",
});

describe("offeredPanels", () => {
  it("should plot an arm's joints and control the arm, before a base or a motor", () => {
    const offered = offeredPanels({
      resources: [
        component("motor", "motor1"),
        component("base", "rover"),
        component("arm", "arm1"),
      ],
      signals: [
        signal("arm1/joint1"),
        signal("arm1/joint0"),
        signal("motor1/position"),
      ],
      framed: true,
    });

    expect(offered.plot).toEqual({
      kind: "plot",
      id: "plot",
      signals: ["arm1/joint0", "arm1/joint1"],
    });
    expect(offered.control).toEqual({
      kind: "control",
      id: "control",
      component: "arm1",
    });
  });

  it("should control a base before a motor, and plot the motor's position", () => {
    const offered = offeredPanels({
      resources: [component("motor", "motor1"), component("base", "rover")],
      signals: [signal("motor1/power"), signal("motor1/position")],
      framed: false,
    });

    expect(
      offered.control?.kind === "control" && offered.control.component,
    ).toBe("rover");
    expect(offered.plot?.kind === "plot" && offered.plot.signals).toEqual([
      "motor1/position",
    ]);
  });

  it("should show a Scene only for a machine with one, and its first camera", () => {
    const offered = offeredPanels({
      resources: [component("camera", "cam1"), component("camera", "cam2")],
      signals: [],
      framed: false,
    });

    expect(offered.scene).toBeNull();
    expect(offered.camera).toEqual({
      kind: "camera",
      id: "camera",
      camera: "cam1",
    });
    expect(offered.plot).toBeNull();
  });

  it("should plot the first signal of a machine with nothing that moves", () => {
    const offered = offeredPanels({
      resources: [component("sensor", "temp")],
      signals: [signal("temp/celsius")],
      framed: false,
    });

    expect(offered.plot?.kind === "plot" && offered.plot.signals).toEqual([
      "temp/celsius",
    ]);
    expect(offered.control).toBeNull();
  });
});

describe("offeredDashboard", () => {
  it("should put the Scene over a plot at the left, and a camera over the controls at the right", () => {
    const dashboard = offeredDashboard("d1", {
      resources: [component("arm", "arm1"), component("camera", "cam1")],
      signals: [signal("arm1/joint0")],
      framed: true,
    });

    expect(dashboard.name).toBe("Overview");
    expect(dashboard.layout).toMatchObject({
      kind: "split",
      direction: "row",
      sizes: [0.62, 0.38],
      children: [
        {
          kind: "split",
          direction: "column",
          children: [
            { kind: "tabs", panels: [{ kind: "scene" }] },
            { kind: "tabs", panels: [{ kind: "plot" }] },
          ],
        },
        {
          kind: "split",
          direction: "column",
          children: [
            { kind: "tabs", panels: [{ kind: "camera" }] },
            { kind: "tabs", panels: [{ kind: "control" }] },
          ],
        },
      ],
    });
  });

  it("should leave no hole where a panel is missing", () => {
    const dashboard = offeredDashboard("d1", {
      resources: [component("motor", "motor1")],
      signals: [signal("motor1/position")],
      framed: false,
    });

    expect(dashboard.layout).toEqual({
      kind: "split",
      direction: "row",
      children: [
        {
          kind: "tabs",
          panels: [{ kind: "plot", id: "plot", signals: ["motor1/position"] }],
          active: 0,
        },
        {
          kind: "tabs",
          panels: [{ kind: "control", id: "control", component: "motor1" }],
          active: 0,
        },
      ],
      sizes: [0.62, 0.38],
    });
  });

  it("should be empty for a machine with nothing", () => {
    const dashboard = offeredDashboard("d1", {
      resources: [],
      signals: [],
      framed: false,
    });

    expect(panelsOf(dashboard.layout)).toEqual([]);
    expect(dashboard.layout).toBeNull();
  });
});

describe("offerNow", () => {
  const known = { signals: true, frames: true, connected: true, waitedMs: 0 };

  it("should offer at once when signals and frames are known", () => {
    expect(offerNow(known)).toBe(true);
  });

  it("should wait for a connected machine's frames past the short wait", () => {
    expect(
      offerNow({ ...known, frames: false, waitedMs: OFFER_WAIT_MS + 1 }),
    ).toBe(false);
  });

  it("should give up on a connected machine's frames after the long wait", () => {
    expect(
      offerNow({ ...known, frames: false, waitedMs: FRAMES_WAIT_MS }),
    ).toBe(true);
  });

  it("should offer after the short wait when signals never come", () => {
    expect(
      offerNow({ ...known, signals: false, waitedMs: OFFER_WAIT_MS }),
    ).toBe(true);
    expect(
      offerNow({ ...known, signals: false, waitedMs: OFFER_WAIT_MS - 1 }),
    ).toBe(false);
  });

  it("should not wait for frames of a machine that is not connected", () => {
    expect(
      offerNow({
        signals: false,
        frames: false,
        connected: false,
        waitedMs: OFFER_WAIT_MS,
      }),
    ).toBe(true);
  });
});
