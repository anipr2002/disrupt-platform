import { describe, expect, it } from "vitest";
import {
  type ComparedRecording,
  comparedKey,
  inSlots,
  offsetAligning,
  offsetText,
  orderCompared,
  paler,
  readCompared,
  slotOfTopic,
  slotPath,
} from "./compare";

const B: ComparedRecording = {
  slot: "B",
  prefix: "//B",
  paths: ["/data/later.mcap"],
  offsetNs: 0n,
  shiftNs: -100_000_000_000n,
  startNs: 1_763_400_100_000_000_000n,
  endNs: 1_763_400_120_000_000_000n,
};

describe("readCompared", () => {
  it("reads where a compared recording is, to the nanosecond, offsets below zero too", () => {
    expect(
      readCompared({
        slot: "B",
        prefix: "//B",
        paths: ["/data/later.mcap"],
        offset_ns: "-1500000000",
        shift_ns: "-99999999999",
        start_ns: "1763400100000000001",
        end_ns: "1763400120000000000",
      }),
    ).toEqual({
      ...B,
      offsetNs: -1_500_000_000n,
      shiftNs: -99_999_999_999n,
      startNs: 1_763_400_100_000_000_001n,
    });
  });
});

describe("slots", () => {
  it("tells B's topics by their prefix, with their own names", () => {
    expect(slotOfTopic("//B/imu", [B])).toEqual({ slot: "B", topic: "/imu" });
    expect(slotOfTopic("/imu", [B])).toEqual({ slot: "A", topic: "/imu" });
    expect(slotOfTopic("//Bx/imu", [B])).toEqual({
      slot: "A",
      topic: "//Bx/imu",
    });
  });

  it("reads a path from B's recording by putting its prefix before the topic", () => {
    expect(slotPath("/imu.linear.x", "//B")).toBe("//B/imu.linear.x");
    expect(slotPath("  /odom.pose[0]", "//B")).toBe("//B/odom.pose[0]");
    expect(slotPath("$var", "//B")).toBe("$var");
  });
});

describe("inSlots", () => {
  const series = [
    { path: "/imu.x", label: "/imu.x", color: "#6d74f2" },
    { path: "/odom.v", label: "speed", color: "#e2701f" },
  ];

  it("draws each path from both recordings, B's paler, both labelled", () => {
    expect(inSlots(series, [B])).toEqual([
      { ...series[0], slot: "A" },
      {
        path: "//B/imu.x",
        label: "/imu.x",
        color: paler("#6d74f2", 0.45),
        slot: "B",
      },
      { ...series[1], slot: "A" },
      {
        path: "//B/odom.v",
        label: "speed",
        color: paler("#e2701f", 0.45),
        slot: "B",
      },
    ]);
  });

  it("leaves the series alone when nothing is compared", () => {
    expect(inSlots(series, [])).toEqual(series);
  });

  it("makes a colour paler towards white, as a colour the plot can draw", () => {
    expect(paler("#000000", 0.5)).toBe("#808080");
    expect(paler("#6d74f2", 0)).toBe("#6d74f2");
    expect(paler("#6d74f2", 1)).toBe("#ffffff");
  });
});

describe("orderCompared", () => {
  const tracks = [
    { topic: "/a" },
    { topic: "/b" },
    { topic: "//B/a" },
    { topic: "//B/c" },
    { topic: "//B/b" },
  ];

  it("puts each of B's tracks under A's of the same name, interleaved, and the rest after", () => {
    expect(orderCompared(tracks, [B], true).map((t) => t.topic)).toEqual([
      "/a",
      "//B/a",
      "/b",
      "//B/b",
      "//B/c",
    ]);
  });

  it("puts A's and then B's, side by side", () => {
    expect(orderCompared(tracks, [B], false).map((t) => t.topic)).toEqual([
      "/a",
      "/b",
      "//B/a",
      "//B/c",
      "//B/b",
    ]);
  });
});

describe("offsets", () => {
  it("lines B's event up with A's", () => {
    expect(offsetAligning(500_000_000n, 3_000_000_000n, 3_700_000_000n)).toBe(
      -200_000_000n,
    );
  });

  it("says an offset with its sign, to the millisecond", () => {
    expect(offsetText(1_500_000_000n)).toBe("+1.500 s");
    expect(offsetText(-250_000_000n)).toBe("−0.250 s");
    expect(offsetText(0n)).toBe("+0.000 s");
  });

  it("tells one comparison from another by its files and offset", () => {
    expect(comparedKey([B])).not.toBe(comparedKey([{ ...B, offsetNs: 1n }]));
    expect(comparedKey([])).toBe("");
  });
});
