import { describe, expect, it } from "vitest";
import { kindOfTrack } from "./kinds";

describe("kindOfTrack", () => {
  it("should draw every log type Foxglove's Log panel reads as a log", () => {
    for (const schema of [
      "rcl_interfaces/msg/Log",
      "rosgraph_msgs/Log",
      "foxglove.Log",
    ])
      expect(kindOfTrack(schema)).toBe("log");
  });

  it("should draw pictures and video as filmstrips of their own kinds", () => {
    expect(kindOfTrack("sensor_msgs/msg/CompressedImage")).toBe("picture");
    expect(kindOfTrack("foxglove.RawImage")).toBe("picture");
    expect(kindOfTrack("foxglove.CompressedVideo")).toBe("video");
  });

  it("should draw anything else as where its messages are", () => {
    expect(kindOfTrack("nav_msgs/msg/Odometry")).toBe("messages");
    expect(kindOfTrack("")).toBe("messages");
  });
});
