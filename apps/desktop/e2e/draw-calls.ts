import { request as httpRequest } from "node:http";

/**
 * Draw calls written out as protobuf, as Viam's visualizer client sends them, for the
 * tests and benchmarks that draw without building the Go program
 * (`draw-program.ts`). Only the few messages they need are written here.
 */

function varint(n: number): number[] {
  const out: number[] = [];
  let rest = n;
  while (rest >= 0x80) {
    out.push((rest & 0x7f) | 0x80);
    rest = Math.floor(rest / 128);
  }
  out.push(rest);
  return out;
}

/** Field `number` holding `bytes`, length-delimited. */
function field(number: number, bytes: Uint8Array | number[]): number[] {
  return [(number << 3) | 2, ...varint(bytes.length), ...bytes];
}

/** Field `number` holding the double `value`. */
function double(number: number, value: number): number[] {
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setFloat64(0, value, true);
  return [(number << 3) | 1, ...bytes];
}

const text = (words: string) => new TextEncoder().encode(words);

/** `PoseInFrame { reference_frame: parent, pose: Pose { x, y, z } }`. */
function placedAt(parent: string, x: number, y: number, z: number): number[] {
  return [
    ...field(1, text(parent)),
    ...field(2, [...double(1, x), ...double(2, y), ...double(3, z)]),
  ];
}

/** Where a marker is and, if given, the box it carries, in millimetres. */
export interface MarkerAt {
  x: number;
  y?: number;
  z?: number;
  parent?: string;
  box?: [number, number, number];
}

/**
 * `AddEntityRequest` of a frame called `name`, with id `[id; 16]`, at `at.x`, `at.y`,
 * `at.z` in `at.parent` (the world when not given), carrying a box when `at.box` is
 * given. A number alone is a frame `at` millimetres along the world's x.
 */
export function marker(
  name: string,
  id: number,
  at: number | MarkerAt,
): Uint8Array {
  const where = typeof at === "number" ? { x: at } : at;
  const box = where.box
    ? field(
        3,
        field(
          3,
          field(1, [
            ...double(1, where.box[0]),
            ...double(2, where.box[1]),
            ...double(3, where.box[2]),
          ]),
        ),
      )
    : [];
  const transform = [
    ...field(1, text(name)),
    ...field(
      2,
      placedAt(where.parent ?? "world", where.x, where.y ?? 0, where.z ?? 0),
    ),
    ...box,
    ...field(4, new Array(16).fill(id)),
  ];
  return new Uint8Array(field(1, transform));
}

/**
 * `AddEntityRequest` of a drawing called `name`, with id `[id; 16]`, of `count` points
 * in a row along x from (300, 300, 100) mm, 50 mm apart, or in a square sheet
 * `sheet` millimetres across when it is given.
 */
export function dots(
  name: string,
  id: number,
  count: number,
  sheet?: number,
): Uint8Array {
  const positions = new Uint8Array(count * 12);
  const view = new DataView(positions.buffer);
  const side = Math.ceil(Math.sqrt(count));
  for (let i = 0; i < count; i++) {
    const [x, y] =
      sheet === undefined
        ? [300 + i * 50, 300]
        : [
            -sheet / 2 + ((i % side) * sheet) / side,
            -sheet / 2 + (Math.floor(i / side) * sheet) / side,
          ];
    view.setFloat32(i * 12, x, true);
    view.setFloat32(i * 12 + 4, y, true);
    view.setFloat32(i * 12 + 8, 100, true);
  }
  const drawing = [
    ...field(1, text(name)),
    ...field(3, field(5, field(1, positions))),
    ...field(4, new Array(16).fill(id)),
  ];
  return new Uint8Array(field(2, drawing));
}

/** `RemoveEntityRequest { uuid: [id; 16] }`. */
export const removal = (id: number) =>
  new Uint8Array(field(1, new Array(16).fill(id)));

/** Sends a draw call to `port` as a program on this computer does, and checks it was taken. */
export function draw(
  port: number,
  method: string,
  body: Uint8Array,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const call = httpRequest(
      {
        host: "127.0.0.1",
        port,
        method: "POST",
        path: `/draw.v1.DrawService/${method}`,
        headers: {
          Host: `localhost:${port}`,
          "Content-Type": "application/proto",
          "Content-Length": body.length,
        },
      },
      (answer) => {
        answer.resume();
        answer.on("end", () =>
          answer.statusCode === 200
            ? resolve()
            : reject(new Error(`${method} answered ${answer.statusCode}`)),
        );
      },
    );
    call.on("error", reject);
    call.end(body);
  });
}
