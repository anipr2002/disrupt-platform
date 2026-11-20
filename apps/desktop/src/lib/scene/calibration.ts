/**
 * The rules of calibrating a camera in the Scene, apart from drawing: the board, where
 * it was relative to the camera's parent, how the numbers are written, and what saving
 * a calibration changes in the machine's configuration.
 *
 * A calibration is written where Viam reads it: the camera's
 * `attributes.intrinsic_parameters` and `attributes.distortion_parameters`, and its
 * `frame`'s translation and orientation (as `ov_degrees`), keeping its parent. Saving
 * goes through the configuration file like every other change, so it is a version
 * that can be compared and put back.
 */

import type {
  Board,
  CameraPlacement,
  Distortion,
  Intrinsics,
  Pixel,
} from "../datalink/calibration";
import { configProblem } from "../workbench/config";
import { inCamera, project } from "./camera-lens";
import {
  compose,
  fromOrientationVector,
  invert,
  type OrientationVector,
  orientationVector,
  type Placement,
  rotate,
} from "./pose";

/**
 * The board offered first: OpenCV's classic 9 × 6 inner corners, an odd and an even
 * count so a camera can be placed from it, with Viam's printed board's 25 mm squares.
 */
export const DEFAULT_BOARD: Board = { columns: 9, rows: 6, square_mm: 25 };

/** The fewest pictures the engine solves from; ten to twenty at many angles is better. */
export const FEWEST_PICTURES = 3;

/** What is wrong with a board, or null when it can be used. */
export function boardProblem(board: Board): string | null {
  const sides = [board.columns, board.rows];
  if (sides.some((n) => !Number.isInteger(n) || n < 3 || n > 64)) {
    return "Count 3 to 64 inner corners each way";
  }
  if (!(board.square_mm > 0)) return "A square needs a size above zero";
  return null;
}

/**
 * Whether the board looks the same turned half round, as one whose counts are both odd
 * or both even does: which way round it lies cannot then be told, so it can calibrate
 * a lens but not place a camera.
 */
export function looksTheSameTurned(board: Board): boolean {
  return (board.columns + board.rows) % 2 === 0;
}

/**
 * Where the board was in the camera's parent frame, given where that frame and the
 * frame the board is placed in were in the world when the picture was taken, and the
 * board's place in its own frame.
 */
export function boardInParent(
  cameraParentWorld: Placement,
  boardFrameWorld: Placement,
  boardInFrame: Placement,
): Placement {
  return compose(
    invert(cameraParentWorld),
    compose(boardFrameWorld, boardInFrame),
  );
}

/** A board's place as typed: millimetres and an orientation vector in degrees. */
export interface PlaceFields {
  x: string;
  y: string;
  z: string;
  o_x: string;
  o_y: string;
  o_z: string;
  theta: string;
}

export const AT_ORIGIN: PlaceFields = {
  x: "0",
  y: "0",
  z: "0",
  o_x: "0",
  o_y: "0",
  o_z: "1",
  theta: "0",
};

/** The place typed, or what is wrong with it. */
export function placeFromFields(fields: PlaceFields): Placement | string {
  const n = (name: keyof PlaceFields) => {
    const text = fields[name].trim();
    return text === "" ? Number.NaN : Number(text);
  };
  const numbers = (Object.keys(fields) as (keyof PlaceFields)[]).map(n);
  if (numbers.some((v) => !Number.isFinite(v))) return "Type a number in each";
  const [x, y, z, oX, oY, oZ, theta] = numbers;
  if (Math.hypot(oX, oY, oZ) === 0) return "The orientation needs a direction";
  return {
    x,
    y,
    z,
    rotation: fromOrientationVector({ oX, oY, oZ, theta }),
  };
}

/** What saving would write: a lens, a place, or both. */
export interface CalibrationChange {
  intrinsics?: Intrinsics;
  distortion?: Distortion;
  /** Where the camera is in the frame `parent`. */
  frame?: { parent: string; placement: Placement };
}

type Config = Record<string, unknown>;
type Changed = { text: string } | { problem: string };

/**
 * How many places each number is written to: a hundredth of a micrometre or of a
 * pixel would be noise, but no less than the calibration can tell.
 */
const round = (value: number, places: number) =>
  Number.parseFloat(value.toFixed(places));
const significant = (value: number, digits: number) =>
  value === 0 ? 0 : Number.parseFloat(value.toPrecision(digits));

/** An orientation vector as Viam's configuration writes one. */
function ovDegrees(ov: OrientationVector) {
  return {
    type: "ov_degrees",
    value: {
      x: round(ov.oX, 6),
      y: round(ov.oY, 6),
      z: round(ov.oZ, 6),
      th: round(ov.theta, 4),
    },
  };
}

/**
 * `text`, a machine's configuration, with the camera called `camera` given what
 * `change` holds. Everything else, its other attributes and its frame's parent and
 * geometry among them, stays as written.
 */
