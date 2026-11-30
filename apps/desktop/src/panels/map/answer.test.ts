import { describe, expect, it } from "vitest";
import { readAnswer } from "./answer";

/**
 * An answer laid out byte for byte as the Map processor writes it
 * (`crates/live/src/processor/map.rs`, the end of `ask`): "DMP1", the JSON's length as
 * a u32 counting the spaces that pad it to four bytes, the JSON, then every point as
 * little-endian f32 pairs.
 */
function written(header: object, floats: number[]): ArrayBuffer {
  const text = [...new TextEncoder().encode(JSON.stringify(header))];
  while (text.length % 4 !== 0) text.push(0x20);
  const out = new Uint8Array(8 + text.length + floats.length * 4);
  const view = new DataView(out.buffer);
  out.set(
    [..."DMP1"].map((c) => c.charCodeAt(0)),
    0,
  );
  view.setUint32(4, text.length, true);
  out.set(text, 8);
  for (const [i, v] of floats.entries())
    view.setFloat32(8 + text.length + i * 4, v, true);
  return out.buffer;
}

/** One topic of the JSON, with every field the processor writes. */
const topic = (over: Record<string, unknown>) => ({
  topic: "/gps/fix",
  kind: "fix",
  schema: "sensor_msgs/msg/NavSatFix",
  total: 0,
  dropped: 0,
  loading: false,
  problem: null,
  version: null,
  sent: false,
  count: 0,
  shapes: [],
  bounds: null,
  latest: null,
  ...over,
});

const header = (topics: object[]) => ({
  seq: "41",
  zoom: 17,
  origin: [33_554_432, 21_000_000],
  topics,
});

const latest = {
  lat: 49.79,
  lon: 9.95,
  alt: 182.5,
  logTimeNs: "1700000000123456789",
  noFix: false,
  covarianceType: 2,
  ellipse: { major: 3, minor: 1.5, angle: 0.25 },
};

