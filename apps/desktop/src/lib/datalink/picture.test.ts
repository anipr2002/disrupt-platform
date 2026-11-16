import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodePicture, isPicture } from "./picture";

/** Bytes written by the data link's own encoder; see the fixture test in `picture.rs`. */
function datalinkFixture(): ArrayBuffer {
  const file = readFileSync(
    new URL(
      "../../../../../crates/datalink/fixtures/picture.bin",
      import.meta.url,
    ),
  );
  return file.buffer.slice(file.byteOffset, file.byteOffset + file.byteLength);
}

describe("decodePicture, given bytes from the data link's encoder", () => {
  it("reads the request, the time and the header", () => {
    const picture = decodePicture(datalinkFixture());

    expect({
      requestId: picture.requestId,
      tNs: picture.tNs,
      source: picture.source,
      mime: picture.mime,
      sources: picture.sources,
    }).toEqual({
      requestId: 7,
      tNs: BigInt("1763000000123456789"),
      source: "color",
      mime: "image/jpeg",
      sources: ["color", "depth"],
    });
  });

  it("ends with the picture as the camera encoded it", () => {
    const picture = decodePicture(datalinkFixture());

    expect([...picture.bytes]).toEqual([0xff, 0xd8, 0xff, 0xe0, 0x00]);
  });
});

describe("isPicture", () => {
  it("knows a picture by its first four bytes", () => {
    expect(isPicture(datalinkFixture())).toBe(true);
  });

  it("says a frame is not a picture", () => {
    const frame = new Uint8Array([0x44, 0x46, 0x52, 0x33, 0, 0, 0, 0]);

    expect(isPicture(frame.buffer)).toBe(false);
  });
});

describe("decodePicture, given bytes that are not a picture", () => {
  it("refuses a message too short to hold the header", () => {
    expect(() => decodePicture(new ArrayBuffer(8))).toThrow("too short");
  });

  it("refuses a header longer than the message", () => {
    const bytes = new Uint8Array(datalinkFixture().slice(0, 30));

    expect(() => decodePicture(bytes.buffer)).toThrow("inside its header");
  });
});
