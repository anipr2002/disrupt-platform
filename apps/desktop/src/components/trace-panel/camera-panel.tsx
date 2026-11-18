"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import type { DataLink } from "@/lib/datalink/client";
import type { Picture } from "@/lib/datalink/picture";
import { cameraMoment, pictureLag, sameSources } from "@/lib/workbench/camera";
import { sentence } from "@/lib/workbench/sentence";
import {
  OFF,
  problemText,
  shownService,
  visionAsked,
} from "@/lib/workbench/vision";
import { FOCUS, NUMBER } from "../ui/styles";
import { useVisionServices } from "../workbench/use-vision-services";
import { drawVision, fitLayer } from "../workbench/vision-layer";
import { clockTime } from "./axis";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** The cameras there are pictures of, by name; at least one. */
  cameras: string[];
  /** Kept up to date by the plots' drawing loop. */
  windowRef: React.RefObject<ShownWindow | null>;
  /** The moment under the pointer while it is over the plots, kept up by the same loop. */
  pointerRef: React.RefObject<bigint | null>;
  /** Whether this is a recording played back, whose cameras cannot be asked now. */
  playback: boolean;
}

/** How long to wait before asking a camera again after it failed to answer. */
const RETRY_MS = 1000;
const MILLISECOND = 1e6;

const utcOffsetNs = () => -new Date().getTimezoneOffset() * 60e9;

/**
 * What a camera saw, under the plots and in step with them: at the moment under the
 * pointer, or live while the plots follow live data, or at the right-hand edge of what
 * they show. Moving across the plots moves through the pictures.
 *
 * Like the traces, pictures go straight onto a canvas and the line beside them is
 * written in place, so moving the pointer does not re-render the panel. One picture
 * is asked for at a time; a moment passed over while one was coming is skipped.
 *
 * What a vision service found in a picture is drawn over it, live and at any moment
 * past, since each picture is kept and recorded with its results. Live, the pictures
 * are taken through the service whose configuration names the camera.
 */
