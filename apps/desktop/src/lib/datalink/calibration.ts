/**
 * Calibrating a camera over the data link: the replies of `board`, `calibrate`,
 * `place_camera` and `camera_lens`, laid out in `crates/datalink/src/calibration.rs`.
 * Numbers keep the names Viam's configuration gives them, so a result goes into a
 * camera's `intrinsic_parameters` and `distortion_parameters` as it is.
 */

import type { Placement } from "../scene/pose";

/** A camera's intrinsics, in pixels, named as Viam's `intrinsic_parameters`. */
export interface Intrinsics {
  width_px: number;
  height_px: number;
  fx: number;
  fy: number;
  ppx: number;
  ppy: number;
}

/** Brown–Conrady distortion, named as Viam's `distortion_parameters`. */
export interface Distortion {
  rk1: number;
  rk2: number;
  rk3: number;
  tp1: number;
  tp2: number;
}

/** A checkerboard, counted by its inner corners. */
export interface Board {
  columns: number;
  rows: number;
  square_mm: number;
}

/** A pixel, its centre at whole numbers. */
export type Pixel = readonly [number, number];

/** The board in one picture. */
export interface BoardSeen {
  /** When the picture was taken; the `image` at this time is the picture itself. */
  tNs: bigint;
  widthPx: number;
  heightPx: number;
  /** Row by row from the board's origin, or null when not every corner shows. */
  corners: Pixel[] | null;
  foundMs: number;
}

/** A camera's lens, found from pictures of the board. */
export interface Calibration {
  intrinsics: Intrinsics;
  distortion: Distortion;
  /** One standard deviation of each number. */
  spread: Omit<Intrinsics, "width_px" | "height_px"> & Distortion;
  /** Root mean square distance from each corner found to where the lens puts it, px. */
  errorPx: number;
  pictures: { errorPx: number; worstPx: number }[];
  solveMs: number;
}

/** Where a camera is in its parent frame, found from pictures of the board. */
export interface CameraPlacement {
  cameraInParent: Placement;
  errorPx: number;
  pictures: {
    errorPx: number;
    worstPx: number;
    /** How far this picture alone puts the camera from the place found. */
    apartMm: number;
    apartDeg: number;
  }[];
  solveMs: number;
}

/** What a camera says of its lens; either is null when it says nothing. */
export interface CameraLens {
  intrinsics: Intrinsics | null;
  distortion: Distortion | null;
  /** The distortion model's name, when it has one; only Brown–Conrady is read. */
  distortionModel: string | null;
}

/** A picture of the board at a known place, for placing the camera. */
export interface Sighting {
  corners: readonly Pixel[];
  boardInParent: Placement;
}

/** The replies, as they come off the link. */
export type WireCalibrationReply =
  | {
      type: "board";
      id: number;
      t_ns: string;
      width_px: number;
      height_px: number;
      corners: Pixel[] | null;
      found_ms: number;
    }
  | {
      type: "calibration";
      id: number;
      intrinsics: Intrinsics;
      distortion: Distortion;
      spread: Calibration["spread"];
      error_px: number;
      pictures: { error_px: number; worst_px: number }[];
      solve_ms: number;
    }
  | {
      type: "camera_placed";
      id: number;
      camera_in_parent: Placement;
      error_px: number;
      pictures: {
        error_px: number;
        worst_px: number;
        apart_mm: number;
        apart_deg: number;
      }[];
      solve_ms: number;
    }
  | {
      type: "camera_lens";
      id: number;
      intrinsics: Intrinsics | null;
      distortion: Distortion | null;
      distortion_model: string | null;
    };

/** The reply types this file reads. */
export const CALIBRATION_REPLIES: ReadonlySet<string> = new Set([
  "board",
  "calibration",
  "camera_placed",
  "camera_lens",
]);

/** A reply made what a caller is given. */
export function calibrationFromWire(
  reply: WireCalibrationReply,
): BoardSeen | Calibration | CameraPlacement | CameraLens {
  switch (reply.type) {
    case "board":
      return {
        tNs: BigInt(reply.t_ns),
        widthPx: reply.width_px,
        heightPx: reply.height_px,
        corners: reply.corners,
        foundMs: reply.found_ms,
      };
    case "calibration":
      return {
        intrinsics: reply.intrinsics,
        distortion: reply.distortion,
        spread: reply.spread,
        errorPx: reply.error_px,
        pictures: reply.pictures.map((p) => ({
          errorPx: p.error_px,
          worstPx: p.worst_px,
        })),
        solveMs: reply.solve_ms,
      };
    case "camera_placed":
      return {
        cameraInParent: reply.camera_in_parent,
        errorPx: reply.error_px,
        pictures: reply.pictures.map((p) => ({
          errorPx: p.error_px,
          worstPx: p.worst_px,
          apartMm: p.apart_mm,
          apartDeg: p.apart_deg,
        })),
        solveMs: reply.solve_ms,
      };
    case "camera_lens":
      return {
        intrinsics: reply.intrinsics,
        distortion: reply.distortion,
        distortionModel: reply.distortion_model,
      };
  }
}
