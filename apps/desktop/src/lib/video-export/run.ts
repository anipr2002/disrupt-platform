/**
 * One video export, frame by frame: the recording stepped to each frame's moment, the
 * panels let settle, the dashboard painted and its pixels sent to the engine, which
 * encodes them (`crates/video-export`). What the window does is given in, so the order
 * of it is tested without a browser (`run.test.ts`); `capture.ts` gives the browser's.
 */

import type { Playback } from "../live/bridge";
import type { RangeNs } from "../timeline/range";
import { frameAt, frameCount, type VideoFormat } from "./frames";
import type { AskLedger } from "./settle";
import { isUnderWay, type VideoExportState } from "./state";

/** What a video export asks of the data link. */
export interface VideoLink {
  startVideoExport(start: {
    path: string;
    format: VideoFormat;
    width: number;
    height: number;
    fps: number;
    frames: number;
    replace: boolean;
  }): Promise<VideoExportState>;
  videoExportState(): Promise<VideoExportState>;
  stepVideoExport(atNs: bigint): Promise<{ playback: Playback; epoch: number }>;
  sendVideoFrame(
    index: number,
    pixels: Uint8ClampedArray | Uint8Array,
  ): Promise<VideoExportState>;
  finishVideoExport(): Promise<VideoExportState>;
  cancelVideoExport(): Promise<VideoExportState>;
}

/** What the window does for each frame. */
export interface Window {
  /** Takes in where playback was stepped, so the panels draw that moment. */
  stepped(playback: Playback, epoch: number): void;
  /** Resolves once every panel has drawn what it was answered since `markMs`. */
  settle(markMs: number): Promise<readonly string[] | undefined>;
  /** The dashboard's pixels, `width × height` RGBA. */
  paint(): Promise<Uint8ClampedArray>;
  now(): number;
  /** Waits a little before asking again how the start goes. */
  pause(ms: number): Promise<void>;
}

export interface VideoRequest {
  path: string;
  format: VideoFormat;
  width: number;
  height: number;
  fps: number;
  range: RangeNs;
  replace: boolean;
}

/** How long each frame took, in milliseconds, for measuring. */
export interface FrameCost {
  stepMs: number;
  settleMs: number;
  paintMs: number;
  sendMs: number;
  /** The panels waited for last before the frame was taken, if any. */
  heldBy?: readonly string[];
}

/**
 * Exports `request`, telling `progress` how it stands after each frame. Cancelled
 * through `signal`, leaving nothing behind. Resolves with how it ended; an error from
 * the window or the link is said as a failure.
 */
export async function runVideoExport(
  link: VideoLink,
  window: Window,
  request: VideoRequest,
  progress: (state: VideoExportState, cost?: FrameCost) => void,
  signal: AbortSignal,
): Promise<VideoExportState> {
  const frames = frameCount(request.range, request.fps);
  const cancelled = async () => {
    const state = await link
      .cancelVideoExport()
      .catch((): VideoExportState => ({ state: "cancelled" }));
    progress(state);
    return state;
  };
  try {
    let state = await link.startVideoExport({
      path: request.path,
      format: request.format,
      width: request.width,
      height: request.height,
      fps: request.fps,
      frames,
      replace: request.replace,
    });
    progress(state);
    // An MP4's first export fetches Cisco's library before any frame is taken.
    while (state.state === "preparing") {
      if (signal.aborted) return await cancelled();
      await window.pause(100);
      state = await link.videoExportState();
      progress(state);
    }
    if (state.state !== "writing") return state;

    for (let n = 0; n < frames; n++) {
      if (signal.aborted) return await cancelled();
      const began = window.now();
      const stepped = await link.stepVideoExport(
        frameAt(request.range, n, request.fps),
      );
      window.stepped(stepped.playback, stepped.epoch);
      const mark = window.now();
      const heldBy = await window.settle(mark);
      const settled = window.now();
      if (signal.aborted) return await cancelled();
      const pixels = await window.paint();
      const painted = window.now();
      state = await link.sendVideoFrame(n, pixels);
      const sent = window.now();
      progress(state, {
        stepMs: mark - began,
        settleMs: settled - mark,
        ...(heldBy && heldBy.length > 0 ? { heldBy } : {}),
        paintMs: painted - settled,
        sendMs: sent - painted,
      });
      if (!isUnderWay(state)) return state;
    }
    state = await link.finishVideoExport();
    progress(state);
    return state;
  } catch (error) {
    await link.cancelVideoExport().catch(() => undefined);
    const state: VideoExportState = {
      state: "failed",
      path: request.path,
      problem: error instanceof Error ? error.message : String(error),
    };
    progress(state);
    return state;
  }
}

/**
 * Resolves once no panel in `asks` is still waiting for or drawing an answer since
 * `markMs`, checking once a frame; then `after` frames more, so what was answered last
 * is on the canvas. Only the panels `shown` are waited for: others asking through the
 * same session (the timeline) are not in the video. Gives the panels waited for last,
 * for measuring.
 */
export async function settleAsks(
  asks: AskLedger,
  markMs: number,
  nextFrame: () => Promise<number>,
  after = 2,
  shown: (panel: string) => boolean = () => true,
): Promise<readonly string[]> {
  let last: readonly string[] = [];
  for (;;) {
    const now = await nextFrame();
    const waiting = asks.waitingFor(markMs, now).filter(shown);
    if (waiting.length === 0) break;
    last = waiting;
  }
  for (let n = 0; n < after; n++) await nextFrame();
  return last;
}
