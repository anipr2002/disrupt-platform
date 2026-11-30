import { describe, expect, it } from "vitest";
import type { DataLink } from "@/lib/datalink/client";
import type { SourceStatus } from "./bridge";
import { SourceSession } from "./panel-data";

const playback = {
  startNs: 100n,
  endNs: 900n,
  atNs: 400n,
  playing: false,
  speed: 1,
  looping: false,
};

const status = (kind: SourceStatus["kind"], played: typeof playback | null) =>
  ({ kind, epoch: 0, playback: played }) as unknown as SourceStatus;

describe("SourceSession's moment", () => {
  it("gives a recording's first and last moments as its range", () => {
    const session = new SourceSession({} as DataLink);
    session.noteStatus(status("files", playback));
    expect(session.moment.range()).toEqual({ startNs: 100n, endNs: 900n });
    expect(session.moment.now()).toBe(400n);
  });

  it("gives no range for a live source", () => {
    const session = new SourceSession({} as DataLink);
    session.noteStatus(status("foxglove", null));
    expect(session.moment.range()).toBeNull();
    expect(session.moment.live()).toBe(true);
  });
});
