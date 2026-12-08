import { describe, expect, it } from "vitest";
import {
  doneShare,
  failedOnExisting,
  isUnderWay,
  readVideoExport,
  underWayText,
} from "./state";

describe("readVideoExport", () => {
  it("should read a finished export's file size and time in the window's words", () => {
    expect(
      readVideoExport({
        state: "done",
        path: "/a.mp4",
        frames: 300,
        file_bytes: 1234,
        took_ms: 9000,
      }),
    ).toEqual({
      state: "done",
      path: "/a.mp4",
      frames: 300,
      fileBytes: 1234,
      tookMs: 9000,
    });
  });

  it("should keep why an export failed", () => {
    expect(
      readVideoExport({ state: "failed", path: "/a.mp4", problem: "no room" }),
    ).toEqual({ state: "failed", path: "/a.mp4", problem: "no room" });
  });
});

describe("doneShare", () => {
  it("should count the frames encoded of all there are while writing", () => {
    expect(
      doneShare({ state: "writing", path: "/a", frames: 75, total: 300 }),
    ).toBe(0.25);
  });

  it("should count nothing while Cisco's library is fetched", () => {
    expect(doneShare({ state: "preparing", path: "/a", fetching: true })).toBe(
      0,
    );
  });

  it("should never pass the whole when more frames are said than expected", () => {
    expect(
      doneShare({ state: "writing", path: "/a", frames: 4, total: 3 }),
    ).toBe(1);
  });
});

describe("underWayText", () => {
  it("should say Cisco's library is being fetched on the first MP4", () => {
    expect(
      underWayText({ state: "preparing", path: "/a", fetching: true }),
    ).toBe("Fetching Cisco's H.264 library");
  });

  it("should say which frame of how many, with thousands separated", () => {
    expect(
      underWayText({ state: "writing", path: "/a", frames: 1200, total: 3000 }),
    ).toBe("Frame 1,200 of 3,000");
  });

  it("should say nothing once an export has ended", () => {
    expect(underWayText({ state: "cancelled" })).toBeNull();
    expect(isUnderWay({ state: "cancelled" })).toBe(false);
  });
});

describe("failedOnExisting", () => {
  it("should offer to replace only a file the engine found already there", () => {
    const failed = (problem: string) =>
      failedOnExisting({ state: "failed", path: "/a.gif", problem });
    expect(
      failed("/a.gif already exists: choose another name, or replace it"),
    ).toBe(true);
    expect(failed("/a.gif could not be written: no room")).toBe(false);
  });
});
