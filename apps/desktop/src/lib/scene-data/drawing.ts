/**
 * Reader of what one 3D panel topic draws: the binary layout `disrupt-scene-data` writes.
 *
 * The layout is defined in `crates/scene-data/src/wire.rs`; the two must change
 * together, and the version with them. Everything is little endian and every field
 * starts on a four-byte boundary, so positions, instances, values and colours are
 * typed-array views straight onto the received buffer, ready to hand to the GPU without
 * copying.
 */

const MAGIC = 0x4e435344; // "DSCN"
/** The version of the layout this reader reads. */
export const SCENE_DATA_VERSION = 2;

const CUBES = 1;
const SPHERES = 2;
const CYLINDERS = 3;
const LINES = 4;
const TRIANGLES = 5;
const TEXTS = 6;
const MODELS = 7;
const POINTS = 8;
const GRID = 9;
const PICTURE = 10;

/** Bytes one instance takes. */
export const INSTANCE_BYTES = 56;
/**
 * Where each part of an instance is, in `f32`s from its start: position (3),
 * orientation `x y z w` (4), scale (3), then the colour's four bytes, the owner (`u32`),
 * and a cylinder's bottom and top faces as shares of its diameter.
 */
export const INSTANCE_FLOATS = {
  position: 0,
  orientation: 3,
  scale: 7,
  colour: 10,
  owner: 11,
  bottom: 12,
  top: 13,
  stride: 14,
} as const;

/**
 * Shapes of one kind, drawn instanced: a cube of side 1, a sphere of diameter 1, or a
 * cylinder of diameter 1 and height 1 along z, each centred on its origin.
 */
export interface Instances {
  count: number;
  /** The instances interleaved, `INSTANCE_FLOATS.stride` floats each. */
  floats: Float32Array;
  /** The same bytes, to read colours (four bytes at float `colour`). */
  bytes: Uint8Array;
}

export type LineKind = "strip" | "loop" | "list";

export interface Lines {
  kind: LineKind;
  owner: number;
  /** Metres, or pixels when `scaleInvariant`. */
  width: number;
  scaleInvariant: boolean;
  /** x, y, z of each vertex. */
  positions: Float32Array;
  /** RGBA bytes: four for each vertex, or four for all of them. */
  colours: Uint8Array;
  perVertexColours: boolean;
}

export interface Triangles {
  owner: number;
  /** x, y, z of each vertex, three vertices a triangle. */
  positions: Float32Array;
  /** RGBA bytes: four for each vertex, or four for all of them. */
  colours: Uint8Array;
  perVertexColours: boolean;
}

export interface Text {
  owner: number;
  position: [number, number, number];
  orientation: [number, number, number, number];
  /** Metres, or pixels when `scaleInvariant`. */
  size: number;
  colour: [number, number, number, number];
  billboard: boolean;
  scaleInvariant: boolean;
  text: string;
}

export interface Model {
  owner: number;
  position: [number, number, number];
  orientation: [number, number, number, number];
  scale: [number, number, number];
  colour: [number, number, number, number];
  /** Keep the model's own materials rather than `colour`. */
  ownColours: boolean;
  /** Where to fetch it; empty when `data` holds it. */
  url: string;
  mediaType: string;
  data: Uint8Array;
}

export interface PointField {
  name: string;
  /** Numbered as `foxglove.PackedElementField`: UINT8 1 … FLOAT64 8. */
  numericType: number;
}

export interface Points {
  owner: number;
  count: number;
  /** Finite points before thinning. */
  of: number;
  /** Points left out for a position that is NaN or infinite. */
  notFinite: number;
  /** Edge of the voxels each kept point stands for, metres; 0 when none was thinned out. */
  voxelM: number;
  /** A marker's point size in metres; 0 when the panel sizes them. */
  size: number;
  /** x, y, z of each point. */
  positions: Float32Array;
  /** One number a point, to colour through a colour map or gradient, or null. */
  values: Float32Array | null;
  /** The smallest and largest finite value, NaN when there are none. */
  min: number;
  max: number;
  /** Four RGBA bytes a point, or null. */
  rgba: Uint8Array | null;
  /** The field the colours came from, empty when flat. */
  colourField: string;
  /** The cloud's fields, to choose among. */
  fields: PointField[];
}

