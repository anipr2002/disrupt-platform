/**
 * Exporting a range to video: which moments become frames, the sizes and rates offered,
 * where the file is suggested to go, and how a frame travels to the engine
 * (`crates/datalink/src/video_export.rs` reads it). No React and no canvas here.
 */

import { exportPath } from "../timeline/export";
import type { RangeNs } from "../timeline/range";

/** The files a video is written as. */
export type VideoFormat = "mp4" | "gif";

const SECOND = 1_000_000_000n;

/**
 * How many frames a range has at `fps`: one at its start and one every `1 / fps` s
 * after, up to and including its end.
 */
export function frameCount(range: RangeNs, fps: number): number {
  const length = range.toNs - range.fromNs;
  if (length < 0n || fps <= 0) return 0;
  return Number((length * BigInt(fps)) / SECOND) + 1;
}

/** The moment frame `n` shows: `n / fps` s after the range's start, to the nanosecond. */
export function frameAt(range: RangeNs, n: number, fps: number): bigint {
  const fpsBig = BigInt(fps);
  // Rounded to the nearest nanosecond.
  return range.fromNs + (BigInt(n) * SECOND * 2n + fpsBig) / (2n * fpsBig);
}

/** Frames a second offered for each format, and the one chosen first. */
export const RATES: Record<VideoFormat, { offered: number[]; chosen: number }> =
  {
    mp4: { offered: [24, 30, 60], chosen: 30 },
    // Browsers slow a GIF faster than 50 to 10 a second; 15 keeps files small.
    gif: { offered: [10, 15, 24, 30], chosen: 15 },
  };

/** The most pixels a frame may have: 16 MiB of RGBA, the WebSocket's largest frame. */
export const MOST_PIXELS = (16 * 1024 * 1024) / 4;
/** The largest side OpenH264 encodes. */
const MOST_SIDE = 3840;

/** A size a video can be made at. */
export interface VideoSize {
  id: string;
  /** What it is called in the popover: `As shown`, `720p`. */
  label: string;
  width: number;
  height: number;
}

const even = (n: number) => Math.max(16, Math.round(n / 2) * 2);

/** `width` × `height` scaled to `height` `to`, keeping the shape, both even. */
function scaledTo(width: number, height: number, to: number) {
  return { width: even((width * to) / height), height: even(to) };
}

/**
 * The sizes offered for a dashboard shown `width` × `height` CSS pixels: as shown, and
 * scaled to the usual heights for MP4 or to smaller widths for GIF, which grows fast
 * with its size. Every size keeps the dashboard's shape and is even, as H.264's 4:2:0
 * needs; none is over the most a frame may be.
 */
export function sizesFor(
  width: number,
  height: number,
  format: VideoFormat,
): VideoSize[] {
  if (width < 1 || height < 1) return [];
  const shown = { width: even(width), height: even(height) };
  const sizes: VideoSize[] = [];
  const fits = (s: { width: number; height: number }) =>
    s.width * s.height <= MOST_PIXELS &&
    Math.max(s.width, s.height) <= MOST_SIDE;
  if (format === "mp4") {
    sizes.push({ id: "shown", label: "As shown", ...shown });
    for (const to of [720, 1080, 1440]) {
      const size = scaledTo(width, height, to);
      if (fits(size) && size.height !== shown.height)
        sizes.push({ id: `${to}p`, label: `${to}p`, ...size });
    }
  } else {
    for (const to of [480, 640, 800]) {
      if (to >= width) continue;
      const size = {
        width: even(to),
        height: even((height * to) / width),
      };
      sizes.push({ id: `w${to}`, label: `${to} wide`, ...size });
    }
    sizes.push({ id: "shown", label: "As shown", ...shown });
  }
  return sizes.filter(fits);
}

/** The size chosen first: 1080p or as shown for MP4, 640 wide or less for GIF. */
export function firstSize(sizes: readonly VideoSize[], format: VideoFormat) {
  const want = format === "mp4" ? "1080p" : "w640";
  return (
    sizes.find((s) => s.id === want) ??
    (format === "mp4" ? sizes[0] : sizes[sizes.length - 1]) ??
    null
  );
}

/**
 * Where the video of `range` of the recording at `paths` is suggested to go: beside the
 * first file, named as an export of the range is (`run-12.500-20.000.mp4`).
 */
export function videoPath(
  paths: readonly string[],
  range: RangeNs,
  startNs: bigint,
  format: VideoFormat,
): string {
  return exportPath(paths, range, startNs).replace(/\.mcap$/, `.${format}`);
}

/** The same path with the extension of `format`, as the format is switched. */
export function withFormat(path: string, format: VideoFormat): string {
  return /\.(mp4|gif)$/i.test(path)
    ? path.replace(/\.(mp4|gif)$/i, `.${format}`)
    : path;
}

/** The first four bytes of a frame: `DVF1`. */
export const FRAME_MAGIC = 0x31465644;

/** A frame as it travels: `DVF1`, the request's id, the frame's index, then its pixels. */
export function frameMessage(
  id: number,
  index: number,
  pixels: Uint8ClampedArray | Uint8Array,
): ArrayBuffer {
  const out = new ArrayBuffer(12 + pixels.byteLength);
  const view = new DataView(out);
  view.setUint32(0, FRAME_MAGIC, true);
  view.setUint32(4, id, true);
  view.setUint32(8, index, true);
  new Uint8Array(out, 12).set(pixels);
  return out;
}

/** How long, in seconds, a video of `frames` at `fps` plays. */
export function playsFor(frames: number, fps: number): number {
  return fps > 0 ? frames / fps : 0;
}
