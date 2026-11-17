"use client";

import { clsx } from "clsx";
import { useEffect, useState } from "react";
import type { DataLink, HealthChange } from "@/lib/datalink/client";
import { healthMarks } from "@/lib/workbench/health";
import { clockTime } from "./axis";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  onError: (message: string) => void;
}

/** How many changes are asked for: more than a window can show apart. */
const MOST = 500;
/** How often changes are asked for again while the plots follow new data. */
const LIVE_EVERY_MS = 1_000;
const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

interface Shown {
  changes: HealthChange[];
  t0Ns: bigint;
  t1Ns: bigint;
}

/**
 * Where a part or module of the machine failed, recovered or was restarted, marked on
 * the time axis right under the plots, so a failure lines up with what the signals did
 * at that moment: red for a failure, grey for the rest. Pointing at a mark says what
 * changed; the machine popover lists what is failing now.
 */
export function HealthMarks({ link, windowRef, onError }: Props) {
  const [shown, setShown] = useState<Shown | null>(null);

  useEffect(() => {
    let current = true;
    let asking = false;
    let asked = "";
    const check = () => {
      const window = windowRef.current;
      if (!window || asking) return;
      const key = window.following
        ? `live|${Math.floor(Date.now() / LIVE_EVERY_MS)}`
        : `${window.t0Ns}|${window.t1Ns}`;
      if (key === asked) return;
      asked = key;
      asking = true;
      const { t0Ns, t1Ns } = window;
      link
        .healthChanges({ t0Ns, t1Ns, limit: MOST })
        .then(({ changes }) => {
          if (current) setShown({ changes, t0Ns, t1Ns });
        })
        .catch((error: unknown) => {
          if (current)
            onError(error instanceof Error ? error.message : String(error));
        })
        .finally(() => {
          asking = false;
        });
    };
    check();
    const timer = setInterval(check, 100);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [link, windowRef, onError]);

  if (!shown || shown.changes.length === 0) return null;
  const marks = healthMarks(shown.changes, shown.t0Ns, shown.t1Ns);
  const offset = utcOffsetNs();

  return (
    <div
      data-testid="health-marks"
      className="pointer-events-none absolute inset-x-0 top-0 h-2"
    >
      {marks.map((mark, i) => (
        <span
          // biome-ignore lint/suspicious/noArrayIndexKey: marks have no identity beyond their place
          key={i}
          data-failed={mark.failed}
          title={`${clockTime(mark.tNs, MILLISECOND, offset)} ${mark.words}`}
          className={clsx(
            // A wider place to point at than the mark itself.
            "pointer-events-auto absolute top-0 h-2 w-0.5 -translate-x-1/2 rounded-full before:absolute before:-inset-x-1.5 before:-inset-y-1",
            mark.failed ? "bg-red-500" : "bg-zinc-400",
          )}
          style={{ left: `${mark.fraction * 100}%` }}
        />
      ))}
    </div>
  );
}
