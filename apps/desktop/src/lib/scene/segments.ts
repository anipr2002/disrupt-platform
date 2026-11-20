/**
 * Rules for drawing what a vision service found in 3D in the scene: each object's
 * colour, which service a camera is segmented by, where an object's label goes, and
 * the line that says what is shown. Kept free of three.js and the page so they can be
 * tested; `components/scene/layers/segments.ts` only draws.
 */

import { clockTime } from "@/components/trace-panel/axis";
import type { SegmentObject } from "@/lib/datalink/segments";
import { pictureLag } from "@/lib/workbench/camera";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { labelColour, OFF, shownService } from "@/lib/workbench/vision";
import type { Shape } from "./frame-system";
import type { Moment } from "./moment";
import type { Vector } from "./pose";

const MILLISECOND = 1e6;
/** How far above an object's top its label sits, in millimetres. */
const LABEL_GAP_MM = 10;

/**
 * The colour of an object's points and box: its label's colour, the same as the
 * label's boxes over a camera's picture, so a person learns it; an object with no
 * label takes the colour of its place in the list, so neighbours differ. Objects are
 * data, so this colour is never put on text.
 */
export function segmentColour(label: string, index: number): string {
  return label
    ? labelColour(label)
    : SERIES_COLORS[index % SERIES_COLORS.length];
}

/** The choice that turns a camera's segmenting off. */
export const SEGMENTS_OFF = OFF;

/**
 * The service a camera is segmented by: the one chosen while it is still there, none
 * once turned off, else the first. None on a camera with no service.
 */
export function chosenSegmenter(
  services: readonly string[],
  chosen: string | undefined,
): string | null {
  return shownService(services, chosen);
}

/**
 * The corners of what holds `shape`, centred on its own origin, in millimetres: a
 * box's eight corners, or the extremes along each axis of a ball or capsule. None for
 * a shape with no size.
 */
export function shapeCorners(shape: Shape): Vector[] {
  let half: Vector;
  if (shape.kind === "box") half = [shape.x / 2, shape.y / 2, shape.z / 2];
  else if (shape.kind === "sphere")
    half = [shape.radius, shape.radius, shape.radius];
  else if (shape.kind === "capsule")
    half = [shape.radius, shape.radius, shape.length / 2];
  else return [];
  const corners: Vector[] = [];
  for (const x of [-1, 1])
    for (const y of [-1, 1])
      for (const z of [-1, 1])
        corners.push([x * half[0], y * half[1], z * half[2]]);
  return corners;
}

/**
 * Where an object's label goes, given the corners of its shape where they are in the
 * world: above the middle of the shape, a little over its highest corner, so it reads
 * however the camera, and so the shape, is turned. Null with no corners.
 */
export function labelAbove(corners: readonly Vector[]): Vector | null {
  if (corners.length === 0) return null;
  let [x, y, top] = [0, 0, Number.NEGATIVE_INFINITY];
  for (const c of corners) {
    x += c[0];
    y += c[1];
    top = Math.max(top, c[2]);
  }
  return [x / corners.length, y / corners.length, top + LABEL_GAP_MM];
}

/** What a camera's segments say under the scene. */
export interface SegmentsLine {
  /** How many objects, as words: `2 objects`. */
  objects: string;
  /** Points shown, grouped in thousands. */
  shown: string;
  /** Points the objects had, or null when none was left out. */
  of: string | null;
  /** When they were found, as a time of day to the millisecond. */
  time: string;
  /** How long before the moment shown they were found, when that might mislead. */
  lag: string | null;
}

export function segmentsLine(
  found: {
    tNs: bigint;
    objects: readonly Pick<SegmentObject, "count" | "of">[];
  },
  moment: Moment,
): SegmentsLine {
  const offsetNs = -new Date().getTimezoneOffset() * 60e9;
  const shown = found.objects.reduce((sum, o) => sum + o.count, 0);
  const had = found.objects.reduce((sum, o) => sum + o.of, 0);
  const n = found.objects.length;
  return {
    objects: `${n.toLocaleString("en-US")} ${n === 1 ? "object" : "objects"}`,
    shown: shown.toLocaleString("en-US"),
    of: had > shown ? had.toLocaleString("en-US") : null,
    time: clockTime(found.tNs, MILLISECOND, offsetNs),
    lag:
      moment.live || moment.tNs === null
        ? null
        : pictureLag(moment.tNs, found.tNs),
  };
}

/** The labels of the objects found, in order, an unlabelled one as `unlabelled`. */
export function segmentLabels(objects: readonly { label: string }[]): string[] {
  return objects.map((o) => o.label || "unlabelled");
}
