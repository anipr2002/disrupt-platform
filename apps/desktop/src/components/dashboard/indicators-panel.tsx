"use client";

import { useEffect, useRef } from "react";
import { dashboardCursor, readingStretch } from "@/lib/dashboard/panels";
import { indicatorLabel, indicatorLook } from "@/lib/dashboard/workbench";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import { clockTime } from "../trace-panel/axis";
import { FramePacer } from "../trace-panel/view";
import { FOCUS, NUMBER, PILL_BUTTON } from "../ui/styles";

const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/** The dot beside each indicator: green while in place, red once something is not. */
const DOT = {
  fine: "size-2 shrink-0 rounded-full bg-emerald-500",
  bad: "size-2 shrink-0 rounded-full bg-red-500",
  unknown: "size-2 shrink-0 rounded-full bg-zinc-200",
};

/** The line over the rows: quiet while all is in place, red once something is not. */
const HEAD = {
  fine: "pb-2 font-medium text-zinc-900",
  bad: "pb-2 font-medium text-red-600",
};

/**
 * Whether each thing is in place, at the dashboard's moment: one row per signal, green
 * and "In place" while its value is 0, red and what went wrong once it is not ("Fell
 * off", "2 fell off", "Person in the cell"). Written straight into the page as the
 * engine answers, so nothing renders per frame.
 */
export function IndicatorsPanel({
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
  const listRef = useRef<HTMLUListElement>(null);
  const momentRef = useRef<HTMLSpanElement>(null);
  const headRef = useRef<HTMLParagraphElement>(null);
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
    let frame = 0;
    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      const cursor = dashboardCursor(cursorRef.current, pointerRef.current);
      const stretch = readingStretch(cursor);
      if (!stretch) return;
      const following = cursor?.pointerNs === null && cursor.following;
      if (!pacer.shouldRequest(`${stretch.t0Ns}|${asked}`, following)) return;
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
          let wrong = 0;
          for (const row of listRef.current?.querySelectorAll<HTMLElement>(
            "[data-signal-id]",
          ) ?? []) {
            const reading = byId.get(Number(row.dataset.signalId));
            const raw = reading?.atEnd?.value;
            const value = raw === undefined || Number.isNaN(raw) ? null : raw;
            const look = indicatorLook(row.dataset.signal ?? "", value);
            const state =
              value === null ? "unknown" : look.fine ? "fine" : "bad";
            if (state === "bad") wrong++;
            if (row.dataset.state !== state) {
              row.dataset.state = state;
              const dot = row.querySelector<HTMLElement>("[data-dot]");
              if (dot) dot.className = DOT[state];
            }
            const words = row.querySelector<HTMLElement>("[data-words]");
            if (words && words.textContent !== look.words)
              words.textContent = look.words;
          }
          const head = headRef.current;
          if (head) {
            const text =
              wrong === 0
                ? "All in place"
                : `${wrong} ${wrong === 1 ? "thing" : "things"} not in place`;
            if (head.textContent !== text) head.textContent = text;
            const look = wrong === 0 ? HEAD.fine : HEAD.bad;
            if (head.className !== look) head.className = look;
          }
        })
        .catch((error: unknown) => {
          if (!stopped)
            onError(error instanceof Error ? error.message : String(error));
        });
    };
    frame = requestAnimationFrame(tick);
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
      data-testid="dashboard-indicators"
      className="flex size-full flex-col overflow-y-auto px-3 py-2 text-[13px]"
    >
      <p ref={headRef} data-testid="indicators-head" className={HEAD.fine}>
        Reading…
      </p>
      <ul ref={listRef} className="flex flex-col gap-1.5">
        {signals.map((name) => {
          const signal = byName.get(name);
          return (
            <li
              key={name}
              data-testid="indicator"
              data-signal={name}
              data-signal-id={signal?.id}
              data-state="unknown"
              title={name}
              className="group flex items-center gap-2"
            >
              <span aria-hidden data-dot className={DOT.unknown} />
              <span className="min-w-0 truncate text-zinc-500">
                {indicatorLabel(name)}
              </span>
              <span
                data-words
                className="ml-auto shrink-0 text-zinc-900 group-data-[state=bad]:font-medium group-data-[state=bad]:text-red-600"
              >
                {signal ? "–" : "Not read"}
              </span>
            </li>
          );
        })}
      </ul>
      <p className="mt-auto pt-2 text-[11px] text-zinc-400">
        at{" "}
        <span ref={momentRef} className={NUMBER}>
          –
        </span>
      </p>
    </div>
  );
}
