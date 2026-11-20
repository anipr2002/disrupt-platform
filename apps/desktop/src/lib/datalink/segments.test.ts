import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodeCloud } from "./cloud";
import { decodeSegments, isSegments } from "./segments";

/** Bytes written by the data link's own encoder; see the fixture test in `segments.rs`. */
function datalinkFixture(name = "segments.bin"): ArrayBuffer {
  const file = readFileSync(
    new URL(`../../../../../crates/datalink/fixtures/${name}`, import.meta.url),
  );
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("decodeSegments, given bytes from the data link's encoder", () => {
  it("reads the request, the time and the service", () => {
    const found = decodeSegments(datalinkFixture());

    expect({
      requestId: found.requestId,
      tNs: found.tNs,
      service: found.service,
    }).toEqual({
      requestId: 7,
      tNs: BigInt("1763000000123456789"),
      service: "segmenter",
    });
  });

  it("reads each object's label, frame, counts and box", () => {
    const found = decodeSegments(datalinkFixture());

    expect(
      found.objects.map((o) => ({
        label: o.label,
        frame: o.frame,
        count: o.count,
        of: o.of,
        voxelM: o.voxelM,
        geometries: o.geometries,
      })),
    ).toEqual([
      {
        label: "crate",
        frame: "cam",
        count: 2,
        of: 2,
        voxelM: 0,
        geometries: [
          {
            label: "crate",
            center: {
              x: 10,
              y: 20,
              z: 600,
              rotation: { w: 1, x: 0, y: 0, z: 0 },
            },
            shape: { kind: "box", x: 200, y: 100, z: 40 },
          },
        ],
      },
      { label: "", frame: "cam", count: 1, of: 1, voxelM: 0, geometries: [] },
    ]);
  });

  it("gives each object its own points, in metres", () => {
    const found = decodeSegments(datalinkFixture());

    expect(found.objects[0].positions.length).toBe(6);
    expect([...found.objects[0].positions].sort((a, b) => a - b)).toEqual([
      -1, 0.5, 2, 3, 4, 5,
    ]);
    expect([...found.objects[1].positions]).toEqual([6, 7, 8]);
  });

  it("views the points in place rather than copying them", () => {
    const buffer = datalinkFixture();

    const found = decodeSegments(buffer);

    expect(found.objects[1].positions.buffer).toBe(buffer);
  });
});

describe("isSegments", () => {
  it("tells segments from a point cloud", () => {
    expect(isSegments(datalinkFixture())).toBe(true);
    expect(isSegments(datalinkFixture("cloud.bin"))).toBe(false);
  });

  it("is not fooled into decoding a cloud", () => {
    expect(() => decodeSegments(datalinkFixture("cloud.bin"))).toThrow(
      /not segments/,
    );
    expect(decodeCloud(datalinkFixture("cloud.bin")).count).toBe(2);
  });
});

describe("decodeSegments, given a broken message", () => {
  it("refuses one that ends inside its points", () => {
    const whole = datalinkFixture();

    expect(() => decodeSegments(whole.slice(0, whole.byteLength - 4))).toThrow(
      /inside their points/,
    );
  });
});
