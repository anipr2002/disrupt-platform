import { describe, expect, it } from "vitest";
import { readListing, sameRows } from "./listing";

const WIRE = {
  source: "recording",
  from_ns: "1700000000123456789",
  to_ns: "1700000005123456789",
  took_ms: 12.5,
  tracks: [
    {
      topic: "/a",
      schema: "pkg/V",
      count: 3,
      first_ns: "1700000000123456789",
      last_ns: "1700000001123456789",
      gaps: 1,
      taken: true,
    },
    {
      topic: "/b",
      schema: "",
      count: 0,
      first_ns: null,
      last_ns: null,
      gaps: 0,
      taken: false,
    },
  ],
};

describe("readListing", () => {
  it("should read times past what a number holds exactly", () => {
    const listing = readListing(WIRE);
    expect(listing.fromNs).toBe(1_700_000_000_123_456_789n);
    expect(listing.tracks[0].lastNs).toBe(1_700_000_001_123_456_789n);
  });

  it("should keep a track with no messages as having no times", () => {
    const listing = readListing(WIRE);
    expect(listing.tracks[1]).toEqual({
      topic: "/b",
      schema: "",
      count: 0,
      firstNs: null,
      lastNs: null,
      gaps: 0,
      taken: false,
    });
  });
});

describe("sameRows", () => {
  it("should hold for the same tracks", () => {
    expect(sameRows(readListing(WIRE), readListing(WIRE))).toBe(true);
  });

  it("should not hold once a count changes", () => {
    const more = structuredClone(WIRE);
    more.tracks[0].count = 4;
    expect(sameRows(readListing(WIRE), readListing(more))).toBe(false);
  });
});
