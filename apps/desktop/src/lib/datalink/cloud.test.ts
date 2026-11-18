import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodeCloud, isCloud } from "./cloud";

/** Bytes written by the data link's own encoder; see the fixture test in `cloud.rs`. */
function datalinkFixture(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/datalink/fixtures/cloud.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("decodeCloud, given bytes from the data link's encoder", () => {
  it("reads the request, the time and the counts", () => {
    const cloud = decodeCloud(datalinkFixture());

    expect({
      requestId: cloud.requestId,
      tNs: cloud.tNs,
      count: cloud.count,
      of: cloud.of,
      voxelM: cloud.voxelM,
    }).toEqual({
      requestId: 7,
      tNs: BigInt("1763000000123456789"),
      count: 2,
      of: 1000,
      voxelM: 0.25,
    });
  });

  it("reads each point's position in metres", () => {
    const cloud = decodeCloud(datalinkFixture());

    expect([...cloud.positions]).toEqual([0.5, -1, 2, 3, 4, 5]);
  });

  it("reads each point's colour", () => {
    const cloud = decodeCloud(datalinkFixture());

    expect(cloud.colours && [...cloud.colours]).toEqual([255, 128, 1, 0, 0, 7]);
  });

  it("views the positions on the message itself, without copying them", () => {
    const buffer = datalinkFixture();

    const cloud = decodeCloud(buffer);

    expect(cloud.positions.buffer).toBe(buffer);
  });
});

describe("decodeCloud, given a cloud with no colour", () => {
  it("gives no colours", () => {
    const bytes = new Uint8Array(datalinkFixture().slice(0, 32 + 24));
    new DataView(bytes.buffer).setUint32(28, 0, true);

    expect(decodeCloud(bytes.buffer).colours).toBeNull();
  });
});

describe("isCloud", () => {
  it("knows a cloud by its first four bytes", () => {
    expect(isCloud(datalinkFixture())).toBe(true);
  });

  it("says a picture is not a cloud", () => {
    const picture = new Uint8Array([0x44, 0x50, 0x43, 0x31, 0, 0, 0, 0]);

    expect(isCloud(picture.buffer)).toBe(false);
  });
});

describe("decodeCloud, given bytes that are not a cloud", () => {
  it("refuses a message too short to hold the header", () => {
    expect(() => decodeCloud(new ArrayBuffer(8))).toThrow("too short");
  });

  it("refuses a message shorter than the points it says it holds", () => {
    const bytes = datalinkFixture().slice(0, 40);

    expect(() => decodeCloud(bytes)).toThrow("ends inside its points");
  });
});