export function withCalibration(
  text: string,
  camera: string,
  change: CalibrationChange,
): Changed {
  const problem = configProblem(text);
  if (problem) return { problem: `Fix the file first: ${problem}` };
  const config = JSON.parse(text) as Config;
  const components = Array.isArray(config.components) ? config.components : [];
  const at = components.findIndex(
    (c) =>
      typeof c === "object" &&
      c !== null &&
      (c as { name?: unknown }).name === camera,
  );
  if (at < 0) {
    return { problem: `${camera} is not in this file, so it cannot be saved` };
  }
  const component = { ...(components[at] as Config) };
  const attributes = { ...((component.attributes as Config) ?? {}) };
  if (change.intrinsics) {
    const i = change.intrinsics;
    attributes.intrinsic_parameters = {
      width_px: i.width_px,
      height_px: i.height_px,
      fx: round(i.fx, 3),
      fy: round(i.fy, 3),
      ppx: round(i.ppx, 3),
      ppy: round(i.ppy, 3),
    };
  }
  if (change.distortion) {
    const d = change.distortion;
    attributes.distortion_parameters = {
      rk1: significant(d.rk1, 6),
      rk2: significant(d.rk2, 6),
      rk3: significant(d.rk3, 6),
      tp1: significant(d.tp1, 6),
      tp2: significant(d.tp2, 6),
    };
  }
  component.attributes = attributes;
  if (change.frame) {
    const p = change.frame.placement;
    component.frame = {
      ...((component.frame as Config) ?? {}),
      parent: change.frame.parent,
      translation: { x: round(p.x, 2), y: round(p.y, 2), z: round(p.z, 2) },
      orientation: ovDegrees(orientationVector(p.rotation)),
    };
  }
  const written = [...components];
  written[at] = component;
  return { text: write({ ...config, components: written }, text) };
}

/** `config` written back the way `text` was: the same indentation and last line break. */
function write(config: Config, text: string): string {
  const indent = /\n([ \t]+)"/.exec(text)?.[1] ?? "  ";
  const written = JSON.stringify(config, null, indent);
  return text.endsWith("\n") ? `${written}\n` : written;
}

/** The camera's frame's parent in `text`, or null when it has no frame there. */
export function frameParentOf(text: string, camera: string): string | null {
  try {
    const config = JSON.parse(text) as Config;
    const components = Array.isArray(config.components)
      ? config.components
      : [];
    const component = components.find(
      (c) => (c as { name?: unknown })?.name === camera,
    ) as { frame?: { parent?: unknown } } | undefined;
    const parent = component?.frame?.parent;
    return typeof parent === "string" ? parent : null;
  } catch {
    return null;
  }
}

/** A distance in pixels as the panel writes it: to a hundredth, with its unit. */
export function pixelsText(px: number): string {
  return `${px.toFixed(2)} px`;
}

/**
 * A number and its standard deviation as the panel writes them, to as many places as
 * the deviation's first two digits need.
 */
export function withSpread(value: number, spread: number): [string, string] {
  if (!Number.isFinite(spread) || spread <= 0) {
    return [value.toPrecision(6), "held"];
  }
  const places = Math.max(0, Math.min(8, 1 - Math.floor(Math.log10(spread))));
  return [value.toFixed(places), `±${spread.toFixed(places)}`];
}

/** How far apart the pictures put the camera, in words, for several pictures. */
export function agreementWords(placed: CameraPlacement): string | null {
  if (placed.pictures.length < 2) return null;
  const mm = Math.max(...placed.pictures.map((p) => p.apartMm));
  const deg = Math.max(...placed.pictures.map((p) => p.apartDeg));
  return `Each picture alone puts it within ${mm.toFixed(1)} mm and ${deg.toFixed(2)}°.`;
}

/**
 * Where a camera placed at `camera` in the world, with this lens, would see the
 * corners of `board` lying at `boardWorld`, row by row from its origin; null when any
 * is behind the camera.
 */
export function predictedCorners(
  board: Board,
  intrinsics: Intrinsics,
  distortion: Distortion,
  camera: Placement,
  boardWorld: Placement,
): Pixel[] | null {
  const corners: Pixel[] = [];
  for (let row = 0; row < board.rows; row++) {
    for (let column = 0; column < board.columns; column++) {
      const [x, y, z] = rotate(boardWorld.rotation, [
        column * board.square_mm,
        row * board.square_mm,
        0,
      ]);
      const seen = project(
        intrinsics,
        distortion,
        inCamera(camera, [
          boardWorld.x + x,
          boardWorld.y + y,
          boardWorld.z + z,
        ]),
      );
      if (!seen) return null;
      corners.push(seen);
    }
  }
  return corners;
}

/**
 * The root mean square distance, in pixels, between two lists of the same corners:
 * how far the camera as configured puts the board from where it is seen.
 */
export function apartPx(a: readonly Pixel[], b: readonly Pixel[]): number {
  if (a.length === 0 || a.length !== b.length) return Number.NaN;
  let sum = 0;
  for (let k = 0; k < a.length; k++) {
    sum += (a[k][0] - b[k][0]) ** 2 + (a[k][1] - b[k][1]) ** 2;
  }
  return Math.sqrt(sum / a.length);
}
