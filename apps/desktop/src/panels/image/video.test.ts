import { describe, expect, it } from "vitest";
import type { Topic } from "../context";
import { formatName, isVideo, readFrames } from "./video";

interface Written {
  seq: bigint;
  logTime: bigint;
  stamp: bigint;
  key: boolean;
  codec: string | null;
  data: number[];
}

/**
 * An answer laid out byte for byte as `encode` in `crates/live/src/processor/video.rs`
 * writes it: "DVD1", the count, `fresh` and three zeros; then each frame's seq, log
 * time and stamp as u64s, the key byte, the codec's length, two zeros, the frame's
 * length as a u32, the codec in ASCII and the frame.
 */
function written(fresh: boolean, frames: Written[]): ArrayBuffer {
  const bytes: number[] = [];
  const u32 = (v: number) => {
    for (let i = 0; i < 4; i++) bytes.push((v >>> (8 * i)) & 0xff);
  };
  const u64 = (v: bigint) => {
    for (let i = 0n; i < 8n; i++) bytes.push(Number((v >> (8n * i)) & 0xffn));
  };
  bytes.push(..."DVD1".split("").map((c) => c.charCodeAt(0)));
  u32(frames.length);
  bytes.push(fresh ? 1 : 0, 0, 0, 0);
  for (const frame of frames) {
    const codec = [...(frame.codec ?? "")].map((c) => c.charCodeAt(0));
    u64(frame.seq);
    u64(frame.logTime);
    u64(frame.stamp);
    bytes.push(frame.key ? 1 : 0, codec.length, 0, 0);
    u32(frame.data.length);
    bytes.push(...codec, ...frame.data);
  }
  return new Uint8Array(bytes).buffer;
}

const keyframe: Written = {
  seq: 41n,
  logTime: 1_700_000_000_123_456_789n,
  stamp: 1_700_000_000_100_000_000n,
  key: true,
  codec: "avc1.42E01E",
  data: [0, 0, 0, 1, 0x67, 0x42],
};
const delta: Written = {
  seq: 42n,
  logTime: 1_700_000_000_156_789_012n,
  stamp: 1_700_000_000_133_333_333n,
  key: false,
  codec: null,
  data: [0, 0, 0, 1, 0x41],
};

describe("readFrames", () => {
  it("should read each frame's numbers, kind and codec as the processor writes them", () => {
    const read = readFrames(written(true, [keyframe, delta]));

    expect(read?.frames.map(({ data: _data, ...frame }) => frame)).toEqual([
      {
        seq: 41n,
        logTimeNs: 1_700_000_000_123_456_789n,
        stampNs: 1_700_000_000_100_000_000n,
        key: true,
        codec: "avc1.42E01E",
      },
      {
        seq: 42n,
        logTimeNs: 1_700_000_000_156_789_012n,
        stampNs: 1_700_000_000_133_333_333n,
        key: false,
        codec: "",
      },
    ]);
  });

  it("should give each frame's bytes as they came, after its codec", () => {
    const read = readFrames(written(true, [keyframe, delta]));

    expect(read?.frames.map((f) => [...f.data])).toEqual([
      keyframe.data,
      delta.data,
    ]);
  });

  it("should give the frames as views onto the answer, not copies", () => {
    const buffer = written(true, [keyframe]);

    expect(readFrames(buffer)?.frames[0]?.data.buffer).toBe(buffer);
  });

  it("should say an answer starts over from a keyframe when its flag is 1", () => {
    expect(readFrames(written(true, [keyframe]))?.fresh).toBe(true);
  });

  it("should say an answer follows on when its flag is 0", () => {
    expect(readFrames(written(false, [delta]))?.fresh).toBe(false);
  });

  it("should read nanoseconds past 2^53 exactly", () => {
    const late = { ...delta, logTime: 2n ** 63n + 1n };

    expect(readFrames(written(false, [late]))?.frames[0]?.logTimeNs).toBe(
      2n ** 63n + 1n,
    );
  });

  it("should read an answer of no frames as none", () => {
    expect(readFrames(written(false, []))).toEqual({
      fresh: false,
      frames: [],
    });
  });

  it("should refuse bytes that are not an answer of frames", () => {
    const other = new Uint8Array(written(true, [keyframe]));
    other.set(
      [..."D3D2"].map((c) => c.charCodeAt(0)),
      0,
    );

    expect(readFrames(other.buffer)).toBeNull();
  });

  it("should refuse an answer shorter than its head", () => {
    expect(readFrames(written(true, []).slice(0, 11))).toBeNull();
  });

  it("should refuse an answer cut inside a frame's head", () => {
    const whole = written(true, [keyframe]);

    expect(readFrames(whole.slice(0, 12 + 31))).toBeNull();
  });

  it("should refuse an answer cut inside a frame's bytes", () => {
    const whole = written(true, [keyframe, delta]);

    expect(readFrames(whole.slice(0, whole.byteLength - 1))).toBeNull();
  });
});

describe("isVideo", () => {
  const topic = (schemaName: string): Topic => ({
    name: "/camera/h264",
    schemaName,
    encoding: "cdr",
    schemaEncoding: "ros2msg",
  });

  it("should take Foxglove's compressed video under each of its names", () => {
    expect(
      [
        "foxglove.CompressedVideo",
        "foxglove_msgs/CompressedVideo",
        "foxglove_msgs/msg/CompressedVideo",
      ].map((name) => isVideo(topic(name))),
    ).toEqual([true, true, true]);
  });

  it("should not take a compressed picture or no topic", () => {
    expect(isVideo(topic("sensor_msgs/msg/CompressedImage"))).toBe(false);
    expect(isVideo(undefined)).toBe(false);
  });
});

describe("formatName", () => {
  it("should name each format by its codec string, as a person reads it", () => {
    expect(
      [
        "avc1.42E01E",
        "avc3.640028",
        "hev1.1.6.L93.B0",
        "hvc1.1.6",
        "vp09.00.10.08",
        "av01.0.04M.08",
      ].map(formatName),
    ).toEqual(["H.264", "H.264", "H.265", "H.265", "VP9", "AV1"]);
  });

  it("should leave a codec string it does not know as it is", () => {
    expect(formatName("mp4v.20.9")).toBe("mp4v.20.9");
  });
});
