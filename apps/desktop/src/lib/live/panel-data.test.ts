import { describe, expect, it } from "vitest";
import type { DataLink } from "@/lib/datalink/client";
import type { SourceStatus } from "./bridge";
import { clockNow, SourceSession } from "./panel-data";

const playback = {
  startNs: 100n,
  endNs: 900n,
  atNs: 400n,
  playing: false,
  speed: 1,
  looping: false,
  rangeNs: null as readonly [bigint, bigint] | null,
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

describe("clockNow", () => {
  const playing = { ...playback, playing: true, speed: 1 };

  it("runs on from where the engine said, at its speed, to the end", () => {
    expect(clockNow({ playback: playing, at: 0 }, 0.0002)).toBe(600n);
    expect(clockNow({ playback: playing, at: 0 }, 1)).toBe(900n);
  });

  it("stops at a range's end while it stood before it, as the engine's clock does", () => {
    const ranged = { ...playing, rangeNs: [300n, 500n] as const };
    expect(clockNow({ playback: ranged, at: 0 }, 1)).toBe(500n);
    const past = { ...ranged, atNs: 600n };
    expect(clockNow({ playback: past, at: 0 }, 1)).toBe(900n);
  });
});

describe("SourceSession's asks", () => {
  const answering = () => {
    let answer: (value: unknown) => void = () => {};
    const link = {
      sourceAsk: () =>
        new Promise((resolve) => {
          answer = (body) => resolve({ epoch: 0, body });
        }),
    } as unknown as DataLink;
    return { link, answer: (body: unknown) => answer(body) };
  };

  it("should hold a panel's ask open until it is answered, for an export to wait on", async () => {
    const { link, answer } = answering();
    const session = new SourceSession(link);
    const data = session.panel("plot-1");

    const mark = performance.now();
    const asked = data.ask("plot", {});
    const whileAsked = session.asks.waitingFor(mark, mark);
    answer("ok");
    await asked;
    const later = performance.now() + 1000;

    expect(whileAsked).toEqual(["plot-1"]);
    expect(session.asks.waitingFor(later, later)).toEqual([]);
  });

  it("should forget a panel once it has gone", () => {
    const { link } = answering();
    const session = new SourceSession(link);
    const data = session.panel("image-1");
    void data.ask("image", {});

    data.dispose();

    expect(session.asks.known()).toEqual([]);
  });
});
