"use client";

import { clsx } from "clsx";
import { useEffect, useRef } from "react";
import { NUMBER } from "@/components/ui/styles";
import type { PanelProps } from "../context";
import type { PlaybackPerformanceConfig } from ".";
import {
  FrameMeter,
  fpsText,
  History,
  messagesText,
  msText,
  sparkPoints,
  speedText,
  type Throughput,
  throughputText,
} from "./meter";

/** How often the numbers are written and the processor asked. */
const EVERY_MS = 500;
/** A sparkline's size, in CSS pixels. */
const SPARK_W = 72;
const SPARK_H = 16;

const ROWS = [
  { key: "speed", label: "Playback speed" },
  { key: "fps", label: "Frame rate" },
  { key: "data", label: "Data per frame" },
  { key: "throughput", label: "Throughput" },
  { key: "messages", label: "Messages" },
  { key: "seek", label: "Last seek" },
] as const;
type Key = (typeof ROWS)[number]["key"];

/**
 * How well playback keeps up, as Foxglove's Playback Performance shows it: the speed the
 * moment shown actually moves at, the page's frame rate and how much of the source's
 * time each frame shows (measured here, from the page's frames), what reaches the panels
 * a second in all and by topic, and how long the last seek took to bring anything (from
 * the panel's processor). Each number keeps a sparkline of its last thirty seconds.
 * Written straight into the page twice a second: nothing here goes through React state.
 */
export default function PlaybackPerformancePanel({
  context,
}: PanelProps<PlaybackPerformanceConfig>) {
  const { data, moment } = context;
  const live = context.source.kind !== "file";
  const values = useRef(new Map<Key, HTMLElement>());
  const sparks = useRef(new Map<Key, SVGPolylineElement>());
  const topicsRef = useRef<HTMLTableSectionElement>(null);

  useEffect(() => data.want([]), [data]);

  useEffect(() => {
    const meter = new FrameMeter();
    const histories = new Map<Key, History>(
      ROWS.map((r) => [r.key, new History()]),
    );
    let frame = 0;
    const tick = () => {
      meter.frame(performance.now(), moment.now());
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);

    let answer: Throughput | null = null;
    let asking = false;
    const write = () => {
      const frames = meter.read(live);
      const numbers: Record<Key, [string, number | null]> = {
        speed: live ? ["Live", null] : [speedText(frames.speed), frames.speed],
        fps: [fpsText(frames.fps), frames.fps],
        data: live
          ? ["—", null]
          : [msText(frames.dataPerFrameMs), frames.dataPerFrameMs],
        throughput: [
          throughputText(answer?.bytes_per_s ?? null),
          answer?.bytes_per_s ?? null,
        ],
        messages: [
          messagesText(answer?.messages_per_s ?? null),
          answer?.messages_per_s ?? null,
        ],
        seek: [
          msText(answer?.last_seek_ms ?? null),
          answer?.last_seek_ms ?? null,
        ],
      };
      for (const { key } of ROWS) {
        const [text, value] = numbers[key];
        const element = values.current.get(key);
        if (element && element.textContent !== text) element.textContent = text;
        const history = histories.get(key);
        if (!history) continue;
        history.push(value);
        sparks.current
          .get(key)
          ?.setAttribute(
            "points",
            sparkPoints(history.values, SPARK_W, SPARK_H - 1),
          );
      }
      writeTopics(topicsRef.current, answer);
      if (asking) return;
      asking = true;
      data
        .ask<Throughput>("playback_performance", {})
        .then((body) => {
          if (!(body instanceof ArrayBuffer)) answer = body;
        })
        .catch(() => {
          answer = null;
        })
        .finally(() => {
          asking = false;
        });
    };
    write();
    const timer = setInterval(write, EVERY_MS);
    return () => {
      cancelAnimationFrame(frame);
      clearInterval(timer);
    };
  }, [data, moment, live]);

  return (
    <div
      data-testid="playback-performance"
      className="flex size-full flex-col overflow-hidden text-[13px] tracking-tight"
    >
      <dl className="grid shrink-0 grid-cols-[1fr_auto_auto] items-center gap-x-4 gap-y-1.5 px-3 pt-2 pb-3">
        {ROWS.map(({ key, label }) => (
          <div key={key} className="contents">
            <dt className="truncate text-zinc-500">{label}</dt>
            <dd
              data-testid={`performance-${key}`}
              ref={(element) => {
                if (element) values.current.set(key, element);
                else values.current.delete(key);
              }}
              className={clsx(
                NUMBER,
                "min-w-[11ch] text-right text-zinc-900 tabular-nums",
              )}
            >
              —
            </dd>
            <svg
              aria-hidden="true"
              width={SPARK_W}
              height={SPARK_H}
              className="overflow-visible"
            >
              <polyline
                ref={(element) => {
                  if (element) sparks.current.set(key, element);
                  else sparks.current.delete(key);
                }}
                fill="none"
                strokeWidth={1}
                strokeLinejoin="round"
                className="stroke-zinc-400"
              />
            </svg>
          </div>
        ))}
      </dl>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-zinc-100">
        <table className="w-full table-fixed border-collapse">
          <thead className="sticky top-0 bg-white">
            <tr className="text-left text-xs text-zinc-400">
              <th className="px-3 py-1 font-normal">Topic</th>
              <th className="w-[11ch] px-3 py-1 text-right font-normal">
                Throughput
              </th>
              <th className="w-[12ch] px-3 py-1 text-right font-normal">
                Messages
              </th>
            </tr>
          </thead>
          <tbody ref={topicsRef} data-testid="performance-topics" />
        </table>
      </div>
    </div>
  );
}

/** Writes each topic's rates into `body`, the most bytes first, reusing its rows. */
function writeTopics(
  body: HTMLTableSectionElement | null,
  answer: Throughput | null,
) {
  if (!body) return;
  const topics = answer?.topics ?? [];
  while (body.rows.length > topics.length) body.deleteRow(-1);
  topics.forEach((topic, i) => {
    const row = body.rows[i] ?? makeRow(body);
    row.dataset.topic = topic.topic;
    const [name, bytes, messages] = Array.from(row.cells);
    const texts = [
      topic.topic,
      throughputText(topic.bytes_per_s),
      messagesText(topic.messages_per_s),
    ];
    [name, bytes, messages].forEach((cell, j) => {
      if (cell.textContent !== texts[j]) cell.textContent = texts[j];
    });
    name.title = topic.topic;
  });
}

function makeRow(body: HTMLTableSectionElement): HTMLTableRowElement {
  const row = body.insertRow();
  row.dataset.testid = "performance-topic";
  row.className = "border-t border-zinc-50";
  const name = row.insertCell();
  name.className = "truncate px-3 py-1 text-zinc-900";
  for (let i = 0; i < 2; i++) {
    const cell = row.insertCell();
    cell.className = `${NUMBER} px-3 py-1 text-right text-zinc-700 tabular-nums`;
  }
  return row;
}
