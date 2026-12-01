import { describe, expect, it } from "vitest";
import { findPanel, type Node, panelsOf } from "@/lib/dashboard/layout";
import {
  plottedPaths,
  problemsByPath,
  shownTopics,
  showTopic,
  signalsByPath,
} from "./panels";

const random = () => "abcdef123456";

describe("showTopic", () => {
  it("should make the first panel of a dashboard with none", () => {
    const { layout, id } = showTopic(null, "/fixture/pose", null, random);

    expect(findPanel(layout, id)).toEqual({
      kind: "panel",
      id: "rawmessages",
      type: "RawMessages",
      config: {
        diffEnabled: false,
        diffMethod: "custom",
        diffTopicPath: "",
        showFullMessageForDiff: false,
        topicPath: "/fixture/pose",
      },
    });
  });

  it("should add a panel beside the one named", () => {
    const first = showTopic(null, "/a", null, random);

    const { layout, id } = showTopic(first.layout, "/b", first.id, random);

    expect(panelsOf(layout).map((p) => p.id)).toEqual([first.id, id]);
    expect(layout.kind).toBe("split");
  });

  it("should bring a topic already shown to the front instead of adding another", () => {
    const tabs: Node = {
      kind: "tabs",
      active: 1,
      panels: [
        { kind: "raw_messages", id: "r", topic: "/a" },
        { kind: "plot", id: "p", signals: [] },
      ],
    };

    const { layout, id } = showTopic(tabs, "/a", null, random);

    expect(id).toBe("r");
    expect(layout).toEqual({ ...tabs, active: 0 });
  });
});

describe("signalsByPath and problemsByPath", () => {
  const plots = [
    { path: "/a.x", signal: 3, problem: null },
    { path: "/a.s", signal: null, problem: "a plot needs a number" },
  ];

  it("should give each plotted path's signal, and why the rest are not", () => {
    expect(signalsByPath(plots)).toEqual(new Map([["/a.x", 3]]));
    expect(problemsByPath(plots)).toEqual(
      new Map([["/a.s", "a plot needs a number"]]),
    );
  });
});

describe("shownTopics", () => {
  it("should name the topics with a Raw Messages panel", () => {
    const { layout } = showTopic(null, "/a", null, random);

    expect(shownTopics(layout)).toEqual(new Set(["/a"]));
    expect(shownTopics(null)).toEqual(new Set());
  });
});

describe("plottedPaths", () => {
  it("should list each path a Plot draws once, in its colour, and nothing else", () => {
    const plot = (id: string, paths: unknown[]): Node => ({
      kind: "tabs",
      active: 0,
      panels: [{ kind: "panel", id, type: "Plot", config: { paths } }],
    });
    const layout: Node = {
      kind: "split",
      direction: "row",
      children: [
        plot("Plot!a", [
          { value: "/odom.twist.linear.x", enabled: true, color: "#9b59d0" },
          { value: "/imu.z", enabled: false },
        ]),
        plot("Plot!b", [{ value: "/odom.twist.linear.x" }, { value: "/b.y" }]),
      ],
      sizes: [0.5, 0.5],
    };

    expect(plottedPaths(layout)).toEqual([
      { path: "/odom.twist.linear.x", color: "#9b59d0" },
      // The second of its Plot's rows, in the palette's second colour.
      { path: "/b.y", color: "#e2701f" },
    ]);
    expect(plottedPaths(showTopic(null, "/a", null, random).layout)).toEqual(
      [],
    );
  });
});