export function CameraPanel({
  link,
  cameras,
  windowRef,
  pointerRef,
  playback,
}: Props) {
  const [chosen, setChosen] = useState<string | null>(null);
  const camera =
    chosen !== null && cameras.includes(chosen) ? chosen : cameras[0];
  const [sources, setSources] = useState<string[]>([]);
  const [source, setSource] = useState<string | undefined>(undefined);
  /** Why there is no picture of the moment shown, and whether that is a failure. */
  const [missing, setMissing] = useState<{
    words: string;
    failed: boolean;
  } | null>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const when = useRef<HTMLSpanElement>(null);
  const lag = useRef<HTMLSpanElement>(null);
  const liveMark = useRef<HTMLSpanElement>(null);
  const services = useVisionServices(link, camera, !playback);
  const [chosenVision, setChosenVision] = useState<Record<string, string>>({});
  const [visionProblem, setVisionProblem] = useState<string | null>(null);
  const shownVision = shownService(services, chosenVision[camera]);
  const asked = visionAsked(shownVision, source, sources);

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

  // A new camera starts with its first sensor.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the camera changing is what resets them
  useEffect(() => {
    setSource(undefined);
    setSources([]);
  }, [camera]);

  useEffect(() => {
    let live = true;
    let busy = false;
    /** The moment whose picture is on screen, so a still view is not asked again. */
    let shown = "";
    /** The picture on screen, so the same one is not decoded again. */
    let drawn = "";
    let retryAt = 0;

    const draw = async (picture: Picture) => {
      const { bytes, mime } = picture;
      const bitmap = await createImageBitmap(
        new Blob([bytes as Uint8Array<ArrayBuffer>], { type: mime }),
      );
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
      bitmap.close();
    };

    let animation = requestAnimationFrame(function look() {
      animation = requestAnimationFrame(look);
      const window = windowRef.current;
      if (busy || !window || document.hidden) return;
      const moment = cameraMoment(
        { following: window.following, t1Ns: window.t1Ns, playback },
        pointerRef.current,
      );
      const key = moment.kind === "live" ? "live" : `at|${moment.tNs}`;
      // Live, a new picture is asked for as soon as the last is drawn.
      if (moment.kind === "at" && key === shown) return;
      if (moment.kind === "live" && performance.now() < retryAt) return;
      busy = true;
      const asking =
        moment.kind === "live"
          ? link.image(
              camera,
              asked === undefined ? source : undefined,
              undefined,
              asked,
            )
          : link.image(camera, source, moment.tNs);
      asking
        .then(async (picture) => {
          if (!live) return;
          const pictureKey = `${picture.tNs}|${picture.source}`;
          if (pictureKey !== drawn) {
            await draw(picture);
            drawn = pictureKey;
          }
          setVisionProblem(problemText(picture.vision));
          if (!live) return;
          if (when.current) {
            when.current.textContent = clockTime(
              picture.tNs,
              MILLISECOND,
              utcOffsetNs(),
            );
          }
          if (lag.current) {
            lag.current.textContent =
              moment.kind === "at"
                ? (pictureLag(moment.tNs, picture.tNs) ?? "")
                : "";
          }
          if (liveMark.current)
            liveMark.current.hidden = moment.kind !== "live";
          canvas.current?.removeAttribute("data-missing");
          if (canvas.current) {
            canvas.current.dataset.tNs = String(picture.tNs);
            canvas.current.dataset.moment = key;
          }
          setMissing(null);
          setSources((before) =>
            sameSources(before, picture.sources) ? before : picture.sources,
          );
        })
        .catch((error: unknown) => {
          if (!live) return;
          const words = sentence(
            error instanceof Error ? error.message : String(error),
          );
          // Live, the camera failed; at a moment past, there is no picture of it.
          setMissing({ words, failed: moment.kind === "live" });
          canvas.current?.setAttribute("data-missing", "");
          if (moment.kind === "live") retryAt = performance.now() + RETRY_MS;
        })
        .finally(() => {
          shown = key;
          busy = false;
        });
    });
    return () => {
      live = false;
      cancelAnimationFrame(animation);
    };
  }, [link, camera, source, asked, playback, windowRef, pointerRef]);

  return (
    <section
      aria-label="Camera"
      data-testid="camera-panel"
      className="flex h-64 shrink-0 gap-5 border-t border-zinc-100 px-6 py-3"
    >
      <div className="relative flex h-full max-w-[60%] shrink-0">
        <canvas
          ref={canvas}
          data-testid="camera-panel-picture"
          role="img"
          aria-label={`What ${camera} saw`}
          // A 4:3 space until the first picture says its real size.
          width={640}
          height={480}
          // A picture of another moment than the one shown is dimmed, so it is not
          // taken for that moment.
          className={clsx(
            "h-full w-auto max-w-full rounded-lg bg-zinc-100 object-contain",
            missing && "opacity-40",
          )}
        />
        <div
          ref={layer}
          data-testid="vision-layer"
          className={clsx(
            "pointer-events-none absolute overflow-hidden rounded-lg",
            missing && "opacity-40",
          )}
        />
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-2 text-[13px]">
        <header className="flex flex-wrap items-center gap-2">
          <h2 className="font-semibold tracking-tighter text-zinc-900">
            Camera
          </h2>
          {cameras.length > 1 ? (
            <Choice
              legend="Camera"
              name="camera"
              options={cameras}
              value={camera}
              onPick={setChosen}
            />
          ) : (
            <span className="text-zinc-500">{camera}</span>
          )}
        </header>
        {sources.length > 1 && (
          <Choice
            legend="Sensor"
            name="sensor"
            options={sources}
            value={source ?? sources[0]}
            onPick={setSource}
          />
        )}
        {services.length > 0 && (
          <Choice
            legend="Vision service"
            name="vision"
            options={[...services, OFF]}
            labelOf={(option) => (option === OFF ? "Off" : option)}
            value={shownVision ?? OFF}
            onPick={(option) =>
              setChosenVision((all) => ({ ...all, [camera]: option }))
            }
          />
        )}
        <p data-testid="camera-when" className="flex items-baseline gap-2">
          <span
            ref={liveMark}
            hidden
            className="flex items-center gap-1.5 text-indigo-600"
          >
            <span aria-hidden className="size-1.5 rounded-full bg-indigo-500" />
            Live
          </span>
          <span ref={when} className={`text-zinc-900 ${NUMBER}`} />
          <span ref={lag} className="text-zinc-400" />
        </p>
        {missing && (
          <p
            data-testid="camera-missing"
            className={clsx(
              "break-words",
              missing.failed ? "text-red-600" : "text-zinc-500",
            )}
          >
            {missing.words}
          </p>
        )}
        {visionProblem && (
          <p data-testid="vision-problem" className="break-words text-red-600">
            {visionProblem}
          </p>
        )}
      </div>
    </section>
  );
}

/** A row of pills, one of which is picked: a camera, or one of its sensors. */
function Choice({
  legend,
  name,
  options,
  value,
  onPick,
  labelOf = (option) => option || "default",
}: {
  legend: string;
  name: string;
  options: string[];
  value: string;
  onPick: (option: string) => void;
  /** How an option reads; an unnamed sensor reads as `default`. */
  labelOf?: (option: string) => string;
}) {
  return (
    <fieldset className="flex w-fit rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">{legend}</legend>
      {options.map((option, i) => {
        const on = option === value;
        return (
          <label
            key={option || i}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              on
                ? "bg-white text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.04),0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-zinc-500 hover:text-zinc-900",
              FOCUS,
            )}
          >
            <input
              type="radio"
              name={`${name}-choice`}
              value={option}
              checked={on}
              onChange={() => onPick(option)}
              className="sr-only"
            />
            {labelOf(option)}
          </label>
        );
      })}
    </fieldset>
  );
}