export type GridCells =
  | { format: "flat" }
  | {
      format: "occupancy";
      /** RGBA of each of the 256 values (−1 is 255). */
      palette: Uint8Array;
      /** One byte a cell, row by row. */
      values: Uint8Array;
    }
  | { format: "values"; values: Float32Array; min: number; max: number }
  | { format: "rgba"; rgba: Uint8Array };

export interface Grid {
  owner: number;
  columns: number;
  rows: number;
  /** The rectangle here, within the whole grid: all of it unless an update. */
  x: number;
  y: number;
  width: number;
  height: number;
  cellSize: [number, number];
  colourField: string;
  cells: GridCells;
}

/**
 * A camera's picture on a surface: a mesh of `columns × rows` cells, its vertices row by
 * row from the picture's top left, and the picture stretched across it.
 */
export interface Picture {
  owner: number;
  width: number;
  height: number;
  columns: number;
  rows: number;
  /** What the picture is multiplied by, RGBA bytes. */
  tint: Uint8Array;
  /** x, y and z of each of `(columns + 1) × (rows + 1)` vertices. */
  positions: Float32Array;
  /** RGBA of each pixel, row 0 the top. */
  pixels: Uint8Array;
}

/** Everything in one frame at one stamp. */
export interface Group {
  frameId: string;
  stampSec: bigint;
  stampNsec: number;
  frameLocked: boolean;
  /** Where the contents sit in the frame: x, y, z, then qx, qy, qz, qw. */
  pose: [number, number, number, number, number, number, number];
  /** Who drew each primitive, by the `owner` index each carries. */
  owners: string[];
  cubes: Instances | null;
  spheres: Instances | null;
  cylinders: Instances | null;
  lines: Lines[];
  triangles: Triangles[];
  texts: Text[];
  models: Model[];
  points: Points[];
  grids: Grid[];
  pictures: Picture[];
}

export interface Drawing {
  groups: Group[];
  /** What was left out and why. */
  problems: string[];
}

/** Whether `buffer` holds a drawing rather than a frame, cloud or picture. */
export function isDrawing(buffer: ArrayBuffer): boolean {
  return (
    buffer.byteLength >= 4 && new DataView(buffer).getUint32(0, true) === MAGIC
  );
}

const utf8 = new TextDecoder();

/** Reads fields one after another, refusing to run past the end. */
class Cursor {
  readonly buffer: ArrayBuffer;
  readonly view: DataView;
  readonly end: number;
  at: number;

  constructor(buffer: ArrayBuffer, at: number, end: number) {
    this.buffer = buffer;
    this.view = new DataView(buffer);
    this.at = at;
    this.end = end;
  }

  need(bytes: number): number {
    if (bytes < 0 || this.at + bytes > this.end) {
      throw new Error(`scene drawing ends inside a field at byte ${this.at}`);
    }
    const at = this.at;
    this.at += bytes;
    return at;
  }

  u32(): number {
    return this.view.getUint32(this.need(4), true);
  }

  f32(): number {
    return this.view.getFloat32(this.need(4), true);
  }

  f64(): number {
    return this.view.getFloat64(this.need(8), true);
  }

  i64(): bigint {
    return this.view.getBigInt64(this.need(8), true);
  }

  floats(count: number): Float32Array {
    return new Float32Array(this.buffer, this.need(count * 4), count);
  }

  bytes(count: number): Uint8Array {
    const at = this.need(count);
    this.pad();
    return new Uint8Array(this.buffer, at, count);
  }

  pad(): void {
    this.at = Math.min(this.end, (this.at + 3) & ~3);
  }

  string(): string {
    return utf8.decode(this.bytes(this.u32()));
  }

  vec3(): [number, number, number] {
    return [this.f32(), this.f32(), this.f32()];
  }

