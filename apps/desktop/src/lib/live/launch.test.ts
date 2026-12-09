import { describe, expect, it } from "vitest";
import {
  distroTitle,
  type LaunchStatus,
  type LaunchWay,
  launchGroups,
  launching,
  readLaunch,
  type WireLaunch,
  wayLine,
} from "./launch";

const jazzy: LaunchWay = {
  id: "ros:/opt/ros/jazzy",
  title: "ROS 2 Jazzy",
  detail: "/opt/ros/jazzy",
  cannot: null,
  install: null,
  caveat: null,
  distros: [],
  built: [],
};

const noetic: LaunchWay = {
  ...jazzy,
  id: "ros:/opt/ros/noetic",
  title: "ROS 1 Noetic",
  cannot: "foxglove_bridge is not installed in it",
  install: "sudo apt install ros-noetic-foxglove-bridge",
};

const fresh: LaunchWay = {
  ...jazzy,
  id: "docker:orbstack:new",
  title: "A new container",
  detail: "Sees only what runs inside it",
  distros: ["jazzy", "humble", "noetic"],
  built: ["jazzy"],
};

const status = (over: Partial<LaunchStatus> = {}): LaunchStatus => ({
  state: "idle",
  kind: null,
  way: null,
  wayId: null,
  url: null,
  problem: null,
  log: [],
  offers: [
    {
      kind: "foxglove",
      way: "ROS 2 Jazzy",
      cannot: null,
      groups: [
        {
          id: "here",
          title: "This computer",
          detail: null,
          problem: null,
          ways: [jazzy, noetic],
        },
      ],
    },
  ],
  looking: false,
  ...over,
});

describe("readLaunch", () => {
  it("should read a reply from before every way was offered as having none", () => {
    const wire: WireLaunch = {
      type: "source_launch",
      id: 1,
      state: "idle",
      kind: null,
      way: null,
      url: null,
      problem: null,
      offers: [{ kind: "foxglove", way: "ROS 2 Jazzy", cannot: null }],
    };
    expect(readLaunch(wire)).toEqual(
      status({
        offers: [
          { kind: "foxglove", way: "ROS 2 Jazzy", cannot: null, groups: [] },
        ],
      }),
    );
  });

  it("should read the way a bridge was started by", () => {
    const read = readLaunch({
      type: "source_launch",
      id: 1,
      state: "running",
      kind: "foxglove",
      way: "ROS 2 Jazzy",
      way_id: "ros:/opt/ros/jazzy",
      url: "ws://localhost:8765",
      problem: null,
      looking: true,
    });
    expect(read.wayId).toBe("ros:/opt/ros/jazzy");
    expect(read.looking).toBe(true);
  });
});

describe("launchGroups", () => {
  it("should give the groups of the kind asked for and none for another", () => {
    expect(launchGroups(status(), "foxglove")[0].ways).toEqual([jazzy, noetic]);
    expect(launchGroups(status(), "rosbridge")).toEqual([]);
    expect(launchGroups(null, "foxglove")).toEqual([]);
  });
});

describe("wayLine", () => {
  it("should offer to start a way that can", () => {
    expect(wayLine(status(), "foxglove", jazzy)).toEqual({
      action: "Start",
      words: null,
      wrong: false,
      mine: false,
    });
  });

  it("should give no button but the reason when a way cannot", () => {
    expect(wayLine(status(), "foxglove", noetic)).toEqual({
      action: null,
      words: "foxglove_bridge is not installed in it",
      wrong: false,
      mine: false,
    });
  });

  it("should say a new container builds its image when its distro has none", () => {
    expect(wayLine(status(), "foxglove", fresh, "jazzy").words).toBeNull();
    expect(wayLine(status(), "foxglove", fresh, "humble").words).toBe(
      "Builds its image the first time, which takes a few minutes",
    );
  });

  it("should say how the bridge started this way is getting on, only on its own row", () => {
    const running = status({
      state: "running",
      kind: "foxglove",
      wayId: jazzy.id,
      url: "ws://localhost:8766",
    });
    expect(wayLine(running, "foxglove", jazzy)).toEqual({
      action: "Stop",
      words: "Runs at ws://localhost:8766. It stops when Disrupt does.",
      wrong: false,
      mine: true,
    });
    expect(wayLine(running, "foxglove", fresh).action).toBe("Start");
    expect(wayLine(running, "rosbridge", jazzy).mine).toBe(false);
    expect(
      wayLine({ ...running, state: "building" }, "foxglove", jazzy).words,
    ).toBe(
      "Building foxglove_bridge's image, the first time only: a few minutes",
    );
    expect(
      wayLine({ ...running, state: "starting" }, "foxglove", jazzy).words,
    ).toBe("Starting foxglove_bridge");
  });

  it("should say why it failed in red, offering to try again", () => {
    const failed = status({
      state: "failed",
      kind: "foxglove",
      wayId: jazzy.id,
      problem: "foxglove_bridge stopped before it listened",
    });
    expect(wayLine(failed, "foxglove", jazzy)).toEqual({
      action: "Try again",
      words: "foxglove_bridge stopped before it listened",
      wrong: true,
      mine: true,
    });
  });

  it("should leave a stopped bridge's row as any other", () => {
    const stopped = status({ kind: "foxglove", wayId: jazzy.id });
    expect(wayLine(stopped, "foxglove", jazzy).mine).toBe(false);
  });
});

describe("launching", () => {
  it("should be on its way up only while building or starting", () => {
    expect(launching(status({ state: "building" }))).toBe(true);
    expect(launching(status({ state: "starting" }))).toBe(true);
    expect(launching(status({ state: "running" }))).toBe(false);
    expect(launching(null)).toBe(false);
  });
});

describe("distroTitle", () => {
  it("should name ROS 1 and ROS 2 distributions as people do", () => {
    expect(distroTitle("jazzy")).toBe("ROS 2 Jazzy");
    expect(distroTitle("noetic")).toBe("ROS 1 Noetic");
  });
});
