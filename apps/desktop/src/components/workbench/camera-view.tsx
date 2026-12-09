"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { DataLink } from "@/lib/datalink/client";
import { PictureRate, rateText, sameSources } from "@/lib/workbench/camera";
import {
  OFF,
  problemText,
  shownService,
  visionAsked,
} from "@/lib/workbench/vision";
import { NUMBER } from "../ui/styles";
import { useVisionServices } from "./use-vision-services";
import { drawVision, fitLayer } from "./vision-layer";

/** How long to wait before asking a camera again after it failed to answer. */
const RETRY_MS = 1000;

/**
 * A camera, live. Asks for a picture newer than the one on screen as soon as that one
 * is drawn, so it runs as fast as the engine takes the camera and never faster than
 * the screen. Stops asking while the
 * window is hidden, the panel is closed, or it shows something else.
 *
 * Pictures go straight onto a canvas and the line under it is written in place, so a
 * camera at thirty pictures a second does not re-render the panel.
 *
 * When a vision service's configuration names this camera, the pictures are taken
 * through it, and what it found in each is drawn over that picture. A camera with
 * several offers a choice, and a way to turn them off.
 */
export function CameraView({
  link,
  camera,
}: {
  link: DataLink;
  camera: string;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const line = useRef<HTMLElement>(null);
  const width = useRef<HTMLSpanElement>(null);
  const height = useRef<HTMLSpanElement>(null);
  const perSecond = useRef<HTMLSpanElement>(null);
  const [chosen, setChosen] = useState<Record<string, string>>({});
  const [sources, setSources] = useState<string[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const source = chosen[camera];
  const services = useVisionServices(link, camera, true);
  const [chosenVision, setChosenVision] = useState<Record<string, string>>({});
  const [visionProblem, setVisionProblem] = useState<string | null>(null);
  const asked = visionAsked(
    shownService(services, chosenVision[camera]),
    source,
    sources,
  );

  // The boxes stay over the picture as the panel is resized.
  useEffect(() => {
    const drawing = canvas.current;
    if (!drawing) return;
    const refit = new ResizeObserver(() => {
      if (layer.current) fitLayer(layer.current, drawing);
    });
    refit.observe(drawing);
    return () => refit.disconnect();
  }, []);

  useEffect(() => {
    let live = true;
    let waiting: number | undefined;
    /** When the picture on screen was taken, so the next is a newer one. */
    let shownNs: bigint | undefined;
    const rate = new PictureRate();
    const again = (ms: number) => {
      if (live) waiting = window.setTimeout(look, ms);
    };

    async function look() {
      if (!live) return;
      if (document.hidden || !onScreen(canvas.current)) {
        again(250);
        return;
      }
      let picture: Awaited<ReturnType<DataLink["image"]>>;
      try {
        picture = await link.image(
          camera,
          asked === undefined ? source : undefined,
          undefined,
          asked,
          shownNs,
        );
      } catch (error) {
        if (!live) return;
        setProblem(error instanceof Error ? error.message : String(error));
        again(RETRY_MS);
        return;
      }
      if (!live) return;
      shownNs = picture.tNs;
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
      if (layer.current) {
        fitLayer(layer.current, drawing);
        drawVision(layer.current, picture.vision, bitmap.width, bitmap.height);
      }
      setVisionProblem(problemText(picture.vision));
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
  }, [link, camera, source, asked]);

  return (
    <figure className="flex flex-col gap-2">
      {sources.length > 1 && (
        <Pills
          legend="Sensor"
          name={`sensor-${camera}`}
          options={sources.map((s) => ({ value: s, label: s || "default" }))}
          value={source ?? sources[0]}
          onPick={(s) => setChosen((all) => ({ ...all, [camera]: s }))}
        />
      )}
      {services.length > 0 && (
        <Pills
          legend="Vision service"
          name={`vision-${camera}`}
          options={[
            ...services.map((s) => ({ value: s, label: s })),
            { value: OFF, label: "Off" },
          ]}
          value={shownService(services, chosenVision[camera]) ?? OFF}
          onPick={(s) => setChosenVision((all) => ({ ...all, [camera]: s }))}
        />
      )}
      <div className="relative">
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
        <div
          ref={layer}
          data-testid="vision-layer"
          className={clsx(
            "pointer-events-none absolute overflow-hidden rounded-lg",
            problem && "opacity-40",
          )}
        />
      </div>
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
      {visionProblem && (
        <p data-testid="vision-problem" className="break-words text-red-600">
          {visionProblem}
        </p>
      )}
    </figure>
  );
}

/**
 * Whether `element` is on screen. The Control panel stays mounted while closed, only
 * hidden, and a camera nobody can see must not be asked for pictures: they would be
 * taken, run through a vision service and recorded for nothing.
 */
export function onScreen(element: HTMLElement | null): boolean {
  if (!element) return false;
  // WebKitGTK before 2.44 has no checkVisibility; there it keeps asking, as before.
  if (typeof element.checkVisibility !== "function") return true;
  return element.checkVisibility({
    visibilityProperty: true,
    checkVisibilityCSS: true,
  });
}

/** A row of pills, one of which is picked: one of a camera's sensors, or services. */
function Pills({
  legend,
  name,
  options,
  value,
  onPick,
}: {
  legend: string;
  name: string;
  options: { value: string; label: string }[];
  value: string;
  onPick: (value: string) => void;
}) {
  return (
    <fieldset className="relative isolate flex rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">{legend}</legend>
      <SlidingThumb on={value} />
      {options.map((option, i) => {
        const on = option.value === value;
        return (
          <label
            key={option.value || i}
            className={clsx(
              "relative flex h-7 flex-1 cursor-default items-center justify-center rounded-full has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              on
                ? "font-medium text-zinc-900"
                : "text-zinc-500 hover:text-zinc-900",
            )}
          >
            <input
              type="radio"
              name={name}
              value={option.value}
              checked={on}
              onChange={() => onPick(option.value)}
              className="sr-only"
            />
            {option.label}
          </label>
        );
      })}
    </fieldset>
  );
}
