import { describe, expect, it } from "vitest";
import type { MachineStatus } from "@/lib/datalink/client";
import {
  type MachineAbilities,
  machinePages,
  ONLY_TIMELINE,
  openMachine,
  shownPage,
  sidebarSections,
} from "./sidebar";

const status = (more: Partial<MachineStatus>): MachineStatus => ({
  state: "connected",
  address: "localhost:18080",
  problem: null,
  keyProblem: null,
  keyId: null,
  session: true,
  resources: [],
  run: null,
  access: null,
  sampling: null,
  health: null,
  ...more,
});

const NOTHING = ONLY_TIMELINE;
// With the pages only a Viam machine has shown, unless a test says otherwise.
const able = (more: Partial<MachineAbilities>): MachineAbilities => ({
  ...ONLY_TIMELINE,
  viamPages: true,
  ...more,
});
const EVERYTHING: MachineAbilities = {
  drivable: true,
  tunable: true,
  logged: true,
  configurable: true,
  reachable: true,
  framed: true,
  dashboards: true,
  viamPages: true,
};

describe("openMachine", () => {
  it("is nothing at home with no machine connected", () => {
    expect(
      openMachine({ status: null, route: "machines", recording: null }),
    ).toBeNull();
    expect(
      openMachine({
        status: status({ state: "idle", address: null }),
        route: "agents",
        recording: null,
      }),
    ).toBeNull();
  });

  it("is the demo while one of its pages is shown", () => {
    expect(
      openMachine({ status: null, route: "timeline", recording: null }),
    ).toEqual({ kind: "demo", title: "Demo signals" });
  });

  it("is the connected machine anywhere in the app", () => {
    for (const route of ["machines", "timeline", "agents"] as const) {
      expect(
        openMachine({ status: status({}), route, recording: null }),
      ).toEqual({ kind: "machine", title: "localhost:18080" });
    }
  });

  it("is called by its name when this app made it", () => {
    expect(
      openMachine({
        status: status({}),
        route: "timeline",
        recording: null,
        name: "bench arm",
      }),
    ).toEqual({ kind: "machine", title: "bench arm" });
  });

  it("is a machine still being reached", () => {
    expect(
      openMachine({
        status: status({ state: "connecting" }),
        route: "machines",
        recording: null,
      }),
    ).toEqual({ kind: "machine", title: "localhost:18080" });
  });

  it("is the recording being played back, ahead of the machine", () => {
    expect(
      openMachine({
        status: status({}),
        route: "timeline",
        recording: "bench run",
      }),
    ).toEqual({ kind: "recording", title: "bench run" });
  });
});

describe("machinePages", () => {
  it("always has the timeline", () => {
    expect(machinePages(NOTHING)).toEqual(["timeline"]);
  });

  it("adds each page once there is something behind it, in the sidebar's order", () => {
    expect(machinePages(EVERYTHING)).toEqual([
      "timeline",
      "dashboards",
      "control",
      "tuning",
      "scene",
      "logs",
      "configure",
      "connect",
    ]);
    expect(machinePages(able({ configurable: true }))).toEqual([
      "timeline",
      "configure",
    ]);
    expect(machinePages(able({ logged: true, reachable: true }))).toEqual([
      "timeline",
      "logs",
      "connect",
    ]);
  });

  it("offers dashboards only for a machine with an address to keep them by", () => {
    expect(machinePages(able({ dashboards: true }))).toEqual([
      "timeline",
      "dashboards",
    ]);
    expect(machinePages(NOTHING)).not.toContain("dashboards");
  });

  it("should offer only the timeline and dashboards when the Viam pages are hidden", () => {
    expect(machinePages({ ...EVERYTHING, viamPages: false })).toEqual([
      "timeline",
      "dashboards",
    ]);
    expect(machinePages({ ...EVERYTHING, viamPages: undefined })).toEqual([
      "timeline",
      "dashboards",
    ]);
  });
});

describe("shownPage", () => {
  it("shows the page asked for when the machine offers it", () => {
    expect(shownPage("control", able({ drivable: true }))).toBe("control");
    expect(shownPage("logs", able({ logged: true }))).toBe("logs");
  });

  it("falls back to the timeline for a page the machine cannot offer now", () => {
    expect(shownPage("control", NOTHING)).toBe("timeline");
    expect(shownPage("configure", NOTHING)).toBe("timeline");
    expect(shownPage("tuning", able({ drivable: true }))).toBe("timeline");
    expect(shownPage("connect", NOTHING)).toBe("timeline");
    expect(shownPage("scene", NOTHING)).toBe("timeline");
  });

  it("shows the scene of a machine whose parts have frames", () => {
    expect(shownPage("scene", able({ framed: true }))).toBe("scene");
  });

  it("should fall back to the timeline for a Viam page while they are hidden", () => {
    const hidden = { ...EVERYTHING, viamPages: false };
    for (const page of [
      "control",
      "tuning",
      "scene",
      "logs",
      "configure",
      "connect",
    ] as const)
      expect(shownPage(page, hidden)).toBe("timeline");
    expect(shownPage("dashboards", hidden)).toBe("dashboards");
  });
});

describe("sidebarSections", () => {
  const titles = (sections: ReturnType<typeof sidebarSections>) =>
    sections.map((section) => [
      section.title,
      section.entries.map((entry) => entry.title),
    ]);

  it("lists the home screen and the app's areas when no machine is open", () => {
    expect(
      titles(
        sidebarSections({ open: null, abilities: NOTHING, recordings: true }),
      ),
    ).toEqual([
      [null, ["Machines"]],
      [null, ["Agents", "Recordings"]],
    ]);
  });

  it("lists the open machine's pages under its name", () => {
    expect(
      titles(
        sidebarSections({
          open: { kind: "machine", title: "localhost:18080" },
          abilities: able({ drivable: true }),
          recordings: false,
        }),
      ),
    ).toEqual([
      [null, ["Machines"]],
      ["localhost:18080", ["Timeline", "Control"]],
      [null, ["Agents"]],
    ]);
  });

  it("lists the open ROS bridge's page under its address, after the machine's", () => {
    expect(
      titles(
        sidebarSections({
          open: { kind: "machine", title: "localhost:18080" },
          abilities: NOTHING,
          recordings: false,
          bridge: "localhost:8765",
        }),
      ),
    ).toEqual([
      [null, ["Machines"]],
      ["localhost:18080", ["Timeline"]],
      ["localhost:8765", ["Live"]],
      [null, ["Agents"]],
    ]);
  });
});
