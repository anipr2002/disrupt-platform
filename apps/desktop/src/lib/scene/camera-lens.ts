/**
 * What a camera sees, as Viam's camera model describes it: a pinhole with
 * Brown–Conrady distortion. The camera's frame has x right, y down and z out along
 * its axis, in millimetres; pixels have their centres at whole numbers. The same model
 * as `crates/calibration/src/model.rs`, kept free of three.js so the Scene's frustums
 * and what is drawn over a picture can be tested in Node.
 */

import type { Distortion, Intrinsics } from "../datalink/calibration";
import { invert, type Placement, rotate, type Vector } from "./pose";

export const NO_DISTORTION: Distortion = {
  rk1: 0,
  rk2: 0,
  rk3: 0,
  tp1: 0,
  tp2: 0,
};

/** Where the lens bends a point on the plane a millimetre in front of the camera. */
export function distort(d: Distortion, x: number, y: number): [number, number] {
  const r2 = x * x + y * y;
  const radial = 1 + r2 * (d.rk1 + r2 * (d.rk2 + r2 * d.rk3));
  return [
    x * radial + 2 * d.tp1 * x * y + d.tp2 * (r2 + 2 * x * x),
    y * radial + 2 * d.tp2 * x * y + d.tp1 * (r2 + 2 * y * y),
  ];
}

/** The inverse of `distort`, by iterating as OpenCV does. */
export function undistort(
  d: Distortion,
  xd: number,
  yd: number,
): [number, number] {
  let x = xd;
  let y = yd;
  for (let i = 0; i < 30; i++) {
    const r2 = x * x + y * y;
    const radial = 1 + r2 * (d.rk1 + r2 * (d.rk2 + r2 * d.rk3));
    const dx = 2 * d.tp1 * x * y + d.tp2 * (r2 + 2 * x * x);
    const dy = d.tp1 * (r2 + 2 * y * y) + 2 * d.tp2 * x * y;
    x = (xd - dx) / radial;
    y = (yd - dy) / radial;
  }
  return [x, y];
}

/**
 * Where a point in the camera's frame lands in the picture, in pixels; null for a
 * point at or behind the camera.
 */
export function project(
  i: Intrinsics,
  d: Distortion,
  point: Vector,
): [number, number] | null {
  const [x, y, z] = point;
  if (!(z > 0)) return null;
  const [bx, by] = distort(d, x / z, y / z);
  return [i.fx * bx + i.ppx, i.fy * by + i.ppy];
}

/** The direction a pixel looks along, as the point on it at a depth of one. */
export function ray(
  i: Intrinsics,
  d: Distortion,
  u: number,
  v: number,
): Vector {
  const [x, y] = undistort(d, (u - i.ppx) / i.fx, (v - i.ppy) / i.fy);
  return [x, y, 1];
}

/** How far out a camera's view is drawn in the Scene, in millimetres. */
export const FRUSTUM_DEPTH = 300;

/**
 * The edges of what a camera sees, out to `depth` millimetres, in its own frame:
 * from the lens to each corner of the picture, and the picture's outline there, as
 * pairs of points, three numbers each. The corners are traced back through the lens,
 * so a wide lens's view is as wide as it truly is.
 */
export function frustum(
  i: Intrinsics,
  d: Distortion,
  depth = FRUSTUM_DEPTH,
): Float32Array {
  // The picture's outer edges are half a pixel beyond the outermost centres.
  const corners: Vector[] = [
    [-0.5, -0.5],
    [i.width_px - 0.5, -0.5],
    [i.width_px - 0.5, i.height_px - 0.5],
    [-0.5, i.height_px - 0.5],
  ].map(([u, v]) => {
    const [x, y] = ray(i, d, u, v);
    return [x * depth, y * depth, depth];
  });
  const segments: number[] = [];
  for (let k = 0; k < 4; k++) {
    segments.push(0, 0, 0, ...corners[k]);
  }
  for (let k = 0; k < 4; k++) {
    segments.push(...corners[k], ...corners[(k + 1) % 4]);
  }
  return new Float32Array(segments);
}

