import { describe, expect, it } from "vitest";
import {
  APP_AREAS,
  HOME,
  isMachinePage,
  MACHINE_PAGES,
  parseRoute,
  routeHash,
  VIAM_PAGES,
  viamPagesShown,
  washed,
} from "./route";

describe("viamPagesShown", () => {
  it("should hide the Viam pages unless the address asks for them", () => {
    expect(viamPagesShown("")).toBe(false);
    expect(viamPagesShown("?port=4782&token=machine")).toBe(false);
    expect(viamPagesShown("?viam=0")).toBe(false);
    expect(viamPagesShown("?port=4782&viam=1")).toBe(true);
    expect(viamPagesShown("?viam=1")).toBe(true);
  });

  it("should leave the timeline and dashboards out of the Viam pages", () => {
    expect(VIAM_PAGES).not.toContain("timeline");
    expect(VIAM_PAGES).not.toContain("dashboards");
    for (const page of VIAM_PAGES) expect(MACHINE_PAGES).toContain(page);
  });
});

describe("parseRoute", () => {
  it("opens on the machines when there is no fragment", () => {
    expect(parseRoute("")).toBe("machines");
    expect(parseRoute("#")).toBe("machines");
    expect(parseRoute("#/")).toBe("machines");
  });

  it("reads a machine's page", () => {
    expect(parseRoute("#/timeline")).toBe("timeline");
    expect(parseRoute("#/control")).toBe("control");
    expect(parseRoute("#/configure")).toBe("configure");
    expect(parseRoute("#/tuning")).toBe("tuning");
    expect(parseRoute("#/scene")).toBe("scene");
    expect(parseRoute("#/logs")).toBe("logs");
    expect(parseRoute("#/connect")).toBe("connect");
  });

  it("reads the open ROS bridge's page", () => {
    expect(parseRoute("#/live")).toBe("live");
    expect(isMachinePage("live")).toBe(false);
  });

  it("reads one of the app's areas", () => {
    expect(parseRoute("#/agents")).toBe("agents");
    expect(parseRoute("#/recordings")).toBe("recordings");
  });

  it("forgives a missing slash or a trailing one", () => {
    expect(parseRoute("#timeline")).toBe("timeline");
    expect(parseRoute("#/timeline/")).toBe("timeline");
  });

  it("goes home for a place it does not know", () => {
    expect(parseRoute("#/nowhere")).toBe(HOME);
    expect(parseRoute("#/Timeline")).toBe(HOME);
    expect(parseRoute("#/timeline/extra")).toBe(HOME);
  });
});

describe("routeHash", () => {
  it("writes the home screen as the bare fragment", () => {
    expect(routeHash("machines")).toBe("#/");
  });

  it("comes back to the same place when read again", () => {
    for (const route of [...MACHINE_PAGES, ...APP_AREAS]) {
      expect(parseRoute(routeHash(route))).toBe(route);
    }
  });
});

describe("isMachinePage", () => {
  it("is true only for a page about the open machine", () => {
    expect(MACHINE_PAGES.every(isMachinePage)).toBe(true);
    expect(APP_AREAS.some(isMachinePage)).toBe(false);
  });
});

describe("washed", () => {
  it("should wash the pages of words with the brand's indigo", () => {
    for (const route of [
      "machines",
      "agents",
      "recordings",
      "connect",
    ] as const)
      expect(washed(route), route).toBe(true);
  });

  it("should leave the data's pages with nothing behind them", () => {
    for (const route of [
      "live",
      "timeline",
      "dashboards",
      "scene",
      "control",
      "tuning",
      "logs",
      "configure",
    ] as const)
      expect(washed(route), route).toBe(false);
  });
});
