"use client";

import { useEffect, useRef } from "react";
import { dashboardCursor, readingStretch } from "@/lib/dashboard/panels";
import {
  nearest,
  type RadarView,
  radarIds,
  radarRequest,
  radarView,
  rangeRings,
  targetXY,
} from "@/lib/dashboard/workbench";
import type { DataLink, SignalInfo } from "@/lib/datalink/client";
import type { PlotCursor } from "@/lib/scene/moment";
import { SERIES_COLORS } from "@/lib/workbench/palette";
import { FramePacer } from "../trace-panel/view";
import { NUMBER } from "../ui/styles";

/** How long a target's path stays drawn behind it. */
const TRAIL_NS = BigInt(3e9);
/** A jump in the moment bigger than this starts every path again. */
const JUMP_NS = BigInt(1e9);

const MONO = '11px "Geist Mono Variable", ui-monospace, monospace';
const SANS = '10px "Inter Variable", ui-sans-serif, system-ui';

interface Trail {
  points: { x: number; y: number; tNs: bigint }[];
}

/**
 * A radar's view at the dashboard's moment: its field as a wedge with rings at round
 * distances, the radar at its point, each target where it is with the path it took over
 * the last 3 s and its range beside it. Drawn on a canvas outside React, as answers
 * come, so nothing renders per frame.
 */
