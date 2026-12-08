import { describe, expect, it } from "vitest";
import type { Playback } from "../live/bridge";
import { runVideoExport, settleAsks, type VideoLink, type Window } from "./run";
import { AskLedger } from "./settle";
import type { VideoExportState } from "./state";

const S = 1_000_000_000n;
const playback = (atNs: bigint): Playback => ({
  startNs: 0n,
  endNs: 10n * S,
  atNs,
  playing: false,
  speed: 1,
  looping: false,
  rangeNs: null,
});

/** A link that does what the engine does and writes down what it was asked. */
function fakeLink(options: { preparing?: number; failAt?: number } = {}) {
  const said: string[] = [];
  let preparing = options.preparing ?? 0;
  let frames = 0;
  const total = { n: 0 };
  const writing = (): VideoExportState => ({
    state: "writing",
    path: "/v.gif",
    frames,
    total: total.n,
  });
  const link: VideoLink = {
    async startVideoExport(start) {
      said.push(`start ${start.frames}`);
      total.n = start.frames;
      return preparing > 0
        ? { state: "preparing", path: start.path, fetching: true }
        : writing();
    },
    async videoExportState() {
      said.push("state");
      preparing -= 1;
      return preparing > 0
        ? { state: "preparing", path: "/v.gif", fetching: true }
        : writing();
    },
    async stepVideoExport(atNs) {
      said.push(`step ${atNs}`);
      return { playback: playback(atNs), epoch: 3 };
    },
    async sendVideoFrame(index, pixels) {
      said.push(`frame ${index} ${pixels.length}`);
      if (index === options.failAt)
        return { state: "failed", path: "/v.gif", problem: "no room" };
      frames += 1;
      return writing();
    },
    async finishVideoExport() {
      said.push("finish");
      return {
        state: "done",
        path: "/v.gif",
        frames,
        fileBytes: 10,
        tookMs: 1,
      };
    },
    async cancelVideoExport() {
      said.push("cancel");
      return { state: "cancelled" };
    },
  };
  return { link, said };
}

function fakeWindow(said: string[], onPaint?: () => void): Window {
  let now = 0;
  return {
    stepped: (p) => said.push(`stepped ${p.atNs}`),
    settle: async () => {
      said.push("settle");
      return undefined;
    },
    paint: async () => {
      said.push("paint");
      onPaint?.();
      now += 5;
      return new Uint8ClampedArray(8);
    },
    now: () => now,
    pause: async () => {},
  };
}

const request = {
  path: "/v.gif",
  format: "gif" as const,
  width: 2,
  height: 1,
  fps: 2,
  range: { fromNs: 2n * S, toNs: 3n * S },
  replace: false,
};

describe("runVideoExport", () => {
  it("should step, settle, paint and send each frame in turn, then finish", async () => {
    const { link, said } = fakeLink();
    const window = fakeWindow(said);

    const ended = await runVideoExport(
      link,
      window,
      request,
      () => {},
      new AbortController().signal,
    );

    expect(said).toEqual([
      "start 3",
      `step ${2n * S}`,
      `stepped ${2n * S}`,
      "settle",
      "paint",
      "frame 0 8",
      `step ${2n * S + S / 2n}`,
      `stepped ${2n * S + S / 2n}`,
      "settle",
      "paint",
      "frame 1 8",
      `step ${3n * S}`,
      `stepped ${3n * S}`,
      "settle",
      "paint",
      "frame 2 8",
      "finish",
    ]);
    expect(ended.state).toBe("done");
  });

  it("should wait while Cisco's library is fetched before stepping", async () => {
    const { link, said } = fakeLink({ preparing: 3 });

    await runVideoExport(
      link,
      fakeWindow(said),
      request,
      () => {},
      new AbortController().signal,
    );

    expect(said.slice(0, 5)).toEqual([
      "start 3",
      "state",
      "state",
      "state",
      `step ${2n * S}`,
    ]);
  });

  it("should cancel and send nothing more once asked to stop", async () => {
    const { link, said } = fakeLink();
    const stop = new AbortController();
    const window = fakeWindow(said, () => {
      if (said.filter((s) => s === "paint").length === 2) stop.abort();
    });

    const ended = await runVideoExport(
      link,
      window,
      request,
      () => {},
      stop.signal,
    );

    expect(said.slice(-3)).toEqual(["paint", "frame 1 8", "cancel"]);
    expect(ended.state).toBe("cancelled");
  });

  it("should stop at a frame the engine could not encode, saying why", async () => {
    const { link, said } = fakeLink({ failAt: 1 });

    const ended = await runVideoExport(
      link,
      fakeWindow(said),
      request,
      () => {},
      new AbortController().signal,
    );

    expect(ended).toEqual({
      state: "failed",
      path: "/v.gif",
      problem: "no room",
    });
    expect(said).not.toContain("finish");
  });

  it("should say a step the engine refused as the failure, and cancel", async () => {
    const { link, said } = fakeLink();
    link.stepVideoExport = async () => {
      throw new Error("the panels took longer than 20 s");
    };

    const ended = await runVideoExport(
      link,
      fakeWindow(said),
      request,
      () => {},
      new AbortController().signal,
    );

    expect(ended).toEqual({
      state: "failed",
      path: "/v.gif",
      problem: "the panels took longer than 20 s",
    });
    expect(said.at(-1)).toBe("cancel");
  });

  it("should tell how long each part of a frame took", async () => {
    const { link, said } = fakeLink();
    const costs: number[] = [];

    await runVideoExport(
      link,
      fakeWindow(said),
      request,
      (_, cost) => {
        if (cost) costs.push(cost.paintMs);
      },
      new AbortController().signal,
    );

    expect(costs).toEqual([5, 5, 5]);
  });
});

describe("settleAsks", () => {
  it("should wait frames until the panel asking has been answered, then two more", async () => {
    let now = 1000;
    const asks = new AskLedger(() => now);
    const answered = asks.begin("plot");
    let frames = 0;
    const nextFrame = async () => {
      frames += 1;
      now += 16;
      if (frames === 3) answered();
      return now;
    };

    const heldBy = await settleAsks(asks, 1000, nextFrame);

    // Answered on the third frame, drawn once quiet for 20 ms (the fifth), then two.
    expect(frames).toBe(7);
    expect(heldBy).toEqual(["plot"]);
  });
});

describe("settleAsks shown", () => {
  it("should not wait for a panel outside the video, such as the timeline", async () => {
    let now = 1000;
    const asks = new AskLedger(() => now);
    asks.begin("timeline");
    let frames = 0;
    const nextFrame = async () => {
      frames += 1;
      now += 16;
      return now;
    };

    const heldBy = await settleAsks(
      asks,
      1000,
      nextFrame,
      2,
      (panel) => panel !== "timeline",
    );

    expect([frames, heldBy]).toEqual([3, []]);
  });
});
