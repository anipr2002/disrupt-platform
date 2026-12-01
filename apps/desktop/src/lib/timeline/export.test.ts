import { describe, expect, it } from "vitest";
import {
  countText,
  exportableTopics,
  exportPath,
  failedOnExisting,
  isWholePath,
  percentText,
  readExport,
  sizeText,
  tookText,
  topicsToAsk,
} from "./export";

const S = 1_000_000_000n;
const START = 1_763_400_000n * S;
const range = { fromNs: START + 12n * S + S / 2n, toNs: START + 20n * S };

describe("exportPath", () => {
  it("should put the copy beside the recording, named by it and the range's ends", () => {
    expect(exportPath(["/data/run.mcap"], range, START)).toBe(
      "/data/run-12.500-20.000.mcap",
    );
    expect(exportPath(["/data/drive.bag", "/data/b.bag"], range, START)).toBe(
      "/data/drive-12.500-20.000.mcap",
    );
  });

  it("should give only a name for a recording read by URL, which has no folder here", () => {
    expect(
      exportPath(["https://example.com/logs/run%201.mcap?sig=x"], range, START),
    ).toBe("run 1-12.500-20.000.mcap");
  });
});

describe("isWholePath", () => {
  it("should take only a path from the root", () => {
    expect([isWholePath("/a/b.mcap"), isWholePath("b.mcap")]).toEqual([
      true,
      false,
    ]);
  });
});

describe("exportableTopics", () => {
  it("should list the recording's own topics once, in order, without one compared", () => {
    expect(
      exportableTopics([
        { topic: "/b" },
        { topic: "//B/a" },
        { topic: "/a" },
        { topic: "/a" },
      ]),
    ).toEqual(["/a", "/b"]);
  });
});

describe("topicsToAsk", () => {
  it("should ask for every topic as null, and otherwise for those chosen in order", () => {
    const every = ["/a", "/b", "/c"];
    expect(topicsToAsk(every, new Set(every))).toBeNull();
    expect(topicsToAsk(every, new Set(["/c", "/a"]))).toEqual(["/a", "/c"]);
    expect(topicsToAsk(every, new Set())).toEqual([]);
  });
});

describe("readExport", () => {
  it("should read each state the engine says", () => {
    expect(readExport({ state: "idle" })).toEqual({ state: "idle" });
    expect(
      readExport({
        state: "writing",
        path: "/c.mcap",
        done: 0.25,
        messages: 10,
        bytes: 400,
      }),
    ).toEqual({
      state: "writing",
      path: "/c.mcap",
      done: 0.25,
      messages: 10,
      bytes: 400,
    });
    expect(
      readExport({
        state: "done",
        path: "/c.mcap",
        done: 1,
        messages: 12,
        bytes: 500,
        file_bytes: 300,
        topics: 2,
        latched: ["/tf_static"],
        events: 1,
        took_ms: 4.5,
      }),
    ).toEqual({
      state: "done",
      path: "/c.mcap",
      messages: 12,
      bytes: 500,
      fileBytes: 300,
      topics: 2,
      latched: ["/tf_static"],
      events: 1,
      tookMs: 4.5,
    });
    expect(
      readExport({ state: "failed", path: "/c.mcap", problem: "full" }),
    ).toEqual({ state: "failed", path: "/c.mcap", problem: "full" });
    expect(readExport({ state: "cancelled", path: "/c.mcap" })).toEqual({
      state: "cancelled",
      path: "/c.mcap",
    });
  });

  it("should tell a failure over a file already there from any other", () => {
    const failed = (problem: string) =>
      readExport({ state: "failed", path: "/c.mcap", problem });
    expect(
      failedOnExisting(
        failed("/c.mcap already exists: choose another name, or replace it"),
      ),
    ).toBe(true);
    expect(failedOnExisting(failed("could not write /c.mcap: disk full"))).toBe(
      false,
    );
  });
});

describe("the numbers it shows", () => {
  it("should write counts, sizes, times and progress exactly", () => {
    expect(countText(1234567)).toBe("1,234,567");
    expect([sizeText(512), sizeText(12_345_678), sizeText(1e9)]).toEqual([
      ["512", "B"],
      ["12.3", "MB"],
      ["1.0", "GB"],
    ]);
    expect([tookText(840.4), tookText(2150)]).toEqual([
      ["840", "ms"],
      ["2.15", "s"],
    ]);
    expect([
      percentText(0.426, false),
      percentText(1, false),
      percentText(1, true),
    ]).toEqual(["42", "99", "100"]);
  });
});
