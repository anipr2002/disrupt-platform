import { describe, expect, it } from "vitest";
import { type ComparedRecording, paler } from "@/lib/live/compare";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import type { Topic } from "../context";
import { DEFAULT_MAP, mapTopics, topicColours } from "./config";

const B: ComparedRecording = {
  slot: "B",
  prefix: "//B",
  paths: ["/data/b.mcap"],
  offsetNs: 1_500_000_000n,
  shiftNs: 0n,
  startNs: 0n,
  endNs: 1n,
};

const topic = (name: string, schemaName: string): Topic => ({
  name,
  schemaName,
  encoding: "cdr",
  schemaEncoding: "ros2msg",
});
const fix = (name: string) => topic(name, "sensor_msgs/msg/NavSatFix");
const TOPICS = [
  fix("//B/gps/fix"),
  fix("/gps/fix"),
  fix("/gps/filtered"),
  fix("//B/gps/filtered"),
  topic("/scan", "sensor_msgs/msg/LaserScan"),
];

describe("mapTopics", () => {
  it("should list each compared recording's topic under the first's of the same name", () => {
    expect(mapTopics(TOPICS, [B]).map((t) => t.name)).toEqual([
      "/gps/filtered",
      "//B/gps/filtered",
      "/gps/fix",
      "//B/gps/fix",
    ]);
  });

  it("should list by name, as Foxglove does, when nothing is compared", () => {
    expect(
      mapTopics(TOPICS.filter((t) => !t.name.startsWith("//"))).map(
        (t) => t.name,
      ),
    ).toEqual(["/gps/filtered", "/gps/fix"]);
  });
});

describe("topicColours", () => {
  it("should give a compared recording's topic a paler colour of the first's, and the palette only the first's", () => {
    const colours = topicColours(DEFAULT_MAP, TOPICS, [B]);
    expect(colours.get("/gps/filtered")).toBe(SERIES_COLORS[0]);
    expect(colours.get("//B/gps/filtered")).toBe(paler(SERIES_COLORS[0], 0.45));
    expect(colours.get("/gps/fix")).toBe(SERIES_COLORS[1]);
    expect(colours.get("//B/gps/fix")).toBe(paler(SERIES_COLORS[1], 0.45));
  });

  it("should keep a colour chosen for a topic", () => {
    const colours = topicColours(
      { ...DEFAULT_MAP, topicColors: { "/gps/fix": "#123456" } },
      TOPICS,
      [B],
    );
    expect(colours.get("/gps/fix")).toBe("#123456");
    expect(colours.get("//B/gps/fix")).toBe(paler("#123456", 0.45));
  });
});
