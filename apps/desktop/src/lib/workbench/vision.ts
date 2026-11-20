/**
 * Rules for showing what a vision service found over a camera's picture: where each
 * box goes, how its label reads, which service is shown and when it is asked for.
 * Kept free of React and the page so they can be tested; `vision-layer.ts` draws.
 */

import type { Detection, Vision } from "@/lib/datalink/picture";
import { SERIES_COLORS } from "./palette";
import { sentence } from "./sentence";

/** A box over the picture, as fractions of its width and height. */
export interface Placed {
  left: number;
  top: number;
  width: number;
  height: number;
}

const clamp = (x: number) => Math.min(1, Math.max(0, x));

/**
 * Where `detection`'s box goes over a picture `width` × `height` pixels: by the
 * fractions the service gave, else by its pixels. Null when it gave neither, or gave
 * only pixels and the picture's size is not known yet. Kept inside the picture.
 */
export function boxOf(
  detection: Detection,
  width: number,
  height: number,
): Placed | null {
  let edges = detection.fractions;
  if (edges === null && detection.pixels !== null && width > 0 && height > 0) {
    const [l, t, r, b] = detection.pixels;
    edges = [l / width, t / height, r / width, b / height];
  }
  if (edges === null) return null;
  const [l, t, r, b] = edges.map(clamp);
  return {
    left: Math.min(l, r),
    top: Math.min(t, b),
    width: Math.abs(r - l),
    height: Math.abs(b - t),
  };
}

/** How sure a service is, as shown: two decimal places, `0.92`. */
export function confidenceText(confidence: number): string {
  return confidence.toFixed(2);
}

/**
 * The colour of `label`'s boxes: one of the signal colours, the same for a label every
 * time, so a person learns it. Boxes are data, so this colour is never put on text.
 */
export function labelColour(label: string): string {
  // FNV-1a: cheap, and spreads short words well.
  let hash = 0x811c9dc5;
  for (let i = 0; i < label.length; i++) {
    hash ^= label.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return SERIES_COLORS[(hash >>> 0) % SERIES_COLORS.length];
}

/** The height a box's label takes, in CSS pixels, with a little air. */
const LABEL_ROOM_PX = 18;

/**
 * Whether `box`'s label goes above it, as is usual, or inside it, when the box is so
 * near the top of a picture shown `shownHeight` pixels high that it would be cut off.
 */
export function labelAbove(box: Placed, shownHeight: number): boolean {
  return box.top * shownHeight >= LABEL_ROOM_PX;
}

/**
 * Where a picture `width` × `height` is drawn in a space `spaceWidth` × `spaceHeight`
 * scaled to fit and centred, as `object-fit: contain` draws it, in that space's
 * pixels. Null before the picture's size is known.
 */
export function contained(
  spaceWidth: number,
  spaceHeight: number,
  width: number,
  height: number,
): Placed | null {
  if (width <= 0 || height <= 0 || spaceWidth <= 0 || spaceHeight <= 0) {
    return null;
  }
  const scale = Math.min(spaceWidth / width, spaceHeight / height);
  const shownWidth = width * scale;
  const shownHeight = height * scale;
  return {
    left: (spaceWidth - shownWidth) / 2,
    top: (spaceHeight - shownHeight) / 2,
    width: shownWidth,
    height: shownHeight,
  };
}

/**
 * The choice that turns a camera's vision services off. Not a name a service can
 * have, since viam-server names nothing with an empty string.
 */
export const OFF = "";

/**
 * The names of the services that can show something over a camera's picture: those
 * that find things in it or label it. One that only segments in 3D has nothing to
 * draw there, and is offered in the Scene instead.
 */
export function pictureServices(
  services: readonly {
    name: string;
    detections: boolean;
    classifications: boolean;
  }[],
): string[] {
  return services
    .filter((s) => s.detections || s.classifications)
    .map((s) => s.name);
}

/** The vision services listed for one camera. */
export interface ListedServices {
  camera: string;
  names: string[];
}

/**
 * The services to offer for `camera`: none while the list at hand is another
 * camera's, so a picture of a camera just chosen is never taken through a service
 * that was for the one before.
 */
export function servicesFor(
  listed: ListedServices | null,
  camera: string,
): string[] {
  return listed !== null && listed.camera === camera ? listed.names : [];
}

/**
 * The vision service shown over a camera: the one chosen while it is still there,
 * none once turned off, else the first. None on a camera with no service.
 */
export function shownService(
  services: readonly string[],
  chosen: string | undefined,
): string | null {
  if (chosen === OFF) return null;
  if (chosen !== undefined && services.includes(chosen)) return chosen;
  return services[0] ?? null;
}

/**
 * The service to name when asking for the next picture. A service sees only the
 * camera's first sensor, so it is not asked while another is shown.
 */
export function visionAsked(
  service: string | null,
  source: string | undefined,
  sources: readonly string[],
): string | undefined {
  if (service === null) return undefined;
  if (source !== undefined && sources.length > 0 && source !== sources[0]) {
    return undefined;
  }
  return service;
}

/** Why the service found nothing, when it failed, naming it. */
export function problemText(vision: Vision | null): string | null {
  if (vision?.problem == null) return null;
  return `${vision.service} failed: ${sentence(vision.problem)}`;
}

/** Whether two answers hold the same results, so the same boxes are not drawn again. */
export function sameVision(a: Vision | null, b: Vision | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
