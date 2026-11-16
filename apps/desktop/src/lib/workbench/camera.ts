/**
 * Rules for showing a camera live: which components are cameras, how fast pictures
 * are arriving, and the line that says so. Kept free of React and canvas so they can
 * be tested.
 */

import type { MachineResource } from "@/lib/datalink/client";
import { kindOf } from "./machine";

/** Whether `resource` is a camera, whose pictures the control panel shows. */
export function isCamera(resource: MachineResource): boolean {
  return (
    resource.api.includes(":component:") && kindOf(resource.api) === "camera"
  );
}

/** How long back pictures are counted when saying how many arrive a second. */
const WINDOW_MS = 1000;

/**
 * Counts pictures as they arrive and says how many a second arrived over the last
 * second. A camera can be slower than the screen, so this is what the person sees,
 * not what the camera could do.
 */
export class PictureRate {
  private readonly arrivals: number[] = [];

  /** Notes a picture that arrived at `ms`, on the clock `performance.now()` keeps. */
  add(ms: number): void {
    this.arrivals.push(ms);
    this.forget(ms);
  }

  /** Pictures a second over the second before `ms`, or null until there are two. */
  perSecond(ms: number): number | null {
    this.forget(ms);
    if (this.arrivals.length < 2) return null;
    const first = this.arrivals[0];
    const last = this.arrivals[this.arrivals.length - 1];
    if (last === first) return null;
    return ((this.arrivals.length - 1) * 1000) / (last - first);
  }

  private forget(ms: number): void {
    while (this.arrivals.length > 0 && this.arrivals[0] < ms - WINDOW_MS) {
      this.arrivals.shift();
    }
  }
}

/** A figure space: as wide as a digit, so a number padded with it keeps its width. */
const FIGURE_SPACE = " ";

/**
 * Pictures a second as shown: whole, and padded to two digits so the line keeps its
 * width as it changes. A dash until the rate is known.
 */
export function rateText(perSecond: number | null): string {
  if (perSecond === null) return `${FIGURE_SPACE}–`;
  return String(Math.round(perSecond)).padStart(2, FIGURE_SPACE);
}

/** Whether two lists of a camera's sensors name the same ones in the same order. */
export function sameSources(
  a: readonly string[],
  b: readonly string[],
): boolean {
  return a.length === b.length && a.every((source, i) => source === b[i]);
}
