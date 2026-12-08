/**
 * How a video export stands, as the engine says it (`crates/datalink/src/video_export.rs`),
 * read into what the popover shows. No React here.
 */

/** The engine's words for an export, as they arrive. */
export type WireVideoExport =
  | { state: "idle" }
  | { state: "preparing"; path: string; fetching: boolean }
  | { state: "writing"; path: string; frames: number; total: number }
  | {
      state: "done";
      path: string;
      frames: number;
      file_bytes: number;
      took_ms: number;
    }
  | { state: "failed"; path: string; problem: string }
  | { state: "cancelled" };

/** How a video export stands. */
export type VideoExportState =
  | { state: "idle" }
  | { state: "preparing"; path: string; fetching: boolean }
  | { state: "writing"; path: string; frames: number; total: number }
  | {
      state: "done";
      path: string;
      frames: number;
      fileBytes: number;
      tookMs: number;
    }
  | { state: "failed"; path: string; problem: string }
  | { state: "cancelled" };

export function readVideoExport(wire: WireVideoExport): VideoExportState {
  switch (wire.state) {
    case "done":
      return {
        state: "done",
        path: wire.path,
        frames: wire.frames,
        fileBytes: wire.file_bytes,
        tookMs: wire.took_ms,
      };
    case "preparing":
      return { state: "preparing", path: wire.path, fetching: wire.fetching };
    case "writing":
      return {
        state: "writing",
        path: wire.path,
        frames: wire.frames,
        total: wire.total,
      };
    case "failed":
      return { state: "failed", path: wire.path, problem: wire.problem };
    case "cancelled":
      return { state: "cancelled" };
    default:
      return { state: "idle" };
  }
}

/** Whether an export in `state` is still under way. */
export function isUnderWay(
  state: VideoExportState,
): state is Extract<VideoExportState, { state: "preparing" | "writing" }> {
  return state.state === "preparing" || state.state === "writing";
}

/**
 * How far an export has gone, from 0 to 1: the frames drawn and encoded of all there
 * are. Fetching Cisco's library and making the file count as nothing yet.
 */
export function doneShare(state: VideoExportState): number {
  if (state.state === "done") return 1;
  if (state.state !== "writing" || state.total <= 0) return 0;
  return Math.min(1, state.frames / state.total);
}

/** What the popover says while an export is under way. */
export function underWayText(state: VideoExportState): string | null {
  switch (state.state) {
    case "preparing":
      return state.fetching
        ? "Fetching Cisco's H.264 library"
        : "Preparing the file";
    case "writing":
      return `Frame ${state.frames.toLocaleString("en-US")} of ${state.total.toLocaleString("en-US")}`;
    default:
      return null;
  }
}

/** Whether `state` failed because a file is already where the video was to go. */
export function failedOnExisting(state: VideoExportState): boolean {
  return (
    state.state === "failed" &&
    state.problem.endsWith("already exists: choose another name, or replace it")
  );
}
