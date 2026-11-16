"use client";

import type { RecordingFile } from "@/lib/datalink/client";
import { recordingDetail, recordingTitle } from "@/lib/workbench/recordings";
import { PlayIcon } from "../icons/bulk.generated";
import { FOCUS, PRESS } from "../ui/styles";

/**
 * Takes the place of the machine's name while a recording is played back: what is on
 * screen is the past, and going back to the machine as it is now is one press.
 */
export function PlaybackBar({
  file,
  problem,
  onBack,
}: {
  file: RecordingFile;
  /** Why it cannot be played back, when it cannot. */
  problem: string | null;
  onBack: () => void;
}) {
  return (
    <div
      data-testid="playback"
      className="flex min-w-0 items-center gap-2 text-[13px]"
    >
      <PlayIcon aria-hidden className="size-3.5 shrink-0 text-indigo-500" />
      <span className="shrink-0 text-zinc-500">Playing back</span>
      <span className="truncate font-medium tracking-tighter">
        {recordingTitle(file)}
      </span>
      {problem ? (
        <span role="alert" className="truncate text-red-600">
          {problem}
        </span>
      ) : (
        <span className="truncate text-zinc-500">{recordingDetail(file)}</span>
      )}
      <button
        type="button"
        onClick={onBack}
        className={`ml-1 h-7 shrink-0 rounded-full bg-zinc-100 px-3 text-zinc-700 hover:bg-zinc-200 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
      >
        Back to live
      </button>
    </div>
  );
}
