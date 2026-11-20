import { describe, expect, it } from "vitest";
import { CALIBRATION_REPLIES, calibrationFromWire } from "./calibration";

describe("calibrationFromWire", () => {
  it("should read a board's time as a bigint and keep its corners", () => {
    const seen = calibrationFromWire({
      type: "board",
      id: 1,
      t_ns: "1800000000123456789",
      width_px: 640,
      height_px: 480,
      corners: [[1.5, 2.25]],
      found_ms: 3.1,
    });
    expect(seen).toEqual({
      tNs: 1800000000123456789n,
      widthPx: 640,
      heightPx: 480,
      corners: [[1.5, 2.25]],
      foundMs: 3.1,
    });
  });

  it("should name each picture's errors as the panel reads them", () => {
    const placed = calibrationFromWire({
      type: "camera_placed",
      id: 2,
      camera_in_parent: {
        x: 1,
        y: 2,
        z: 3,
        rotation: { w: 1, x: 0, y: 0, z: 0 },
      },
      error_px: 0.1,
      pictures: [
        { error_px: 0.1, worst_px: 0.2, apart_mm: 0.5, apart_deg: 0.01 },
      ],
      solve_ms: 0.4,
    });
    expect(placed).toMatchObject({
      errorPx: 0.1,
      pictures: [{ errorPx: 0.1, worstPx: 0.2, apartMm: 0.5, apartDeg: 0.01 }],
    });
  });

  it("should know every reply type it reads", () => {
    expect([...CALIBRATION_REPLIES].sort()).toEqual([
      "board",
      "calibration",
      "camera_lens",
      "camera_placed",
    ]);
  });
});
