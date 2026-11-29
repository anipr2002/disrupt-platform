import { describe, expect, it } from "vitest";
import type { Node } from "@/lib/dashboard/layout";
import { wantsKey, wantsOf } from "./wants";

const layout: Node = {
  kind: "split",
  direction: "row",
  sizes: [0.5, 0.5],
  children: [
    {
      kind: "tabs",
      active: 0,
      panels: [
        { kind: "raw_messages", id: "r", topic: "/fixture/pose" },
        { kind: "raw_messages", id: "s", topic: "/fixture/greeting" },
      ],
    },
    {
      kind: "tabs",
      active: 0,
      panels: [
        { kind: "plot", id: "p", signals: ["/fixture/pose.pose.position.x"] },
        {
          kind: "plot",
          id: "q",
          signals: [
            "/fixture/pose.pose.position.x",
            "/odom.twist.twist.linear.x",
          ],
        },
        { kind: "raw_messages", id: "t", topic: "/fixture/pose" },
      ],
    },
  ],
};

describe("wantsOf", () => {
  it("should want every shown topic and plotted path once, hidden tabs too", () => {
    expect(wantsOf(layout, false)).toEqual({
      topics: ["/fixture/greeting", "/fixture/pose"],
      paths: ["/fixture/pose.pose.position.x", "/odom.twist.twist.linear.x"],
      all: false,
    });
  });

  it("should want every topic while the topic list is open", () => {
    expect(wantsOf(null, true)).toEqual({ topics: [], paths: [], all: true });
  });
});

describe("wantsKey", () => {
  it("should be the same for the same wants, whatever order the panels are in", () => {
    const flipped: Node = {
      ...(layout as Extract<Node, { kind: "split" }>),
      children: [
        ...(layout as Extract<Node, { kind: "split" }>).children,
      ].reverse(),
    };

    expect(wantsKey(wantsOf(flipped, false))).toBe(
      wantsKey(wantsOf(layout, false)),
    );
    expect(wantsKey(wantsOf(layout, true))).not.toBe(
      wantsKey(wantsOf(layout, false)),
    );
  });
});
