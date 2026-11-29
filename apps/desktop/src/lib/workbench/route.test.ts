import { describe, expect, it } from "vitest";
import {
  APP_AREAS,
  HOME,
  isMachinePage,
  MACHINE_PAGES,
  parseRoute,
  routeHash,
} from "./route";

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
    expect(parseRoute("#/floor")).toBe("floor");
    expect(isMachinePage("floor")).toBe(false);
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
