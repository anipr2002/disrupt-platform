import { describe, expect, it } from "vitest";
import type { Node } from "./layout";
import {
  canAdd,
  dashboardCursor,
  freshPanelId,
  MOST_SCENES,
  type Offer,
  panelTitle,
  panelTooltip,
  readingStretch,
} from "./panels";

describe("panelTitle", () => {
  it("should name a plot by its first signal and how many more", () => {
    const plot = {
      kind: "plot" as const,
      id: "p",
      signals: ["arm1/joint0", "arm1/joint1", "arm1/joint2"],
    };

    expect(panelTitle(plot)).toBe("arm1/joint0 and 2 more");
    expect(panelTooltip(plot)).toBe(
      "Plot: arm1/joint0, arm1/joint1, arm1/joint2",
    );
  });

  it("should name a panel with nothing chosen by its kind", () => {
    expect(panelTitle({ kind: "readings", id: "r", signals: [] })).toBe(
      "Readings",
    );
    expect(panelTitle({ kind: "scene", id: "s" })).toBe("Scene");
  });

  it("should name a camera and a control by what they show", () => {
    expect(panelTitle({ kind: "camera", id: "c", camera: "cam1" })).toBe(
      "cam1",
    );
    expect(panelTitle({ kind: "control", id: "k", component: "rover" })).toBe(
      "rover",
    );
  });

  it("should name raw messages by their topic", () => {
    const raw = { kind: "raw_messages" as const, id: "r", topic: "/odom" };

    expect(panelTitle(raw)).toBe("/odom");
    expect(panelTooltip(raw)).toBe("Raw messages: /odom");
  });
});

describe("the dashboard's moment", () => {
  const cursor = { t0Ns: 0n, t1Ns: 1000n, following: true, pointerNs: null };

  it("should follow the pointer over a plot", () => {
    expect(dashboardCursor(cursor, 400n)).toEqual({
      ...cursor,
      pointerNs: 400n,
    });
    expect(readingStretch(dashboardCursor(cursor, 400n))).toEqual({
      t0Ns: 400n,
      t1Ns: 400n,
    });
  });

  it("should read the last instant of the window with the pointer away", () => {
    expect(readingStretch(dashboardCursor(cursor, null))).toEqual({
      t0Ns: 999n,
      t1Ns: 999n,
    });
  });

  it("should have no moment before the strip has one", () => {
    expect(readingStretch(dashboardCursor(null, 400n))).toBeNull();
  });
});

describe("canAdd", () => {
  const offer: Offer = {
    framed: true,
    cameras: ["cam1"],
    drivable: ["arm1"],
    logged: true,
    signals: true,
  };

  it("should offer every kind a machine has", () => {
    for (const kind of [
      "scene",
      "plot",
      "camera",
      "control",
      "log",
      "readings",
    ] as const) {
      expect(canAdd(kind, offer, null)).toEqual({ ok: true });
    }
  });

  it("should say why a machine without a kind cannot have it", () => {
    const bare: Offer = {
      framed: false,
      cameras: [],
      drivable: [],
      logged: false,
      signals: false,
    };

    expect(canAdd("scene", bare, null)).toEqual({
      ok: false,
      why: "No part of this machine has a frame",
    });
    expect(canAdd("camera", bare, null)).toEqual({
      ok: false,
      why: "This machine has no camera",
    });
    expect(canAdd("control", bare, null)).toMatchObject({ ok: false });
    expect(canAdd("log", bare, null)).toMatchObject({ ok: false });
    expect(canAdd("plot", bare, null)).toMatchObject({ ok: false });
  });

  it("should offer raw messages only to a ROS bridge, never a machine", () => {
    expect(canAdd("raw_messages", offer, null)).toEqual({
      ok: false,
      why: "Only a ROS bridge's topics have messages",
    });
  });

  it("should refuse a Scene past the most a dashboard draws", () => {
    const layout: Node = {
      kind: "tabs",
      panels: Array.from({ length: MOST_SCENES }, (_, i) => ({
        kind: "scene" as const,
        id: `s${i}`,
      })),
      active: 0,
    };

    expect(canAdd("scene", offer, layout)).toEqual({
      ok: false,
      why: `A dashboard draws at most ${MOST_SCENES} Scenes at once`,
    });
  });
});

describe("freshPanelId", () => {
  it("should name the first of a kind by its kind, and later ones apart", () => {
    const layout: Node = {
      kind: "tabs",
      panels: [{ kind: "log", id: "log" }],
      active: 0,
    };

    expect(freshPanelId("scene", layout, () => "x")).toBe("scene");
    expect(freshPanelId("log", layout, () => "abcdef123456")).toBe(
      "log-abcdef12",
    );
  });
});
