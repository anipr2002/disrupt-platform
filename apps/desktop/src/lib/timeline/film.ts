/**
 * Filmstrips: the timeline processor's answer of pictures (`DFS1`, written by
 * `crates/live/src/processor/timeline/film.rs`), where along a track its pictures go,
 * and how often they are asked for.
 *
 * Slots are placed on a grid of time, one picture wide, so panning keeps the pictures
 * where they are and only zooming asks for new ones. Questions are paced: one at a time,
 * at most ten a second, never back to back (`docs/learnings.md`, 2026-11-30: a page
 * taking large answers back to back cannot be reached by Playwright).
 */

import type { View } from "./view";

/** A picture of an answer. */
export type FilmPicture =
  | {
      logNs: bigint;
      kind: "pixels";
      width: number;
      height: number;
      /** Rows of red, green, blue and alpha. */
      data: Uint8ClampedArray;
    }
  | {
      logNs: bigint;
      kind: "key";
      /** The codec string for `VideoDecoder.configure`. */
      codec: string;
      /** The keyframe as recorded. */
      data: Uint8Array;
    };

/** An answer: the picture each slot shows (0 for none), and pictures not held before. */
export interface Film {
  slots: bigint[];
  pictures: FilmPicture[];
  /** A video's keyframes are still being found: ask again. */
  finding: boolean;
}

const MAGIC = "DFS1";

/** Reads an answer of pictures; throws on bytes that are not one. */
export function readFilm(buffer: ArrayBuffer): Film {
  const view = new DataView(buffer);
  if (buffer.byteLength < 16) throw new Error(`too short for ${MAGIC}`);
  const magic = String.fromCharCode(...new Uint8Array(buffer, 0, 4).values());
  if (magic !== MAGIC)
    throw new Error(`not ${MAGIC} but ${JSON.stringify(magic)}`);
  const slotCount = view.getUint32(4, true);
  const pictureCount = view.getUint32(8, true);
  const finding = (view.getUint32(12, true) & 1) !== 0;
  let at = 16;
  if (at + slotCount * 8 > buffer.byteLength)
    throw new Error(`${MAGIC} ends inside its slots`);
  const slots: bigint[] = [];
  for (let i = 0; i < slotCount; i++, at += 8)
    slots.push(view.getBigUint64(at, true));
  const pictures: FilmPicture[] = [];
  for (let p = 0; p < pictureCount; p++) {
    if (at + 32 > buffer.byteLength)
      throw new Error(`${MAGIC} ends inside a picture`);
    const logNs = view.getBigUint64(at, true);
    const kind = view.getUint32(at + 8, true);
    const width = view.getUint32(at + 12, true);
    const height = view.getUint32(at + 16, true);
    const codecLength = view.getUint32(at + 20, true);
    const dataLength = view.getUint32(at + 24, true);
    at += 32;
    if (at + codecLength + dataLength > buffer.byteLength)
      throw new Error(`${MAGIC} ends inside a picture's data`);
    const codec = new TextDecoder().decode(
      new Uint8Array(buffer, at, codecLength),
    );
    at += codecLength;
    if (kind === 1)
      pictures.push({
        logNs,
        kind: "pixels",
        width,
        height,
        data: new Uint8ClampedArray(buffer, at, dataLength),
      });
    else
      pictures.push({
        logNs,
        kind: "key",
        codec,
        data: new Uint8Array(buffer, at, dataLength),
      });
    at = Math.ceil((at + dataLength) / 4) * 4;
  }
  return { slots, pictures, finding };
}

/** Where a track's pictures go across a view: one slot a picture wide. */
export interface Slots {
  /** Each slot's time, in ms from the origin: the picture shown is the latest by then. */
  ms: number[];
  /** How long a slot is, in ms. */
  stepMs: number;
}

/**
 * The slots across `view`, `width` pixels wide, each `slotPx` wide: on a grid of
 * time, so a view moved sideways keeps the slots it had, starting at or before its
 * left edge and ending past its right.
 */
export function slotsFor(view: View, width: number, slotPx: number): Slots {
  const stepMs = (view.spanMs / Math.max(1, width)) * Math.max(1, slotPx);
  const first = Math.floor(view.startMs / stepMs);
  const last = Math.ceil((view.startMs + view.spanMs) / stepMs);
  const ms: number[] = [];
  for (let k = first; k < last; k++) ms.push(k * stepMs);
  return { ms, stepMs };
}

/** Says when a question may go: one at a time, and no sooner than `gapMs` after the last began. */
export class Pacer {
  private busy = false;
  private last = Number.NEGATIVE_INFINITY;

  constructor(private readonly gapMs = 100) {}

  /** Whether a question may go at `now`. */
  ready(now: number): boolean {
    return !this.busy && now - this.last >= this.gapMs;
  }

  /** A question went at `now`. */
  start(now: number): void {
    this.busy = true;
    this.last = now;
  }

  /** Its answer came, or it failed. */
  done(): void {
    this.busy = false;
  }
}
