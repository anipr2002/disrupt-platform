import { describe, expect, it } from "vitest";
import type { LaunchStatus } from "@/lib/live/launch";
import { launchMark, machineMark, sourceMark } from "./marks";

describe("machineMark", () => {
  it("should give a machine reached at an address viam-server's mark", () => {
    expect(machineMark("address", true)).toBe("viam");
  });

  it("should give a machine run here from a file this Mac's mark", () => {
    expect(machineMark("config", true)).toBe("apple");
    expect(machineMark("made", true)).toBe("apple");
  });

  it("should give a machine run here on Linux Linux's mark", () => {
    expect(machineMark("made", false)).toBe("linux");
  });

  it("should give the demo its own mark", () => {
    expect(machineMark("demo", false)).toBe("demo");
  });
});

describe("sourceMark", () => {
  it("should give both kinds of bridge ROS's mark", () => {
    expect(sourceMark("foxglove")).toBe("ros");
    expect(sourceMark("rosbridge")).toBe("ros");
  });

  it("should give files a recording's mark", () => {
    expect(sourceMark("files")).toBe("recording");
  });
});

const idle: LaunchStatus = {
  state: "idle",
  kind: null,
  way: null,
  wayId: null,
  looking: false,
  url: null,
  problem: null,
  log: [],
  offers: [
    {
      kind: "foxglove",
      way: "Docker, ROS 2 Jazzy",
      cannot: null,
      groups: [],
    },
    { kind: "rosbridge", way: "ROS 2 Jazzy", cannot: null, groups: [] },
  ],
};

describe("launchMark", () => {
  it("should give Docker's mark when the offer runs in Docker", () => {
    expect(launchMark(idle, "foxglove")).toBe("docker");
  });

  it("should give ROS's mark when the offer runs under the ROS installed here", () => {
    expect(launchMark(idle, "rosbridge")).toBe("ros");
  });

  it("should give no mark when the bridge cannot be started here", () => {
    const cannot: LaunchStatus = {
      ...idle,
      offers: [{ kind: "foxglove", way: null, cannot: "No ROS", groups: [] }],
    };
    expect(launchMark(cannot, "foxglove")).toBeNull();
    expect(launchMark(null, "foxglove")).toBeNull();
  });

  it("should follow the way the started bridge runs, not the offer", () => {
    const running: LaunchStatus = {
      ...idle,
      state: "running",
      kind: "rosbridge",
      way: "Docker, ROS 2 Jazzy",
    };
    expect(launchMark(running, "rosbridge")).toBe("docker");
  });
});