  vec4(): [number, number, number, number] {
    return [this.f32(), this.f32(), this.f32(), this.f32()];
  }

  rgba(): [number, number, number, number] {
    const at = this.need(4);
    const b = new Uint8Array(this.buffer, at, 4);
    return [b[0], b[1], b[2], b[3]];
  }
}

function instances(c: Cursor): Instances {
  const count = c.u32();
  const at = c.need(count * INSTANCE_BYTES);
  return {
    count,
    floats: new Float32Array(c.buffer, at, count * INSTANCE_FLOATS.stride),
    bytes: new Uint8Array(c.buffer, at, count * INSTANCE_BYTES),
  };
}

function vertexColours(c: Cursor, n: number, perVertex: boolean): Uint8Array {
  return c.bytes(perVertex ? n * 4 : 4);
}

function lines(c: Cursor): Lines {
  const kinds: LineKind[] = ["strip", "loop", "list"];
  const kind = kinds[c.u32()] ?? "strip";
  const owner = c.u32();
  const width = c.f32();
  const flags = c.u32();
  const n = c.u32();
  const positions = c.floats(n * 3);
  const perVertexColours = (flags & 2) !== 0;
  return {
    kind,
    owner,
    width,
    scaleInvariant: (flags & 1) !== 0,
    positions,
    colours: vertexColours(c, n, perVertexColours),
    perVertexColours,
  };
}

function triangles(c: Cursor): Triangles {
  const owner = c.u32();
  const perVertexColours = (c.u32() & 2) !== 0;
  const n = c.u32();
  const positions = c.floats(n * 3);
  return {
    owner,
    positions,
    colours: vertexColours(c, n, perVertexColours),
    perVertexColours,
  };
}

function texts(c: Cursor): Text[] {
  const out: Text[] = [];
  for (let i = c.u32(); i > 0; i--) {
    const position = c.vec3();
    const orientation = c.vec4();
    const size = c.f32();
    const colour = c.rgba();
    const owner = c.u32();
    const flags = c.u32();
    out.push({
      owner,
      position,
      orientation,
      size,
      colour,
      billboard: (flags & 1) !== 0,
      scaleInvariant: (flags & 2) !== 0,
      text: c.string(),
    });
  }
  return out;
}

function models(c: Cursor): Model[] {
  const out: Model[] = [];
  for (let i = c.u32(); i > 0; i--) {
    const position = c.vec3();
    const orientation = c.vec4();
    const scale = c.vec3();
    const colour = c.rgba();
    const owner = c.u32();
    const ownColours = (c.u32() & 1) !== 0;
    const url = c.string();
    const mediaType = c.string();
    out.push({
      owner,
      position,
      orientation,
      scale,
      colour,
      ownColours,
      url,
      mediaType,
      data: c.bytes(c.u32()),
    });
  }
  return out;
}

function points(c: Cursor): Points {
  const owner = c.u32();
  const count = c.u32();
  const of = c.u32();
  const notFinite = c.u32();
  const voxelM = c.f32();
  const size = c.f32();
  const kind = c.u32();
  const min = c.f32();
  const max = c.f32();
  const colourField = c.string();
  const fields: PointField[] = [];
  for (let i = c.u32(); i > 0; i--) {
    fields.push({ name: c.string(), numericType: c.u32() });
  }
  const positions = c.floats(count * 3);
  return {
    owner,
    count,
    of,
    notFinite,
    voxelM,
    size,
    positions,
    values: kind === 1 ? c.floats(count) : null,
    min,
    max,
    rgba: kind === 2 ? c.bytes(count * 4) : null,
    colourField,
    fields,
  };
}

