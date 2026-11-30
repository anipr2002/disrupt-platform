/**
 * Image's settings as Foxglove writes them, the question its processor is asked, and the
 * picture it answers with, read from bytes. Free of React and the canvas.
 */

import type { Topic } from "../context";
import { VIDEO_SCHEMAS } from "./video";

/** Foxglove's Image panel settings for the picture, under `imageMode`. */
export interface ImageMode {
  imageTopic?: string;
  /** Kept as written; calibration is not drawn yet. */
  calibrationTopic?: string;
  /** For pictures of one channel: `gradient` or `colormap`. */
  colorMode?: string;
  /** `turbo` or `rainbow`. */
  colorMap?: string;
  /** Two colours, `#rrggbb` or `#rrggbbaa`, from the lowest value to the highest. */
  gradient?: [string, string];
  /** The value given the first colour; 0 when left out. */
  minValue?: number;
  /** The value given the last colour; Foxglove's default for the encoding when left out. */
  maxValue?: number;
  flipHorizontal?: boolean;
  flipVertical?: boolean;
  /** Degrees clockwise: 0, 90, 180 or 270. */
  rotation?: number;
}

/** Foxglove's Image settings. Its 3D settings, which a layout carries, are kept as written. */
export interface ImageConfig {
  imageMode: ImageMode;
  /** The topic, as Foxglove's older Image panel wrote it. */
  cameraTopic?: string;
  /** Whether a picture shown larger than it is is smoothed; true when left out. */
  smooth?: boolean;
}

export const DEFAULT_IMAGE: ImageConfig = { imageMode: {}, smooth: true };

/** The schemas of the pictures Image shows. */
export const IMAGE_SCHEMAS: readonly string[] = [
  "sensor_msgs/Image",
  "sensor_msgs/msg/Image",
  "sensor_msgs/CompressedImage",
  "sensor_msgs/msg/CompressedImage",
  "foxglove.RawImage",
  "foxglove.CompressedImage",
  "foxglove_msgs/RawImage",
  "foxglove_msgs/msg/RawImage",
  "foxglove_msgs/CompressedImage",
  "foxglove_msgs/msg/CompressedImage",
];

/** The schemas Image shows: pictures and compressed video. */
export const PICTURE_SCHEMAS: readonly string[] = [
  ...IMAGE_SCHEMAS,
  ...VIDEO_SCHEMAS,
];

/** The source's topics of pictures and video, by name. */
export function pictureTopics(topics: readonly Topic[]): Topic[] {
  return topics.filter((topic) => PICTURE_SCHEMAS.includes(topic.schemaName));
}

/** The topic shown. */
export function topicOf(config: ImageConfig): string {
  const topic = config.imageMode?.imageTopic ?? config.cameraTopic ?? "";
  return typeof topic === "string" ? topic.trim() : "";
}

/** The rotation, in degrees clockwise, as one of the four Foxglove allows. */
export function rotationOf(config: ImageConfig): 0 | 90 | 180 | 270 {
  const r = Number(config.imageMode?.rotation ?? 0);
  return r === 90 || r === 180 || r === 270 ? r : 0;
}

/** How the values of a picture of one channel become colours, as the processor reads it. */
export function colorsOf(mode: ImageMode): Record<string, unknown> {
  const colors: Record<string, unknown> = {
    mode: mode.colorMode === "colormap" ? "colormap" : "gradient",
  };
  if (mode.colorMap === "rainbow" || mode.colorMap === "turbo")
    colors.map = mode.colorMap;
  if (
    Array.isArray(mode.gradient) &&
    mode.gradient.length === 2 &&
    mode.gradient.every((c) => typeof c === "string")
  )
    colors.gradient = mode.gradient;
  if (typeof mode.minValue === "number" && Number.isFinite(mode.minValue))
    colors.min = mode.minValue;
  if (typeof mode.maxValue === "number" && Number.isFinite(mode.maxValue))
    colors.max = mode.maxValue;
  return colors;
}

/** A picture as Image's processor sends it (`crates/live/src/processor/image.rs`). */
export interface Picture {
  seq: bigint;
  logTimeNs: bigint;
  /** The pixels sent. */
  width: number;
  height: number;
  /** The picture's own size. */
  fullWidth: number;
  fullHeight: number;
  /** The message's size in bytes. */
  bytes: number;
  /** Rows of red, green, blue and alpha: a view onto the bytes received. */
  pixels: Uint8ClampedArray<ArrayBuffer>;
}

const MAGIC = 0x314d4944; // "DIM1"
const HEADER_LEN = 40;

/** The picture in `buffer`, or null when it is not one. */
export function readPicture(buffer: ArrayBuffer): Picture | null {
  if (buffer.byteLength < HEADER_LEN) return null;
  const view = new DataView(buffer);
  if (view.getUint32(0, true) !== MAGIC) return null;
  const width = view.getUint32(20, true);
  const height = view.getUint32(24, true);
  const length = width * height * 4;
  if (buffer.byteLength < HEADER_LEN + length) return null;
  return {
    seq: view.getBigUint64(4, true),
    logTimeNs: view.getBigUint64(12, true),
    width,
    height,
    fullWidth: view.getUint32(28, true),
    fullHeight: view.getUint32(32, true),
    bytes: view.getUint32(36, true),
    pixels: new Uint8ClampedArray(buffer, HEADER_LEN, length),
  };
}

/**
 * Where the picture goes in a panel `width × height` CSS pixels, turned by `rotation`:
 * the box to ask for (before turning, in CSS pixels), and the picture's size in it,
 * fitted with its shape kept.
 */
export function placement(
  width: number,
  height: number,
  rotation: number,
  fullWidth: number,
  fullHeight: number,
): {
  boxWidth: number;
  boxHeight: number;
  shownWidth: number;
  shownHeight: number;
} {
  const turned = rotation === 90 || rotation === 270;
  const boxWidth = turned ? height : width;
  const boxHeight = turned ? width : height;
  if (fullWidth <= 0 || fullHeight <= 0)
    return { boxWidth, boxHeight, shownWidth: 0, shownHeight: 0 };
  const scale = Math.min(boxWidth / fullWidth, boxHeight / fullHeight);
  return {
    boxWidth,
    boxHeight,
    shownWidth: fullWidth * scale,
    shownHeight: fullHeight * scale,
  };
}
