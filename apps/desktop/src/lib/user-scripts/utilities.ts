/**
 * The helper modules a user script may import beside `./types`, with the names and
 * signatures Foxglove's User Scripts panel gives them, so a script written there runs
 * here unchanged: `./time`, `./vectors`, `./quaternions`, `./markers`, `./pointClouds`
 * and `./readers`. Written here from that interface alone; none of Foxglove's code.
 *
 * Each is TypeScript, checked and compiled with the script (`compile.ts`), and run in
 * the script's worker on `require` (`runtime.ts`). A script may name one with or
 * without its `.ts`.
 */

const TIME = `import { Time } from "./types";

/** Whether two times are the same, second and nanosecond. */
export function areSame(t1: Time, t2: Time): boolean {
  return t1.sec === t2.sec && t1.nsec === t2.nsec;
}

/**
 * Negative when left is earlier, positive when later, 0 when the same: for
 * Array.prototype.sort.
 */
export function compare(left: Time, right: Time): number {
  const seconds = left.sec - right.sec;
  return seconds !== 0 ? seconds : left.nsec - right.nsec;
}

/** left less right, with nanoseconds carried into seconds. */
export function subtractTimes(left: Time, right: Time): Time {
  let sec = left.sec - right.sec;
  let nsec = left.nsec - right.nsec;
  while (nsec >= 1e9) {
    nsec -= 1e9;
    sec += 1;
  }
  while (nsec < 0) {
    nsec += 1e9;
    sec -= 1;
  }
  return { sec, nsec };
}
`;

const VECTORS = `import { Point, Rotation } from "./types";

type vec3 = [number, number, number];

/** The dot product, over the shorter of the two. */
export function dot(vec1: number[], vec2: number[]): number {
  let sum = 0;
  const n = Math.min(vec1.length, vec2.length);
  for (let i = 0; i < n; i++) sum += vec1[i] * vec2[i];
  return sum;
}

/** The cross product of two 3-vectors. */
export function cross(vec1: vec3, vec2: vec3): vec3 {
  const [ax, ay, az] = vec1;
  const [bx, by, bz] = vec2;
  return [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
}

/** \`point\` rotated by the quaternion \`rotation\`, which is taken as it is, unnormalised. */
export function rotate(rotation: Rotation, point: Point): Point {
  const { x: qx, y: qy, z: qz, w: qw } = rotation;
  const { x, y, z } = point;
  // t = 2 q×v; v' = v + w t + q×t
  const tx = 2 * (qy * z - qz * y);
  const ty = 2 * (qz * x - qx * z);
  const tz = 2 * (qx * y - qy * x);
  return {
    x: x + qw * tx + (qy * tz - qz * ty),
    y: y + qw * ty + (qz * tx - qx * tz),
    z: z + qw * tz + (qx * ty - qy * tx),
  };
}

/** A new vector, each element times \`scalar\`. */
export function scalarMultiply(vector: number[], scalar: number): number[] {
  return vector.map((value) => value * scalar);
}

/** The element-wise sum, as long as the first vector. */
export function vectorAddition(vectors: number[][]): number[] {
  if (vectors.length === 0) throw new Error("vectorAddition requires vectors");
  return vectors[0].map((_, i) =>
    vectors.reduce((sum, vector) => sum + (vector[i] as number), 0),
  );
}
`;

const QUATERNIONS = `export type Quaternion = { x: number; y: number; z: number; w: number };
export type Euler = { roll: number; pitch: number; yaw: number };

/** Roll, pitch and yaw in degrees, of a unit quaternion, as ROS's RPY. */
export function quaternionToEuler(quaternion: Quaternion): Euler {
  const { x, y, z, w } = quaternion;
  const degrees = 180 / Math.PI;
  const roll = Math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y));
  const pitch = Math.asin(2 * (w * y - z * x));
  const yaw = Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z));
  return { roll: roll * degrees, pitch: pitch * degrees, yaw: yaw * degrees };
}
`;

