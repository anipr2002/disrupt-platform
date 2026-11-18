/**
 * Poses and distances as people read them off the scene: millimetres to a hundredth,
 * the direction a frame points to four places, and degrees to a hundredth, each in a
 * fixed width so a number that changes as you watch keeps its place.
 */

import { orientationVector, type Placement } from "./pose";

/** A minus sign as wide as a digit, so negative and positive numbers line up. */
const MINUS = "−";

/** `value` with `places` decimals, no negative zero, and a typographic minus. */
export function fixed(value: number, places: number): string {
  const text = value.toFixed(places);
  // -0.00 is zero: nothing below the last place shown.
  if (Number(text) === 0) return (0).toFixed(places);
  return text.startsWith("-") ? `${MINUS}${text.slice(1)}` : text;
}

/** One row of a pose: its name, the number, and the number's unit. */
export interface PoseRow {
  name: string;
  value: string;
  unit: string;
}

/**
 * A placement as viam writes a pose: x, y and z in millimetres, then the direction
 * its z axis points (o_x, o_y, o_z) and the turn about it, theta, in degrees.
 */
export function poseRows(placement: Placement): PoseRow[] {
  const ov = orientationVector(placement.rotation);
  return [
    { name: "x", value: fixed(placement.x, 2), unit: "mm" },
    { name: "y", value: fixed(placement.y, 2), unit: "mm" },
    { name: "z", value: fixed(placement.z, 2), unit: "mm" },
    { name: "o_x", value: fixed(ov.oX, 4), unit: "" },
    { name: "o_y", value: fixed(ov.oY, 4), unit: "" },
    { name: "o_z", value: fixed(ov.oZ, 4), unit: "" },
    { name: "theta", value: fixed(ov.theta, 2), unit: "°" },
  ];
}

/** The widest a pose's numbers get, in characters, so a column of them keeps its width. */
export const POSE_WIDTH = "−00000.00".length;

/** A distance in millimetres, to a hundredth. */
export function distanceText(millimetres: number): string {
  return fixed(millimetres, 2);
}
