import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  MOST_TRACKS,
  rangeEnds,
  rangeLength,
  sliceOfRange,
  sliceTracks,
} from "./ask-range";
import type { Density } from "./density";
import type { TrackInfo } from "./listing";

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

/** The counts `crates/live/src/processor/timeline/mod.rs` writes in its own fixture test. */
function counted(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/live/fixtures/answers/timeline.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(
    file.byteOffset,
    file.byteOffset + file.byteLength,
  ) as ArrayBuffer;
}

/** A listing of `n` topics, as the timeline processor sends it. */
const listing = (n: number) => ({
  source: "recording",
  from_ns: "1700000000000000000",
  to_ns: "1700000060000000000",
  took_ms: 1,
  tracks: Array.from({ length: n }, (_, i) => ({
    topic: `/t${i}`,
    schema: "pkg/T",
    count: 1,
    first_ns: null,
    last_ns: null,
    gaps: 0,
    taken: true,
  })),
});

const RANGE = {
  fromNs: 1_700_000_002_000_000_000n,
  toNs: 1_700_000_014_590_000_000n,
};

describe("rangeEnds", () => {
  it("should write a recording's ends into it, with the time of day for clock times", () => {
    const ends = rangeEnds(RANGE, {
      startNs: 1_700_000_000_000_000_000n,
      endNs: 1_700_000_030_000_000_000n,
    });
    expect(ends.from).toMatch(/^2\.000 · \d\d:\d\d:\d\d\.000$/);
    expect(ends.to).toMatch(/^14\.590 · \d\d:\d\d:\d\d\.590$/);
  });

  it("should write a simulation's ends without a time of day", () => {
    const ends = rangeEnds(
      { fromNs: 2_000_000_000n, toNs: 75_000_000_000n },
      { startNs: 0n, endNs: 90_000_000_000n },
    );
    expect(ends).toEqual({ from: "0:02.000", to: "1:15.000" });
  });

  it("should write a live source's ends as times of day", () => {
    const ends = rangeEnds(RANGE, null);
    expect(ends.from).toMatch(/^\d\d:\d\d:\d\d\.000$/);
    expect(ends.to).toMatch(/^\d\d:\d\d:\d\d\.590$/);
  });
});

describe("rangeLength", () => {
  it("should be seconds to the millisecond", () => {
    expect(rangeLength(RANGE)).toBe("12.590 s");
  });
});

describe("sliceOfRange", () => {
  it("should count every listed topic over exactly the range, in one column", async () => {
    const asked: unknown[] = [];
    const slice = await sliceOfRange(
      async (_processor, body) => {
        asked.push(body);
        return asked.length === 1 ? listing(4) : counted();
      },
      RANGE,
      "run.mcap, a recording",
      null,
    );
    expect(asked[1]).toEqual({
      what: "density",
      from_ns: "1700000002000000000",
      to_ns: "1700000014590000000",
      columns: 1,
      topics: ["/t0", "/t1", "/t2", "/t3"],
    });
    expect(slice.source).toBe("run.mcap, a recording");
    expect(slice.t0Ns).toBe(RANGE.fromNs);
    expect(slice.t1Ns).toBe(RANGE.toNs);
    expect(slice.duration).toBe("12.590 s");
    expect(slice.readings).toEqual([]);
    expect(slice.tracks?.map((t) => [t.topic, t.count])).toEqual([
      ["/t0", 70_004],
      ["/t1", 45],
      ["/t2", 7],
      ["/t3", 1],
    ]);
  });

  it("should tell about at most the first topics listed", async () => {
    let topics: string[] = [];
    await sliceOfRange(
      async (_processor, body) => {
        const b = body as { what: string; topics?: string[] };
        if (b.what === "tracks") return listing(MOST_TRACKS + 5);
        topics = b.topics ?? [];
        return counted();
      },
      RANGE,
      "bridge",
      null,
    );
    expect(topics).toHaveLength(MOST_TRACKS);
  });

  it("should ask nothing more of a source with no topics", async () => {
    let asks = 0;
    const slice = await sliceOfRange(
      async () => {
        asks += 1;
        return listing(0);
      },
      RANGE,
      "bridge",
      null,
    );
    expect(asks).toBe(1);
    expect(slice.tracks).toEqual([]);
  });

  it("should fail when the counts are not the timeline's bytes", async () => {
    await expect(
      sliceOfRange(
        async (_processor, body) =>
          (body as { what: string }).what === "tracks" ? listing(1) : {},
        RANGE,
        "bridge",
        null,
      ),
    ).rejects.toThrow("did not count");
  });
});
