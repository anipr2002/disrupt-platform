import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  decodeMeshSet,
  type MeshPart,
  meshLookup,
  meshSetOf,
  meshSetsOf,
  meshUrl,
  partColour,
} from "./robot-meshes";

/** The G1's meshes as the app ships them, built by `scripts/robot-meshes/build.sh`. */
const g1File = readFileSync(
  new URL("../../../public/robots/unitree-g1-29dof.bin", import.meta.url),
);
const g1 = decodeMeshSet(
  g1File.buffer.slice(g1File.byteOffset, g1File.byteOffset + g1File.byteLength),
);

/** Where a part's mesh reaches, in its link's frame, in millimetres. */
function bounds(part: MeshPart) {
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < part.positions.length; i += 3) {
    for (let a = 0; a < 3; a++) {
      min[a] = Math.min(min[a], part.positions[i + a]);
      max[a] = Math.max(max[a], part.positions[i + a]);
    }
  }
  return {
    centre: min.map((m, a) => (m + max[a]) / 2),
    size: min.map((m, a) => max[a] - m),
  };
}

describe("decodeMeshSet, the G1's shipped meshes", () => {
  it("holds a mesh for every link of the 29-joint G1 that has one", () => {
    const motors = [
      "hip_pitch",
      "hip_roll",
      "hip_yaw",
      "knee",
      "ankle_pitch",
      "ankle_roll",
      "shoulder_pitch",
      "shoulder_roll",
      "shoulder_yaw",
      "elbow",
      "wrist_roll",
      "wrist_pitch",
      "wrist_yaw",
    ].flatMap((joint) => [`left_${joint}_link`, `right_${joint}_link`]);
    const rest = [
      "pelvis",
      "pelvis_contour_link",
      "waist_yaw_link",
      "waist_roll_link",
      "torso_link",
      "head_link",
      "logo_link",
      "waist_support_link",
      "left_rubber_hand",
      "right_rubber_hand",
    ];
    expect([...g1.keys()].sort()).toEqual([...motors, ...rest].sort());
  });

  it("gives every triangle corners that exist", () => {
    for (const [link, part] of g1) {
      expect(part.positions.length % 3, link).toBe(0);
      expect(part.indices.length % 3, link).toBe(0);
      const vertices = part.positions.length / 3;
      expect(Math.max(...part.indices), link).toBeLessThan(vertices);
    }
  });

  it("puts each mesh where erh's driver puts that link's box", () => {
    // The boxes' centres, in millimetres in each link's frame, as viam-server reported
    // them from erh/viam-unitree on 2026-11-27. The driver sized them to the same
    // meshes, so a mesh in the wrong frame, units or turn would miss its box.
    const boxes: Record<string, [number, number, number]> = {
      pelvis: [0, 0, -72],
      left_shoulder_pitch_link: [0, 37, -5],
      torso_link: [8, 0, 145],
      head_link: [4, 0, 428],
      left_hip_pitch_link: [-1, 49, -21],
    };
    for (const [link, centre] of Object.entries(boxes)) {
      const part = g1.get(link);
      expect(part, link).toBeDefined();
      if (!part) continue;
      const found = bounds(part).centre;
      centre.forEach((value, axis) => {
        expect(
          Math.abs(found[axis] - value),
          `${link} axis ${axis}`,
        ).toBeLessThan(6);
      });
    }
  });

  it("keeps the shoulder its real size, in millimetres", () => {
    const part = g1.get("left_shoulder_pitch_link");
    expect(part).toBeDefined();
    if (!part) return;
    // The driver's box for it is 64 × 76 × 92 mm.
    const size = bounds(part).size;
    [64, 76, 92].forEach((value, axis) => {
      expect(Math.abs(size[axis] - value)).toBeLessThan(6);
    });
  });

  it("marks the dark parts dark and the white ones light", () => {
    // Unitree's description gives the pelvis and hip pitch "dark", the rest "white".
    expect(g1.get("pelvis")?.shade).toBeCloseTo(0.2, 3);
    expect(g1.get("left_hip_pitch_link")?.shade).toBeCloseTo(0.2, 3);
    expect(g1.get("left_shoulder_pitch_link")?.shade).toBeCloseTo(0.7, 3);
  });
});

describe("decodeMeshSet, a file it cannot read", () => {
  it("refuses a file that is not a mesh set", () => {
    expect(() =>
      decodeMeshSet(new TextEncoder().encode("PNG!........").buffer),
    ).toThrow(/not a mesh set/);
  });

  it("refuses a newer version", () => {
    const file = new Uint8Array(12);
    file.set(new TextEncoder().encode("DRMS"));
    new DataView(file.buffer).setUint32(4, 2, true);
    expect(() => decodeMeshSet(file.buffer)).toThrow(/version 2/);
  });

  it("refuses a file cut short", () => {
    const cut = g1File.subarray(0, 1000);
    expect(() =>
      decodeMeshSet(cut.buffer.slice(cut.byteOffset, cut.byteOffset + 1000)),
    ).toThrow(/cut short/);
  });
});

describe("meshSetOf", () => {
  it("gives the G1's meshes to its driver's body and arms", () => {
    for (const model of [
      "erh:viam-unitree:g1-body",
      "erh:viam-unitree:g1-left-arm",
      "erh:viam-unitree:g1-right-arm",
    ]) {
      expect(meshSetOf(model), model).toBe("unitree-g1-29dof");
    }
  });

  it("gives none to models whose links are not the G1's", () => {
    for (const model of [
      "erh:viam-unitree:g1",
      "disrupt:sim:humanoid-body",
      "rdk:builtin:fake",
      null,
      undefined,
    ]) {
      expect(meshSetOf(model), String(model)).toBeNull();
    }
  });
});

describe("meshSetsOf", () => {
  it("names each component that has meshes, with its set", () => {
    expect(
      meshSetsOf([
        { name: "body", model: "erh:viam-unitree:g1-body" },
        { name: "left-arm", model: "erh:viam-unitree:g1-left-arm" },
        { name: "lidar", model: "erh:viam-unitree:g1-lidar" },
        { name: "arm", model: null },
      ]),
    ).toEqual([
      ["body", "unitree-g1-29dof"],
      ["left-arm", "unitree-g1-29dof"],
    ]);
  });
});

describe("meshUrl", () => {
  it("is a file the app ships with itself", () => {
    expect(meshUrl("unitree-g1-29dof")).toBe("/robots/unitree-g1-29dof.bin");
  });
});

describe("partColour", () => {
  it("keeps white parts the Scene's light grey and dark ones a darker grey", () => {
    expect(partColour(0.7)).toBe(0xd4d4d8);
    expect(partColour(0.2)).toBe(0x71717a);
  });
});

describe("meshLookup", () => {
  const part: MeshPart = {
    positions: new Float32Array(9),
    indices: new Uint16Array([0, 1, 2]),
    shade: 0.7,
  };
  const loaded = new Map([["unitree-g1-29dof", new Map([["pelvis", part]])]]);

  it("finds a component's link in the set its model takes", () => {
    const find = meshLookup([["body", "unitree-g1-29dof"]], loaded);
    expect(find("body", "pelvis")).toBe(part);
  });

  it("finds nothing for a component with no set, or a link the set lacks", () => {
    const find = meshLookup([["body", "unitree-g1-29dof"]], loaded);
    expect(find("arm", "pelvis")).toBeNull();
    expect(find("body", "imu_in_pelvis")).toBeNull();
  });

  it("finds nothing while a set has not loaded", () => {
    const find = meshLookup([["body", "unitree-g1-29dof"]], new Map());
    expect(find("body", "pelvis")).toBeNull();
  });
});
