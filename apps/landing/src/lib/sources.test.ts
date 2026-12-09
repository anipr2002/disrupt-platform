import { describe, expect, it } from "vitest";
import {
  arrivals,
  hex,
  LIMITED,
  logStamp,
  messageBytes,
  rollTo,
  STARTED_URL,
  STARTED_WAY,
  sample,
  startLine,
  startSummary,
  topicRate,
  wheelSpeed,
} from "./sources";

describe("topicRate", () => {
  it("should stay within one percent of the nominal rate", () => {
    for (let t = 0; t < 30; t += 0.37) {
      const shown = Number(topicRate(50, 3, t));
      expect(Math.abs(shown - 50)).toBeLessThanOrEqual(0.5);
    }
  });

  it("should show one decimal place", () => {
    expect(topicRate(10, 1, 2.5)).toMatch(/^\d+\.\d$/);
  });
});

describe("logStamp", () => {
  it("should write nine digits of nanoseconds", () => {
    expect(logStamp({ sec: 100, nsec: 5 }, 0)).toBe("100.000000005");
  });

  it("should carry nanoseconds past a second into the seconds", () => {
    expect(logStamp({ sec: 100, nsec: 900_000_000 }, 0.25)).toBe(
      "101.150000000",
    );
  });

  it("should hold at the start for a time before it", () => {
    expect(logStamp({ sec: 7, nsec: 1 }, -3)).toBe("7.000000001");
  });
});

describe("wheelSpeed", () => {
  it("should cruise near 2.45 m/s outside the limit", () => {
    expect(wheelSpeed(2)).toBeGreaterThan(2.3);
    expect(wheelSpeed(2)).toBeLessThan(2.6);
  });

  it("should be held under 1 m/s while the driver limits it", () => {
    expect(wheelSpeed((LIMITED.from + LIMITED.to) / 2)).toBeLessThan(1);
  });

  it("should meet the limit earlier by its lead", () => {
    const t = LIMITED.from - 1;
    expect(wheelSpeed(t)).toBeGreaterThan(2);
    expect(wheelSpeed(t, 1.5)).toBeLessThan(1);
  });
});

describe("sample", () => {
  it("should include both ends", () => {
    const points = sample((t) => t * 2, 1, 3, 3);
    expect(points).toEqual([
      [1, 2],
      [2, 4],
      [3, 6],
    ]);
  });

  it("should give nothing for no samples", () => {
    expect(sample((t) => t, 0, 1, 0)).toEqual([]);
  });
});

describe("arrivals", () => {
  it("should hold about rate × window messages for a steady topic", () => {
    const ages = arrivals(10, 2, 12.3, 3);
    expect(ages.length).toBeGreaterThanOrEqual(29);
    expect(ages.length).toBeLessThanOrEqual(31);
  });

  it("should only hold messages that arrived within the window", () => {
    for (const age of arrivals(50, 1, 7.7, 2.5)) {
      expect(age).toBeGreaterThanOrEqual(0);
      expect(age).toBeLessThan(2.5);
    }
  });

  it("should move each message one frame older as time goes on", () => {
    const before = arrivals(5, 4, 20, 3);
    const after = arrivals(5, 4, 20.1, 3);
    // The newest of `before` is still there, a tenth of a second older.
    const newest = Math.min(...before);
    expect(after.some((age) => Math.abs(age - (newest + 0.1)) < 1e-9)).toBe(
      true,
    );
  });

  it("should hold nothing for a topic that never sends", () => {
    expect(arrivals(0, 1, 10, 3)).toEqual([]);
  });

  it("should be the same on every visit", () => {
    expect(arrivals(2, 9, 5, 3)).toEqual(arrivals(2, 9, 5, 3));
  });
});

describe("messageBytes", () => {
  it("should start with CDR's little-endian encapsulation header", () => {
    expect(messageBytes("/imu", 8).slice(0, 4)).toEqual([0, 1, 0, 0]);
  });

  it("should give as many bytes as asked, each a byte", () => {
    const bytes = messageBytes("/battery", 140);
    expect(bytes).toHaveLength(140);
    for (const b of bytes) {
      expect(Number.isInteger(b)).toBe(true);
      expect(b).toBeGreaterThanOrEqual(0);
      expect(b).toBeLessThan(256);
    }
  });

  it("should differ between topics and be the same on every visit", () => {
    expect(messageBytes("/imu", 32)).toEqual(messageBytes("/imu", 32));
    expect(messageBytes("/imu", 32)).not.toEqual(messageBytes("/odom", 32));
  });
});

describe("hex", () => {
  it("should write a byte as two lowercase digits", () => {
    expect(hex(0)).toBe("00");
    expect(hex(10)).toBe("0a");
    expect(hex(255)).toBe("ff");
  });
});

describe("rollTo", () => {
  it("should give each digit's place in its column and keep other characters", () => {
    expect(rollTo("1.7")).toEqual([
      { char: "1", digit: 1 },
      { char: ".", digit: null },
      { char: "7", digit: 7 },
    ]);
  });

  it("should roll every digit to zero before the number is shown", () => {
    expect(rollTo("605", false).map((p) => p.digit)).toEqual([0, 0, 0]);
  });
});

describe("startSummary", () => {
  it("should list every place that could start a bridge while none runs", () => {
    expect(startSummary("idle")).toBe(
      "ROS 2 Jazzy here · 1 ROS container in Docker, OrbStack · a new container on pi@robot.local",
    );
  });

  it("should name the way pressed while its bridge starts", () => {
    expect(startSummary("starting")).toBe(`Starting on ${STARTED_WAY}`);
  });

  it("should give the address once the bridge listens", () => {
    expect(startSummary("running")).toBe(
      `Runs on ${STARTED_WAY}, at ws://localhost:8765`,
    );
  });
});

describe("startLine", () => {
  it("should offer Start with no words before anything is pressed", () => {
    expect(startLine("idle")).toEqual({ action: "Start", words: null });
  });

  it("should offer Stop while the bridge starts", () => {
    expect(startLine("starting")).toEqual({
      action: "Stop",
      words: "Starting foxglove_bridge",
    });
  });

  it("should say where it listens and that it ends with the app once running", () => {
    expect(startLine("running")).toEqual({
      action: "Stop",
      words: `Runs at ${STARTED_URL}. It stops when Disrupt quits.`,
    });
  });
});
