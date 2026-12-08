import { describe, expect, it } from "vitest";
import { VideoJob } from "./job";
import type { VideoLink, Window } from "./run";
import type { VideoExportState } from "./state";

const S = 1_000_000_000n;

/** A link whose frames wait until the test lets them through. */
function gatedLink() {
  const gates: (() => void)[] = [];
  let frames = 0;
  const writing = (): VideoExportState => ({
    state: "writing",
    path: "/v.gif",
    frames,
    total: 3,
  });
  const link: VideoLink = {
    startVideoExport: async () => writing(),
    videoExportState: async () => writing(),
    stepVideoExport: async (atNs) => ({
      playback: {
        startNs: 0n,
        endNs: 10n * S,
        atNs,
        playing: false,
        speed: 1,
        looping: false,
        rangeNs: null,
      },
      epoch: 0,
    }),
    sendVideoFrame: () =>
      new Promise((resolve) =>
        gates.push(() => {
          frames += 1;
          resolve(writing());
        }),
      ),
    finishVideoExport: async () => ({
      state: "done",
      path: "/v.gif",
      frames,
      fileBytes: 1,
      tookMs: 1,
    }),
    cancelVideoExport: async () => ({ state: "cancelled" }),
  };
  return { link, open: () => gates.shift()?.() };
}

const window: Window = {
  stepped: () => {},
  settle: async () => undefined,
  paint: async () => new Uint8ClampedArray(4),
  now: () => 0,
  pause: async () => {},
};

const request = {
  path: "/v.gif",
  format: "gif" as const,
  width: 1,
  height: 1,
  fps: 2,
  range: { fromNs: 0n, toNs: S },
  replace: false,
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("VideoJob", () => {
  it("should tell those listening how far it has got, frame by frame", async () => {
    const { link, open } = gatedLink();
    const job = new VideoJob();
    const seen: string[] = [];
    job.subscribe(() => {
      const { state } = job.get();
      seen.push(
        state.state === "writing" ? `writing ${state.frames}` : state.state,
      );
    });

    const ended = job.start(link, window, request);
    for (let n = 0; n < 3; n++) {
      await tick();
      open();
    }

    expect((await ended)?.state).toBe("done");
    expect(seen).toEqual([
      "preparing",
      "writing 0",
      "writing 1",
      "writing 2",
      "writing 3",
      "done",
    ]);
  });

  it("should refuse a second export while one is under way", async () => {
    const { link, open } = gatedLink();
    const job = new VideoJob();

    const first = job.start(link, window, request);
    const second = await job.start(link, window, request);
    for (let n = 0; n < 3; n++) {
      await tick();
      open();
    }
    await first;

    expect(second).toBeNull();
    expect(job.running).toBe(false);
  });

  it("should end cancelled when cancelled between frames", async () => {
    const { link, open } = gatedLink();
    const job = new VideoJob();

    const ended = job.start(link, window, request);
    await tick();
    job.cancel();
    open();

    expect((await ended)?.state).toBe("cancelled");
    expect(job.get().state.state).toBe("cancelled");
  });
});

describe("VideoJob measured", () => {
  it("should keep each frame's cost where someone measuring asked for it", async () => {
    const { link, open } = gatedLink();
    const kept: unknown[] = [];
    (globalThis as { __measureVideoExport?: unknown }).__measureVideoExport =
      kept;
    try {
      const ended = new VideoJob().start(link, window, request);
      for (let n = 0; n < 3; n++) {
        await tick();
        open();
      }
      await ended;
    } finally {
      delete (globalThis as { __measureVideoExport?: unknown })
        .__measureVideoExport;
    }

    expect(kept).toHaveLength(3);
    expect(kept[0]).toEqual({ stepMs: 0, settleMs: 0, paintMs: 0, sendMs: 0 });
  });
});
