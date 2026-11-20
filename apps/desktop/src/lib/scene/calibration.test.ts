import { describe, expect, it } from "vitest";
import {
  AT_ORIGIN,
  agreementWords,
  apartPx,
  boardInParent,
  boardProblem,
  DEFAULT_BOARD,
  frameParentOf,
  looksTheSameTurned,
  placeFromFields,
  predictedCorners,
  withCalibration,
  withSpread,
} from "./calibration";
import { aboutAxis, compose, ORIGIN, orientationVector } from "./pose";

const CONFIG = `{
    "components": [
        {
            "name": "cam",
            "api": "rdk:component:camera",
            "model": "disrupt:sim:boardcamera",
            "attributes": { "width_px": 640, "lens": { "fx": 600 } },
            "frame": { "parent": "arm", "translation": { "x": 0, "y": 0, "z": 0 },
                       "geometry": { "type": "box", "x": 30, "y": 30, "z": 30 } }
        },
        { "name": "arm", "api": "rdk:component:arm", "model": "fake" }
    ]
}
`;

describe("boardProblem", () => {
  it("should take the default board", () => {
    expect(boardProblem(DEFAULT_BOARD)).toBeNull();
  });

  it("should refuse a board too small to find or with no size", () => {
    expect(boardProblem({ columns: 2, rows: 6, square_mm: 25 })).not.toBeNull();
    expect(boardProblem({ columns: 9, rows: 6, square_mm: 0 })).not.toBeNull();
    expect(
      boardProblem({ columns: 9.5, rows: 6, square_mm: 25 }),
    ).not.toBeNull();
  });
});

describe("looksTheSameTurned", () => {
  it("should hold for Viam's printed board of 8 × 6 and not for 9 × 6", () => {
    expect(looksTheSameTurned({ columns: 8, rows: 6, square_mm: 25 })).toBe(
      true,
    );
    expect(looksTheSameTurned(DEFAULT_BOARD)).toBe(false);
  });
});

describe("boardInParent", () => {
  it("should carry the board from where its frame is into the camera's parent", () => {
    // The camera hangs from an arm's end 300 mm along x; the board lies 50 mm along
    // the world's y, so from the end it is 300 mm back and 50 mm across.
    const end = { ...ORIGIN, x: 300 };
    const board = boardInParent(end, ORIGIN, { ...ORIGIN, y: 50 });
    expect(board.x).toBeCloseTo(-300, 9);
    expect(board.y).toBeCloseTo(50, 9);
  });

  it("should turn the board with the frame it lies in", () => {
    const turned = { ...ORIGIN, rotation: aboutAxis([0, 0, 1], 90) };
    const board = boardInParent(ORIGIN, turned, { ...ORIGIN, x: 100 });
    expect(board.x).toBeCloseTo(0, 9);
    expect(board.y).toBeCloseTo(100, 9);
  });
});

describe("placeFromFields", () => {
  it("should read a place typed as viam writes one", () => {
    const place = placeFromFields({ ...AT_ORIGIN, x: "-100", theta: "90" });
    expect(typeof place).toBe("object");
    if (typeof place === "string") return;
    expect(place.x).toBe(-100);
    expect(orientationVector(place.rotation).theta).toBeCloseTo(90, 9);
  });

  it("should say what is wrong with a place that is not numbers", () => {
    expect(placeFromFields({ ...AT_ORIGIN, y: "" })).toBe(
      "Type a number in each",
    );
    expect(placeFromFields({ ...AT_ORIGIN, o_z: "0" })).toBe(
      "The orientation needs a direction",
    );
  });
});

