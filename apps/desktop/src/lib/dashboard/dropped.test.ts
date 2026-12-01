import { describe, expect, it } from "vitest";
import { panelForDropped } from "./dropped";

describe("panelForDropped", () => {
  it("should open a camera's topic in Image, showing it", () => {
    const panel = panelForDropped(
      { topic: "/camera", schema: "sensor_msgs/msg/CompressedImage" },
      "file",
    );

    expect(panel.type).toBe("Image");
    expect(panel.title).toBe("Image");
    expect(JSON.stringify(panel.config)).toContain("/camera");
  });

  it("should open a log topic in the Log panel", () => {
    const panel = panelForDropped(
      { topic: "/rosout", schema: "rcl_interfaces/msg/Log" },
      "bridge",
    );

    expect(panel.type).toBe("RosOut");
    expect(panel.config.topicToRender).toBe("/rosout");
  });

  it("should open anything else in Raw Messages", () => {
    const panel = panelForDropped(
      { topic: "/odom", schema: "nav_msgs/msg/Odometry" },
      "file",
    );

    expect(panel.type).toBe("RawMessages");
    expect(panel.config.topicPath).toBe("/odom");
  });
});