describe("readAnswer", () => {
  it("should read the answer's sequence, zoom and region's corner", () => {
    const answer = readAnswer(written(header([]), []));

    expect(answer).toEqual({
      seq: "41",
      zoom: 17,
      origin: [33_554_432, 21_000_000],
      topics: [],
    });
  });

  it("should read what the processor says of a topic", () => {
    const sent = topic({
      total: 12,
      dropped: 1,
      loading: true,
      problem: "2 fixes had no position",
      version: "40:17:0:0:512:512",
      bounds: [0.1, 0.2, 0.3, 0.4],
      latest,
    });

    const read = readAnswer(written(header([sent]), []))?.topics[0];

    expect(read).toMatchObject({
      topic: "/gps/fix",
      kind: "fix",
      schema: "sensor_msgs/msg/NavSatFix",
      total: 12,
      dropped: 1,
      loading: true,
      problem: "2 fixes had no position",
      version: "40:17:0:0:512:512",
      bounds: [0.1, 0.2, 0.3, 0.4],
      latest,
    });
  });

  it("should give a sent topic's history its count of points, as x, y pairs", () => {
    const fix = topic({ sent: true, count: 3 });

    const read = readAnswer(written(header([fix]), [1, 2, 3, 4, 5, 6]));

    expect([...(read?.topics[0]?.points ?? [])]).toEqual([1, 2, 3, 4, 5, 6]);
  });

  it("should keep a break in a history's line as the NaN pair it was sent as", () => {
    const fix = topic({ sent: true, count: 3 });

    const read = readAnswer(
      written(header([fix]), [1, 2, Number.NaN, Number.NaN, 5, 6]),
    );

    expect(Number.isNaN(read?.topics[0]?.points[2])).toBe(true);
  });

  it("should give each shape's rings their points, after the topic's history", () => {
    const field = topic({
      topic: "/field",
      kind: "geojson",
      schema: "foxglove.GeoJSON",
      sent: true,
      count: 1,
      shapes: [
        { kind: "polygon", rings: [3, 2], style: null, name: "Plot A" },
        { kind: "points", rings: [1], style: null, name: null },
      ],
    });
    const floats = [0, 0, 10, 11, 12, 13, 14, 15, 20, 21, 22, 23, 30, 31];

    const read = readAnswer(written(header([field]), floats))?.topics[0];

    expect([...(read?.points ?? [])]).toEqual([0, 0]);
    expect(
      read?.shapes.map((s) => [s.kind, s.name, s.rings.map((r) => [...r])]),
    ).toEqual([
      [
        "polygon",
        "Plot A",
        [
          [10, 11, 12, 13, 14, 15],
          [20, 21, 22, 23],
        ],
      ],
      ["points", null, [[30, 31]]],
    ]);
  });

  it("should take no points for a topic not sent, giving the next topic its own", () => {
    const held = topic({ topic: "/held", sent: false, count: 0 });
    const fix = topic({ topic: "/gps/fix", sent: true, count: 1 });

    const read = readAnswer(written(header([held, fix]), [7, 8]));

    expect(read?.topics.map((t) => [...t.points])).toEqual([[], [7, 8]]);
  });

  it("should give the points as views onto the answer, not copies", () => {
    const buffer = written(header([topic({ sent: true, count: 1 })]), [7, 8]);

    expect(readAnswer(buffer)?.topics[0]?.points.buffer).toBe(buffer);
  });

  it("should read a header whose names are not ASCII by its length in bytes", () => {
    const fix = topic({ topic: "/gnss/größe", sent: true, count: 1 });

    const read = readAnswer(written(header([fix]), [7, 8]));

    expect(read?.topics[0]?.topic).toBe("/gnss/größe");
    expect([...(read?.topics[0]?.points ?? [])]).toEqual([7, 8]);
  });

  it("should keep a shape's Leaflet look, as Foxglove reads it", () => {
    const style = {
      color: "#ff0000",
      weight: 3,
      opacity: 0.5,
      fillColor: "#00ff00",
      fillOpacity: 0.25,
    };
    const field = topic({
      sent: true,
      shapes: [{ kind: "line", rings: [0], style, name: null }],
    });

    const read = readAnswer(written(header([field]), []));

    expect(read?.topics[0]?.shapes[0]?.style).toEqual(style);
  });

  it("should leave out a look's fields that are not of their kind", () => {
    const field = topic({
      sent: true,
      shapes: [
        {
          kind: "line",
          rings: [0],
          style: { color: 7, weight: "3", opacity: 0.5 },
          name: null,
        },
      ],
    });

    const read = readAnswer(written(header([field]), []));

    expect(read?.topics[0]?.shapes[0]?.style).toEqual({
      color: undefined,
      weight: undefined,
      opacity: 0.5,
      fillColor: undefined,
      fillOpacity: undefined,
    });
  });

  it("should give no look to a shape sent with none", () => {
    const field = topic({
      sent: true,
      shapes: [{ kind: "line", rings: [0], style: null, name: null }],
    });

    expect(
      readAnswer(written(header([field]), []))?.topics[0]?.shapes[0]?.style,
    ).toBeNull();
  });

  it("should read an answer with no region as having no zoom or corner", () => {
    const answer = readAnswer(
      written({ seq: "3", zoom: null, origin: null, topics: [] }, []),
    );

    expect(answer).toMatchObject({ zoom: null, origin: null });
  });

  it("should refuse bytes that are not a map answer", () => {
    const other = new Uint8Array(written(header([]), []));
    other.set(
      [..."DVD1"].map((c) => c.charCodeAt(0)),
      0,
    );

    expect(readAnswer(other.buffer)).toBeNull();
  });

  it("should refuse an answer shorter than its head", () => {
    const cut = new Uint8Array(written(header([]), [])).slice(0, 7);

    expect(readAnswer(cut.buffer)).toBeNull();
  });
});
