"use client";

import { clsx } from "clsx";
import { useEffect, useRef, useState } from "react";
import { SlidingThumb } from "@/components/ui/sliding-thumb";
import type { DataLink } from "@/lib/datalink/client";
import type { Picture } from "@/lib/datalink/picture";
import {
  cameraMoment,
  pictureLag,
  sameSources,
  shownCameras,
  toggleCamera,
} from "@/lib/workbench/camera";
import { sentence } from "@/lib/workbench/sentence";
import {
  OFF,
  problemText,
  shownService,
  visionAsked,
} from "@/lib/workbench/vision";
import { FOCUS, NUMBER, PRESS } from "../ui/styles";
import { onScreen } from "../workbench/camera-view";
import { useVisionServices } from "../workbench/use-vision-services";
import { drawVision, fitLayer } from "../workbench/vision-layer";
import { clockTime } from "./axis";
import type { ShownWindow } from "./profile-panel";

interface Props {
  link: DataLink;
  /** The cameras there are pictures of, by name, in the machine's order; at least one. */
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
 * What the machine's cameras saw, under the plots and in step with them: at the
 * moment under the pointer, or live while the plots follow live data, or at the
 * right-hand edge of what they show. Moving across the plots moves through the
 * pictures of every camera shown at once.
 *
 * The machine's first camera is shown until the operator picks others; any number
 * can be shown side by side. The engine takes every camera of a machine on this
 * computer on its own, shown or not, so a camera picked now still has what it saw a
 * minute ago; a machine across a network has a camera taken only while something
 * shows it or a recording by hand is on, so there it may have nothing from before.
 */
export function CameraPanel({
  link,
  cameras,
  windowRef,
  pointerRef,
  playback,
}: Props) {
  const [chosen, setChosen] = useState<string[] | null>(null);
  const shown = shownCameras(chosen, cameras);
  const several = cameras.length > 1;
  return (
    <section
      aria-label="Camera"
      data-testid="camera-panel"
      className="flex h-72 shrink-0 flex-col gap-2 border-t border-zinc-100 px-6 py-3"
    >
      <header className="flex items-center gap-2 text-[13px]">
        <h2 className="font-semibold tracking-tighter text-zinc-900">
          {several ? "Cameras" : "Camera"}
        </h2>
        {several ? (
          <Toggles
            legend="Cameras"
            options={cameras}
            on={shown}
            onToggle={(camera) => setChosen(toggleCamera(shown, camera))}
          />
        ) : (
          <span className="text-zinc-500">{cameras[0]}</span>
        )}
      </header>
      <div className="flex min-h-0 flex-1 gap-6 overflow-x-auto">
        {shown.map((camera) => (
          <CameraTile
            key={camera}
            link={link}
            camera={camera}
            named={several}
            windowRef={windowRef}
            pointerRef={pointerRef}
            playback={playback}
          />
        ))}
      </div>
    </section>
  );
}

/**
 * One camera under the plots, in step with them.
 *
 * Like the traces, pictures go straight onto a canvas and the line beside them is
 * written in place, so moving the pointer does not re-render the panel. One picture
 * is asked for at a time; a moment passed over while one was coming is skipped. Live,
 * each request gives the time of the picture on screen and is answered as soon as the
 * camera has a newer one.
 *
 * What a vision service found in a picture is drawn over it, live and at any moment
 * past, since each picture is kept and recorded with its results. Live, the pictures
 * are taken through the service whose configuration names the camera.
 */
export function CameraTile({
  link,
  camera,
  named,
  windowRef,
  pointerRef,
  playback,
  fill = false,
}: Omit<Props, "cameras"> & {
  camera: string;
  /** Whether to say which camera this is: the machine has several. */
  named: boolean;
  /**
   * Whether the picture fills the room it is given, with its line under it, as in a
   * dashboard's panel, rather than sitting at its own size beside its line.
   */
  fill?: boolean;
}) {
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
    /** When the live picture on screen was taken, so the next is a newer one. */
    let liveNs: bigint | undefined;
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

    // Over a network the engine takes a camera only while something shows it. This
    // tile may show a moment from a second ago, with the pointer over the plots or
    // the plots paused, so for as long as it can be seen it says the camera is on
    // screen, not only while it asks for live pictures. A tile in a dashboard's
    // hidden tab, or in a hidden window, cannot be seen, and asks for nothing.
    let release: (() => void) | undefined;
    const seen = (visible: boolean) => {
      if (!visible) {
        release?.();
        release = undefined;
      } else {
        release ??= link.showCamera(camera);
      }
    };
    // Frames stop while the window is hidden, so this is heard from instead.
    const windowSeen = () => {
      if (document.hidden) seen(false);
    };
    document.addEventListener("visibilitychange", windowSeen);

    let animation = requestAnimationFrame(function look() {
      animation = requestAnimationFrame(look);
      const visible = !document.hidden && onScreen(canvas.current);
      seen(visible);
      const window = windowRef.current;
      if (busy || !window || !visible) return;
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
              liveNs,
            )
          : link.image(camera, source, moment.tNs);
      asking
        .then(async (picture) => {
          if (!live) return;
          if (moment.kind === "live") liveNs = picture.tNs;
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
          if (canvas.current) canvas.current.dataset.moment = key;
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
      document.removeEventListener("visibilitychange", windowSeen);
      release?.();
    };
  }, [link, camera, source, asked, playback, windowRef, pointerRef]);

  return (
    <figure
      data-testid="camera-tile"
      data-camera={camera}
      // Several side by side: each is as wide as its picture, its line under it.
      className={clsx(
        fill
          ? "flex size-full min-h-0 flex-col"
          : named
            ? "flex h-full w-min shrink-0 flex-col gap-1.5"
            : "flex h-full shrink-0 gap-4",
      )}
    >
      <div
        className={clsx(
          "relative flex",
          fill ? "min-h-0 flex-1" : "shrink-0",
          !fill && (named ? "min-h-0 flex-1" : "h-full"),
        )}
      >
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
            fill
              ? "size-full object-contain"
              : "h-full w-auto rounded-lg bg-zinc-100 object-contain outline outline-1 -outline-offset-1 outline-black/10",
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
      <figcaption
        className={clsx(
          "flex min-w-0 flex-col text-[13px]",
          fill
            ? "shrink-0 gap-1.5 px-3 py-2"
            : named
              ? "gap-1.5"
              : "w-56 gap-2",
        )}
      >
        <p
          data-testid="camera-when"
          className="flex items-baseline gap-2 whitespace-nowrap"
        >
          {named && <span className="text-zinc-500">{camera}</span>}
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
        {sources.length > 1 && (
          <Choice
            legend="Sensor"
            name={`sensor-${camera}`}
            options={sources}
            value={source ?? sources[0]}
            onPick={setSource}
          />
        )}
        {services.length > 0 && (
          <Choice
            legend="Vision service"
            name={`vision-${camera}`}
            options={[...services, OFF]}
            labelOf={(option) => (option === OFF ? "Off" : option)}
            value={shownVision ?? OFF}
            onPick={(option) =>
              setChosenVision((all) => ({ ...all, [camera]: option }))
            }
          />
        )}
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
      </figcaption>
    </figure>
  );
}

/** A row of pills, any of which may be on: the cameras shown. */
function Toggles({
  legend,
  options,
  on,
  onToggle,
}: {
  legend: string;
  options: readonly string[];
  on: readonly string[];
  onToggle: (option: string) => void;
}) {
  return (
    <fieldset className="flex w-fit rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">{legend}</legend>
      {options.map((option) => {
        const shown = on.includes(option);
        return (
          <label
            key={option}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              shown
                ? "bg-white text-zinc-900 shadow-[0_0_0_1px_rgba(0,0,0,0.04),0_1px_2px_rgba(0,0,0,0.08)]"
                : "text-zinc-500 hover:text-zinc-900",
              PRESS,
              FOCUS,
            )}
          >
            <input
              type="checkbox"
              value={option}
              checked={shown}
              onChange={() => onToggle(option)}
              className="sr-only"
            />
            {option}
          </label>
        );
      })}
    </fieldset>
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
    <fieldset className="relative isolate flex w-fit rounded-full bg-zinc-100 p-0.5">
      <legend className="sr-only">{legend}</legend>
      <SlidingThumb on={value} />
      {options.map((option, i) => {
        const on = option === value;
        return (
          <label
            key={option || i}
            className={clsx(
              "relative flex h-6 cursor-default items-center rounded-full px-2.5 has-focus-visible:ring-2 has-focus-visible:ring-indigo-300",
              on ? "text-zinc-900" : "text-zinc-500 hover:text-zinc-900",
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