describe("withCalibration", () => {
  const intrinsics = {
    width_px: 640,
    height_px: 480,
    fx: 604.123456,
    fy: 601.5,
    ppx: 324.2,
    ppy: 236.9,
  };
  const distortion = {
    rk1: -0.1801234567,
    rk2: 0.05,
    rk3: 0,
    tp1: 0.000912345678,
    tp2: -0.0006,
  };

  it("should write the lens where Viam reads it and keep the other attributes", () => {
    const changed = withCalibration(CONFIG, "cam", { intrinsics, distortion });
    if ("problem" in changed) throw new Error(changed.problem);
    const cam = JSON.parse(changed.text).components[0];
    expect(cam.attributes.lens).toEqual({ fx: 600 });
    expect(cam.attributes.intrinsic_parameters).toEqual({
      width_px: 640,
      height_px: 480,
      fx: 604.123,
      fy: 601.5,
      ppx: 324.2,
      ppy: 236.9,
    });
    expect(cam.attributes.distortion_parameters).toEqual({
      rk1: -0.180123,
      rk2: 0.05,
      rk3: 0,
      tp1: 0.000912346,
      tp2: -0.0006,
    });
    expect(cam.frame.translation).toEqual({ x: 0, y: 0, z: 0 });
  });

  it("should move the frame within its parent and keep its shape", () => {
    const placement = compose(
      { ...ORIGIN, x: 12.3456, y: -7, z: 900.004 },
      { ...ORIGIN, rotation: aboutAxis([0, 1, 0], 180) },
    );
    const changed = withCalibration(CONFIG, "cam", {
      frame: { parent: "arm", placement },
    });
    if ("problem" in changed) throw new Error(changed.problem);
    const frame = JSON.parse(changed.text).components[0].frame;
    expect(frame.parent).toBe("arm");
    expect(frame.translation).toEqual({ x: 12.35, y: -7, z: 900 });
    expect(frame.orientation.type).toBe("ov_degrees");
    expect(frame.orientation.value.z).toBeCloseTo(-1, 6);
    expect(frame.geometry).toEqual({ type: "box", x: 30, y: 30, z: 30 });
  });

  it("should keep the file's indentation and last line break", () => {
    const changed = withCalibration(CONFIG, "cam", { intrinsics });
    if ("problem" in changed) throw new Error(changed.problem);
    expect(changed.text).toMatch(/^\{\n {4}"components"/);
    expect(changed.text.endsWith("}\n")).toBe(true);
  });

  it("should refuse a camera the file does not have, and a file that is not JSON", () => {
    expect(withCalibration(CONFIG, "nope", { intrinsics })).toEqual({
      problem: "nope is not in this file, so it cannot be saved",
    });
    expect("problem" in withCalibration("{", "cam", { intrinsics })).toBe(true);
  });
});

describe("frameParentOf", () => {
  it("should name the frame the camera hangs from", () => {
    expect(frameParentOf(CONFIG, "cam")).toBe("arm");
    expect(frameParentOf(CONFIG, "arm")).toBeNull();
    expect(frameParentOf("{", "cam")).toBeNull();
  });
});

describe("withSpread", () => {
  it("should write a number to the places its spread can tell", () => {
    expect(withSpread(604.12345, 1.13)).toEqual(["604.1", "±1.1"]);
    expect(withSpread(-0.180123, 0.00537)).toEqual(["-0.1801", "±0.0054"]);
  });

  it("should say a number held at zero is held", () => {
    expect(withSpread(0, 0)).toEqual(["0.00000", "held"]);
  });
});

describe("agreementWords", () => {
  it("should say how far the pictures alone put the camera, for more than one", () => {
    const placed = {
      cameraInParent: ORIGIN,
      errorPx: 0.1,
      solveMs: 1,
      pictures: [
        { errorPx: 0.1, worstPx: 0.2, apartMm: 0.4, apartDeg: 0.02 },
        { errorPx: 0.1, worstPx: 0.2, apartMm: 1.26, apartDeg: 0.1 },
      ],
    };
    expect(agreementWords(placed)).toBe(
      "Each picture alone puts it within 1.3 mm and 0.10°.",
    );
    expect(
      agreementWords({ ...placed, pictures: placed.pictures.slice(0, 1) }),
    ).toBeNull();
  });
});

describe("predictedCorners", () => {
  const camera = {
    width_px: 640,
    height_px: 480,
    fx: 600,
    fy: 600,
    ppx: 320,
    ppy: 240,
  };
  const none = { rk1: 0, rk2: 0, rk3: 0, tp1: 0, tp2: 0 };
  // A metre up, looking down.
  const above = { x: 0, y: 0, z: 1000, rotation: aboutAxis([0, 1, 0], 180) };

  it("should put a board lying under the camera where a pinhole would", () => {
    const corners = predictedCorners(
      DEFAULT_BOARD,
      camera,
      none,
      above,
      ORIGIN,
    );
    expect(corners).toHaveLength(54);
    // The origin is under the lens; the next corner 25 mm along the world's x, which
    // the camera sees to its left: 15 px at a metre with a focal length of 600.
    expect(corners?.[0][0]).toBeCloseTo(320, 9);
    expect(corners?.[1][0]).toBeCloseTo(305, 9);
    expect(corners?.[9][1]).toBeCloseTo(255, 9);
  });

  it("should give nothing when the board is behind the camera", () => {
    const below = { ...ORIGIN, z: 2000 };
    expect(
      predictedCorners(DEFAULT_BOARD, camera, none, above, below),
    ).toBeNull();
  });
});

describe("apartPx", () => {
  it("should give the root mean square distance between the same corners", () => {
    expect(
      apartPx(
        [
          [0, 0],
          [10, 10],
        ],
        [
          [3, 4],
          [10, 10],
        ],
      ),
    ).toBeCloseTo(Math.sqrt(12.5), 12);
    expect(apartPx([], [])).toBeNaN();
  });
});