const MARKERS = `import { Header, Point, Pose, RGBA, Time } from "./types";

/** A visualization_msgs/Marker. */
export interface IMarker {
  header: Header;
  ns: string;
  id: number;
  type: number;
  action: number;
  pose: Pose;
  scale: Point;
  color: RGBA;
  lifetime: Time;
  frame_locked: boolean;
  points: Point[];
  colors: RGBA[];
  text: string;
  mesh_resource: string;
  mesh_use_embedded_materials: boolean;
}

export type IRosMarker = IMarker;

/** A visualization_msgs/ImageMarker. */
export interface ImageMarker {
  header: Header;
  ns: string;
  id: number;
  type: number;
  action: number;
  position: Point;
  scale: number;
  outline_color: RGBA;
  filled: boolean;
  fill_color: RGBA;
  lifetime: Time;
  points: Point[];
  outline_colors: RGBA[];
}

export enum MarkerTypes {
  ARROW = 0,
  CUBE = 1,
  SPHERE = 2,
  CYLINDER = 3,
  LINE_STRIP = 4,
  LINE_LIST = 5,
  CUBE_LIST = 6,
  SPHERE_LIST = 7,
  POINTS = 8,
  TEXT = 9,
  MESH = 10,
  TRIANGLE_LIST = 11,
}

const zeroPoint = (): Point => ({ x: 0, y: 0, z: 0 });
const zeroColor = (): RGBA => ({ r: 0, g: 0, b: 0, a: 0 });
const zeroTime = (): Time => ({ sec: 0, nsec: 0 });

/** A marker with every field not given set to nothing: zeros, empty text and lists. */
export function buildRosMarker(args: Partial<IRosMarker> = {}): IRosMarker {
  return {
    header: args.header ?? { frame_id: "", stamp: zeroTime(), seq: 0 },
    ns: args.ns ?? "",
    id: args.id ?? 0,
    type: args.type ?? 0,
    action: args.action ?? 0,
    pose: args.pose ?? {
      position: zeroPoint(),
      orientation: { x: 0, y: 0, z: 0, w: 0 },
    },
    scale: args.scale ?? zeroPoint(),
    color: args.color ?? zeroColor(),
    lifetime: args.lifetime ?? zeroTime(),
    frame_locked: args.frame_locked ?? false,
    points: args.points ?? [],
    colors: args.colors ?? [],
    text: args.text ?? "",
    mesh_resource: args.mesh_resource ?? "",
    mesh_use_embedded_materials: args.mesh_use_embedded_materials ?? false,
  };
}

/** An image marker with every field not given set to nothing, and a scale of 1. */
export function buildImageMarker(args: Partial<ImageMarker> = {}): ImageMarker {
  return {
    header: args.header ?? { frame_id: "", stamp: zeroTime(), seq: 0 },
    ns: args.ns ?? "",
    id: args.id ?? 0,
    type: args.type ?? 0,
    action: args.action ?? 0,
    position: args.position ?? zeroPoint(),
    scale: args.scale ?? 1,
    outline_color: args.outline_color ?? zeroColor(),
    filled: args.filled ?? false,
    fill_color: args.fill_color ?? zeroColor(),
    lifetime: args.lifetime ?? zeroTime(),
    points: args.points ?? [],
    outline_colors: args.outline_colors ?? [],
  };
}

/** @deprecated Use buildRosMarker. */
export class Marker implements IMarker {
  header: Header;
  ns: string;
  id: number;
  type: number;
  action: number;
  pose: Pose;
  scale: Point;
  color: RGBA;
  lifetime: Time;
  frame_locked: boolean;
  points: Point[];
  colors: RGBA[];
  text: string;
  mesh_resource: string;
  mesh_use_embedded_materials: boolean;

  constructor(args: Partial<IMarker> = {}) {
    const built = buildRosMarker(args);
    this.header = built.header;
    this.ns = built.ns;
    this.id = built.id;
    this.type = built.type;
    this.action = built.action;
    this.pose = built.pose;
    this.scale = built.scale;
    this.color = built.color;
    this.lifetime = built.lifetime;
    this.frame_locked = built.frame_locked;
    this.points = built.points;
    this.colors = built.colors;
    this.text = built.text;
    this.mesh_resource = built.mesh_resource;
    this.mesh_use_embedded_materials = built.mesh_use_embedded_materials;
  }
}
`;

