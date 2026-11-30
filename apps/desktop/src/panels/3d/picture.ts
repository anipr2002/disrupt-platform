/**
 * How a camera's picture is stretched over the mesh Rust places it on
 * (`disrupt_scene_data::picture`): the texture coordinate of each vertex, and the
 * triangles of each cell. Free of three.js, so it is tested in Node.
 */

/** Grid meshes already worked out, by their cells across and down. */
const made = new Map<string, { uvs: Float32Array; index: Uint32Array }>();

/**
 * For a mesh of `columns × rows` cells whose vertices run row by row from the picture's
 * top left: each vertex's texture coordinate, `u` across and `v` down (row 0 of the
 * pixels is `v = 0`, as a texture that is not flipped holds it), and two triangles a cell,
 * turning the same way. Shared between pictures of the same mesh: do not change them.
 */
export function pictureMesh(
  columns: number,
  rows: number,
): { uvs: Float32Array; index: Uint32Array } {
  const key = `${columns}x${rows}`;
  const found = made.get(key);
  if (found) return found;
  const across = columns + 1;
  const uvs = new Float32Array(across * (rows + 1) * 2);
  for (let j = 0; j <= rows; j++) {
    for (let i = 0; i <= columns; i++) {
      const at = (j * across + i) * 2;
      uvs[at] = i / columns;
      uvs[at + 1] = j / rows;
    }
  }
  const index = new Uint32Array(columns * rows * 6);
  let n = 0;
  for (let j = 0; j < rows; j++) {
    for (let i = 0; i < columns; i++) {
      const a = j * across + i;
      const b = a + 1;
      const c = a + across;
      const d = c + 1;
      index.set([a, c, b, b, c, d], n);
      n += 6;
    }
  }
  const mesh = { uvs, index };
  made.set(key, mesh);
  return mesh;
}
