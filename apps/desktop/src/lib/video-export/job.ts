/**
 * The page's video export: at most one at a time, kept outside React so it goes on
 * while the popover is shut, and read by the popover through `subscribe` and `get`
 * (`useSyncExternalStore`). No React here.
 */

import {
  type FrameCost,
  runVideoExport,
  type VideoLink,
  type VideoRequest,
  type Window,
} from "./run";
import { isUnderWay, type VideoExportState } from "./state";

export interface VideoJobView {
  state: VideoExportState;
  /** What the last frame cost, while frames are made. */
  cost: FrameCost | null;
}

/**
 * Where each frame's cost goes when someone measuring asked, by setting
 * `__measureVideoExport` on the window to an array, as the benchmarks do.
 */
function measured(): FrameCost[] | null {
  const kept = (globalThis as { __measureVideoExport?: unknown })
    .__measureVideoExport;
  return Array.isArray(kept) ? kept : null;
}

export class VideoJob {
  private view: VideoJobView = { state: { state: "idle" }, cost: null };
  private readonly listeners = new Set<() => void>();
  private stop: AbortController | null = null;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  readonly get = (): VideoJobView => this.view;

  /** Whether an export is under way here. */
  get running(): boolean {
    return this.stop !== null;
  }

  private set(state: VideoExportState, cost: FrameCost | null) {
    this.view = { state, cost };
    for (const listener of this.listeners) listener();
  }

  /** Starts `request`, unless one is under way; resolves with how it ended. */
  async start(
    link: VideoLink,
    window: Window,
    request: VideoRequest,
  ): Promise<VideoExportState | null> {
    if (this.stop) return null;
    const stop = new AbortController();
    this.stop = stop;
    this.set({ state: "preparing", path: request.path, fetching: false }, null);
    try {
      return await runVideoExport(
        link,
        window,
        request,
        (state, cost) => {
          if (cost) measured()?.push(cost);
          this.set(state, isUnderWay(state) ? (cost ?? this.view.cost) : null);
        },
        stop.signal,
      );
    } finally {
      this.stop = null;
    }
  }

  /** Cancels the export under way; it says so once nothing is left of it. */
  cancel(): void {
    this.stop?.abort();
  }

  /** Forgets how the last export ended, as when what is asked changes. */
  clear(): void {
    if (!this.stop) this.set({ state: "idle" }, null);
  }
}
