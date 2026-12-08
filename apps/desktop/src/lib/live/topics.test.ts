import { describe, expect, it } from "vitest";
import type { BridgeProblem, BridgeTopic } from "./bridge";
import {
  checked,
  checkedText,
  checkLabel,
  clockText,
  findTopics,
  heavyKind,
  lastedText,
  listTakes,
  problemCounts,
  problemWhen,
  rateText,
  rateTitle,
  rowFigure,
} from "./topics";

const topic = (name: string, over: Partial<BridgeTopic> = {}): BridgeTopic => ({
  topic: name,
  schema: "std_msgs/msg/String",
  encoding: "cdr",
  schemaEncoding: "ros2msg",
  problem: null,
  subscribed: true,
  rateHz: 10,
  messages: 30,
  ...over,
});

const problem = (over: Partial<BridgeProblem>): BridgeProblem => ({
  level: "warning",
  kind: "status",
  topic: null,
  message: "",
  count: null,
  fromNs: null,
  untilNs: null,
  action: null,
  checkedNs: null,
  ...over,
});

describe("findTopics", () => {
  const topics = [
    topic("/fixture/greeting"),
    topic("/fixture/pose", { schema: "geometry_msgs/msg/PoseStamped" }),
    topic("/rosout", { schema: "rcl_interfaces/msg/Log" }),
  ];

  it("should give every topic for nothing typed", () => {
    expect(findTopics(topics, " ").map((t) => t.topic)).toEqual([
      "/fixture/greeting",
      "/fixture/pose",
      "/rosout",
    ]);
  });

  it("should find topics by name or schema, loosely", () => {
    expect(findTopics(topics, "fxpose").map((t) => t.topic)).toEqual([
      "/fixture/pose",
    ]);
    expect(findTopics(topics, "PoseStamped").map((t) => t.topic)).toEqual([
      "/fixture/pose",
    ]);
  });
});

describe("rateText", () => {
  it("should give messages a second to one decimal while arriving", () => {
    expect(rateText(topic("/a", { rateHz: 9.987 }))).toBe("10.0 Hz");
    expect(rateText(topic("/a", { rateHz: 1000 }))).toBe("1000.0 Hz");
  });

  it("should say a rate is not known when not subscribed", () => {
    expect(rateText(topic("/a", { subscribed: false, rateHz: null }))).toBe(
      "—",
    );
  });

  it("should tell no message yet from a slow topic", () => {
    expect(rateText(topic("/a", { rateHz: null, messages: 0 }))).toBe(
      "none yet",
    );
    expect(rateText(topic("/a", { rateHz: null, messages: 3 }))).toBe(
      "< 0.2 Hz",
    );
  });
});

describe("rateTitle", () => {
  it("should say why a topic cannot be read, else whether it is taken", () => {
    expect(rateTitle(topic("/a", { problem: "no schema" }))).toBe(
      "Cannot be read: no schema",
    );
    expect(rateTitle(topic("/a", { subscribed: false }))).toContain(
      "Not subscribed",
    );
    expect(rateTitle(topic("/a"))).toBe("30 messages received");
  });

  it("should say what a recording's count counts, never that it is not subscribed", () => {
    expect(
      rateTitle(topic("/a", { subscribed: false, messages: 2698 }), true),
    ).toBe("2,698 messages in the recording");
  });

  it("should say why a heavy topic's rate is not taken", () => {
    expect(
      rateTitle(
        topic("/camera/rgb", {
          schema: "sensor_msgs/msg/Image",
          subscribed: false,
        }),
      ),
    ).toBe(
      "Rate not taken: pictures are taken only while a panel shows them, so the list leaves the bridge's bandwidth to the panels",
    );
  });
});

describe("heavyKind", () => {
  it("should find pictures, video, clouds, grids, meshes and sound however the source names them", () => {
    for (const [schema, kind] of [
      ["sensor_msgs/msg/Image", "Pictures"],
      ["sensor_msgs/CompressedImage", "Pictures"],
      ["foxglove.RawImage", "Pictures"],
      ["foxglove_msgs::msg::CompressedImage", "Pictures"],
      ["foxglove_msgs/msg/CompressedVideo", "Video"],
      ["foxglove.CompressedVideo", "Video"],
      ["sensor_msgs/msg/PointCloud2", "Point clouds"],
      ["foxglove.PointCloud", "Point clouds"],
      ["nav_msgs/msg/OccupancyGrid", "Grids"],
      ["foxglove.Grid", "Grids"],
      ["shape_msgs/msg/Mesh", "Meshes"],
      ["foxglove.RawAudio", "Audio"],
      ["foxglove.CompressedAudio", "Audio"],
      ["foxglove_msgs/msg/CompressedAudio", "Audio"],
      ["audio_common_msgs/msg/AudioData", "Audio"],
    ] as const) {
      expect(heavyKind(schema), schema).toBe(kind);
    }
  });

  it("should leave poses, numbers, scans, markers, logs and transforms light", () => {
    for (const schema of [
      "geometry_msgs/msg/PoseStamped",
      "std_msgs/msg/Float64",
      "std_msgs/msg/String",
      "std_msgs/msg/UInt8MultiArray",
      "sensor_msgs/msg/LaserScan",
      "sensor_msgs/msg/CameraInfo",
      "sensor_msgs/msg/NavSatFix",
      "visualization_msgs/msg/MarkerArray",
      "foxglove.SceneUpdate",
      "rcl_interfaces/msg/Log",
      "tf2_msgs/msg/TFMessage",
      "",
    ]) {
      expect(heavyKind(schema), schema).toBeNull();
    }
  });
});

