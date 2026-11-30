import { describe, expect, it } from "vitest";
import { SCENE_DATA_VERSION } from "@/lib/scene-data/drawing";
import { decodeAnswer, type Head } from "./answer";

/** Little-endian bytes, written as the Rust side writes them. */
class Bytes {
  private readonly out: number[] = [];
  ascii(text: string) {
    for (const c of text) this.out.push(c.charCodeAt(0));
  }
  raw(bytes: Iterable<number>) {
    for (const byte of bytes) this.out.push(byte);
  }
  u32(v: number) {
    const b = new DataView(new ArrayBuffer(4));
    b.setUint32(0, v, true);
    this.raw(new Uint8Array(b.buffer));
  }
  f32(v: number) {
    const b = new DataView(new ArrayBuffer(4));
    b.setFloat32(0, v, true);
    this.raw(new Uint8Array(b.buffer));
  }
  f64(v: number) {
    const b = new DataView(new ArrayBuffer(8));
    b.setFloat64(0, v, true);
    this.raw(new Uint8Array(b.buffer));
  }
  i64(v: bigint) {
    const b = new DataView(new ArrayBuffer(8));
    b.setBigInt64(0, v, true);
    this.raw(new Uint8Array(b.buffer));
  }
  /** A `u32` byte length, UTF-8, zeros to four, as `disrupt_scene_data`'s wire writes. */
  string(text: string) {
    const utf8 = new TextEncoder().encode(text);
    this.u32(utf8.length);
    this.raw(utf8);
    this.pad();
  }
  pad() {
    while (this.out.length % 4 !== 0) this.out.push(0);
  }
  get length() {
    return this.out.length;
  }
  buffer(): ArrayBuffer {
    return new Uint8Array(this.out).buffer;
  }
}

const head = (over: Partial<Head> = {}): Head => ({
  seq: "7",
  fixedFrame: "map",
  displayFrame: "base_link",
  noTransforms: false,
  view: null,
  frames: [
    { name: "map", parent: null, depth: 0 },
    { name: "base_link", parent: "map", depth: 1 },
  ],
  framesKey: "2:abc",
  sections: [{ topic: "/scan", version: "3", sent: true, groups: 1 }],
  topics: [],
  missing: [],
  robot: null,
  transforms: [],
  ...over,
});

type Pose = [number, number, number, number, number, number, number];

/**
 * A drawing in the "DSCN" layout (`crates/scene-data/src/wire.rs`): one group in
 * `frame`, with no shapes, and the problems given.
 */
function drawing(out: Bytes, frame: string | null, problems: string[] = []) {
  out.ascii("DSCN");
  out.u32(SCENE_DATA_VERSION);
  out.u32(frame === null ? 0 : 1);
  out.u32(problems.length);
  for (const problem of problems) out.string(problem);
  if (frame === null) return;
  out.string(frame);
  out.i64(1_700_000_000n);
  out.u32(250_000_000);
  out.u32(1);
  for (const v of [1, 2, 3, 0, 0, 0, 1]) out.f64(v);
  out.u32(1);
  out.string("/scan");
  out.u32(0);
}

/**
 * An answer laid out byte for byte as the 3D processor writes it
 * (`crates/live/src/processor/three_d.rs`, the end of `ask`): "D3D2", the JSON's length
 * before padding, the JSON, zeros to four, the frames' count and poses, the groups'
 * count and poses, then the drawing.
 */
function written(
  json: Head,
  frames: Pose[],
  groups: Pose[],
  frame: string | null = "base_link",
  problems: string[] = [],
): ArrayBuffer {
  const out = new Bytes();
  const text = new TextEncoder().encode(JSON.stringify(json));
  out.ascii("D3D2");
  out.u32(text.length);
  out.raw(text);
  out.pad();
  for (const poses of [frames, groups]) {
    out.u32(poses.length);
    for (const pose of poses) for (const v of pose) out.f32(v);
  }
  drawing(out, frame, problems);
  return out.buffer();
}

