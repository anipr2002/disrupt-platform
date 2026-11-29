/**
 * Reader of the 3D processor's answer (`crates/live/src/processor/three_d.rs`): JSON
 * saying what is drawn and what is missing, every frame's place in the fixed frame, and
 * the drawing, each group already placed there. Change both together, and the magic
 * with the layout.
 *
 * ```text
 *      0  4  magic        "D3D1"
 *      4  4  JSON length  n
 *      8  n  JSON         UTF-8, zeros to four
 *         4  frames       m
 *            poses        f32 × 7m: x y z, qx qy qz qw; x is NaN for no place
 *            drawing      the rest, as `lib/scene-data/drawing.ts` reads it
 * ```
 */

import { type Drawing, decodeDrawing } from "@/lib/scene-data/drawing";

const MAGIC = 0x31443344; // "D3D1"

export interface FrameEntry {
  name: string;
  parent: string | null;
  depth: number;
}

export interface TopicStatus {
  topic: string;
  schema: string | null;
  kind: string | null;
  messages: number;
  /** Points drawn, of how many there were. */
  points: number;
  of: number;
  /** The cloud's fields, to colour by. */
  fields: { name: string; type: number }[];
  problems: string[];
}

export interface Missing {
  topic: string | null;
  frame: string;
  why: string;
}

export interface RobotStatus {
  name: string | null;
  source: string;
  url: string | null;
  links?: number;
  joints?: number;
  warnings?: string[];
  problem: string | null;
}

export interface Head {
  seq: string;
  fixedFrame: string | null;
  displayFrame: string | null;
  /** The view frame in the fixed frame, x y z qx qy qz qw; null when it does not move. */
  view: [number, number, number, number, number, number, number] | null;
  frames: FrameEntry[];
  /** The topic each group of the drawing came from; `urdf` for the robot's links. */
  groups: string[];
  topics: TopicStatus[];
  missing: Missing[];
  robot: RobotStatus | null;
  transforms: { topic: string; count: number; last: string }[];
}

export interface ThreeDAnswer {
  head: Head;
  /** Seven floats a frame, in the order of `head.frames`. */
  poses: Float32Array;
  drawing: Drawing;
}

const utf8 = new TextDecoder();

/** Reads an answer. Throws when it is not one, or is cut short. */
export function decodeAnswer(buffer: ArrayBuffer): ThreeDAnswer {
  const view = new DataView(buffer);
  if (buffer.byteLength < 12 || view.getUint32(0, true) !== MAGIC) {
    throw new Error("not an answer of the 3D processor");
  }
  const length = view.getUint32(4, true);
  if (8 + length > buffer.byteLength) {
    throw new Error("the 3D processor's answer ends inside its JSON");
  }
  const head = JSON.parse(
    utf8.decode(new Uint8Array(buffer, 8, length)),
  ) as Head;
  let at = (8 + length + 3) & ~3;
  const frames = view.getUint32(at, true);
  at += 4;
  if (at + frames * 28 > buffer.byteLength) {
    throw new Error("the 3D processor's answer ends inside its frames");
  }
  const poses = new Float32Array(buffer, at, frames * 7);
  at += frames * 28;
  return { head, poses, drawing: decodeDrawing(buffer, at) };
}
