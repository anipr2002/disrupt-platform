"use client";

import { useEffect, useRef } from "react";
import { dashboardCursor, readingStretch } from "@/lib/dashboard/panels";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { clockTime } from "../trace-panel/axis";
import { describeAt } from "../trace-panel/readout";
import { writeReading } from "../trace-panel/trace-panel";
import { FramePacer } from "../trace-panel/view";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * Signals as exact numbers at the dashboard's moment: under the pointer while it is
 * over a plot, else the strip's. Each value is written straight into the page at the
 * pace the engine answers, and keeps its width as it changes, so nothing beside it
 * moves.
 */
export function ReadingsPanel({
  link,
  signals,
  catalog,
  cursorRef,
  pointerRef,
  onChoose,
  onError,
}: {
  link: DataLink;
  signals: string[];
  catalog: readonly SignalInfo[];
  cursorRef: React.RefObject<PlotCursor | null>;
  pointerRef: React.RefObject<bigint | null>;
  onChoose: () => void;
  onError: (message: string) => void;
}) {
  const listRef = useRef<HTMLDListElement>(null);
  const momentRef = useRef<HTMLSpanElement>(null);
  const byName = new Map(catalog.map((s) => [s.name, s]));
  const ids = signals.flatMap((name) => {
    const found = byName.get(name);
    return found ? [found.id] : [];
  });
  const idKey = ids.join(",");

  useEffect(() => {
    const asked = idKey === "" ? [] : idKey.split(",").map(Number);
    if (asked.length === 0) return;
    const pacer = new FramePacer();
    let stopped = false;
    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      const cursor = dashboardCursor(cursorRef.current, pointerRef.current);
      const stretch = readingStretch(cursor);
      if (!stretch) return;
      const following = cursor?.pointerNs === null && cursor.following;
      const key = `${stretch.t0Ns}|${asked}`;
      if (!pacer.shouldRequest(key, following)) return;
      link
        .read({ signals: asked, ...stretch })
        .then((readings) => {
          pacer.replied();
          if (stopped) return;
          const moment = momentRef.current;
          if (moment) {
            const text = clockTime(stretch.t0Ns, MILLISECOND, utcOffsetNs());
            if (moment.textContent !== text) moment.textContent = text;
          }
          const byId = new Map(readings.map((r) => [r.signalId, r]));
          for (const value of listRef.current?.querySelectorAll<HTMLElement>(
            "[data-signal-id]",
          ) ?? []) {
            const reading = byId.get(Number(value.dataset.signalId));
            if (reading) writeReading(value, describeAt(reading));
          }
        })
        .catch((error: unknown) => {
          if (!stopped)
            onError(error instanceof Error ? error.message : String(error));
        });
    };
    let frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
    };
  }, [link, idKey, cursorRef, pointerRef, onError]);

  if (signals.length === 0) {
    return (
      <div className="grid size-full place-items-center">
        <button
          type="button"
          onClick={onChoose}
          className={`${PILL_BUTTON} bg-zinc-100 px-3 text-zinc-700 hover:bg-zinc-200 ${FOCUS}`}
        >
          Choose signals
        </button>
      </div>
    );
  }
  return (
    <div
      data-testid="dashboard-readings"
      className="flex size-full flex-col overflow-y-auto px-3 py-2 text-[13px]"
    >
      <dl
        ref={listRef}
        className="grid grid-cols-[minmax(0,max-content)_max-content_max-content] gap-x-4 gap-y-1.5"
      >
        {signals.map((name, slot) => {
          const signal = byName.get(name);
          return (
            <div key={name} className="contents">
              <dt className="flex min-w-0 items-center gap-1.5 text-zinc-500">
                <span
                  aria-hidden
                  className="size-1.5 shrink-0 rounded-full"
                  style={{
                    backgroundColor: SERIES_COLORS[slot % SERIES_COLORS.length],
                  }}
                />
                <span className="truncate">{name}</span>
              </dt>
              <dd
                data-testid="dashboard-reading"
                data-signal={name}
                data-signal-id={signal?.id}
                className={`text-right text-zinc-900 ${NUMBER}`}
              >
                {signal ? (
                  "–"
                ) : (
                  <span className="font-sans text-zinc-400">not read</span>
                )}
              </dd>
              <dd className="text-zinc-400">{signal?.unit ?? ""}</dd>
            </div>
          );
        })}
      </dl>
      <p className="mt-auto pt-2 text-[11px] text-zinc-400">
        at{" "}
        <span
          ref={momentRef}
          data-testid="dashboard-readings-moment"
          className={NUMBER}
        />
      </p>
    </div>
  );
}
