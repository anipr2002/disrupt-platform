import { describe, expect, it } from "vitest";
import type { BridgeStatus } from "./bridge";
import {
  bridgeRows,
  bridgeTitle,
  forgetBridge,
  MOST_BRIDGES,
  parseRecentBridges,
  type RecentBridge,
  rememberBridge,
  seenBridge,
  serializeRecentBridges,
} from "./recent-bridges";

const bridge = (url: string, seenAt = 1): RecentBridge => ({
  kind: "foxglove",
  url,
  seenAt,
  rosDistro: "jazzy",
  topics: 7,
});

const status = (over: Partial<BridgeStatus>): BridgeStatus => ({
  kind: "foxglove",
  name: "ws://localhost:8765",
  paths: [],
  epoch: 0,
  playback: null,
  state: "connected",
  url: "ws://localhost:8765",
  problem: null,
  server: {
    name: "",
    protocol: "foxglove.sdk.v1",
    rosDistro: "jazzy",
    ros: 2,
    capabilities: [],
  },
  sinceNs: null,
  topics: 9,
  problems: 0,
  ...over,
});

const NOW = new Date(2026, 10, 29, 12).getTime();

describe("rememberBridge", () => {
  it("should put the bridge first, once, and keep at most the most", () => {
    const many = Array.from({ length: MOST_BRIDGES }, (_, i) =>
      bridge(`ws://b${i}:8765`),
    );

    const list = rememberBridge(many, bridge("ws://b5:8765", 9));

    expect(list[0]).toEqual(bridge("ws://b5:8765", 9));
    expect(list.filter((b) => b.url === "ws://b5:8765")).toHaveLength(1);
    expect(rememberBridge(many, bridge("ws://new:1"))).toHaveLength(
      MOST_BRIDGES,
    );
  });
});

describe("forgetBridge", () => {
  it("should take the bridge off the list", () => {
    expect(
      forgetBridge([bridge("ws://a:1"), bridge("ws://b:1")], "ws://a:1"),
    ).toEqual([bridge("ws://b:1")]);
  });
});

describe("parseRecentBridges", () => {
  it("should read back what was saved", () => {
    const list = [bridge("ws://a:1"), bridge("ws://b:1")];

    expect(parseRecentBridges(serializeRecentBridges(list))).toEqual(list);
  });

  it("should keep only well-formed entries, and nothing from junk", () => {
    expect(parseRecentBridges("not json")).toEqual([]);
    expect(parseRecentBridges(null)).toEqual([]);
    expect(parseRecentBridges('{"url":"x"}')).toEqual([]);
    expect(parseRecentBridges('[{"url":""},{"url":"ws://a:1"},7]')).toEqual([
      { url: "ws://a:1", seenAt: 0, rosDistro: null, topics: 0 },
    ]);
  });
});

describe("seenBridge", () => {
  it("should remember a bridge only once it is connected", () => {
    expect(seenBridge(status({}), NOW)).toEqual({
      url: "ws://localhost:8765",
      seenAt: NOW,
      rosDistro: "jazzy",
      topics: 9,
    });
    expect(seenBridge(status({ state: "connecting" }), NOW)).toBeNull();
  });
});

describe("bridgeRows", () => {
  it("should list the bridges remembered, newest first, saying when", () => {
    const rows = bridgeRows([bridge("ws://a:1", NOW - 5 * 60_000)], null, NOW);

    expect(rows).toEqual([
      {
        url: "ws://a:1",
        title: "a:1",
        detail: "ROS bridge, jazzy, 7 topics",
        state: null,
        problem: null,
        when: "5 min ago",
      },
    ]);
  });

  it("should put the bridge being reached first, with why it is not reached yet", () => {
    const rows = bridgeRows(
      [bridge("ws://a:1"), bridge("ws://localhost:8765")],
      status({
        state: "reconnecting",
        problem: "connection refused",
        topics: 0,
      }),
      NOW,
    );

    expect(rows.map((r) => r.url)).toEqual(["ws://localhost:8765", "ws://a:1"]);
    expect(rows[0]).toMatchObject({
      state: "reconnecting",
      problem: "connection refused",
      detail: "ROS bridge, jazzy, 7 topics",
    });
  });

  it("should say nothing is wrong with the bridge connected", () => {
    const rows = bridgeRows([], status({ problem: "old" }), NOW);

    expect(rows[0]).toMatchObject({ state: "connected", problem: null });
  });

  it("should leave out an idle bridge", () => {
    expect(bridgeRows([], status({ state: "idle", url: null }), NOW)).toEqual(
      [],
    );
  });
});

describe("bridgeTitle", () => {
  it("should leave out the ws://", () => {
    expect(bridgeTitle("ws://robot.local:8765")).toBe("robot.local:8765");
  });
});