const placed: Pose = [1, 2, 3, 0, 0, 0, 1];
const turned: Pose = [0.5, -0.25, 0, 0, 0, 0.5, 0.75];
const nowhere: Pose = [Number.NaN, 0, 0, 0, 0, 0, 1];

describe("decodeAnswer", () => {
  it("should read the JSON the processor writes", () => {
    const json = head({ noTransforms: true, view: [1, 2, 3, 0, 0, 0, 1] });

    expect(decodeAnswer(written(json, [], [])).head).toEqual(json);
  });

  it("should read every frame's place, seven floats a frame, in order", () => {
    const answer = decodeAnswer(written(head(), [placed, turned], []));

    expect([...answer.framePoses]).toEqual([...placed, ...turned]);
  });

  it("should read every group's place after the frames'", () => {
    const answer = decodeAnswer(written(head(), [placed], [turned, placed]));

    expect([...answer.groupPoses]).toEqual([...turned, ...placed]);
  });

  it("should keep a place that is not known as a NaN x", () => {
    const answer = decodeAnswer(written(head(), [nowhere], []));

    expect(Number.isNaN(answer.framePoses[0])).toBe(true);
  });

  it("should read the drawing that follows the poses", () => {
    const answer = decodeAnswer(written(head(), [placed], [placed]));

    expect(answer.drawing.groups.map((g) => [g.frameId, g.owners])).toEqual([
      ["base_link", ["/scan"]],
    ]);
  });

  it("should read the drawing's problems", () => {
    const answer = decodeAnswer(
      written(head(), [], [], null, ["/scan: no frame_id"]),
    );

    expect(answer.drawing.problems).toEqual(["/scan: no frame_id"]);
  });

  it("should find the poses after JSON whose length is not a multiple of four", () => {
    for (const pad of ["", "x", "xx", "xxx"]) {
      const answer = decodeAnswer(
        written(head({ framesKey: `k${pad}` }), [placed], [turned]),
      );

      expect([...answer.framePoses, ...answer.groupPoses]).toEqual([
        ...placed,
        ...turned,
      ]);
    }
  });

  it("should read JSON longer than 64 KiB, as a tree of thousands of frames makes", () => {
    const frames = Array.from({ length: 3_000 }, (_, i) => ({
      name: `link_${i}_with_a_long_name`,
      parent: "map",
      depth: 1,
    }));

    const answer = decodeAnswer(written(head({ frames }), [placed], []));

    expect(answer.head.frames).toHaveLength(3_000);
    expect([...answer.framePoses]).toEqual(placed);
  });

  it("should find the poses after JSON with names that are not ASCII", () => {
    const json = head({ displayFrame: "Greifer_größe" });

    const answer = decodeAnswer(written(json, [placed], []));

    expect(answer.head.displayFrame).toBe("Greifer_größe");
    expect([...answer.framePoses]).toEqual(placed);
  });

  it("should give the poses as views onto the answer, not copies", () => {
    const buffer = written(head(), [placed], [turned]);

    expect(decodeAnswer(buffer).groupPoses.buffer).toBe(buffer);
  });

  it("should refuse bytes that are not the 3D processor's", () => {
    const other = new Uint8Array(written(head(), [], []));
    other.set(
      [..."D3D1"].map((c) => c.charCodeAt(0)),
      0,
    );

    expect(() => decodeAnswer(other.buffer)).toThrow(
      "not an answer of the 3D processor",
    );
  });

  it("should refuse an answer that ends inside its JSON", () => {
    const whole = written(head(), [], []);

    expect(() => decodeAnswer(whole.slice(0, 40))).toThrow(
      "ends inside its JSON",
    );
  });

  it("should refuse an answer that ends inside its poses", () => {
    const whole = new Uint8Array(written(head(), [placed, turned], [], null));
    const text = new DataView(whole.buffer).getUint32(4, true);
    const posesAt = (8 + text + 3) & ~3;

    expect(() =>
      decodeAnswer(whole.slice(0, posesAt + 4 + 28 + 10).buffer),
    ).toThrow("ends inside its poses");
  });
});
