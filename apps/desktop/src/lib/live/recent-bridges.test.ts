import { describe, expect, it } from "vitest";
import type { BridgeStatus } from "./bridge";
import {
  bridgeRows,
  bridgeTitle,
  forgetBridge,
  homeWays,
  MOST_BRIDGES,
  parseHomeWay,
  parseRecentBridges,
  type RecentBridge,
  rememberBridge,
  seenBridge,
  serializeRecentBridges,
  sourceTitle,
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
  compared: [],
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
      {
        kind: "foxglove",
        url: "ws://a:1",
        seenAt: 0,
        rosDistro: null,
        topics: 0,
      },
    ]);
  });
});

describe("parseRecentBridges, by kind", () => {
  it("should keep rosbridges and recordings as what they are", () => {
    const saved = JSON.stringify([
      { kind: "rosbridge", url: "ws://r:9090" },
      { kind: "files", url: "/a.mcap\n/b.mcap" },
    ]);

    expect(parseRecentBridges(saved).map((b) => b.kind)).toEqual([
      "rosbridge",
      "files",
    ]);
  });

  it("should read a kind it does not know as a ROS bridge", () => {
    const saved = JSON.stringify([{ kind: "carrier-pigeon", url: "ws://a:1" }]);

    expect(parseRecentBridges(saved)[0]?.kind).toBe("foxglove");
  });
});

describe("seenBridge", () => {
  it("should remember recordings by their paths, one per line", () => {
    const files = status({
      kind: "files",
      url: null,
      paths: ["/runs/a.mcap", "/runs/b.mcap"],
      server: null,
    });

    expect(seenBridge(files, NOW)).toMatchObject({
      kind: "files",
      url: "/runs/a.mcap\n/runs/b.mcap",
      rosDistro: null,
    });
  });

  it("should remember a bridge only once it is connected", () => {
    expect(seenBridge(status({}), NOW)).toEqual({
      kind: "foxglove",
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
        kind: "foxglove",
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

describe("sourceTitle", () => {
  it("should name one recording by its file's name", () => {
    expect(sourceTitle("files", "/runs/day 1/a.mcap")).toBe("a.mcap");
  });

  it("should name several recordings by the first and how many more", () => {
    expect(sourceTitle("files", "/a.mcap\nC:\\runs\\b.bag\n/c.db3")).toBe(
      "a.mcap and 2 more",
    );
  });

  it("should name a recording read over HTTP by its file's name alone", () => {
    expect(
      sourceTitle(
        "files",
        "http://127.0.0.1:4890/v1/recordings/rec_1/bytes/drive%201.mcap?a=b#disrupt-index=http%3A%2F%2Fs%2Fx",
      ),
    ).toBe("drive 1.mcap");
  });

  it("should keep a # or ? in the name of a file on this computer", () => {
    expect(sourceTitle("files", "/runs/take #2?.mcap")).toBe("take #2?.mcap");
  });

  it("should name a rosbridge by its address without the ws://", () => {
    expect(sourceTitle("rosbridge", "ws://r:9090")).toBe("r:9090");
  });
});

describe("bridgeRows, by kind", () => {
  it("should call a recording a recording and a rosbridge a rosbridge", () => {
    const rows = bridgeRows(
      [
        { ...bridge("/a.mcap"), kind: "files", rosDistro: null, topics: 1 },
        { ...bridge("ws://r:9090"), kind: "rosbridge", rosDistro: "noetic" },
      ],
      null,
      NOW,
    );

    expect(rows.map((r) => r.detail)).toEqual([
      "Recording, 1 topic",
      "rosbridge, noetic, 7 topics",
    ]);
  });
});

describe("bridgeTitle", () => {
  it("should leave out the ws://", () => {
    expect(bridgeTitle("ws://robot.local:8765")).toBe("robot.local:8765");
  });
});

describe("parseHomeWay", () => {
  it("should open on a ROS bridge for someone who has chosen nothing", () => {
    expect(parseHomeWay(null)).toBe("bridge");
  });

  it("should open on the way last taken", () => {
    expect(parseHomeWay("files")).toBe("files");
    expect(parseHomeWay("bridge")).toBe("bridge");
    expect(parseHomeWay("viam")).toBe("viam");
  });

  it("should open on a ROS bridge when what was kept is not a way", () => {
    expect(parseHomeWay("")).toBe("bridge");
    expect(parseHomeWay("machine")).toBe("bridge");
  });
});

describe("homeWays", () => {
  it("should offer a recording, a bridge and a viam-server while Viam's pages are shown", () => {
    expect(homeWays(true)).toEqual(["files", "bridge", "viam"]);
  });

  it("should offer no viam-server while Viam's pages are hidden", () => {
    expect(homeWays(false)).toEqual(["files", "bridge"]);
  });

  it("should open on a bridge, not a viam-server kept from before, while it is hidden", () => {
    expect(parseHomeWay("viam", false)).toBe("bridge");
    expect(parseHomeWay("files", false)).toBe("files");
  });
});
