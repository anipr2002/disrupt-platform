"use client";

import {
  type Ref,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type { Stopped } from "@/lib/datalink/client";
import { isStopKey, stopProblem } from "@/lib/workbench/machine";
import { PRESS } from "../ui/styles";

interface Props {
  onStop: () => Promise<Stopped>;
  /** Whether the shortcut is ⌘. (macOS) or Ctrl+. */
  mac: boolean;
  /** For stopping from elsewhere, such as the command palette, with the same answer. */
  ref?: Ref<{ stop: () => void }>;
}

/** How long "Stopped" stays beside the button. */
const SAID_FOR_MS = 2_000;

/**
 * Stops everything on the machine that can move. The one loud thing on screen, and
 * never disabled: pressing it again sends another stop. It stops when pressed, not
 * when let go, so the stop leaves for as long sooner as the button is held. Works from
 * anywhere with ⌘. or Ctrl+., including while typing. A motion service that did not end its teleop
 * is named beside it until the next press, since it could move an arm again.
 */
export function StopButton({ onStop, mac, ref }: Props) {
  const [said, setSaid] = useState<{ text: string; failed: boolean } | null>(
    null,
  );
  const clear = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const stop = useCallback(() => {
    clearTimeout(clear.current);
    onStop()
      .then((stopped) => {
        const problem = stopProblem(stopped);
        setSaid({
          text: problem ? `Stopped. ${problem}` : "Stopped",
          failed: false,
        });
        if (!problem)
          clear.current = setTimeout(() => setSaid(null), SAID_FOR_MS);
      })
      .catch((error: unknown) =>
        setSaid({
          text: `Could not stop: ${error instanceof Error ? error.message : String(error)}`,
          failed: true,
        }),
      );
  }, [onStop]);

  useEffect(() => () => clearTimeout(clear.current), []);
  useImperativeHandle(ref, () => ({ stop }), [stop]);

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
      {/* Long words wrap to two lines beside Stop rather than push it off screen. */}
      <output
        data-testid="stop-said"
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
        onPointerDown={(event) => {
          if (event.button === 0) stop();
        }}
        onClick={(event) => {
          // A pointer's click stopped when pressed. One from the keyboard or a screen
          // reader, which has no press, stops here.
          if (event.detail === 0) stop();
        }}
        aria-keyshortcuts={mac ? "Meta+." : "Control+."}
        title={`Stop everything that can move (${shortcut})`}
        className={`relative flex h-7 shrink-0 items-center gap-2 rounded-full bg-red-600 px-3.5 text-[13px] font-medium text-white outline-none after:absolute after:inset-x-0 after:-inset-y-1.5 hover:bg-red-700 focus-visible:ring-2 focus-visible:ring-red-300 ${PRESS}`}
      >
        Stop
        <kbd className="font-sans text-red-200">{shortcut}</kbd>
      </button>
    </div>
  );
}