/** A camera's picture laid over its view: where each corner of a grid is, and its place in the picture. */
export interface PictureGrid {
  /** x, y, z of each corner in the camera's frame, millimetres, row by row from the top. */
  positions: Float32Array;
  /** Where each corner is in the picture, from 0 to 1 across and down from its top left. */
  uvs: Float32Array;
  /** Three corners a triangle, two triangles a cell. */
  indices: Uint16Array;
}

/**
 * The camera's picture spread over its view, `depth` millimetres out: a grid of
 * `columns` by `rows` cells whose corners are traced back through the lens from their
 * pixels, as the view's outline is, so a picture through a bending lens lies where
 * what it shows is, not on a flat rectangle.
 */
export function pictureGrid(
  i: Intrinsics,
  d: Distortion,
  depth = FRUSTUM_DEPTH,
  columns = 16,
  rows = 12,
): PictureGrid {
  const across = columns + 1;
  const positions = new Float32Array(across * (rows + 1) * 3);
  const uvs = new Float32Array(across * (rows + 1) * 2);
  for (let r = 0; r <= rows; r++) {
    for (let c = 0; c <= columns; c++) {
      const s = c / columns;
      const t = r / rows;
      // The picture's outer edges are half a pixel beyond the outermost centres.
      const [x, y] = ray(i, d, s * i.width_px - 0.5, t * i.height_px - 0.5);
      const n = r * across + c;
      positions.set([x * depth, y * depth, depth], n * 3);
      uvs.set([s, t], n * 2);
    }
  }
  const indices = new Uint16Array(columns * rows * 6);
  let k = 0;
  for (let r = 0; r < rows; r++) {
    for (let c = 0; c < columns; c++) {
      const a = r * across + c;
      const b = a + 1;
      const below = a + across;
      indices.set([a, below, b, b, below, below + 1], k);
      k += 6;
    }
  }
  return { positions, uvs, indices };
}

/** Where a point in the world is in the frame of a camera placed at `camera`. */
export function inCamera(camera: Placement, point: Vector): Vector {
  const back = invert(camera);
  const [x, y, z] = rotate(back.rotation, point);
  return [x + back.x, y + back.y, z + back.z];
}

/** A frame's axes in a picture: its origin and the ends of its x, y and z, in pixels. */
export interface AxesSeen {
  origin: [number, number];
  /** Each null when that end is behind the camera. */
  ends: ([number, number] | null)[];
}

/**
 * Where a frame placed at `frame` in the world shows in the picture of a camera
 * placed at `camera`, its axes `length` millimetres long; null when its origin is
 * behind the camera.
 */
export function axesInPicture(
  i: Intrinsics,
  d: Distortion,
  camera: Placement,
  frame: Placement,
  length: number,
): AxesSeen | null {
  const origin = project(i, d, inCamera(camera, [frame.x, frame.y, frame.z]));
  if (!origin) return null;
  const ends = (
    [
      [length, 0, 0],
      [0, length, 0],
      [0, 0, length],
    ] as Vector[]
  ).map((axis) => {
    const [x, y, z] = rotate(frame.rotation, axis);
    return project(
      i,
      d,
      inCamera(camera, [frame.x + x, frame.y + y, frame.z + z]),
    );
  });
  return { origin, ends };
}

/** The line under the World tree naming cameras with a frame but no lens to draw from. */
export function unseenLine(cameras: readonly string[]): string | null {
  if (cameras.length === 0) return null;
  const names = cameras.join(", ");
  return cameras.length === 1
    ? `${names} reports no intrinsics, so what it sees is not drawn.`
    : `${names} report no intrinsics, so what they see is not drawn.`;
}

/** Whether two lists name the same cameras in the same order. */
export function sameNames(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((name, i) => name === b[i]);
}