describe("listTakes", () => {
  it("should take every readable light topic and no heavy one, by name", () => {
    expect(
      listTakes([
        topic("/video/h264", { schema: "foxglove_msgs/msg/CompressedVideo" }),
        topic("/fixture/pose", { schema: "geometry_msgs/msg/PoseStamped" }),
        topic("/camera/rgb", { schema: "sensor_msgs/msg/Image" }),
        topic("/broken", { problem: "no schema" }),
        topic("/demo/sine", { schema: "std_msgs/msg/Float64" }),
      ]),
    ).toEqual(["/demo/sine", "/fixture/pose"]);
  });
});

describe("rowFigure", () => {
  const video = (over: Partial<BridgeTopic> = {}) =>
    topic("/video/h264", {
      schema: "foxglove_msgs/msg/CompressedVideo",
      ...over,
    });

  it("should show a heavy topic's rate while a panel takes it", () => {
    expect(rowFigure(video({ rateHz: 30 }), false, true)).toBe("30.0 Hz");
  });

  it("should show a dash, never a rate, for a heavy topic nothing takes", () => {
    expect(
      rowFigure(video({ subscribed: false, rateHz: null }), false, true),
    ).toBe("—");
  });

  it("should show nothing for a light topic not taken yet, or while not connected", () => {
    expect(
      rowFigure(topic("/a", { subscribed: false, rateHz: null }), false, true),
    ).toBe("");
    expect(rowFigure(video({ subscribed: false }), false, false)).toBe("");
    expect(rowFigure(video(), false, false)).toBe("");
  });

  it("should show a recording's count, heavy or not", () => {
    expect(
      rowFigure(video({ messages: 1200, subscribed: false }), true, true),
    ).toBe("1,200");
  });
});

describe("problemCounts", () => {
  it("should count problems of each level", () => {
    expect(
      problemCounts([
        problem({ level: "error" }),
        problem({ level: "warning" }),
        problem({ level: "warning" }),
      ]),
    ).toEqual({ error: 1, warning: 2, info: 0 });
  });
});

describe("clockText", () => {
  it("should give the time of day to the millisecond, in the viewer's zone", () => {
    const ns = BigInt(Date.UTC(2026, 10, 29, 14, 5, 9, 123)) * 1_000_000n;

    expect(clockText(ns, 0)).toBe("14:05:09.123");
    expect(clockText(ns, 60)).toBe("15:05:09.123");
    expect(clockText(ns, -15 * 60)).toBe("23:05:09.123");
  });
});

describe("lastedText", () => {
  it("should give a stretch to a tenth of a second", () => {
    expect(lastedText(0n, 3_049_000_000n)).toBe("3.0 s");
    expect(lastedText(5n, 0n)).toBe("0.0 s");
  });
});

describe("problemWhen", () => {
  const from = BigInt(Date.UTC(2026, 10, 29, 14, 0, 0, 0)) * 1_000_000n;

  it("should say since when a lost connection has been lost", () => {
    expect(problemWhen(problem({ kind: "lost", fromNs: from }), 0)).toBe(
      "since 14:00:00.000",
    );
  });

  it("should say when a stretch began and how long it lasted", () => {
    expect(
      problemWhen(
        problem({
          kind: "held_back",
          fromNs: from,
          untilNs: from + 2_500_000_000n,
        }),
        0,
      ),
    ).toBe("14:00:00.000, for 2.5 s");
  });

  it("should give a moment alone, and nothing without one", () => {
    expect(problemWhen(problem({ fromNs: from }), 0)).toBe("14:00:00.000");
    expect(problemWhen(problem({}), 0)).toBeNull();
  });
});

describe("checkedText", () => {
  const at = (day: number, hours: number) =>
    BigInt(Date.UTC(2026, 10, day, hours, 5, 9, 900)) * 1_000_000n;

  const text = (from: bigint, now: bigint, offset: number) =>
    checkedText(checked(from, now, offset));

  it("should say the time to the second when it was checked today", () => {
    expect(checked(at(30, 14), at(30, 18), 0)).toEqual({
      day: null,
      time: "14:05:09",
    });
    expect(text(at(30, 14), at(30, 18), 0)).toBe("Checked today at 14:05:09");
  });

  it("should say the date when it was checked on another day", () => {
    expect(checked(at(28, 14), at(30, 18), 0)).toEqual({
      day: "28 Nov 2026",
      time: "14:05:09",
    });
    expect(text(at(28, 14), at(30, 18), 0)).toBe(
      "Checked on 28 Nov 2026 at 14:05:09",
    );
  });

  it("should tell days apart on the viewer's clock, not UTC's", () => {
    // 23:05 UTC on the 29th is 00:05 on the 30th an hour east, the same day as now.
    expect(text(at(29, 23), at(30, 1), 60)).toBe("Checked today at 00:05:09");
    expect(text(at(29, 23), at(30, 1), 0)).toBe(
      "Checked on 29 Nov 2026 at 23:05:09",
    );
  });
});

describe("checkLabel", () => {
  it("should ask again a bridge that said, and check one that could not be asked", () => {
    expect(checkLabel(1n)).toBe("Check again");
    expect(checkLabel(null)).toBe("Check this bridge");
  });
});
