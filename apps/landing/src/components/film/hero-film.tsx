"use client";

import { type CSSProperties, useEffect, useRef, useState } from "react";
import {
  backdropAt,
  type FilmLayout,
  filmState,
  frameTransform,
  heldTo,
  onceStepAt,
  smooth,
  trackHeight,
} from "~/lib/film";
import { AppWindow } from "../window/app-window";
import { FilmOverlay, STEP_PARTS } from "./film-overlay";

/** The scrolling the window takes to grow once pinned, and each step, in screens. */
const GROW = 0.5;
const STEP = 0.8;
const STEPS = STEP_PARTS.length;

/**
 * Where the film plays it through: wide enough for the app's sidebar to hold the
 * words, and only for someone who has not asked for less motion. Elsewhere the film
 * plays in its place in the page, with its credit under it.
 */
const PINNED = "(min-width: 768px) and (prefers-reduced-motion: no-preference)";

/**
 * The app's dark frame round its page, filling the screen around the film: the colour
 * the file holds, until the playing video says how this browser draws it. Browsers
 * differ, and Chrome draws it black, so a colour written here would show a seam.
 */
const FRAME_DARK = "rgb(9 8 11)";
/** A point of the film on its frame, right of the page, in the film's pixels. */
const FRAME_AT = { x: 1436, y: 450 } as const;

/**
 * The film of the app at the top of the page. Scrolling grows it from its place to
 * fill the screen, pins it there and steps through choosing a stretch of the timeline
 * and asking the assistant about it (`lib/film.ts` says where each is), then lets it
 * scroll away. Placed every frame outside React; React hears only of a new step.
 */
