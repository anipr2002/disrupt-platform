import { describe, expect, it } from "vitest";
import type { Distortion, Intrinsics } from "../datalink/calibration";
import {
  axesInPicture,
  distort,
  frustum,
  inCamera,
  NO_DISTORTION,
  pictureGrid,
  project,
  ray,
  sameNames,
  undistort,
  unseenLine,
} from "./camera-lens";
import { aboutAxis, compose, ORIGIN, type Placement } from "./pose";

const CAMERA: Intrinsics = {
  width_px: 640,
  height_px: 480,
  fx: 600,
  fy: 598,
  ppx: 322,
  ppy: 237,
};
const LENS: Distortion = {
  rk1: -0.2,
  rk2: 0.06,
  rk3: 0,
  tp1: 0.001,
  tp2: -0.0005,
};

/** A metre up, looking straight down: viam's orientation vector (0, 0, −1). */
const ABOVE: Placement = {
  x: 0,
  y: 0,
  z: 1000,
  rotation: aboutAxis([0, 1, 0], 180),
};

describe("distort", () => {
  it("should bend as viam-server's Brown–Conrady formula does", () => {
    const [x, y] = [0.3, 0.2];
    const r2 = x * x + y * y;
    const [bx, by] = distort(LENS, x, y);
    expect(bx).toBeCloseTo(
      x * (1 - 0.2 * r2 + 0.06 * r2 * r2) +
        2 * 0.001 * x * y +
        -0.0005 * (r2 + 2 * x * x),
      14,
    );
    expect(by).toBeCloseTo(
      y * (1 - 0.2 * r2 + 0.06 * r2 * r2) +
        2 * -0.0005 * x * y +
        0.001 * (r2 + 2 * y * y),
      14,
    );
  });

  it("should be undone by undistort", () => {
    const [bx, by] = distort(LENS, -0.45, 0.35);
    const [x, y] = undistort(LENS, bx, by);
    expect(x).toBeCloseTo(-0.45, 9);
    expect(y).toBeCloseTo(0.35, 9);
  });
});

describe("project", () => {
  it("should put a point on the axis at the principal point", () => {
    expect(project(CAMERA, LENS, [0, 0, 500])).toEqual([322, 237]);
  });

  it("should give nothing for a point behind the camera", () => {
    expect(project(CAMERA, LENS, [0, 0, -1])).toBeNull();
    expect(project(CAMERA, LENS, [0, 0, 0])).toBeNull();
  });

  it("should send a pixel's ray back to the same pixel", () => {
    const [x, y, z] = ray(CAMERA, LENS, 40, 410);
    const back = project(CAMERA, LENS, [x * 700, y * 700, z * 700]);
    expect(back?.[0]).toBeCloseTo(40, 6);
    expect(back?.[1]).toBeCloseTo(410, 6);
  });
});

describe("frustum", () => {
  it("should run from the lens to each corner of the picture and round its outline", () => {
    const lines = frustum(CAMERA, NO_DISTORTION, 300);
    // Four edges from the lens, four round the picture, two points of three numbers each.
    expect(lines).toHaveLength(8 * 2 * 3);
    expect(Array.from(lines.slice(0, 3))).toEqual([0, 0, 0]);
    // The top left corner of the picture, out at 300 mm.
    expect(lines[3]).toBeCloseTo(((-0.5 - 322) / 600) * 300, 4);
    expect(lines[4]).toBeCloseTo(((-0.5 - 237) / 598) * 300, 4);
    expect(lines[5]).toBe(300);
  });

  it("should open wider for a lens that pulls the corners in", () => {
    const pinhole = frustum(CAMERA, NO_DISTORTION, 300);
    const barrel = frustum(CAMERA, LENS, 300);
    // A barrel lens's corner pixel looks further out than a pinhole's.
    expect(Math.abs(barrel[3])).toBeGreaterThan(Math.abs(pinhole[3]));
  });
});

describe("inCamera", () => {
  it("should put the world's origin straight ahead of a camera looking down at it", () => {
    const [x, y, z] = inCamera(ABOVE, [0, 0, 0]);
    expect(x).toBeCloseTo(0, 9);
    expect(y).toBeCloseTo(0, 9);
    expect(z).toBeCloseTo(1000, 9);
  });

  it("should put the world's +x on the camera's −x when it is turned half round about y", () => {
    const [x] = inCamera(ABOVE, [100, 0, 0]);
    expect(x).toBeCloseTo(-100, 9);
  });
});

