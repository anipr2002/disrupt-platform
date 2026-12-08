import { describe, expect, it } from "vitest";
import {
  codeText,
  holderText,
  listingCount,
  normaliseServer,
  type PlatformListing,
  pageText,
  parseRecordingFrom,
  readListing,
  readStanding,
  rfc3339Ns,
  serverRows,
} from "./platform";

/** What the engine answers for a server with two recordings, as its API words them. */
const WIRE = {
  type: "platform_recordings",
  id: 4,
  server: "http://127.0.0.1:4890",
  most: 2000,
  recordings: [
    {
      id: "rec_new",
      path: "runs/2025-11-24/drive.mcap",
      size: 48_200_000,
      createdAt: "2025-11-24T17:10:00Z",
      importedAt: "2025-11-24T17:10:01Z",
      start: "2025-11-24T17:00:00.250Z",
      end: "2025-11-24T17:04:12.750Z",
      importStatus: "complete",
      device: { id: "dev_1", name: "rover-1" },
    },
    {
      id: "rec_old",
      path: "bench.mcap",
      size: 512,
      createdAt: "2025-11-24T16:10:00Z",
      start: "2025-11-24T16:00:00Z",
      end: "2025-11-24T16:00:09.990000001Z",
      importStatus: "complete",
    },
    { id: "rec_broken", path: "x.mcap" },
  ],
  devices: [{ id: "dev_1", name: "rover-1" }, { id: 7 }],
};

describe("readListing", () => {
  it("keeps well-formed recordings and devices, and drops the rest", () => {
    const listing = readListing(WIRE);

    expect(listing.server).toBe("http://127.0.0.1:4890");
    expect(listing.recordings.map((r) => r.id)).toEqual(["rec_new", "rec_old"]);
    expect(listing.recordings[1]?.device).toBeNull();
    expect(listing.devices).toEqual([{ id: "dev_1", name: "rover-1" }]);
  });

  it("reads nothing out of an answer that is not a listing", () => {
    expect(readListing(null)).toEqual({
      server: "",
      recordings: [],
      devices: [],
      most: 2000,
    });
  });
});

describe("normaliseServer", () => {
  it("reaches an address without a scheme over HTTP", () => {
    expect(normaliseServer(" 127.0.0.1:4890/ ")).toBe("http://127.0.0.1:4890");
  });

  it("keeps https", () => {
    expect(normaliseServer("https://data.example.org/")).toBe(
      "https://data.example.org",
    );
  });

  it("refuses what no server is reached at", () => {
    for (const text of ["", "ws://127.0.0.1:8765", "http://", "my server"]) {
      expect(normaliseServer(text), text).toBeNull();
    }
  });
});

describe("rfc3339Ns", () => {
  it("keeps every nanosecond", () => {
    expect(rfc3339Ns("2023-04-06T18:27:45.876543210Z")).toBe(
      1_680_805_665_876_543_210n,
    );
  });

  it("reads a shorter fraction as tenths, hundredths and so on", () => {
    expect(rfc3339Ns("2023-04-06T09:15:30.5Z")).toBe(
      1_680_772_530_500_000_000n,
    );
    expect(rfc3339Ns("2023-04-06T09:15:30.250Z")).toBe(
      1_680_772_530_250_000_000n,
    );
  });

  it("reads a whole second and an offset", () => {
    expect(rfc3339Ns("2023-04-06T09:15:30Z")).toBe(1_680_772_530_000_000_000n);
    expect(rfc3339Ns("2023-04-06T11:15:30+02:00")).toBe(
      1_680_772_530_000_000_000n,
    );
  });

  it("reads nothing that is not RFC 3339", () => {
    expect(rfc3339Ns("yesterday")).toBeNull();
    expect(rfc3339Ns("2023-04-06")).toBeNull();
  });
});

describe("serverRows", () => {
  it("names each recording by its file and says its device, length and size", () => {
    const rows = serverRows(readListing(WIRE), "UTC");

    expect(rows).toEqual([
      {
        id: "rec_new",
        title: "drive.mcap",
        path: "runs/2025-11-24/drive.mcap",
        when: "24 Nov, 17:00:00",
        detail: "rover-1 · 4 min 12 s · 48.2 MB",
      },
      {
        id: "rec_old",
        title: "bench.mcap",
        path: "bench.mcap",
        when: "24 Nov, 16:00:00",
        detail: "No device · 9 s · 512 B",
      },
    ]);
  });
});

