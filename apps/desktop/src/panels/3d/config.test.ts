import { describe, expect, it } from "vitest";
import type { Setting } from "../settings";
import {
  cameraInfoFor,
  DEFAULT_CONFIG,
  isDrawn,
  kindOf,
  settingsTree,
  startsHidden,
  topicPrefix,
  topicShown,
} from "./config";

describe("kindOf for cameras", () => {
  it.each([
    ["sensor_msgs/msg/Image", "image"],
    ["sensor_msgs/CompressedImage", "image"],
    ["foxglove.RawImage", "image"],
    ["foxglove.CompressedImage", "image"],
    ["sensor_msgs/msg/CameraInfo", "camera_info"],
    ["sensor_msgs/CameraInfo", "camera_info"],
    ["foxglove.CameraCalibration", "camera_info"],
  ])("reads %s as %s, drawn and hidden at first", (schema, kind) => {
    expect(kindOf(schema)).toBe(kind);
    expect(isDrawn(kindOf(schema))).toBe(true);
    expect(startsHidden(kindOf(schema))).toBe(true);
  });

  it("does not take compressed video, which the 3D panel does not place", () => {
    expect(kindOf("foxglove.CompressedVideo")).toBeNull();
  });
});

describe("topicShown", () => {
  it("hides a camera's topic until its settings show it, as Foxglove does", () => {
    expect(topicShown("image", undefined)).toBe(false);
    expect(topicShown("camera_info", {})).toBe(false);
    expect(topicShown("image", { visible: true })).toBe(true);
  });

  it("shows any other topic until its settings hide it", () => {
    expect(topicShown("point_cloud", undefined)).toBe(true);
    expect(topicShown("point_cloud", { visible: false })).toBe(false);
  });
});

describe("topicPrefix", () => {
  it("takes the name up to its last slash, as Foxglove matches a camera's topics", () => {
    expect(topicPrefix("/camera/rgb")).toBe("/camera/");
    expect(topicPrefix("/a/b/image_raw")).toBe("/a/b/");
  });

  it("has none for a topic at the root, which Foxglove matches to nothing", () => {
    expect(topicPrefix("/image")).toBeNull();
    expect(topicPrefix("image")).toBeNull();
  });
});

describe("cameraInfoFor", () => {
  const topics = [
    { name: "/camera/rgb", schemaName: "sensor_msgs/msg/Image" },
    { name: "/camera/z_info", schemaName: "sensor_msgs/msg/CameraInfo" },
    { name: "/camera/camera_info", schemaName: "sensor_msgs/msg/CameraInfo" },
    { name: "/other/camera_info", schemaName: "sensor_msgs/msg/CameraInfo" },
  ];

  it("takes the first calibration by name that shares the picture's prefix", () => {
    expect(cameraInfoFor("/camera/rgb", undefined, topics)).toBe(
      "/camera/camera_info",
    );
  });

  it("takes the calibration the settings name over any other", () => {
    expect(
      cameraInfoFor(
        "/camera/rgb",
        { cameraInfoTopic: "/other/camera_info" },
        topics,
      ),
    ).toBe("/other/camera_info");
  });

  it("finds none where no calibration shares the prefix", () => {
    expect(cameraInfoFor("/front/image", undefined, topics)).toBeNull();
  });
});

describe("settingsTree for camera topics", () => {
  const keysOf = (tree: readonly Setting[], topic: string): unknown[] => {
    const topics = tree.find((s) => s.label === "Topics");
    const group =
      topics && "children" in topics
        ? topics.children.find((s) => s.label === topic)
        : undefined;
    return group && "children" in group ? group.children.map((s) => s.key) : [];
  };
  const config = {
    ...DEFAULT_CONFIG,
    topics: { "/camera/rgb": {}, "/camera/camera_info": {} },
  };
  const topics = [
    { name: "/camera/rgb", schemaName: "sensor_msgs/msg/Image" },
    { name: "/camera/camera_info", schemaName: "sensor_msgs/msg/CameraInfo" },
  ];

  it("gives a picture topic Foxglove's keys: its calibration, distance, projection, tint", () => {
    expect(keysOf(settingsTree(config, topics), "/camera/rgb")).toEqual([
      "visible",
      "cameraInfoTopic",
      "distance",
      "planarProjectionFactor",
      "color",
    ]);
  });

  it("gives a calibration topic Foxglove's keys: distance, projection, line width, colour", () => {
    expect(keysOf(settingsTree(config, topics), "/camera/camera_info")).toEqual(
      ["visible", "distance", "planarProjectionFactor", "width", "color"],
    );
  });
});