export function HeroFilm() {
  const track = useRef<HTMLDivElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [pinned, setPinned] = useState(false);
  const [step, setStep] = useState(0);
  const [full, setFull] = useState(false);
  const part = useParts(pinned ? step : -1);

  useEffect(() => {
    const query = window.matchMedia(PINNED);
    const update = () => setPinned(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    const root = document.documentElement;
    const element = frame.current;
    const wrap = track.current;
    if (!pinned || !element || !wrap) return;
    let layout: FilmLayout | null = null;
    let radius = 0;
    let scheduled = 0;

    const measure = () => {
      const viewport = { width: window.innerWidth, height: window.innerHeight };
      layout = {
        trackTop: wrap.getBoundingClientRect().top + window.scrollY,
        viewport,
        // Offsets leave out the transform, so this is its place in the page.
        frame: { width: element.offsetWidth, height: element.offsetHeight },
        growPx: GROW * viewport.height,
        stepPx: STEP * viewport.height,
        steps: STEPS,
      };
      wrap.style.height = `${trackHeight(layout)}px`;
      element.style.borderRadius = "";
      radius = Number.parseFloat(getComputedStyle(element).borderTopLeftRadius);
    };

    const place = () => {
      scheduled = 0;
      if (!layout) return;
      // Read each time: the words above it settle as the fonts arrive.
      layout.trackTop = wrap.getBoundingClientRect().top + window.scrollY;
      const state = filmState(window.scrollY, layout);
      const { y, scale } = frameTransform(state.grown, layout);
      element.style.transform = `translateY(${y}px) scale(${scale})`;
      // The corners square off as it reaches the screen's edges.
      element.style.borderRadius = `${(radius * (1 - smooth(state.grown))) / scale}px`;
      if (backdrop.current)
        backdrop.current.style.opacity = String(
          backdropAt(window.scrollY, layout),
        );
      root.toggleAttribute("data-immersed", state.immersed);
      setStep(state.step);
      setFull(state.grown > 0.98);
    };

    const schedule = () => {
      if (!scheduled) scheduled = requestAnimationFrame(place);
    };
    const resize = () => {
      measure();
      schedule();
    };

    measure();
    place();
    window.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", resize);
    return () => {
      window.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", resize);
      cancelAnimationFrame(scheduled);
      root.removeAttribute("data-immersed");
      wrap.style.height = "";
      element.style.transform = "";
      element.style.borderRadius = "";
    };
  }, [pinned]);

  // Once a stretch is chosen, playback stays inside it, as Loop holds it in the app.
  const held = pinned && (step > 1 || (step === 1 && part >= 2));
  useEffect(() => {
    if (!held) return;
    let frameId = 0;
    const hold = () => {
      const film = video.current;
      if (film && film.readyState >= 1 && !film.seeking) {
        const to = heldTo(film.currentTime);
        if (to !== null) film.currentTime = to;
      }
      frameId = requestAnimationFrame(hold);
    };
    frameId = requestAnimationFrame(hold);
    return () => cancelAnimationFrame(frameId);
  }, [held]);

  // The frame's dark as this browser draws the film, for everything drawn beside it.
  useEffect(() => {
    const film = video.current;
    const stage = track.current;
    if (!film || !stage) return;
    const sample = () => {
      const k = film.videoWidth / 1440;
      if (!k) return;
      const canvas = document.createElement("canvas");
      canvas.width = 1;
      canvas.height = 1;
      const context = canvas.getContext("2d", { willReadFrequently: true });
      if (!context) return;
      context.drawImage(film, FRAME_AT.x * k, FRAME_AT.y * k, 1, 1, 0, 0, 1, 1);
      const [r, g, b] = context.getImageData(0, 0, 1, 1).data;
      stage.style.setProperty("--film-frame", `rgb(${r} ${g} ${b})`);
    };
    if (film.readyState >= 2) sample();
    else film.addEventListener("loadeddata", sample, { once: true });
    return () => film.removeEventListener("loadeddata", sample);
  }, []);

  return (
    <div
      ref={track}
      className="film-track relative"
      style={
        {
          "--film-track": `${(1 + GROW + STEPS * STEP) * 100}vh`,
          "--film-frame": FRAME_DARK,
        } as CSSProperties
      }
    >
      <div className="film-stage">
        <div
          ref={backdrop}
          aria-hidden
          className="pointer-events-none fixed inset-0 opacity-0"
          style={{ background: "var(--film-frame)" }}
        />
        <div className="relative mx-auto w-[calc(100%-2*var(--edge))] max-w-[1720px]">
          <AppWindow
            frame={frame}
            video={video}
            className="film-frame relative origin-top overflow-hidden rounded-[clamp(10px,1.4vw,18px)] bg-zinc-950 shadow-[0_0_0_1px_rgb(0_0_0/0.08),0_2px_4px_rgb(0_0_0/0.06),0_40px_80px_-32px_rgb(0_0_0/0.45)]"
          >
            {pinned && (
              <FilmOverlay step={step} part={part} full={full} video={video} />
            )}
          </AppWindow>
        </div>
        <p className="film-credit mt-4 text-center text-[13px] text-[var(--muted)]">
          The app, filmed playing an example recording from{" "}
          <a
            href="https://www.argoverse.org/av2.html"
            className="underline decoration-[var(--rule)] underline-offset-4 transition-colors duration-150 hover:text-[var(--fg)] hover:decoration-current"
          >
            Argoverse 2
          </a>
          , a drive through Pittsburgh, under{" "}
          <a
            href="https://creativecommons.org/licenses/by-nc-sa/4.0/"
            className="underline decoration-[var(--rule)] underline-offset-4 transition-colors duration-150 hover:text-[var(--fg)] hover:decoration-current"
          >
            CC BY-NC-SA 4.0
          </a>
          .
        </p>
      </div>
    </div>
  );
}

/**
 * How far through its parts (`STEP_PARTS`) `step` is, counted from when it began:
 * each part once, in turn. A step of -1, or one with no parts, stays at 0.
 */
function useParts(step: number): number {
  // Kept with the step it counts, so a new step never shows the last one's part.
  const [counted, setCounted] = useState({ step, part: 0 });
  useEffect(() => {
    setCounted({ step, part: 0 });
    const parts = STEP_PARTS[step];
    if (!parts || parts.length === 0) return;
    const started = performance.now();
    const timer = window.setInterval(() => {
      const part = onceStepAt(performance.now() - started, parts);
      setCounted((was) =>
        was.step === step && was.part === part ? was : { step, part },
      );
      if (part >= parts.length) window.clearInterval(timer);
    }, 40);
    return () => window.clearInterval(timer);
  }, [step]);
  return counted.step === step ? counted.part : 0;
}
