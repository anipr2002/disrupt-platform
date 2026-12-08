import { describe, expect, it } from "vitest";
import { compile } from "./compile";
import { workerSource } from "./runtime";
import { generateTypesLib } from "./types-lib";
import { UTILITIES } from "./utilities";

const TYPES = generateTypesLib({ topics: [], datatypes: {} });

/**
 * Compiles `body` as a script's default export, with `imports` above it, runs it in a
 * worker as the app does, and gives what it returns for one event.
 */
function run(imports: string, body: string): unknown {
  const compiled = compile(
    {
      name: "Helpers",
      sourceCode: `${imports}
export const inputs = ["/in"];
export const output = "/studio_script/out";
export default function script(): { value: unknown } {
${body}
}
`,
    },
    TYPES,
  );
  expect(compiled.diagnostics).toEqual([]);
  const posted: unknown[] = [];
  const scope: Record<string, unknown> & {
    onmessage: ((event: { data: unknown }) => void) | null;
  } = {
    onmessage: null,
    postMessage: (message: unknown) => posted.push(message),
  };
  new Function("self", workerSource(compiled.javascript, compiled.modules))(
    scope,
  );
  expect(posted[0]).toEqual({ ready: true, error: null, logs: [] });
  scope.onmessage?.({ data: { events: [{}], globals: {} } });
  const ran = posted.at(-1) as {
    outputs: { message: { value: unknown } }[];
    errors: unknown[];
  };
  expect(ran.errors).toEqual([]);
  return ran.outputs[0].message.value;
}

describe("the helper modules a user script imports", () => {
  it("should each type-check on their own, so no script is blamed for them", () => {
    const imports = Object.keys(UTILITIES)
      .map((name) => `import * as ${name} from "./${name}";`)
      .join("\n");
    const compiled = compile(
      {
        name: "All",
        sourceCode: `${imports}
export const inputs = ["/in"];
export const output = "/studio_script/out";
export default function script(): { n: number } {
  return { n: [${Object.keys(UTILITIES).join(", ")}].length };
}
`,
      },
      TYPES,
    );

    expect(compiled.diagnostics).toEqual([]);
    expect(Object.keys(compiled.modules).sort()).toEqual(
      Object.keys(UTILITIES).sort(),
    );
  });

  it("should be found with or without the .ts Foxglove's documentation writes", () => {
    expect(
      run(
        `import { compare } from "./time.ts";\nimport { dot } from "./vectors";`,
        "return { value: [compare({ sec: 1, nsec: 0 }, { sec: 2, nsec: 0 }), dot([1, 2], [3, 4])] };",
      ),
    ).toEqual([-1, 11]);
  });

  it("should subtract times with nanoseconds carried, and order them", () => {
    expect(
      run(
        `import { areSame, compare, subtractTimes } from "./time";`,
        `return { value: [
  subtractTimes({ sec: 5, nsec: 100 }, { sec: 3, nsec: 200 }),
  subtractTimes({ sec: 1, nsec: 999_999_999 }, { sec: 0, nsec: -1 }),
  compare({ sec: 2, nsec: 5 }, { sec: 2, nsec: 3 }),
  areSame({ sec: 2, nsec: 5 }, { sec: 2, nsec: 5 }),
] };`,
      ),
    ).toEqual([{ sec: 1, nsec: 999_999_900 }, { sec: 2, nsec: 0 }, 2, true]);
  });

  it("should rotate a point by a quaternion and give roll, pitch and yaw in degrees", () => {
    const [rotated, euler] = run(
      `import { rotate } from "./vectors";\nimport { quaternionToEuler } from "./quaternions";`,
      `const quarter = { x: 0, y: 0, z: Math.SQRT1_2, w: Math.SQRT1_2 };
return { value: [rotate(quarter, { x: 1, y: 0, z: 0 }), quaternionToEuler(quarter)] };`,
    ) as [{ x: number; y: number; z: number }, Record<string, number>];

    expect(rotated.x).toBeCloseTo(0, 12);
    expect(rotated.y).toBeCloseTo(1, 12);
    expect(rotated.z).toBeCloseTo(0, 12);
    expect(euler.roll).toBeCloseTo(0, 9);
    expect(euler.pitch).toBeCloseTo(0, 9);
    expect(euler.yaw).toBeCloseTo(90, 9);
  });

  it("should cross, scale and add vectors", () => {
    expect(
      run(
        `import { cross, scalarMultiply, vectorAddition } from "./vectors";`,
        "return { value: [cross([1, 0, 0], [0, 1, 0]), scalarMultiply([1, -2], 3), vectorAddition([[1, 2], [10, 20], [100, 200]])] };",
      ),
    ).toEqual([
      [0, 0, 1],
      [3, -6],
      [111, 222],
    ]);
  });

  it("should build a marker with every field it was not given set to nothing", () => {
    const marker = run(
      `import { buildRosMarker, MarkerTypes } from "./markers";`,
      'return { value: buildRosMarker({ type: MarkerTypes.SPHERE, ns: "goal" }) };',
    ) as Record<string, unknown>;

    expect(marker).toMatchObject({
      type: 2,
      ns: "goal",
      id: 0,
      text: "",
      points: [],
      frame_locked: false,
      header: { frame_id: "", stamp: { sec: 0, nsec: 0 } },
    });
  });

  it("should read a point cloud's points through the reader of each field", () => {
    expect(
      run(
        `import { readPoints } from "./pointClouds";\nimport { DATATYPE } from "./readers";`,
        `const data = new Uint8Array(14);
const view = new DataView(data.buffer);
view.setFloat32(0, 1.5, true); view.setInt16(4, -7, true);
view.setFloat32(7, -2.25, true); view.setInt16(11, 300, true); data[13] = 9;
return { value: readPoints({
  header: { frame_id: "", stamp: { sec: 0, nsec: 0 }, seq: 0 },
  height: 1, width: 2, is_bigendian: false, point_step: 7, row_step: 14, is_dense: true,
  fields: [
    { name: "x", offset: 0, datatype: DATATYPE.float32, count: 1 },
    { name: "i", offset: 4, datatype: DATATYPE.int16, count: 1 },
  ],
  data,
}) };`,
      ),
    ).toEqual([
      [1.5, -7],
      [-2.25, 300],
    ]);
  });

  it("should move points to a range and colour them by how far they were", () => {
    const [colors, points] = run(
      `import { convertToRangeView } from "./pointClouds";`,
      `const points = [{ x: 1, y: 0, z: 0 }, { x: 0, y: 4, z: 0 }];
const colors = convertToRangeView(points, 2, true);
return { value: [colors, points] };`,
    ) as [Record<string, number>[], Record<string, number>[]];

    expect(points).toEqual([
      { x: 2, y: 0, z: 0 },
      { x: 0, y: 2, z: 0 },
    ]);
    expect(colors[0]).toEqual({ r: 1, g: 0.4, b: 0.4, a: 1 });
    expect(colors[1].b).toBe(1);
  });
});

