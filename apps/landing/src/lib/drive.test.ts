import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  chase,
  clock,
  columns,
  corners,
  type DriveInfo,
  derivative,
  filmstrip,
  indexAt,
  linePathOf,
  lookAt,
  parseBoxes,
  parseLidar,
  poseAt,
  project,
  recordingTime,
  sampleAt,
  signed,
} from "./drive";

const ARGO = join(__dirname, "../../public/argo");

function bytes(path: string): ArrayBuffer {
  const file = readFileSync(join(ARGO, path));
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("parseLidar", () => {
  it("should read each sweep's time and points as the extractor wrote them", () => {
    const buffer = new ArrayBuffer(8 + 4 + 2 * 5);
    const view = new DataView(buffer);
    "ALD1".split("").forEach((c, i) => {
      view.setUint8(i, c.charCodeAt(0));
    });
    view.setUint16(4, 1, true);
    view.setUint16(6, 2, true);
    view.setFloat32(8, 1.5, true);
    view.setInt16(12, -1234, true);
    view.setInt16(14, 250, true);
    view.setUint8(16, 30 + 15);
    view.setInt16(17, 0, true);
    view.setInt16(19, 100, true);
    view.setUint8(21, 0);
    const [sweep] = parseLidar(buffer);
    expect(sweep?.t).toBe(1.5);
    expect(sweep?.x[0]).toBeCloseTo(-12.34);
    expect(sweep?.x[1]).toBe(0);
    expect(Array.from(sweep?.y ?? [])).toEqual([2.5, 1]);
    expect(sweep?.z[0]).toBeCloseTo(1.5);
    expect(sweep?.z[1]).toBeCloseTo(-3);
  });

  it("should refuse a file that is not a lidar file", () => {
    expect(() => parseLidar(new ArrayBuffer(8))).toThrow(/ALD1/);
  });

  it("should read the shipped sweeps over the recording's whole length", () => {
    const sweeps = parseLidar(bytes("lidar.bin"));
    expect(sweeps.length).toBeGreaterThan(70);
    expect(sweeps[0]?.t).toBeGreaterThanOrEqual(0);
    expect(sweeps.at(-1)?.t).toBeLessThan(16);
  });
});

describe("parseBoxes", () => {
  it("should read the shipped boxes with sizes an object could have", () => {
    const frames = parseBoxes(bytes("boxes.bin"));
    expect(frames.length).toBe(156);
    const all = frames.flatMap((f) => f.boxes);
    expect(all.length).toBeGreaterThan(1000);
    for (const box of all) {
      expect(box.length).toBeGreaterThan(0);
      expect(box.length).toBeLessThan(26);
      expect(Math.abs(box.yaw)).toBeLessThanOrEqual(Math.PI + 1e-3);
    }
  });
});

describe("indexAt", () => {
  it("should give the last time at or before t", () => {
    expect(indexAt([0, 1, 2, 3], 2.5)).toBe(2);
    expect(indexAt([0, 1, 2, 3], 2)).toBe(2);
    expect(indexAt([0, 1, 2, 3], 9)).toBe(3);
  });

  it("should give the first before it begins", () => {
    expect(indexAt([1, 2], 0)).toBe(0);
  });
});

describe("poseAt", () => {
  const ego: DriveInfo["ego"] = [
    [0, 0, 0, 3.1],
    [1, 10, 0, -3.1],
  ];

  it("should go between the samples either side", () => {
    expect(poseAt(ego, 0.5).x).toBeCloseTo(5);
  });

  it("should turn the short way round through ±π", () => {
    expect(Math.abs(poseAt(ego, 0.5).yaw)).toBeGreaterThan(3.1);
  });

  it("should hold at the ends", () => {
    expect(poseAt(ego, 5).x).toBeCloseTo(10);
  });
});

describe("derivative", () => {
  it("should divide by the seconds between samples", () => {
    expect(
      derivative([
        [0, 0],
        [0.5, 2],
        [1, 2],
      ]),
    ).toEqual([
      [0.5, 4],
      [1, 0],
    ]);
  });

  it("should give no point over no time", () => {
    expect(
      derivative([
        [1, 0],
        [1, 5],
      ]),
    ).toEqual([]);
  });
});

describe("project", () => {
  it("should put what the camera looks at in the middle of the canvas", () => {
    const camera = lookAt([0, -10, 5], [0, 0, 0], 400, 300);
    const [x, y] = project(camera, 0, 0, 0) ?? [];
    expect(x).toBeCloseTo(200);
    expect(y).toBeCloseTo(150);
  });

  it("should not draw what is behind the camera", () => {
    const camera = lookAt([0, -10, 5], [0, 0, 0], 400, 300);
    expect(project(camera, 0, -30, 5)).toBeNull();
  });

  it("should keep the car in the lower middle of the follow view", () => {
    const camera = chase({ x: 3, y: 4, yaw: 1 }, 800, 600, { swing: 0 });
    const [x, y] = project(camera, 3, 4, -0.4) ?? [];
    expect(x).toBeCloseTo(400);
    expect(y).toBeGreaterThan(300);
  });
});

describe("corners", () => {
  it("should turn a box about its middle, base first", () => {
    const [first, , , , top] = corners({
      x: 1,
      y: 1,
      z: 1,
      yaw: Math.PI / 2,
      length: 4,
      width: 2,
      height: 2,
      category: 0,
    });
    expect(first?.[0]).toBeCloseTo(0);
    expect(first?.[1]).toBeCloseTo(3);
    expect(first?.[2]).toBeCloseTo(0);
    expect(top?.[2]).toBeCloseTo(2);
  });
});

describe("clock", () => {
  it("should write a time in a recording as the app does", () => {
    expect(clock(15.942)).toBe("00:00:15.942");
    expect(clock(3725.5)).toBe("01:02:05.500");
  });
});

describe("sampleAt", () => {
  it("should go between the samples either side", () => {
    expect(
      sampleAt(
        [
          [0, 0],
          [2, 4],
        ],
        1,
      ),
    ).toBe(2);
  });

  it("should give nothing for no samples", () => {
    expect(sampleAt([], 1)).toBe(0);
  });
});

describe("columns", () => {
  it("should sum the bins each column covers", () => {
    expect(columns([1, 2, 3, 4, 5, 6], 3)).toEqual([3, 7, 11]);
  });
});

describe("filmstrip", () => {
  it("should fit as many pictures as the track holds at its height", () => {
    const shown = filmstrip([0, 1, 2, 3], 4, 100, 20, 1);
    expect(shown.map((s) => s.left)).toEqual([0, 20, 40, 60, 80]);
  });

  it("should show the picture taken at the middle of each stretch", () => {
    const shown = filmstrip([0, 1, 2, 3], 4, 80, 20, 1);
    expect(shown.map((s) => s.index)).toEqual([0, 1, 2, 3]);
  });

  it("should leave a stretch before the first picture empty", () => {
    expect(filmstrip([3], 4, 80, 20, 1).map((s) => s.index)).toEqual([0]);
  });
});

describe("signed", () => {
  it("should always write the sign, so the reading keeps its width", () => {
    expect(signed(1.5)).toBe("+1.500");
    expect(signed(-1.5)).toBe("−1.500");
    expect(signed(1.5).length).toBe(signed(-1.5).length);
  });

  it("should write a value that rounds to zero as +0", () => {
    expect(signed(-0.0001)).toBe("+0.000");
  });
});

describe("linePathOf", () => {
  it("should move to the first point and draw to the rest", () => {
    expect(
      linePathOf([
        [0, 1],
        [2.25, 3],
      ]),
    ).toBe("M0.0 1.0L2.3 3.0");
  });
});

describe("recordingTime", () => {
  const playing = { still: false, video: null, seconds: 3, speed: 1 };
  const video = { ready: true, paused: false, currentTime: 4 };

  it("should hold on the still moment when the card is not playing", () => {
    expect(
      recordingTime({ ...playing, still: true, video }, 15.94, 0.5, 7.6),
    ).toBe(7.6);
  });

  it("should follow the video once it plays, offset to its first picture", () => {
    expect(recordingTime({ ...playing, video }, 15.94, 0.5, 7.6)).toBe(4.5);
  });

  it("should never run past the end of the recording on the video", () => {
    const late = { ...video, currentTime: 15.9 };
    expect(recordingTime({ ...playing, video: late }, 15.94, 0.5, 7.6)).toBe(
      15.94,
    );
  });

  it("should use the page's clock while the video is loading or paused", () => {
    expect(
      recordingTime(
        { ...playing, video: { ...video, ready: false } },
        15.94,
        0.5,
        7.6,
      ),
    ).toBe(3);
    expect(
      recordingTime(
        { ...playing, video: { ...video, paused: true } },
        15.94,
        0.5,
        7.6,
      ),
    ).toBe(3);
  });

  it("should go round the recording at the speed asked", () => {
    expect(
      recordingTime({ ...playing, seconds: 10, speed: 2 }, 15.94, 0.5, 7.6),
    ).toBeCloseTo(4.06);
  });
});
