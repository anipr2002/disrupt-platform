import { describe, expect, it } from "vitest";
import {
  FRAME_MAGIC,
  firstSize,
  frameAt,
  frameCount,
  frameMessage,
  MOST_PIXELS,
  sizesFor,
  videoPath,
  withFormat,
} from "./frames";

const S = 1_000_000_000n;
const range = (from: bigint, to: bigint) => ({ fromNs: from, toNs: to });

describe("frameCount", () => {
  it("should count a frame at the start and every 1/fps s up to the end", () => {
    expect(frameCount(range(10n * S, 20n * S), 30)).toBe(301);
    expect(frameCount(range(0n, 999_999_999n), 10)).toBe(10);
  });

  it("should count one frame for a range of no length and none backwards", () => {
    expect(frameCount(range(5n, 5n), 30)).toBe(1);
    expect(frameCount(range(5n, 4n), 30)).toBe(0);
  });
});

describe("frameAt", () => {
  it("should place each frame n/fps s after the start, to the nanosecond", () => {
    const r = range(100n * S, 110n * S);
    expect(frameAt(r, 0, 30)).toBe(100n * S);
    expect(frameAt(r, 1, 30)).toBe(100n * S + 33_333_333n);
    expect(frameAt(r, 2, 30)).toBe(100n * S + 66_666_667n);
    expect(frameAt(r, 300, 30)).toBe(110n * S);
  });
});

describe("sizesFor", () => {
  it("should offer an MP4 as shown and at the usual heights, even and in shape", () => {
    const sizes = sizesFor(1201, 677, "mp4");
    expect(sizes.map((s) => [s.label, s.width, s.height])).toEqual([
      ["As shown", 1202, 678],
      ["720p", 1278, 720],
      ["1080p", 1916, 1080],
      ["1440p", 2554, 1440],
    ]);
  });

  it("should leave out a size over the most a frame may be", () => {
    const sizes = sizesFor(3000, 1000, "mp4");
    expect(sizes.every((s) => s.width * s.height <= MOST_PIXELS)).toBe(true);
    expect(sizes.map((s) => s.label)).not.toContain("1440p");
  });

  it("should offer a GIF at smaller widths first, never wider than shown", () => {
    const sizes = sizesFor(700, 400, "gif");
    expect(sizes.map((s) => [s.label, s.width, s.height])).toEqual([
      ["480 wide", 480, 274],
      ["640 wide", 640, 366],
      ["As shown", 700, 400],
    ]);
  });

  it("should offer nothing for a dashboard not laid out", () => {
    expect(sizesFor(0, 400, "mp4")).toEqual([]);
  });
});

describe("firstSize", () => {
  it("should choose 1080p for an MP4 and 640 wide for a GIF where there are such", () => {
    expect(firstSize(sizesFor(1200, 700, "mp4"), "mp4")?.label).toBe("1080p");
    expect(firstSize(sizesFor(1200, 700, "gif"), "gif")?.label).toBe(
      "640 wide",
    );
    expect(firstSize(sizesFor(500, 300, "gif"), "gif")?.label).toBe("As shown");
  });
});

describe("videoPath", () => {
  it("should put the video beside the recording, named after it and the range", () => {
    const r = { fromNs: 12_500_000_000n, toNs: 20_000_000_000n };
    expect(videoPath(["/data/run.mcap"], r, 0n, "mp4")).toBe(
      "/data/run-12.500-20.000.mp4",
    );
    expect(withFormat("/data/run-12.500-20.000.mp4", "gif")).toBe(
      "/data/run-12.500-20.000.gif",
    );
    expect(withFormat("/data/clip.mov", "gif")).toBe("/data/clip.mov");
  });
});

describe("frameMessage", () => {
  it("should lay a frame out as DVF1, its id and index, then its pixels", () => {
    const pixels = new Uint8ClampedArray([1, 2, 3, 4, 5, 6, 7, 8]);
    const view = new DataView(frameMessage(7, 300, pixels));
    expect(view.getUint32(0, true)).toBe(FRAME_MAGIC);
    expect(
      String.fromCharCode(
        view.getUint8(0),
        view.getUint8(1),
        view.getUint8(2),
        view.getUint8(3),
      ),
    ).toBe("DVF1");
    expect([view.getUint32(4, true), view.getUint32(8, true)]).toEqual([
      7, 300,
    ]);
    expect([...new Uint8Array(view.buffer, 12)]).toEqual([
      1, 2, 3, 4, 5, 6, 7, 8,
    ]);
  });
});
