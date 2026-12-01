import { describe, expect, it } from "vitest";
import type { Density } from "./density";
import type { TrackInfo } from "./listing";
import { sliceBetween, sliceTracks } from "./slice";

const track = (topic: string, schema: string): TrackInfo => ({
  topic,
  schema,
  count: 0,
  firstNs: null,
  lastNs: null,
  gaps: 0,
  taken: true,
});

const FROM = 1_000_000_000_000n;
const TO = FROM + 10_000_000_000n;

const density = (tracks: Density["tracks"]): Density => ({
  fromNs: FROM,
  toNs: TO,
  columns: 1,
  tracks,
});

describe("sliceBetween", () => {
  it("should put the ends in order whichever way the drag went", () => {
    expect(sliceBetween(800, 200)).toEqual({ startMs: 200, endMs: 800 });
    expect(sliceBetween(200, 800)).toEqual({ startMs: 200, endMs: 800 });
  });

  it("should be no slice while the pointer has barely moved", () => {
    expect(sliceBetween(200, 200)).toBeNull();
    expect(sliceBetween(200, 203, 5)).toBeNull();
  });
});

describe("sliceTracks", () => {
  it("should give each topic's messages and their rate over the slice", () => {
    const [clock] = sliceTracks(
      [track("/clock", "rosgraph_msgs/Clock")],
      density([
        {
          counts: new Uint32Array([1000]),
          total: 1000,
          gaps: [],
          levels: null,
          readingLevels: false,
        },
      ]),
      FROM,
      TO,
    );
    expect(clock).toEqual({
      topic: "/clock",
      schema: "rosgraph_msgs/Clock",
      count: 1000,
      rate: "100.0 Hz",
      quiet: "",
      worst: "",
    });
  });

  it("should count only the quiet time inside the slice", () => {
    const [scan] = sliceTracks(
      [track("/scan", "sensor_msgs/LaserScan")],
      density([
        {
          counts: new Uint32Array([10]),
          total: 10,
          gaps: [
            // Begun before the slice: only its part inside counts.
            {
              fromNs: FROM - 5_000_000_000n,
              toNs: FROM + 1_000_000_000n,
              periodNs: 1n,
            },
            {
              fromNs: FROM + 4_000_000_000n,
              toNs: FROM + 4_500_000_000n,
              periodNs: 1n,
            },
            // After it: not counted.
            { fromNs: TO + 1n, toNs: TO + 9n, periodNs: 1n },
          ],
          levels: null,
          readingLevels: false,
        },
      ]),
      FROM,
      TO,
    );
    expect(scan.quiet).toBe("quiet twice, 1.500 s in all");
  });

  it("should name a log's most severe level, and none for a log that said nothing", () => {
    const [warned, silent] = sliceTracks(
      [track("/rosout", "rcl_interfaces/msg/Log"), track("/b", "x")],
      density([
        {
          counts: new Uint32Array([3]),
          total: 3,
          gaps: [],
          levels: new Uint8Array([3]),
          readingLevels: false,
        },
        {
          counts: new Uint32Array([0]),
          total: 0,
          gaps: [],
          levels: new Uint8Array([0]),
          readingLevels: false,
        },
      ]),
      FROM,
      TO,
    );
    expect(warned.worst).toBe("Warn");
    expect(silent.worst).toBe("");
    expect(silent.rate).toBe("0.0 Hz");
  });

  it("should leave out a track the answer did not count", () => {
    expect(
      sliceTracks([track("/a", "x"), track("/b", "y")], density([]), FROM, TO),
    ).toEqual([]);
  });
});
