"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import {
  onSourceStop,
  type SourceStopped,
  stoppedWords,
  stopSource,
} from "@/lib/live/panel-act";
import { isStopKey } from "@/lib/workbench/machine";
import { PRESS } from "../ui/styles";

/** How long a Stop that did all it could stays said beside the button. */
const SAID_FOR_MS = 6_000;

/**
 * Stops everything this app publishes on the open source: panels such as Teleop stop
 * sending at once, then a zero velocity goes out on every velocity topic and every
 * topic is let go of. The one loud thing on the source's page, never disabled, as the
 * machine's Stop: it stops when pressed, and works from anywhere with ⌘. or Ctrl+.
 * Beside it, what the Stop did, what it could not do (as when the source is not
 * connected), and that it cannot stop another program; a Stop from a panel is said here
 * too.
 */
export function SourceStop({ link, mac }: { link: DataLink; mac: boolean }) {
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(
    null,
  );
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  // Every Stop of the source, this button's or a panel's, is said here.
  useEffect(
    () =>
      onSourceStop(link, (outcome: Promise<SourceStopped>) => {
        clearTimeout(clear.current);
        setSaid({ text: "Stopping", failed: false });
        outcome
          .then((done) => {
            const words = stoppedWords(done);
            setSaid(words);
            if (!words.failed)
              clear.current = setTimeout(() => setSaid(null), SAID_FOR_MS);
          })
          .catch((error: unknown) =>
            setSaid({
              text: `Stop did not reach the source: ${error instanceof Error ? error.message : String(error)}`,
              failed: true,
            }),
          );
      }),
    [link],
  );
  useEffect(() => () => clearTimeout(clear.current), []);

  const stop = useCallback(() => {
    stopSource(link).catch(() => {
      // Said beside the button by the listener above.
    });
  }, [link]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isStopKey(event, mac)) return;
      event.preventDefault();
      stop();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac, stop]);

  const shortcut = mac ? "⌘." : "Ctrl+.";
  return (
    <div className="flex min-w-0 items-center gap-3">
      <output
        data-testid="source-stop-said"
        title={said?.text}
        className={`line-clamp-2 min-w-0 max-w-md text-right text-[13px] leading-4 text-pretty ${
          said?.failed ? "text-red-600" : "text-zinc-500"
        }`}
      >
        {said?.text}
      </output>
      <button
        tabIndex={0}
        type="button"
        data-testid="source-stop"
        onPointerDown={(event) => {
          if (event.button === 0) stop();
        }}
        onClick={(event) => {
          // A pointer's click stopped when pressed; one from the keyboard stops here.
          if (event.detail === 0) stop();
        }}
        aria-keyshortcuts={mac ? "Meta+." : "Control+."}
        title={`Stop everything this app publishes on the source (${shortcut})`}
        className={`relative flex h-7 shrink-0 items-center gap-2 rounded-full bg-red-600 px-3.5 text-[13px] font-medium text-white outline-none after:absolute after:inset-x-0 after:-inset-y-1.5 hover:bg-red-700 focus-visible:ring-2 focus-visible:ring-red-300 ${PRESS}`}
      >
        Stop
        <kbd className="font-sans text-red-200">{shortcut}</kbd>
      </button>
    </div>
  );
}
