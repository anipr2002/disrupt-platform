/**
 * Rules for drawing a camera's point cloud in the scene: how many points to ask for,
 * colour by height when the cloud has none of its own, the line that says what is
 * shown, and when to ask. Kept free of three.js and the page so they can be tested;
 * `components/scene/layers/point-clouds.ts` only draws.
 */

import { clockTime } from "@/components/trace-panel/axis";
import { pictureLag } from "@/lib/workbench/camera";
import type { Moment } from "./moment";

const MILLISECOND = 1e6;

/** The most points the engine sends any view (`disrupt_engine::cloud::MOST_POINTS`). */
export const MOST_POINTS = 1_000_000;

/**
 * How many pixels of the view each point of a cloud has: a point is drawn two pixels
 * wide, so one for every 2 × 2 pixels already fills the view. Each byte of a cloud
 * costs the page as it arrives, whether drawn or not; a point a pixel cost the Scene's
 * page a quarter of its frames with three cameras (see `learnings.md`, 2026-11-20).
 */
export const PIXELS_PER_POINT = 4;

/**
 * The points each camera's cloud may have in a view `pixels` across in all, shared
 * between `cameras`: one for every `PIXELS_PER_POINT` pixels of the view, so the
 * engine thins the rest away before it crosses the link.
 */
export function cloudBudget(pixels: number, cameras: number): number {
  const each = Math.floor(pixels / PIXELS_PER_POINT / Math.max(cameras, 1));
  return Math.min(Math.max(each, 1), MOST_POINTS);
}

/**
 * Writes a colour for each of the first `count` points into `into`, three bytes each:
 * `low` at the lowest point in the world and `high` at the highest, by height after
 * `matrix` (column-major, as three.js keeps it) places them. For a cloud with no
 * colours of its own.
 */
export function colourByHeight(
  positions: Float32Array,
  count: number,
  matrix: ArrayLike<number>,
  into: Uint8Array,
  low: readonly [number, number, number],
  high: readonly [number, number, number],
): void {
  // Height in the world is the third row of the placement applied to the point.
  const zOf = (i: number) =>
    matrix[2] * positions[i * 3] +
    matrix[6] * positions[i * 3 + 1] +
    matrix[10] * positions[i * 3 + 2] +
    matrix[14];
  let lowest = Number.POSITIVE_INFINITY;
  let highest = Number.NEGATIVE_INFINITY;
  for (let i = 0; i < count; i++) {
    const z = zOf(i);
    if (z < lowest) lowest = z;
    if (z > highest) highest = z;
  }
  const span = highest - lowest;
  for (let i = 0; i < count; i++) {
    const share = span > 0 ? (zOf(i) - lowest) / span : 1;
    for (let c = 0; c < 3; c++) {
      into[i * 3 + c] = Math.round(low[c] + (high[c] - low[c]) * share);
    }
  }
}

/**
 * Writes the first `count` colours of `srgb`, three bytes each as a camera sends
 * them, into `into` as linear light, which three.js takes vertex colours to be. Sixteen
 * bits keep the dark shades that eight would merge.
 */
export function linearColours(
  srgb: Uint8Array,
  count: number,
  into: Uint16Array,
): void {
  const length = count * 3;
  for (let i = 0; i < length; i++) into[i] = TO_LINEAR[srgb[i]];
}

/** Each sRGB byte as linear light in sixteen bits, by the sRGB standard's curve. */
const TO_LINEAR = Uint16Array.from({ length: 256 }, (_, byte) => {
  const v = byte / 255;
  const linear = v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  return Math.round(linear * 65535);
});

/** What a cloud shown says under the scene. */
export interface CloudLine {
  /** Points shown, grouped in thousands. */
  shown: string;
  /** Points the cloud had, or null when none was left out. */
  of: string | null;
  /** When it was taken, as a time of day to the millisecond. */
  time: string;
  /** How long before the moment shown it was taken, when that might mislead. */
  lag: string | null;
}

export function cloudLine(
  cloud: { count: number; of: number; tNs: bigint },
  moment: Moment,
): CloudLine {
  const offsetNs = -new Date().getTimezoneOffset() * 60e9;
  return {
    shown: cloud.count.toLocaleString("en-US"),
    of: cloud.of > cloud.count ? cloud.of.toLocaleString("en-US") : null,
    time: clockTime(cloud.tNs, MILLISECOND, offsetNs),
    lag:
      moment.live || moment.tNs === null
        ? null
        : pictureLag(moment.tNs, cloud.tNs),
  };
}

/** A cloud to ask for: a new one when `atNs` is null, else the one taken by then. */
export interface Ask {
  atNs: bigint | null;
}

/**
 * A camera's cloud is asked for at most once in this many milliseconds, live or played
 * back: ten times a second. A fake camera answers 27 times a second, and three of them
 * sent the Scene's page some 23 million points a second to copy and upload, which cost
 * a third of its frames (see `learnings.md`, 2026-11-20). A moment past that keeps
 * moving, played or scrubbed, would otherwise ask as fast as the engine answers.
 */
export const ASK_EVERY_MS = 100;

/**
 * When to ask for a camera's cloud. One request is in flight at a time, and none is
 * asked sooner than `ASK_EVERY_MS` after the last of its kind, so clouds never queue:
 * while the scene is live a new cloud is asked for as each arrives; otherwise the cloud
 * at the moment shown, and only the latest moment that came while a request was in
 * flight or the pace held it. Live clouds do not hold back a moment past, so going
 * back in time shows that moment's cloud at once.
 */
export class CloudAsking {
  /** The moment shown while a request was in flight, to ask for once it is answered. */
  wanted: Moment | null = null;
  private asking = false;
  /** The moment of the last cloud asked for while not live, not to ask for twice. */
  private askedNs: bigint | null = null;
  /** When the last live cloud was asked for, in milliseconds of `now`. */
  private liveAt = Number.NEGATIVE_INFINITY;
  /** When the last cloud of a moment past was asked for, in milliseconds of `now`. */
  private pastAt = Number.NEGATIVE_INFINITY;

  /**
   * How long until the cloud for `moment` may be asked for, at `now`; 0 when it may
   * be now, or when there is nothing new to ask for.
   */
  waitMs(moment: Moment, now: number): number {
    if (!moment.live && (moment.tNs === null || moment.tNs === this.askedNs))
      return 0;
    const last = moment.live ? this.liveAt : this.pastAt;
    return Math.max(0, last + ASK_EVERY_MS - now);
  }

  next(moment: Moment, now = performance.now()): Ask | null {
    if (this.asking) {
      this.wanted = moment;
      return null;
    }
    this.wanted = null;
    if (moment.live) {
      this.askedNs = null;
      if (this.waitMs(moment, now) > 0) return null;
      this.liveAt = now;
      this.asking = true;
      return { atNs: null };
    }
    if (moment.tNs === null || moment.tNs === this.askedNs) return null;
    if (this.waitMs(moment, now) > 0) return null;
    this.askedNs = moment.tNs;
    this.pastAt = now;
    this.asking = true;
    return { atNs: moment.tNs };
  }

  /** The cloud asked for arrived. */
  arrived(): void {
    this.asking = false;
  }

  /** The cloud asked for could not be had, so the same moment may be asked for again. */
  failed(): void {
    this.asking = false;
    this.askedNs = null;
  }
}