function grid(c: Cursor): Grid {
  const owner = c.u32();
  const columns = c.u32();
  const rows = c.u32();
  const x = c.u32();
  const y = c.u32();
  const width = c.u32();
  const height = c.u32();
  const cellSize: [number, number] = [c.f32(), c.f32()];
  const format = c.u32();
  const min = c.f32();
  const max = c.f32();
  const colourField = c.string();
  const cellCount = width * height;
  let cells: GridCells;
  switch (format) {
    case 1: {
      const palette = c.bytes(256 * 4);
      cells = { format: "occupancy", palette, values: c.bytes(cellCount) };
      break;
    }
    case 2:
      cells = { format: "values", values: c.floats(cellCount), min, max };
      break;
    case 3:
      cells = { format: "rgba", rgba: c.bytes(cellCount * 4) };
      break;
    default:
      cells = { format: "flat" };
  }
  return {
    owner,
    columns,
    rows,
    x,
    y,
    width,
    height,
    cellSize,
    colourField,
    cells,
  };
}

function picture(c: Cursor): Picture {
  const owner = c.u32();
  const width = c.u32();
  const height = c.u32();
  const columns = c.u32();
  const rows = c.u32();
  const tint = c.bytes(4);
  const positions = c.floats((columns + 1) * (rows + 1) * 3);
  const pixels = c.bytes(width * height * 4);
  return { owner, width, height, columns, rows, tint, positions, pixels };
}

function group(c: Cursor): Group {
  const frameId = c.string();
  const stampSec = c.i64();
  const stampNsec = c.u32();
  const frameLocked = (c.u32() & 1) !== 0;
  const pose: Group["pose"] = [
    c.f64(),
    c.f64(),
    c.f64(),
    c.f64(),
    c.f64(),
    c.f64(),
    c.f64(),
  ];
  const owners: string[] = [];
  for (let i = c.u32(); i > 0; i--) owners.push(c.string());
  const out: Group = {
    frameId,
    stampSec,
    stampNsec,
    frameLocked,
    pose,
    owners,
    cubes: null,
    spheres: null,
    cylinders: null,
    lines: [],
    triangles: [],
    texts: [],
    models: [],
    points: [],
    grids: [],
    pictures: [],
  };
  for (let i = c.u32(); i > 0; i--) {
    const tag = c.u32();
    const length = c.u32();
    const end = c.need(length) + length;
    const body = new Cursor(c.buffer, end - length, end);
    switch (tag) {
      case CUBES:
        out.cubes = instances(body);
        break;
      case SPHERES:
        out.spheres = instances(body);
        break;
      case CYLINDERS:
        out.cylinders = instances(body);
        break;
      case LINES:
        out.lines.push(lines(body));
        break;
      case TRIANGLES:
        out.triangles.push(triangles(body));
        break;
      case TEXTS:
        out.texts.push(...texts(body));
        break;
      case MODELS:
        out.models.push(...models(body));
        break;
      case POINTS:
        out.points.push(points(body));
        break;
      case GRID:
        out.grids.push(grid(body));
        break;
      case PICTURE:
        out.pictures.push(picture(body));
        break;
      // A section this reader does not know is skipped by its length.
    }
  }
  return out;
}

/**
 * Reads a drawing that starts `offset` bytes into `buffer` (a multiple of four, so the
 * views stay aligned) and runs to its end. Throws when it is not one, or ends inside a
 * field.
 */
export function decodeDrawing(buffer: ArrayBuffer, offset = 0): Drawing {
  if (offset % 4 !== 0) {
    throw new Error(`a scene drawing must start on four bytes, not ${offset}`);
  }
  const c = new Cursor(buffer, offset, buffer.byteLength);
  const magic = c.u32();
  if (magic !== MAGIC) {
    throw new Error(`not a scene drawing: magic 0x${magic.toString(16)}`);
  }
  const version = c.u32();
  if (version !== SCENE_DATA_VERSION) {
    throw new Error(
      `scene drawing version ${version}, but this reader reads ${SCENE_DATA_VERSION}`,
    );
  }
  const groupCount = c.u32();
  const problemCount = c.u32();
  const problems: string[] = [];
  for (let i = 0; i < problemCount; i++) problems.push(c.string());
  const groups: Group[] = [];
  for (let i = 0; i < groupCount; i++) groups.push(group(c));
  return { groups, problems };
}
