"use client";

import { clsx } from "clsx";
import { useState } from "react";
import type { RecordingStatus } from "@/lib/datalink/client";
import { defaultRecordingName } from "@/lib/workbench/recordings";
import type { RecordingControls } from "@/lib/workbench/use-recordings";
import { RecordIcon } from "../icons/bulk.generated";
import { PILL_BUTTON } from "../ui/styles";

/**
 * Records by hand from beside the plots, so a run can be kept without leaving them:
 * one press starts a recording named for when it starts, one more ends it. The
 * sidebar counts how long it has run; the Recordings page lists it once it ends.
 */
export function RecordButton({
  status,
  controls,
}: {
  status: RecordingStatus;
  controls: RecordingControls;
}) {
  const [problem, setProblem] = useState<string | null>(null);
  const act = (work: () => Promise<unknown>) => {
    setProblem(null);
    work().catch((error: unknown) =>
      setProblem(error instanceof Error ? error.message : String(error)),
    );
  };

  return (
    <>
      {status.named ? (
        <button
          type="button"
          onClick={() => act(controls.end)}
          title={`End recording ${status.named.name}`}
          className={clsx(
            PILL_BUTTON,
            "gap-1.5 bg-indigo-50 px-3 text-indigo-600 hover:bg-indigo-100",
          )}
        >
          <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
          End recording
        </button>
      ) : (
        <button
          type="button"
          onClick={() =>
            act(() => controls.record(defaultRecordingName(Date.now())))
          }
          title="Record from now, named for when it starts"
          className={clsx(
            PILL_BUTTON,
            "gap-1.5 px-2.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900",
          )}
        >
          <RecordIcon className="size-3.5" />
          Record
        </button>
      )}
      {problem && (
        <span role="alert" className="truncate text-xs text-red-600">
          {problem}
        </span>
      )}
    </>
  );
}