const READERS = `/** sensor_msgs/PointField's numbers for the types these readers read. */
export const DATATYPE = {
  uint8: 2,
  uint16: 4,
  int16: 3,
  int32: 5,
  float32: 7,
};

/** Reads one field of a point, \`index\` bytes into the data. */
export interface FieldReader {
  read(data: Uint8Array, index: number): number;
}

function view(data: Uint8Array, at: number, size: number, name: string): DataView {
  if (at < 0 || at + size > data.byteLength) {
    throw new Error(\`cannot read \${name} from data - not enough data\`);
  }
  return new DataView(data.buffer, data.byteOffset + at, size);
}

export class Float32Reader implements FieldReader {
  constructor(private offset: number) {}
  read(data: Uint8Array, index: number): number {
    return view(data, index + this.offset, 4, "Float32").getFloat32(0, true);
  }
}

export class Int32Reader implements FieldReader {
  constructor(private offset: number) {}
  read(data: Uint8Array, index: number): number {
    return view(data, index + this.offset, 4, "Int32").getInt32(0, true);
  }
}

export class Uint16Reader implements FieldReader {
  constructor(private offset: number) {}
  read(data: Uint8Array, index: number): number {
    return view(data, index + this.offset, 2, "Uint16").getUint16(0, true);
  }
}

export class Uint8Reader implements FieldReader {
  constructor(private offset: number) {}
  read(data: Uint8Array, index: number): number {
    return view(data, index + this.offset, 1, "Uint8").getUint8(0);
  }
}

export class Int16Reader implements FieldReader {
  constructor(private offset: number) {}
  read(data: Uint8Array, index: number): number {
    return view(data, index + this.offset, 2, "Int16").getInt16(0, true);
  }
}

/** The reader of a field of \`datatype\` at \`offset\` into each point. */
export function getReader(datatype: number, offset: number): FieldReader {
  switch (datatype) {
    case DATATYPE.float32:
      return new Float32Reader(offset);
    case DATATYPE.int32:
      return new Int32Reader(offset);
    case DATATYPE.uint16:
      return new Uint16Reader(offset);
    case DATATYPE.uint8:
      return new Uint8Reader(offset);
    case DATATYPE.int16:
      return new Int16Reader(offset);
    default:
      throw new Error(\`Unsupported datatype: '\${datatype}'\`);
  }
}
`;

const POINT_CLOUDS = `import { FieldReader, getReader } from "./readers";
import { Header, Point, RGBA } from "./types";

interface sensor_msgs__PointField {
  name: string;
  offset: number;
  datatype: number;
  count: number;
}

export interface sensor_msgs__PointCloud2 {
  header: Header;
  height: number;
  width: number;
  fields: sensor_msgs__PointField[];
  is_bigendian: boolean;
  point_step: number;
  row_step: number;
  data: Uint8Array;
  is_dense: boolean;
}

type Field = number | string;

/** Each point's fields, in the order the message lists them, row by row. */
export function readPoints(message: sensor_msgs__PointCloud2): Array<Field[]> {
  const readers: FieldReader[] = message.fields.map((field) =>
    getReader(field.datatype, field.offset ?? 0),
  );
  const points: Array<Field[]> = [];
  for (let row = 0; row < message.height; row++) {
    for (let col = 0; col < message.width; col++) {
      const at = row * message.row_step + col * message.point_step;
      points.push(readers.map((reader) => reader.read(message.data, at)));
    }
  }
  return points;
}

/** The point's distance from the origin. */
export function norm({ x, y, z }: Point): number {
  return Math.sqrt(x * x + y * y + z * z);
}

/** \`pt\` moved along its ray to \`distance\` from the origin. */
export function setRayDistance(pt: Point, distance: number): Point {
  const scale = distance / norm(pt);
  return { x: pt.x * scale, y: pt.y * scale, z: pt.z * scale };
}

/**
 * Moves every point, in place, to \`range\` from the origin; with \`makeColors\`, gives
 * each a colour by how far it was: from red near to white at the range, and from white
 * past it to blue at the farthest.
 */
export function convertToRangeView(
  points: Point[],
  range: number,
  makeColors: boolean,
): RGBA[] {
  let maxRange = Number.MIN_VALUE;
  const colors: RGBA[] = [];
  if (makeColors) {
    for (const point of points) maxRange = Math.max(maxRange, norm(point));
  }
  points.forEach((point, i) => {
    const dist = norm(point);
    if (makeColors) {
      if (dist <= range) {
        const t = (0.8 * dist) / range;
        colors.push({ r: 1, g: t, b: t, a: 1 });
      } else {
        const t = 0.8 * (1 - dist / (maxRange - range));
        colors.push({ r: t, g: t, b: 1, a: 1 });
      }
    }
    points[i] = setRayDistance(point, range);
  });
  return colors;
}
`;

/** Each helper module's TypeScript, by the name a script imports it by, less `./`. */
export const UTILITIES: Readonly<Record<string, string>> = {
  time: TIME,
  vectors: VECTORS,
  quaternions: QUATERNIONS,
  markers: MARKERS,
  pointClouds: POINT_CLOUDS,
  readers: READERS,
};
