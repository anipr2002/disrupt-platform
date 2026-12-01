import { describe, expect, it } from "vitest";
import {
  type LaunchStatus,
  launching,
  launchLine,
  readLaunch,
  type WireLaunch,
} from "./launch";

const idle = (offers: LaunchStatus["offers"]): LaunchStatus => ({
  state: "idle",
  kind: null,
  way: null,
  url: null,
  problem: null,
  log: [],
  offers,
});

const both: LaunchStatus["offers"] = [
  { kind: "foxglove", way: "ROS 2 Jazzy", cannot: null, caveat: null },
  {
    kind: "rosbridge",
    way: null,
    cannot: "ROS 2 Jazzy is installed here without rosbridge_server",
    caveat: null,
  },
];

describe("readLaunch", () => {
  it("should read a reply that left out its log and offers as having none", () => {
    const wire: WireLaunch = {
      type: "source_launch",
      id: 1,
      state: "idle",
      kind: null,
      way: null,
      url: null,
      problem: null,
    };
    expect(readLaunch(wire)).toEqual(idle([]));
  });
});

describe("launchLine", () => {
  it("should offer to start a bridge saying how it would run", () => {
    expect(launchLine(idle(both), "foxglove")).toEqual({
      action: "Start on this computer",
      words: "With ROS 2 Jazzy",
      wrong: false,
    });
  });

  it("should give no button but the reason when a bridge cannot be started here", () => {
    expect(launchLine(idle(both), "rosbridge")).toEqual({
      action: null,
      words: "ROS 2 Jazzy is installed here without rosbridge_server",
      wrong: false,
    });
  });

  it("should say what to know about Docker on a Mac before starting", () => {
    const line = launchLine(
      idle([
        {
          kind: "foxglove",
          way: "Docker, ROS 2 Jazzy",
          cannot: null,
          caveat: "it sees only topics inside its container",
        },
      ]),
      "foxglove",
    );
    expect(line.words).toBe(
      "With Docker, ROS 2 Jazzy. it sees only topics inside its container",
    );
  });

  it("should say an image is being built the first time, with Stop", () => {
    const line = launchLine(
      {
        ...idle(both),
        state: "building",
        kind: "foxglove",
        way: "Docker, ROS 2 Jazzy",
      },
      "foxglove",
    );
    expect(line).toEqual({
      action: "Stop",
      words:
        "Building foxglove_bridge's image for Docker, ROS 2 Jazzy, the first time only",
      wrong: false,
    });
  });

  it("should say where a running bridge listens and that it stops with the app", () => {
    const line = launchLine(
      {
        ...idle(both),
        state: "running",
        kind: "foxglove",
        way: "ROS 2 Jazzy",
        url: "ws://localhost:8766",
      },
      "foxglove",
    );
    expect(line.action).toBe("Stop");
    expect(line.words).toBe(
      "foxglove_bridge runs here on ROS 2 Jazzy, at ws://localhost:8766. It stops when Disrupt does",
    );
  });

  it("should say why a bridge failed in red, offering to try again", () => {
    const line = launchLine(
      {
        ...idle(both),
        state: "failed",
        kind: "foxglove",
        problem: "foxglove_bridge stopped before it listened: ros2: not found",
      },
      "foxglove",
    );
    expect(line).toEqual({
      action: "Try again",
      words: "foxglove_bridge stopped before it listened: ros2: not found",
      wrong: true,
    });
  });

  it("should not tell one kind what the other kind's bridge is doing", () => {
    const line = launchLine(
      {
        ...idle(both),
        state: "starting",
        kind: "rosbridge",
        way: "ROS 2 Jazzy",
      },
      "foxglove",
    );
    expect(line.action).toBe("Start on this computer");
  });

  it("should say nothing before the engine has answered", () => {
    expect(launchLine(null, "foxglove")).toEqual({
      action: null,
      words: "",
      wrong: false,
    });
  });
});

describe("launching", () => {
  it("should be true only while building or starting", () => {
    expect(launching({ ...idle([]), state: "building" })).toBe(true);
    expect(launching({ ...idle([]), state: "starting" })).toBe(true);
    expect(launching({ ...idle([]), state: "running" })).toBe(false);
    expect(launching(null)).toBe(false);
  });
});
