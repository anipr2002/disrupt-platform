import { describe, expect, it } from "vitest";
import type { Topic } from "@/panels/context";
import { PANELS } from "@/panels/list";
import type { Tabs } from "./layout";
import {
  arrange,
  MOST_SUGGESTED,
  type Suggestion,
  suggestionLabel,
  suggestPanels,
} from "./suggest";

const topic = (name: string, schemaName: string): Topic => ({
  name,
  schemaName,
  encoding: "cdr",
  schemaEncoding: "ros2msg",
});

const CAMERA = topic("/camera/color/image_raw", "sensor_msgs/msg/Image");
const DEPTH = topic("/camera/depth/image_raw", "sensor_msgs/msg/Image");
const TF = topic("/tf", "tf2_msgs/msg/TFMessage");
const SCAN = topic("/scan", "sensor_msgs/msg/LaserScan");
const GOAL = topic("/goal", "geometry_msgs/msg/PoseStamped");
const GPS = topic("/gps/fix", "sensor_msgs/msg/NavSatFix");
const BATTERY = topic("/battery", "std_msgs/msg/Float32");
const LOG = topic("/rosout", "rcl_interfaces/msg/Log");
const DIAGNOSTICS = topic(
  "/diagnostics",
  "diagnostic_msgs/msg/DiagnosticArray",
);
const ODOM = topic("/odom", "nav_msgs/msg/Odometry");

const types = (suggestions: readonly Suggestion[]) =>
  suggestions.map((s) => s.type);

describe("suggestPanels", () => {
  it("should offer a camera, the robot in 3D, a map and a plot first, in that order", () => {
    const made = suggestPanels(PANELS, "bridge", [
      BATTERY,
      GPS,
      TF,
      CAMERA,
      LOG,
    ]);

    expect(types(made)).toEqual(["Image", "3D", "map", "Plot"]);
  });

  it("should offer at most four panels", () => {
    const made = suggestPanels(PANELS, "bridge", [
      CAMERA,
      TF,
      GPS,
      BATTERY,
      LOG,
      DIAGNOSTICS,
      ODOM,
    ]);

    expect(made).toHaveLength(MOST_SUGGESTED);
  });

  it("should show a colour camera before a depth camera", () => {
    const [image] = suggestPanels(PANELS, "bridge", [DEPTH, CAMERA]);

    expect(image?.topics).toEqual([CAMERA.name]);
    expect(image?.config).toMatchObject({
      imageMode: { imageTopic: CAMERA.name },
    });
  });

  it("should show a depth camera last even where its name sorts first", () => {
    const rgb = topic("/camera/rgb/image_raw", "sensor_msgs/msg/Image");

    const [image] = suggestPanels(PANELS, "bridge", [rgb, DEPTH]);

    expect(image?.topics).toEqual([rgb.name]);
  });

  it("should offer 3D with transforms first and everything it draws listed", () => {
    const threeD = suggestPanels(PANELS, "bridge", [SCAN, TF]).find(
      (s) => s.type === "3D",
    );

    expect(threeD?.topics).toEqual(["/tf", "/scan"]);
  });

  it("should not offer 3D for poses alone", () => {
    expect(types(suggestPanels(PANELS, "bridge", [GOAL]))).not.toContain("3D");
  });

  it("should plot at most three single numbers, the robot's own before the middleware's", () => {
    const numbers = [
      topic("/client_count", "std_msgs/msg/UInt32"),
      topic("/a", "std_msgs/msg/Float64"),
      topic("/b", "std_msgs/msg/Float64"),
      topic("/c", "std_msgs/msg/Float64"),
      topic("/d", "std_msgs/msg/Float64"),
    ];

    const plot = suggestPanels(PANELS, "bridge", numbers).find(
      (s) => s.type === "Plot",
    );

    expect(plot?.topics).toEqual(["/a", "/b", "/c"]);
  });

  it("should still plot the middleware's numbers when the robot has none", () => {
    const plot = suggestPanels(PANELS, "bridge", [
      topic("/client_count", "std_msgs/msg/UInt32"),
    ]).find((s) => s.type === "Plot");

    expect(plot?.topics).toEqual(["/client_count"]);
  });

  it("should offer the log and diagnostics where the source has them", () => {
    expect(types(suggestPanels(PANELS, "bridge", [LOG, DIAGNOSTICS]))).toEqual([
      "RosOut",
      "DiagnosticSummary",
    ]);
  });

  it("should offer the raw messages of a topic no other panel took", () => {
    const made = suggestPanels(PANELS, "bridge", [
      topic("/parameter_events", "rcl_interfaces/msg/ParameterEvent"),
      ODOM,
      BATTERY,
    ]);

    expect(made.map((s) => [s.type, s.topics])).toEqual([
      ["Plot", ["/battery"]],
      ["RawMessages", ["/odom"]],
    ]);
  });

  it("should offer no raw messages when four panels are offered already", () => {
    const made = suggestPanels(PANELS, "bridge", [
      CAMERA,
      TF,
      GPS,
      BATTERY,
      ODOM,
    ]);

    expect(types(made)).not.toContain("RawMessages");
  });

  it("should offer nothing for a source with no topics", () => {
    expect(suggestPanels(PANELS, "bridge", [])).toEqual([]);
  });

  it("should offer only panels that can show the source", () => {
    expect(suggestPanels(PANELS, "machine", [CAMERA, ODOM])).toEqual([]);
  });
});

describe("suggestionLabel", () => {
  const label = (topics: string[]) =>
    suggestionLabel({ type: "3D", title: "3D", topics, config: {} });

  it("should name one or two topics in full", () => {
    expect(label(["/tf"])).toBe("/tf");
    expect(label(["/tf", "/scan"])).toBe("/tf, /scan");
  });

  it("should name the first two topics and how many more", () => {
    expect(label(["/tf", "/scan", "/map", "/path"])).toBe("/tf, /scan +2");
  });
});

describe("arrange", () => {
  const panel = (id: string) => ({
    kind: "panel" as const,
    id,
    type: "Plot",
    config: {},
  });
  const stack = (id: string): Tabs => ({
    kind: "tabs",
    panels: [panel(id)],
    active: 0,
  });

  it("should lay out nothing for no panels", () => {
    expect(arrange([])).toBeNull();
  });

  it("should give one panel the whole dashboard", () => {
    expect(arrange([panel("a")])).toEqual(stack("a"));
  });

  it("should put two panels side by side", () => {
    expect(arrange([panel("a"), panel("b")])).toEqual({
      kind: "split",
      direction: "row",
      children: [stack("a"), stack("b")],
      sizes: [0.5, 0.5],
    });
  });

  it("should give the first of three panels a column of its own", () => {
    expect(arrange([panel("a"), panel("b"), panel("c")])).toEqual({
      kind: "split",
      direction: "row",
      children: [
        stack("a"),
        {
          kind: "split",
          direction: "column",
          children: [stack("b"), stack("c")],
          sizes: [0.5, 0.5],
        },
      ],
      sizes: [0.5, 0.5],
    });
  });

  it("should put four panels in two columns of two", () => {
    const column = (a: string, b: string) => ({
      kind: "split",
      direction: "column",
      children: [stack(a), stack(b)],
      sizes: [0.5, 0.5],
    });

    expect(arrange(["a", "b", "c", "d"].map(panel))).toEqual({
      kind: "split",
      direction: "row",
      children: [column("a", "b"), column("c", "d")],
      sizes: [0.5, 0.5],
    });
  });
});
