import { describe, expect, it } from "vitest";
import type { ComparedRecording } from "@/lib/live/compare";
import {
  isTwin,
  ownTopics,
  settingsName,
  wantedWithTwins,
  withTwins,
} from "./compare";

const B: ComparedRecording = {
  slot: "B",
  prefix: "//B",
  paths: ["/data/b.mcap"],
  offsetNs: 1_500_000_000n,
  shiftNs: 0n,
  startNs: 0n,
  endNs: 1n,
};

const topic = (name: string, schemaName: string) => ({ name, schemaName });
const TOPICS = [
  topic("/tf", "tf2_msgs/msg/TFMessage"),
  topic("/scan", "sensor_msgs/msg/LaserScan"),
  topic("/robot_description", "std_msgs/msg/String"),
  topic("/joint_states", "sensor_msgs/msg/JointState"),
  topic("/camera/image", "sensor_msgs/msg/Image"),
  topic("//B/tf", "tf2_msgs/msg/TFMessage"),
  topic("//B/scan", "sensor_msgs/msg/LaserScan"),
  topic("//B/robot_description", "std_msgs/msg/String"),
  topic("//B/joint_states", "sensor_msgs/msg/JointState"),
  topic("//B/camera/image", "sensor_msgs/msg/Image"),
];

describe("ownTopics", () => {
  it("should keep only the first recording's topics when recordings are compared", () => {
    expect(ownTopics(TOPICS, [B]).map((t) => t.name)).toEqual([
      "/tf",
      "/scan",
      "/robot_description",
      "/joint_states",
      "/camera/image",
    ]);
  });

  it("should keep every topic when nothing is compared", () => {
    expect(ownTopics(TOPICS, [])).toHaveLength(TOPICS.length);
  });
});

describe("settingsName", () => {
  it("should draw a compared recording's topic with the first's settings", () => {
    expect(settingsName("//B/scan")).toBe("/scan");
    expect(settingsName("//B/a/b")).toBe("/a/b");
    expect(settingsName("/scan")).toBe("/scan");
    expect(settingsName("urdf")).toBe("urdf");
    expect(isTwin("//B/scan")).toBe(true);
    expect(isTwin("/scan")).toBe(false);
  });
});

describe("withTwins", () => {
  it("should ask for each compared recording's twin of each topic, as the first's is asked", () => {
    const asked = {
      "/scan": { visible: true, colorMode: "flat" },
      "/missing": { visible: true },
    };
    const offered = new Set(TOPICS.map((t) => t.name));
    expect(withTwins(asked, offered, [B])).toEqual({
      "/scan": { visible: true, colorMode: "flat" },
      "/missing": { visible: true },
      "//B/scan": { visible: true, colorMode: "flat" },
    });
  });

  it("should place a picture's twin by its own recording's calibration", () => {
    const asked = {
      "/camera/image": { visible: true, cameraInfoTopic: "/camera/info" },
    };
    const twins = withTwins(asked, new Set(["//B/camera/image"]), [B]);
    expect(twins["//B/camera/image"]?.cameraInfoTopic).toBe("//B/camera/info");
  });

  it("should leave the question as it was when nothing is compared", () => {
    const asked = { "/scan": { visible: true } };
    expect(withTwins(asked, new Set(["//B/scan"]), [])).toEqual(asked);
  });
});

describe("wantedWithTwins", () => {
  it("should want a compared recording's transforms and drawn topics, but not its robot", () => {
    const wanted = [
      "/tf",
      "/scan",
      "/robot_description",
      "/joint_states",
      "/camera/image",
    ];
    expect(wantedWithTwins(wanted, TOPICS, [B])).toEqual([
      ...wanted,
      "//B/tf",
      "//B/scan",
      "//B/camera/image",
    ]);
  });
});
