import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { readTake, TAKE_MAGIC, timeNs } from "./take";

const fixture = () => {
  const bytes = readFileSync(
    new URL(
      "../../../../../crates/live/fixtures/answers/user_scripts.bin",
      import.meta.url,
    ),
  );
  return bytes.buffer.slice(
    bytes.byteOffset,
    bytes.byteOffset + bytes.byteLength,
  );
};

describe("reading a take of user scripts' messages", () => {
  it("reads what the Rust encoder writes, byte arrays as views of the answer", () => {
    const take = readTake(fixture());

    expect(take).toMatchObject({
      epoch: 3,
      restarts: 1,
      wanted: [],
      dropped: 0,
    });
    expect(take.events).toHaveLength(2);
    expect(take.events[0]).toMatchObject({
      topic: "/img",
      receiveTime: { sec: 1, nsec: 7 },
      datatype: "pkg/Blob",
    });
    const data = (take.events[0].message as { data: Uint8Array }).data;
    expect(data).toBeInstanceOf(Uint8Array);
    expect([...data]).toEqual([1, 2, 3, 4]);
    expect(take.events[1].message).toEqual({ x: 0.5, y: 0 });
  });

  it("refuses bytes that are not a take", () => {
    const wrong = new ArrayBuffer(8);
    new DataView(wrong).setUint32(0, TAKE_MAGIC + 1, true);

    expect(() => readTake(wrong)).toThrow("not a take");
  });

  it("gives a receive time in nanoseconds without losing any", () => {
    expect(timeNs({ sec: 1764000000, nsec: 123456789 })).toBe(
      1764000000123456789n,
    );
  });
});
