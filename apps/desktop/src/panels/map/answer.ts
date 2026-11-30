/**
 * The Map processor's answer (`crates/live/src/processor/map.rs`): "DMP1", the length
 * of a JSON header, the header, then f32 pairs, in pixels from the region's top-left
 * corner at the answer's zoom: each sent topic's history, then each of its shapes'
 * rings. Read without copying the points.
 */

/** The last fix logged at or before the moment asked about. */
export interface LatestFix {
  lat: number;
  lon: number;
  alt: number | null;
  logTimeNs: string;
  noFix: boolean;
  covarianceType: number;
  /** One-sigma ellipse: semi-axes in metres, the major's angle anticlockwise from east. */
  ellipse: { major: number; minor: number; angle: number } | null;
}

/** A GeoJSON feature's look, as Leaflet's path options, which Foxglove reads. */
export interface ShapeStyle {
  color?: string;
  weight?: number;
  opacity?: number;
  fillColor?: string;
  fillOpacity?: number;
}

export interface Shape {
  kind: "points" | "line" | "polygon";
  rings: Float32Array[];
  style: ShapeStyle | null;
  name: string | null;
}

/** What the answer says of one topic. */
export interface TopicAnswer {
  topic: string;
  kind: "fix" | "geojson" | null;
  schema: string;
  total: number;
  dropped: number;
  loading: boolean;
  problem: string | null;
  version: string | null;
  /** Whether its geometry came with this answer. */
  sent: boolean;
  /** Its history's points, as x, y pairs; empty unless sent. */
  points: Float32Array;
  shapes: Shape[];
  /** The extent of all it holds, in the unit square. */
  bounds: [number, number, number, number] | null;
  latest: LatestFix | null;
}

export interface MapAnswer {
  seq: string;
  zoom: number | null;
  origin: [number, number] | null;
  topics: TopicAnswer[];
}

interface RawTopic extends Omit<TopicAnswer, "points" | "shapes"> {
  count: number;
  shapes: {
    kind: Shape["kind"];
    rings: number[];
    style: unknown;
    name: string | null;
  }[];
}

const MAGIC = "DMP1";

function styleOf(value: unknown): ShapeStyle | null {
  if (typeof value !== "object" || value === null) return null;
  const v = value as Record<string, unknown>;
  const text = (key: string) =>
    typeof v[key] === "string" ? (v[key] as string) : undefined;
  const num = (key: string) =>
    typeof v[key] === "number" && Number.isFinite(v[key])
      ? (v[key] as number)
      : undefined;
  return {
    color: text("color"),
    weight: num("weight"),
    opacity: num("opacity"),
    fillColor: text("fillColor"),
    fillOpacity: num("fillOpacity"),
  };
}

/** The answer in `buffer`, or null when it is not one. */
export function readAnswer(buffer: ArrayBuffer): MapAnswer | null {
  if (buffer.byteLength < 8) return null;
  const head = new Uint8Array(buffer, 0, 4);
  if (String.fromCharCode(...head) !== MAGIC) return null;
  const length = new DataView(buffer).getUint32(4, true);
  const json = JSON.parse(
    new TextDecoder().decode(new Uint8Array(buffer, 8, length)),
  ) as Omit<MapAnswer, "topics"> & { topics: RawTopic[] };
  const floats = new Float32Array(buffer, 8 + length);
  let at = 0;
  const take = (pairs: number) => {
    const slice = floats.subarray(at, at + pairs * 2);
    at += pairs * 2;
    return slice;
  };
  const topics = json.topics.map((raw): TopicAnswer => {
    const points = raw.sent ? take(raw.count) : new Float32Array(0);
    const shapes = raw.shapes.map(
      (shape): Shape => ({
        kind: shape.kind,
        rings: shape.rings.map((pairs) => take(pairs)),
        style: styleOf(shape.style),
        name: shape.name,
      }),
    );
    return { ...raw, points, shapes };
  });
  return { seq: json.seq, zoom: json.zoom, origin: json.origin, topics };
}