export function RadarPanel({
  link,
  sensor,
  catalog,
  cursorRef,
  pointerRef,
  onError,
}: {
  link: DataLink;
  sensor: string;
  catalog: readonly SignalInfo[];
  cursorRef: React.RefObject<PlotCursor | null>;
  pointerRef: React.RefObject<bigint | null>;
  onError: (message: string) => void;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const countRef = useRef<HTMLSpanElement>(null);
  const wordRef = useRef<HTMLSpanElement>(null);
  const nearRef = useRef<HTMLSpanElement>(null);
  const idKey = catalog
    .filter((s) => s.name.startsWith(`${sensor}/`))
    .map((s) => `${s.id}:${s.name}`)
    .join("\n");

  useEffect(() => {
    const byName = new Map<string, number>();
    for (const line of idKey === "" ? [] : idKey.split("\n")) {
      const at = line.indexOf(":");
      byName.set(line.slice(at + 1), Number(line.slice(0, at)));
    }
    const ids = radarIds(sensor, (name) => byName.get(name));
    const asked = radarRequest(ids);
    const canvas = canvasRef.current;
    const box = boxRef.current;
    if (!canvas || !box) return;

    let view: RadarView | null = null;
    const trails = new Map<number, Trail>();
    let lastNs: bigint | null = null;

    const draw = () => {
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      const dpr = window.devicePixelRatio || 1;
      const w = box.clientWidth;
      const h = box.clientHeight;
      if (canvas.width !== Math.round(w * dpr))
        canvas.width = Math.round(w * dpr);
      if (canvas.height !== Math.round(h * dpr))
        canvas.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, w, h);
      const shown = view ?? radarView(ids, () => null);
      const half = (Math.min(shown.fovDeg, 359.9) / 2) * (Math.PI / 180);
      const wide = shown.fovDeg > 180;
      // The radar at the bottom middle, looking up; one that sees all round in the middle.
      const pad = 18;
      const across = wide ? 1 : Math.sin(half);
      const below = wide ? 1 : 0;
      const scale = Math.max(
        1,
        Math.min(
          (w / 2 - pad) / (shown.maxRangeM * across),
          (h - pad * 2) / (shown.maxRangeM * (1 + below)),
        ),
      );
      const cx = w / 2;
      const cy = wide ? h / 2 : h - pad;
      const up = -Math.PI / 2;

      // The field.
      ctx.beginPath();
      ctx.moveTo(cx, cy);
      ctx.arc(cx, cy, shown.maxRangeM * scale, up - half, up + half);
      ctx.closePath();
      ctx.fillStyle = "#fafafa";
      ctx.fill();
      ctx.strokeStyle = "#e4e4e7";
      ctx.lineWidth = 1;
      ctx.stroke();
      // Rings, each with its distance where it meets the field's left edge.
      ctx.font = SANS;
      ctx.fillStyle = "#a1a1aa";
      for (const r of rangeRings(shown.maxRangeM)) {
        ctx.beginPath();
        ctx.arc(cx, cy, r * scale, up - half, up + half);
        ctx.strokeStyle = "#f0f0f1";
        ctx.stroke();
        const a = up - half;
        ctx.fillText(
          `${r} m`,
          cx + Math.cos(a) * r * scale + 3,
          cy + Math.sin(a) * r * scale - 3,
        );
      }
      // Straight ahead.
      ctx.beginPath();
      ctx.moveTo(cx, cy);
      ctx.lineTo(cx, cy - shown.maxRangeM * scale);
      ctx.strokeStyle = "#f0f0f1";
      ctx.stroke();

      // Paths, then the targets over them.
      for (const target of shown.targets) {
        const colour = SERIES_COLORS[(target.slot - 1) % SERIES_COLORS.length];
        const trail = trails.get(target.slot)?.points ?? [];
        if (trail.length > 1) {
          ctx.beginPath();
          trail.forEach((p, i) => {
            const px = cx + p.x * scale;
            const py = cy - p.y * scale;
            if (i === 0) ctx.moveTo(px, py);
            else ctx.lineTo(px, py);
          });
          ctx.strokeStyle = colour;
          ctx.globalAlpha = 0.35;
          ctx.lineWidth = 1.5;
          ctx.stroke();
          ctx.globalAlpha = 1;
          ctx.lineWidth = 1;
        }
        const { x, y } = targetXY(target);
        const px = cx + x * scale;
        const py = cy - y * scale;
        ctx.beginPath();
        ctx.arc(px, py, 4.5, 0, Math.PI * 2);
        ctx.fillStyle = colour;
        ctx.fill();
        ctx.font = MONO;
        ctx.fillStyle = "#18181b";
        ctx.fillText(`${target.rangeM.toFixed(2)} m`, px + 8, py + 4);
      }
      // The radar itself.
      ctx.beginPath();
      ctx.arc(cx, cy, 3, 0, Math.PI * 2);
      ctx.fillStyle = "#18181b";
      ctx.fill();
    };

    const write = (node: HTMLElement | null, text: string) => {
      if (node && node.textContent !== text) node.textContent = text;
    };
    const summarise = (shown: RadarView) => {
      const count = shown.targets.length;
      write(countRef.current, String(count));
      write(wordRef.current, count === 1 ? "target" : "targets");
      write(nearRef.current, nearest(shown)?.rangeM.toFixed(2) ?? "–");
    };

    const observer = new ResizeObserver(draw);
    observer.observe(box);
    draw();
    if (asked.length === 0) {
      return () => observer.disconnect();
    }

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
      if (!pacer.shouldRequest(`${stretch.t0Ns}`, following)) return;
      link
        .read({ signals: asked, ...stretch })
        .then((readings) => {
          pacer.replied();
          if (stopped) return;
          const values = new Map<number, number | null>();
          for (const r of readings) {
            const v = r.atEnd?.value;
            values.set(
              r.signalId,
              v === undefined || Number.isNaN(v) ? null : v,
            );
          }
          view = radarView(ids, (id) =>
            id === null ? null : (values.get(id) ?? null),
          );
          const at = stretch.t0Ns;
          // A jump back or far ahead is a different stretch of time: paths start again.
          if (lastNs !== null && (at < lastNs || at - lastNs > JUMP_NS))
            trails.clear();
          lastNs = at;
          const seen = new Set<number>();
          for (const target of view.targets) {
            seen.add(target.slot);
            const trail = trails.get(target.slot) ?? { points: [] };
            trail.points.push({ ...targetXY(target), tNs: at });
            while (
              trail.points.length > 0 &&
              at - trail.points[0].tNs > TRAIL_NS
            )
              trail.points.shift();
            trails.set(target.slot, trail);
          }
          for (const slot of trails.keys())
            if (!seen.has(slot)) trails.delete(slot);
          draw();
          summarise(view);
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
      observer.disconnect();
    };
  }, [link, sensor, idKey, cursorRef, pointerRef, onError]);

  return (
    <div
      data-testid="dashboard-radar"
      data-sensor={sensor}
      className="flex size-full flex-col"
    >
      <div ref={boxRef} className="relative min-h-0 flex-1">
        <canvas ref={canvasRef} className="absolute inset-0 size-full" />
      </div>
      <p
        data-testid="radar-summary"
        className="flex items-baseline gap-1 px-3 pb-2 text-[11px] text-zinc-500"
      >
        <span ref={countRef} className={`${NUMBER} text-zinc-900`}>
          0
        </span>
        <span ref={wordRef}>targets</span>
        <span>· nearest</span>
        <span
          ref={nearRef}
          className={`${NUMBER} inline-block min-w-[5ch] text-right text-zinc-900`}
        >
          –
        </span>
        <span>m</span>
      </p>
    </div>
  );
}