describe("Foxglove's schemas in a user script", () => {
  const SCENE = `import { SceneUpdate, LineType } from "@foxglove/schemas";

export const inputs = ["/in"];
export const output = "/studio_script/scene";

export default function script(): SceneUpdate {
  return { deletions: [], entities: [{
    timestamp: { sec: 0, nsec: 0 }, frame_id: "map", id: "a",
    lifetime: { sec: 0, nsec: 0 }, frame_locked: false, metadata: [],
    arrows: [], cubes: [], spheres: [], cylinders: [], triangles: [], texts: [], models: [],
    lines: [{ type: LineType.LINE_LOOP, pose: { position: { x: 0, y: 0, z: 0 }, orientation: { x: 0, y: 0, z: 0, w: 1 } },
      thickness: 1, scale_invariant: false, points: [], color: { r: 1, g: 0, b: 0, a: 1 }, colors: [], indices: [] }],
  }] };
}
`;

  it("should check a script against @foxglove/schemas, its enums inlined", () => {
    const compiled = compile({ name: "Scene", sourceCode: SCENE }, TYPES);

    expect(compiled.diagnostics).toEqual([]);
    expect(compiled.javascript).toMatch(/type: 1 \/\* .*LINE_LOOP \*\//);
  });

  it("should say which field a script's SceneUpdate gets wrong", () => {
    const compiled = compile(
      {
        name: "Scene",
        sourceCode: SCENE.replace('frame_id: "map"', "frame_id: 3"),
      },
      TYPES,
    );

    expect(compiled.diagnostics.map((d) => d.message).join("\n")).toContain(
      "Type 'number' is not assignable to type 'string'",
    );
  });
});
