import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodeDrawing, SCENE_DATA_VERSION } from "./drawing";

/**
 * The drawing `disrupt-scene-data`'s own test writes (`wire.rs`, `everything`): the one
 * check that the two languages read the layout alike. After a deliberate change to it,
 * `UPDATE_FIXTURES=1 cargo test -p disrupt-scene-data fixture` writes it again.
 */
function fixture(): ArrayBuffer {
  const bytes = readFileSync(
    new URL(
      "../../../../../crates/scene-data/fixtures/drawing.bin",
      import.meta.url,
    ),
  );
  return bytes.buffer.slice(
    bytes.byteOffset,
    bytes.byteOffset + bytes.byteLength,
  );
}

describe("decodeDrawing on the Rust encoder's fixture", () => {
  it("reads the version Rust wrote", () => {
    const buffer = fixture();

    expect(new DataView(buffer).getUint32(4, true)).toBe(SCENE_DATA_VERSION);
  });

  it("reads every section of the first group, the picture last", () => {
    const drawing = decodeDrawing(fixture());

    expect(drawing.problems).toEqual([
      "a line strip of one point",
      "marker 3 has an unknown type 42",
    ]);
    const [group, empty] = drawing.groups;
    expect(group.grids).toHaveLength(4);
    expect(group.pictures).toHaveLength(1);
    expect(empty.pictures).toEqual([]);
  });

  it("reads a picture's size, mesh, tint and pixels", () => {
    const [picture] = decodeDrawing(fixture()).groups[0].pictures;

    expect(picture.owner).toBe(2);
    expect([picture.width, picture.height]).toEqual([2, 1]);
    expect([picture.columns, picture.rows]).toEqual([1, 1]);
    expect([...picture.tint]).toEqual([255, 255, 255, 200]);
    expect([...picture.positions]).toEqual([
      -0.5, -0.25, 1, 0.5, -0.25, 1, -0.5, 0.25, 1, 0.5, 0.25, 1,
    ]);
    expect([...picture.pixels]).toEqual([255, 0, 0, 255, 0, 0, 255, 255]);
  });
});