describe("axesInPicture", () => {
  it("should draw the world's axes from the middle of the picture of a camera above them", () => {
    const seen = axesInPicture(CAMERA, NO_DISTORTION, ABOVE, ORIGIN, 100);
    expect(seen?.origin[0]).toBeCloseTo(322, 9);
    expect(seen?.origin[1]).toBeCloseTo(237, 9);
    // x points left in the picture, y down, and z straight at the camera.
    const [x, y, z] = seen?.ends ?? [];
    expect(x?.[0]).toBeCloseTo(322 - 60, 6);
    expect(y?.[1]).toBeCloseTo(237 + 59.8, 6);
    expect(z?.[0]).toBeCloseTo(322, 6);
  });

  it("should give nothing for a frame behind the camera", () => {
    const behind = compose(ABOVE, { ...ORIGIN, z: -50 });
    expect(axesInPicture(CAMERA, LENS, ABOVE, behind, 100)).toBeNull();
  });
});

describe("unseenLine", () => {
  it("should name the cameras whose view cannot be drawn, or say nothing", () => {
    expect(unseenLine([])).toBeNull();
    expect(unseenLine(["cam"])).toBe(
      "cam reports no intrinsics, so what it sees is not drawn.",
    );
    expect(unseenLine(["a", "b"])).toBe(
      "a, b report no intrinsics, so what they see is not drawn.",
    );
  });
});

describe("sameNames", () => {
  it("should hold only for the same cameras in the same order", () => {
    expect(sameNames(["a", "b"], ["a", "b"])).toBe(true);
    expect(sameNames([], ["cam"])).toBe(false);
    expect(sameNames(["b", "a"], ["a", "b"])).toBe(false);
  });
});

describe("pictureGrid", () => {
  const BENT: Distortion = { rk1: -0.2, rk2: 0.05, rk3: 0, tp1: 0.001, tp2: 0 };

  it("puts every corner of the grid on the plane the view is drawn at", () => {
    const grid = pictureGrid(CAMERA, BENT, 300, 4, 3);
    for (let k = 2; k < grid.positions.length; k += 3) {
      expect(grid.positions[k]).toBeCloseTo(300, 9);
    }
  });

  it("puts each corner where its pixel looks, so the lens sends it back to that pixel", () => {
    const grid = pictureGrid(CAMERA, BENT, 300, 4, 3);
    for (let n = 0; n < grid.uvs.length / 2; n++) {
      const point: [number, number, number] = [
        grid.positions[n * 3],
        grid.positions[n * 3 + 1],
        grid.positions[n * 3 + 2],
      ];
      const pixel = project(CAMERA, BENT, point);
      expect(pixel).not.toBeNull();
      if (!pixel) continue;
      // The picture's outer edges are half a pixel beyond the outermost centres.
      expect((pixel[0] + 0.5) / CAMERA.width_px).toBeCloseTo(
        grid.uvs[n * 2],
        6,
      );
      expect((pixel[1] + 0.5) / CAMERA.height_px).toBeCloseTo(
        grid.uvs[n * 2 + 1],
        6,
      );
    }
  });

  it("reaches the corners the view's outline is drawn through", () => {
    const grid = pictureGrid(CAMERA, BENT, 300, 4, 3);
    const lines = frustum(CAMERA, BENT, 300);
    // The outline's first corner is the picture's top left, the grid's first point.
    expect(grid.positions[0]).toBeCloseTo(lines[3], 6);
    expect(grid.positions[1]).toBeCloseTo(lines[4], 6);
  });

  it("joins the grid's corners into two triangles a cell", () => {
    const grid = pictureGrid(CAMERA, NO_DISTORTION, 300, 4, 3);
    expect(grid.positions.length).toBe(5 * 4 * 3);
    expect(grid.indices.length).toBe(4 * 3 * 6);
    expect(Math.max(...grid.indices)).toBe(5 * 4 - 1);
  });

  it("puts the picture's top at the top of the view, as the camera's y points down", () => {
    const grid = pictureGrid(CAMERA, NO_DISTORTION, 300, 2, 2);
    // The first row is the picture's top: v of zero, and above the axis (y < 0).
    expect(grid.uvs[1]).toBe(0);
    expect(grid.positions[1]).toBeLessThan(0);
  });
});
