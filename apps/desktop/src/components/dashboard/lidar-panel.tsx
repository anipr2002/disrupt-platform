"use client";

import { useEffect, useRef } from "react";
import { dashboardCursor } from "@/lib/dashboard/panels";
import { heightRange, rangeRings, scanReach } from "@/lib/dashboard/workbench";
import type { DataLink } from "@/lib/datalink/client";
import type { PointCloud } from "@/lib/datalink/cloud";
import type { PlotCursor } from "@/lib/scene/moment";
import { clockTime } from "../trace-panel/axis";
import { NUMBER } from "../ui/styles";

/** The most points asked for, whatever the panel's size. */
const MOST_POINTS = 40_000;
/** How long to wait before asking again after a camera said no. */
const RETRY_MS = 1000;

const MILLISECOND = 1e6;
const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;
const SANS = '10px "Inter Variable", ui-sans-serif, system-ui';

/** Light grey for the lowest points to near black for the highest. */
function shade(t: number): string {
  const low = [212, 212, 216];
  const high = [39, 39, 42];
  const c = low.map((l, i) => Math.round(l + (high[i] - l) * t));
  return `rgb(${c[0]},${c[1]},${c[2]})`;
}

/**
 * A lidar's scan from above, in its own frame: ahead is up, left is left. Points are
 * shaded by height, light for low and dark for high, with rings at round distances out
 * to where most of them are. Live, the next scan is asked for as each arrives; at
 * another moment, the scan taken by then.
 */
export function LidarPanel({
  link,
  camera,
  cursorRef,
  pointerRef,
}: {
  link: DataLink;
  camera: string;
  cursorRef: React.RefObject<PlotCursor | null>;
  pointerRef: React.RefObject<bigint | null>;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const countRef = useRef<HTMLSpanElement>(null);
  const ofRef = useRef<HTMLSpanElement>(null);
  const timeRef = useRef<HTMLSpanElement>(null);
  const problemRef = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const canvas = canvasRef.current;
    const box = boxRef.current;
    if (!canvas || !box) return;
    let cloud: PointCloud | null = null;
    let stopped = false;
    let asking = false;
    let askedFor: string | null = null;
    let frame = 0;
    let retry: ReturnType<typeof setTimeout> | null = null;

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
      const positions = cloud?.positions ?? new Float32Array();
      const reach = scanReach(positions);
      // A panel still being laid out has no room yet: draw nothing rather than rings
      // of a negative size, which the canvas refuses.
      if (Math.min(w, h) < 40) return;
      const scale = (Math.min(w, h) / 2 - 14) / reach;
      const cx = w / 2;
      const cy = h / 2;

      ctx.font = SANS;
      for (const r of rangeRings(reach)) {
        ctx.beginPath();
        ctx.arc(cx, cy, r * scale, 0, Math.PI * 2);
        ctx.strokeStyle = "#f0f0f1";
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.fillStyle = "#a1a1aa";
        ctx.fillText(`${r} m`, cx + 3, cy - r * scale - 3);
      }

      const [low, high] = heightRange(positions);
      const span = high - low || 1;
      // Points by height bands, so a scan of tens of thousands is a few fill styles.
      const BANDS = 8;
      const size = Math.max(1, Math.min(2, scale / 120));
      for (let band = 0; band < BANDS; band++) {
        ctx.fillStyle = shade(band / (BANDS - 1));
        for (let i = 0; i + 2 < positions.length; i += 3) {
          const t = (positions[i + 2] - low) / span;
          if (Math.min(BANDS - 1, Math.floor(t * BANDS)) !== band) continue;
          // Ahead (+x) is up; left (+y) is left.
          const px = cx - positions[i + 1] * scale;
          const py = cy - positions[i] * scale;
          ctx.fillRect(px - size / 2, py - size / 2, size, size);
        }
      }

      // Where the lidar is, pointing ahead.
      ctx.beginPath();
      ctx.moveTo(cx, cy - 6);
      ctx.lineTo(cx - 4, cy + 4);
      ctx.lineTo(cx + 4, cy + 4);
      ctx.closePath();
      ctx.fillStyle = "#18181b";
      ctx.fill();
    };

    const write = (node: HTMLElement | null, text: string) => {
      if (node && node.textContent !== text) node.textContent = text;
    };
    const describe = () => {
      if (!cloud) return;
      write(countRef.current, cloud.count.toLocaleString("en-US"));
      write(ofRef.current, cloud.of.toLocaleString("en-US"));
      write(timeRef.current, clockTime(cloud.tNs, MILLISECOND, utcOffsetNs()));
    };

    const tick = () => {
      if (stopped) return;
      frame = requestAnimationFrame(tick);
      if (asking || retry) return;
      const cursor = dashboardCursor(cursorRef.current, pointerRef.current);
      const live = !cursor || (cursor.pointerNs === null && cursor.following);
      const atNs = live ? undefined : (cursor.pointerNs ?? cursor.t1Ns);
      const key = atNs === undefined ? "live" : `${atNs}`;
      if (!live && key === askedFor) return;
      asking = true;
      askedFor = key;
      const budget = Math.min(
        MOST_POINTS,
        Math.round(box.clientWidth * box.clientHeight),
      );
      link
        .cloud(camera, Math.max(1000, budget), atNs)
        .then((next) => {
          asking = false;
          if (stopped) return;
          cloud = next;
          if (problemRef.current) problemRef.current.textContent = "";
          draw();
          describe();
        })
        .catch((error: unknown) => {
          asking = false;
          if (stopped) return;
          if (problemRef.current)
            problemRef.current.textContent =
              error instanceof Error ? error.message : String(error);
          askedFor = null;
          retry = setTimeout(() => {
            retry = null;
          }, RETRY_MS);
        });
    };

    const observer = new ResizeObserver(draw);
    observer.observe(box);
    draw();
    describe();
    frame = requestAnimationFrame(tick);
    return () => {
      stopped = true;
      cancelAnimationFrame(frame);
      if (retry) clearTimeout(retry);
      observer.disconnect();
    };
  }, [link, camera, cursorRef, pointerRef]);

  return (
    <div
      data-testid="dashboard-lidar"
      data-camera={camera}
      className="flex size-full flex-col"
    >
      <div ref={boxRef} className="relative min-h-0 flex-1">
        <canvas ref={canvasRef} className="absolute inset-0 size-full" />
      </div>
      <p className="flex items-center gap-2 px-3 pb-2 text-[11px] text-zinc-500">
        <span data-testid="lidar-summary" className="flex items-baseline gap-1">
          <span
            ref={countRef}
            className={`${NUMBER} inline-block min-w-[6ch] text-right text-zinc-900`}
          >
            –
          </span>
          <span>of</span>
          <span ref={ofRef} className={`${NUMBER} text-zinc-900`}>
            –
          </span>
          <span>points at</span>
          <span ref={timeRef} className={`${NUMBER} text-zinc-900`}>
            –
          </span>
        </span>
        <span ref={problemRef} className="min-w-0 truncate text-red-600" />
      </p>
    </div>
  );
}
