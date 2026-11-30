/**
 * Compressed video for the Image panel: which topics carry it, and the frames Video's
 * processor answers with (`crates/live/src/processor/video.rs`), read from bytes. Free
 * of React, the canvas and WebCodecs.
 */

import type { Topic } from "../context";

/** The schemas of compressed video, as Foxglove names them. */
export const VIDEO_SCHEMAS: readonly string[] = [
  "foxglove.CompressedVideo",
  "foxglove_msgs/CompressedVideo",
  "foxglove_msgs/msg/CompressedVideo",
];

/** Whether `topic` carries compressed video. */
export function isVideo(topic: Topic | undefined): boolean {
  return topic !== undefined && VIDEO_SCHEMAS.includes(topic.schemaName);
}

/** One frame as it arrived, with what the processor read of it. */
export interface EncodedFrame {
  seq: bigint;
  logTimeNs: bigint;
  /** The frame's own time, nanoseconds since 1970; its log time when it had none. */
  stampNs: bigint;
  key: boolean;
  /** For a keyframe, the codec string to configure a decoder with; else "". */
  codec: string;
  /** The frame's bytes: a view onto the answer. */
  data: Uint8Array<ArrayBuffer>;
}

/** An answer of frames. */
export interface Frames {
  /** True when the first frame starts over from a keyframe rather than following on. */
  fresh: boolean;
  frames: EncodedFrame[];
}

const MAGIC = 0x31445644; // "DVD1"
const HEAD = 12;
const FRAME_HEAD = 32;

/** The frames in `buffer`, or null when it holds none or is cut short. */
export function readFrames(buffer: ArrayBuffer): Frames | null {
  if (buffer.byteLength < HEAD) return null;
  const view = new DataView(buffer);
  if (view.getUint32(0, true) !== MAGIC) return null;
  const count = view.getUint32(4, true);
  const fresh = view.getUint8(8) === 1;
  const frames: EncodedFrame[] = [];
  const ascii = new TextDecoder("ascii");
  let at = HEAD;
  for (let i = 0; i < count; i++) {
    if (at + FRAME_HEAD > buffer.byteLength) return null;
    const codecLength = view.getUint8(at + 25);
    const length = view.getUint32(at + 28, true);
    const codecAt = at + FRAME_HEAD;
    const dataAt = codecAt + codecLength;
    if (dataAt + length > buffer.byteLength) return null;
    frames.push({
      seq: view.getBigUint64(at, true),
      logTimeNs: view.getBigUint64(at + 8, true),
      stampNs: view.getBigUint64(at + 16, true),
      key: view.getUint8(at + 24) === 1,
      codec: ascii.decode(new Uint8Array(buffer, codecAt, codecLength)),
      data: new Uint8Array(buffer, dataAt, length),
    });
    at = dataAt + length;
  }
  return { fresh, frames };
}

/** The format a codec string names, as a person reads it: `H.264`, `H.265`, `VP9`, `AV1`. */
export function formatName(codec: string): string {
  const prefix = codec.slice(0, 4).toLowerCase();
  if (prefix === "avc1" || prefix === "avc3") return "H.264";
  if (prefix === "hev1" || prefix === "hvc1") return "H.265";
  if (prefix === "vp09") return "VP9";
  if (prefix === "av01") return "AV1";
  return codec;
}
