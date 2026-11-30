import { describe, expect, it } from "vitest";
import { pictureMesh } from "./picture";

describe("pictureMesh", () => {
  it("gives the top left vertex the picture's first pixel and the last its last", () => {
    const { uvs } = pictureMesh(2, 1);

    // Vertices row by row: (0,0) (1,0) (2,0) then (0,1) (1,1) (2,1).
    expect([...uvs]).toEqual([0, 0, 0.5, 0, 1, 0, 0, 1, 0.5, 1, 1, 1]);
  });

  it("makes two triangles a cell, over the cell's own four corners", () => {
    const { index } = pictureMesh(2, 1);

    expect([...index]).toEqual([0, 3, 1, 1, 3, 4, 1, 4, 2, 2, 4, 5]);
  });

  it("covers every cell of a larger mesh once", () => {
    const { uvs, index } = pictureMesh(24, 24);

    expect(uvs.length).toBe(25 * 25 * 2);
    expect(index.length).toBe(24 * 24 * 6);
    expect(Math.max(...index)).toBe(25 * 25 - 1);
  });
});