describe("listingCount", () => {
  const listing = (n: number, most = 2000): PlatformListing => ({
    server: "",
    devices: [],
    most,
    recordings: Array.from({ length: n }, (_, i) => ({
      id: `rec_${i}`,
      path: "a.mcap",
      size: 1,
      start: "2025-11-24T16:00:00Z",
      end: "2025-11-24T16:00:00Z",
      device: null,
    })),
  });

  it("counts the recordings", () => {
    expect(listingCount(listing(0))).toBe("No recordings");
    expect(listingCount(listing(1))).toBe("1 recording");
    expect(listingCount(listing(3))).toBe("3 recordings");
  });

  it("says when older recordings were left out", () => {
    expect(listingCount(listing(3, 3))).toBe("The newest 3 recordings");
  });
});

describe("parseRecordingFrom", () => {
  it("offers files unless a server was chosen last", () => {
    expect(parseRecordingFrom(null)).toBe("files");
    expect(parseRecordingFrom("nonsense")).toBe("files");
    expect(parseRecordingFrom("server")).toBe("server");
  });
});

describe("readStanding", () => {
  it("should read a code waiting to be typed, with its page and how long it works", () => {
    expect(
      readStanding({
        state: "waiting",
        code: "ABCD2345",
        page: "http://127.0.0.1:4894/device?user_code=ABCD2345",
        expires_in: 600,
      }),
    ).toEqual({
      state: "waiting",
      code: "ABCD2345",
      page: "http://127.0.0.1:4894/device?user_code=ABCD2345",
      expiresIn: 600,
    });
  });

  it("should read who is signed in, and as what", () => {
    expect(
      readStanding({
        state: "signed_in",
        role: "admin",
        email: "ada@example.com",
        name: "Ada",
        problem: null,
      }),
    ).toEqual({
      state: "signed_in",
      role: "admin",
      email: "ada@example.com",
      name: "Ada",
      problem: null,
    });
  });

  it("should keep why a sign-in ended", () => {
    expect(
      readStanding({ state: "signed_out", problem: "the code expired" }),
    ).toEqual({ state: "signed_out", problem: "the code expired" });
  });

  it("should read a server without sign-in as open", () => {
    expect(readStanding({ state: "open" })).toEqual({ state: "open" });
  });

  it("should take what it does not know for signed out, never signed in", () => {
    expect(readStanding({ state: "signed_in" })).toEqual({
      state: "signed_out",
      problem: null,
    });
    expect(readStanding({ state: "waiting", code: 4 })).toEqual({
      state: "signed_out",
      problem: null,
    });
    expect(readStanding(null)).toEqual({ state: "signed_out", problem: null });
  });
});

describe("codeText", () => {
  it("should show an eight-letter code in halves", () => {
    expect(codeText("ABCD2345")).toBe("ABCD-2345");
  });

  it("should show a code of another length as it is", () => {
    expect(codeText("CODE0001X")).toBe("CODE0001X");
  });
});

describe("pageText", () => {
  it("should leave out the scheme and the code filled in after the path", () => {
    expect(pageText("https://auth.example.com/device?user_code=ABCD2345")).toBe(
      "auth.example.com/device",
    );
  });

  it("should keep a port", () => {
    expect(pageText("http://127.0.0.1:4894/device")).toBe(
      "127.0.0.1:4894/device",
    );
  });

  it("should give back what is not an address", () => {
    expect(pageText("not a page")).toBe("not a page");
  });
});

describe("holderText", () => {
  const signedIn = {
    state: "signed_in" as const,
    role: "member",
    problem: null,
  };

  it("should name a person by their email", () => {
    expect(
      holderText({ ...signedIn, email: "ada@example.com", name: "Ada" }),
    ).toBe("ada@example.com");
  });

  it("should name an API key by its name", () => {
    expect(holderText({ ...signedIn, email: null, name: "ci" })).toBe("ci");
  });
});
