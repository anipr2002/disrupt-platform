/**
 * Reader of the 3D processor's answer (`crates/live/src/processor/three_d.rs`): JSON
 * saying what is drawn and what is missing, every frame's place in the fixed frame,
 * every group's place, and the geometry of the sections that changed since the panel's
 * last answer. Change both together, and the magic with the layout.
 *
 * ```text
 *      0  4  magic        "D3D2"
 *      4  4  JSON length  n
 *      8  n  JSON         UTF-8, zeros to four
 *         4  frames       m
 *            poses        f32 × 7m: x y z, qx qy qz qw; x is NaN for no place
 *         4  groups       g, every section's groups in order
 *            poses        f32 × 7g, x NaN for no place
 *            drawing      the rest, as `lib/scene-data/drawing.ts` reads it: the groups
 *                         of the sections sent, in order
 * ```
 */

import { type Drawing, decodeDrawing } from "@/lib/scene-data/drawing";

const MAGIC = 0x32443344; // "D3D2"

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

/** One section of the drawing: a topic's groups, or the robot's links as `urdf`. */
export interface Section {
  topic: string;
  /** Changes whenever its geometry does; sent back as what the panel holds. */
  version: string;
  /** Whether its geometry is in this answer's drawing. */
  sent: boolean;
  /** How many groups it has, in the group poses and, when sent, in the drawing. */
  groups: number;
}

export interface Head {
  seq: string;
  fixedFrame: string | null;
  displayFrame: string | null;
  /**
   * True when no transform names any frame and none was chosen, so everything is drawn
   * in the frame of the first message drawn, as Foxglove falls back. Absent from an
   * older engine's answer.
   */
  noTransforms?: boolean;
  /** The view frame in the fixed frame, x y z qx qy qz qw; null when it does not move. */
  view: [number, number, number, number, number, number, number] | null;
  /** The frame list, when it changed since the panel's; null when the panel's is current. */
  frames: FrameEntry[] | null;
  /** Names the frame list, to say which one the panel holds. */
  framesKey: string;
  sections: Section[];
  topics: TopicStatus[];
  missing: Missing[];
  robot: RobotStatus | null;
  transforms: { topic: string; count: number; last: string }[];
}

export interface ThreeDAnswer {
  head: Head;
  /** Seven floats a frame, in the order of the frame list. */
  framePoses: Float32Array;
  /** Seven floats a group, every section's in order. */
  groupPoses: Float32Array;
  /** The groups of the sections sent, in order. */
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
  const poses = (): Float32Array => {
    const count = view.getUint32(at, true);
    at += 4;
    if (at + count * 28 > buffer.byteLength) {
      throw new Error("the 3D processor's answer ends inside its poses");
    }
    const out = new Float32Array(buffer, at, count * 7);
    at += count * 28;
    return out;
  };
  const framePoses = poses();
  const groupPoses = poses();
  return { head, framePoses, groupPoses, drawing: decodeDrawing(buffer, at) };
}
