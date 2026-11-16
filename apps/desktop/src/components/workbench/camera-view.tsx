"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import { PictureRate, rateText, sameSources } from "@/lib/workbench/camera";
import { NUMBER } from "../ui/styles";

/** How long to wait before asking a camera again after it failed to answer. */
const RETRY_MS = 1000;

/**
 * A camera, live. Asks for the next picture as soon as one is drawn, so it runs as
 * fast as the camera answers and never faster than the screen. Stops asking while the
 * window is hidden or the panel shows something else.
 *
 * Pictures go straight onto a canvas and the line under it is written in place, so a
 * camera at thirty pictures a second does not re-render the panel.
 */
export function CameraView({
  link,
  camera,
}: {
  link: DataLink;
  camera: string;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const line = useRef<HTMLElement>(null);
  const width = useRef<HTMLSpanElement>(null);
  const height = useRef<HTMLSpanElement>(null);
  const perSecond = useRef<HTMLSpanElement>(null);
  const [chosen, setChosen] = useState<Record<string, string>>({});
  const [sources, setSources] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const source = chosen[camera];

  useEffect(() => {
    let live = true;
    let waiting: number | undefined;
    const rate = new PictureRate();
    const again = (ms: number) => {
      if (live) waiting = window.setTimeout(look, ms);
    };

    async function look() {
      if (!live) return;
      if (document.hidden) {
        again(250);
        return;
      }
      let picture: Awaited<ReturnType<DataLink["image"]>>;
      try {
        picture = await link.image(camera, source);
      } catch (error) {
        if (!live) return;
        setProblem(error instanceof Error ? error.message : String(error));
        again(RETRY_MS);
        return;
      }
      if (!live) return;
      let bitmap: ImageBitmap;
      try {
        bitmap = await createImageBitmap(
          new Blob([picture.bytes as Uint8Array<ArrayBuffer>], {
            type: picture.mime,
          }),
        );
      } catch {
        if (!live) return;
        setProblem(`This app cannot show ${picture.mime} pictures yet.`);
        again(RETRY_MS);
        return;
      }
      const drawing = canvas.current;
      if (!live || !drawing) {
        bitmap.close();
        return;
      }
      if (drawing.width !== bitmap.width || drawing.height !== bitmap.height) {
        drawing.width = bitmap.width;
        drawing.height = bitmap.height;
      }
      drawing.getContext("2d")?.drawImage(bitmap, 0, 0);
      drawing.dataset.pictures = String(
        Number(drawing.dataset.pictures ?? 0) + 1,
      );
      const now = performance.now();
      rate.add(now);
      if (width.current && height.current && perSecond.current) {
        width.current.textContent = String(bitmap.width);
        height.current.textContent = String(bitmap.height);
        perSecond.current.textContent = rateText(rate.perSecond(now));
      }
      line.current?.removeAttribute("hidden");
      bitmap.close();
      setProblem(null);
      setSources((before) =>
        sameSources(before, picture.sources) ? before : picture.sources,
      );
      // The next picture waits for the screen, so a fast camera cannot outrun it.
      requestAnimationFrame(() => {
        if (live) void look();
      });
    }

    void look();
    return () => {
      live = false;
      window.clearTimeout(waiting);
    };
  }, [link, camera, source]);

  return (
    <figure className="flex flex-col gap-2">
      {sources.length > 1 && (
        <fieldset className="flex rounded-full bg-zinc-100 p-0.5">
          <legend className="sr-only">Sensor</legend>
          {sources.map((s, i) => {
            const on = s === (source ?? sources[0]);
            return (
              <label
                key={s || i}
                className={clsx(
                  "relative flex h-7 flex-1 cursor-default items-center justify-center rounded-full has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
                  on
                    ? "bg-white font-medium text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.06),0_1px_2px_rgba(0,0,0,0.06)]"
                    : "text-zinc-500 hover:text-zinc-900",
                )}
              >
                <input
                  type="radio"
                  name={`sensor-${camera}`}
                  value={s}
                  checked={on}
                  onChange={() => setChosen((all) => ({ ...all, [camera]: s }))}
                  className="sr-only"
                />
                {s || "default"}
              </label>
            );
          })}
        </fieldset>
      )}
      <canvas
        ref={canvas}
        data-testid="camera-picture"
        aria-label={`${camera}, live`}
        role="img"
        // A 4:3 space until the first picture says its real size.
        width={640}
        height={480}
        // A picture from before the camera stopped answering is dimmed, so it is not
        // taken for what the camera sees now.
        className={clsx(
          "h-auto w-full rounded-lg bg-zinc-100",
          problem && "opacity-40",
        )}
      />
      {/* Hidden until the first picture says its size. Numbers in Geist Mono, units
          and words between them in Inter. */}
      <figcaption
        ref={line}
        data-testid="camera-line"
        hidden
        className="text-zinc-500"
      >
        <span ref={width} className={`text-zinc-900 ${NUMBER}`} /> ×{" "}
        <span ref={height} className={`text-zinc-900 ${NUMBER}`} /> px ·{" "}
        <span ref={perSecond} className={`text-zinc-900 ${NUMBER}`} /> fps
      </figcaption>
      {problem && (
        <p data-testid="camera-problem" className="break-words text-red-600">
          {problem}
        </p>
      )}
    </figure>
  );
}
