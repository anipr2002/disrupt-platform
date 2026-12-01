"use client";

import { clsx } from "clsx";
import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowDown2Icon } from "@/components/icons/bulk/arrow-down-2";
import { ArrowUp2Icon } from "@/components/icons/bulk/arrow-up-2";
import { FlagIcon } from "@/components/icons/bulk/flag";
import { PauseIcon } from "@/components/icons/bulk/pause";
import { PlayIcon } from "@/components/icons/bulk/play";
import { RectangleRepeatIcon } from "@/components/icons/bulk/rectangle-repeat";
import { XIcon } from "@/components/icons/bulk/x";
import { LEVEL_LOOK } from "@/components/trace-panel/log-look";
import {
  FOCUS,
  HAIRLINE,
  ICON_BUTTON,
  NUMBER,
  PILL_BUTTON,
  PRESS,
} from "@/components/ui/styles";
import type { LogLevel } from "@/lib/datalink/client";
import { rulerTicks, type Tick } from "@/lib/timeline/ruler";
import {
  DRAG_THRESHOLD_PX,
  fitAll,
  type Limits,
  orderedRange,
  panBy,
  type Range,
  reveal,
  timeAt,
  type View,
  wheelGesture,
  xAt,
  zoomAround,
} from "@/lib/timeline/view";
import { latestAt, rateAt } from "./columns";
import { drawStrip, drawTracks } from "./draw";
import { clock, elapsed, offset, reading, seconds, speed } from "./format";
import {
  clampTime,
  type KeyAction,
  keyAction,
  nextSpeed,
  stepped,
} from "./keys";
import { drawFront, drawWrist, Pictures } from "./pictures";
import { type PlacedRow, placeRows } from "./rows";
import { LEVELS, type MockEvent, type MockRow, makeSession } from "./session";

/** Width of the column of track names, in CSS pixels. */
const NAME_WIDTH = 256;
const RULER_HEIGHT = 28;
/** The expanded timeline's height until the person drags it, and where it is kept. */
const DEFAULT_HEIGHT = 620;
const HEIGHT_KEY = "disrupt.design.timeline.height";
/** Room the layout above keeps, however tall the timeline is dragged. */
const LAYOUT_MIN = 140;
const TOP_BAR = 44;
/** How far into the file has been read, for the collapsed bar's buffered range. */
const BUFFERED_MS = 70_000;

/** Used until the log's level colours are read from the page. */
const FALLBACK_LEVELS: Record<LogLevel, string> = {
  error: "#fb2c36",
  warn: "#ffb900",
  info: "#74d4ff",
  debug: "#e4e4e7",
};

/** Everything that changes while the timeline plays or is dragged: kept out of React. */
interface Live {
  view: View;
  playheadMs: number;
  range: Range | null;
  offsetMs: number;
  playing: boolean;
  speed: number;
  /** 1 forwards, -1 backwards (J). */
  direction: 1 | -1;
  loop: boolean;
  scrollTop: number;
  dirty: boolean;
  lastFrame: number;
  levels: Record<LogLevel, string>;
}

/** What the page's structure is now, for the loop and the listeners that outlive a render. */
interface Structure {
  placed: PlacedRow<MockRow>[];
  folded: ReadonlySet<string>;
  events: MockEvent[];
  expanded: boolean;
  compare: boolean;
}

/** A press under way, and what it turned into. */
type Press =
  | { kind: "ruler"; x0: number; t0: number; moved: boolean }
  | { kind: "scrub" }
  | { kind: "pan"; x0: number; start: View; row: string; moved: boolean }
  | { kind: "slide"; x0: number; offset0: number; row: string; moved: boolean }
  | { kind: "strip" }
  | { kind: "resize"; y0: number; height0: number };

function write(element: HTMLElement | null | undefined, text: string) {
  if (element && element.textContent !== text) element.textContent = text;
}

/** Makes `parent` hold one label per tick, reusing the ones already there. */
function writeTicks(parent: HTMLElement | null, ticks: Tick[]) {
  if (!parent) return;
  while (parent.childElementCount > ticks.length)
    parent.lastElementChild?.remove();
  while (parent.childElementCount < ticks.length) {
    const label = document.createElement("span");
    label.className = "absolute top-1.5 whitespace-nowrap pl-1.5";
    parent.append(label);
  }
  ticks.forEach((tick, i) => {
    const label = parent.children[i] as HTMLElement;
    write(label, tick.label);
    label.style.transform = `translateX(${tick.x}px)`;
  });
}

/** Sizes a canvas to its box in device pixels. True when it changed. */
function fit(canvas: HTMLCanvasElement, dpr: number): boolean {
  const w = Math.round(canvas.clientWidth * dpr);
  const h = Math.round(canvas.clientHeight * dpr);
  if (canvas.width === w && canvas.height === h) return false;
  canvas.width = w;
  canvas.height = h;
  return true;
}

/**
 * Mock-up of the timeline (plan/f5-timeline.md): every topic of a recording as a track
 * under one playhead, as a video editor shows clips, with a second recording slid
 * beside it to compare. Made-up data; nothing is connected.
 */
export function TimelineMock() {
  const session = useMemo(makeSession, []);
  const duration = session.a.durationMs;
  const limits: Limits = useMemo(
    () => ({ minMs: -1_000, maxMs: duration + 1_000, minSpanMs: 50 }),
    [duration],
  );
  const rowById = useMemo(
    () => new Map(session.rows.map((row) => [row.id, row])),
    [session],
  );

  const [expanded, setExpanded] = useState(true);
  const [compare, setCompare] = useState(true);
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set());
  const [selected, setSelected] = useState<string | null>("a:/joint_states");
  const [playing, setPlaying] = useState(false);
  const [rate, setRate] = useState(1);
  const [loop, setLoop] = useState(false);
  const [hasRange, setHasRange] = useState(true);
  const [events, setEvents] = useState<MockEvent[]>(session.a.events);
  const [height, setHeight] = useState(DEFAULT_HEIGHT);

  const { rows: placed, height: listHeight } = useMemo(
    () => placeRows(session.rows, { compare, folded }),
    [session, compare, folded],
  );

  const live = useRef<Live>({
    view: fitAll(limits),
    // The moment the arm stalled, with the error in the log.
    playheadMs: 52_340,
    range: { startMs: 51_500, endMs: 54_000 },
    offsetMs: session.offsetMs,
    playing: false,
    speed: 1,
    direction: 1,
    loop: false,
    scrollTop: 0,
    dirty: true,
    lastFrame: 0,
    levels: FALLBACK_LEVELS,
  });
  const structure = useRef<Structure>({
    placed,
    folded,
    events,
    expanded,
    compare,
  });
  const pictures = useRef<Pictures | null>(null);
  const press = useRef<Press | null>(null);

  const sectionRef = useRef<HTMLElement>(null);
  const layoutRef = useRef<HTMLElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const stripRef = useRef<HTMLCanvasElement>(null);
  const rulerRef = useRef<HTMLDivElement>(null);
  const ticksRef = useRef<HTMLDivElement>(null);
  const pillRef = useRef<HTMLSpanElement>(null);
  const clockRef = useRef<HTMLSpanElement>(null);
  const elapsedRef = useRef<HTMLSpanElement>(null);
  const spanRef = useRef<HTMLSpanElement>(null);
  const rangeRef = useRef<HTMLSpanElement>(null);
  const offsetRef = useRef<HTMLSpanElement>(null);
  const probesRef = useRef<HTMLDivElement>(null);
  const values = useRef(new Map<string, HTMLElement>());
  const cameras = useRef(
    new Map<
      "front" | "wrist",
      {
        canvas: HTMLCanvasElement | null;
        caption: HTMLElement | null;
        drawn: string;
      }
    >([
      ["front", { canvas: null, caption: null, drawn: "" }],
      ["wrist", { canvas: null, caption: null, drawn: "" }],
    ]),
  );

  // The loop and the listeners read the structure through a ref, set after each render.
  useEffect(() => {
    structure.current = { placed, folded, events, expanded, compare };
    live.current.playing = playing;
    live.current.speed = rate;
    live.current.loop = loop;
    live.current.dirty = true;
  });

  // The log's level colours, read from the same classes the log uses everywhere.
  useEffect(() => {
    const probes = probesRef.current;
    if (!probes) return;
    const levels = { ...FALLBACK_LEVELS };
    for (const element of probes.querySelectorAll<HTMLElement>(
      "[data-level]",
    )) {
      const colour = getComputedStyle(element).backgroundColor;
      const level = element.dataset.level as LogLevel;
      if (colour && colour !== "rgba(0, 0, 0, 0)") levels[level] = colour;
    }
    live.current.levels = levels;
    live.current.dirty = true;
    // Text on the canvas waits for the bundled faces.
    document.fonts?.ready.then(() => {
      live.current.dirty = true;
    });
  }, []);

  // The height the person last dragged the timeline to.
  useEffect(() => {
    try {
      const saved = Number(window.localStorage.getItem(HEIGHT_KEY));
      if (saved > 0) {
        setHeight(
          Math.min(
            window.innerHeight - TOP_BAR - LAYOUT_MIN,
            Math.max(200, saved),
          ),
        );
      }
    } catch {
      // Storage can be blocked; the default height is fine.
    }
  }, []);

  // Anything that resizes asks for a frame.
  useEffect(() => {
    const observer = new ResizeObserver(() => {
      live.current.dirty = true;
    });
    // The tracks' box exists only while they are shown.
    const body = expanded ? bodyRef.current : null;
    for (const element of [
      sectionRef.current,
      layoutRef.current,
      body,
      cameras.current.get("front")?.canvas,
      cameras.current.get("wrist")?.canvas,
    ]) {
      if (element) observer.observe(element);
    }
    return () => observer.disconnect();
  }, [expanded]);

  // One loop draws everything: the tracks or the strip, the playhead's time, the
  // values under it and the cameras. It draws only when something changed.
  useEffect(() => {
    pictures.current ??= new Pictures();
    const pictureCache = pictures.current;

    const drawCamera = (
      which: "front" | "wrist",
      rowId: string,
      t: number,
      dpr: number,
    ) => {
      const camera = cameras.current.get(which);
      const data = rowById.get(rowId)?.data;
      if (!camera?.canvas || !data) return;
      const resized = fit(camera.canvas, dpr);
      const i = latestAt(data.times, t);
      const period = 1000 / (data.rateHz ?? 30);
      const stale = i < 0 || t - data.times[i] > 5 * period;
      const key = `${i}:${stale}`;
      if (stale) {
        write(
          camera.caption,
          i < 0
            ? "No picture yet"
            : `No picture for ${seconds(t - data.times[i])}`,
        );
      } else {
        write(camera.caption, clock(session.a.startOfDayMs + data.times[i]));
      }
      if (!resized && camera.drawn === key) return;
      camera.drawn = key;
      const ctx = camera.canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = "#f4f4f5";
      ctx.fillRect(0, 0, camera.canvas.width, camera.canvas.height);
      if (i < 0) return;
      (which === "front" ? drawFront : drawWrist)(
        ctx,
        camera.canvas.width,
        camera.canvas.height,
        data.times[i],
      );
      if (stale) {
        // The last picture stays, faded, so the person sees what it saw before it stopped.
        ctx.fillStyle = "rgba(255,255,255,0.65)";
        ctx.fillRect(0, 0, camera.canvas.width, camera.canvas.height);
      }
    };

    const writeValues = () => {
      const s = live.current;
      for (const [id, element] of values.current) {
        const row = rowById.get(id);
        const data = row?.data;
        if (!row || !data) continue;
        const t =
          row.recording === "b" ? s.playheadMs - s.offsetMs : s.playheadMs;
        const i = latestAt(data.times, t);
        if (data.kind === "density") {
          write(element, String(i < 0 ? 0 : rateAt(data.times, t)).padStart(3));
          continue;
        }
        const period = 1000 / (data.rateHz ?? 1);
        const recording = row.recording === "a" ? session.a : session.b;
        const stale =
          i < 0 || t - data.times[i] > 5 * period || t > recording.durationMs;
        write(
          element,
          stale || !data.values
            ? "–".padStart(6)
            : reading(data.values[i], data.decimals ?? 2, 6),
        );
      }
    };

    /** Gives both cameras the largest 4:3 box that fits side by side in the layout. */
    const placeCameras = () => {
      const layout = layoutRef.current;
      if (!layout) return;
      const caption = 28;
      const room = layout.clientHeight - 12 - caption;
      const across = (layout.clientWidth - 48 - 32) / 2;
      const w = Math.max(0, Math.floor(Math.min((room * 4) / 3, across)));
      const h = Math.floor((w * 3) / 4);
      for (const camera of cameras.current.values()) {
        if (!camera.canvas) continue;
        camera.canvas.style.width = `${w}px`;
        camera.canvas.style.height = `${h}px`;
      }
    };

    const render = () => {
      const s = live.current;
      const st = structure.current;
      const dpr = window.devicePixelRatio || 1;
      placeCameras();
      write(clockRef.current, clock(session.a.startOfDayMs + s.playheadMs));
      write(
        elapsedRef.current,
        `${elapsed(s.playheadMs)} of ${elapsed(duration)}`,
      );
      drawCamera("front", "a:/camera/front/image_raw", s.playheadMs, dpr);
      drawCamera("wrist", "a:/camera/wrist/compressed", s.playheadMs, dpr);
      writeValues();

      if (!st.expanded) {
        const strip = stripRef.current;
        const ctx = strip?.getContext("2d");
        if (!strip || !ctx) return;
        fit(strip, dpr);
        drawStrip(ctx, {
          width: strip.clientWidth,
          height: strip.clientHeight,
          dpr,
          session,
          events: st.events,
          playheadMs: s.playheadMs,
          range: s.range,
          bufferedMs: BUFFERED_MS,
        });
        return;
      }

      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx) return;
      fit(canvas, dpr);
      const width = canvas.clientWidth;
      const ticks = rulerTicks(
        s.view.startMs,
        s.view.spanMs,
        width,
        session.a.startOfDayMs,
      );
      writeTicks(ticksRef.current, ticks.major);
      drawTracks(ctx, {
        width,
        height: canvas.clientHeight,
        dpr,
        rulerHeight: RULER_HEIGHT,
        view: s.view,
        rows: st.placed,
        scrollTop: s.scrollTop,
        session,
        events: st.events,
        offsetMs: s.offsetMs,
        folded: st.folded,
        playheadMs: s.playheadMs,
        range: s.range,
        levels: s.levels,
        minorTicks: ticks.minor,
        majorTicks: ticks.major.map((tick) => tick.x),
        pictures: pictureCache,
      });
      canvas.dataset.viewStart = String(s.view.startMs);
      canvas.dataset.viewSpan = String(s.view.spanMs);

      const pill = pillRef.current;
      if (pill) {
        const x = xAt(s.view, width, s.playheadMs);
        write(pill, clock(session.a.startOfDayMs + s.playheadMs));
        const half = pill.offsetWidth / 2;
        pill.style.transform = `translateX(${Math.min(width - 2 * half, Math.max(0, x - half))}px)`;
        pill.style.visibility = x < 0 || x > width ? "hidden" : "visible";
      }
      write(spanRef.current, seconds(s.view.spanMs));
      if (s.range)
        write(rangeRef.current, seconds(s.range.endMs - s.range.startMs));
      write(offsetRef.current, offset(s.offsetMs));
    };

    let frame = 0;
    const tick = (now: number) => {
      frame = requestAnimationFrame(tick);
      const s = live.current;
      const dt = s.lastFrame ? Math.min(100, now - s.lastFrame) : 0;
      s.lastFrame = now;
      if (s.playing) {
        let t = s.playheadMs + dt * s.speed * s.direction;
        const r = s.range;
        if (
          s.loop &&
          r &&
          r.endMs > r.startMs &&
          s.direction === 1 &&
          t > r.endMs
        ) {
          t = r.startMs + ((t - r.endMs) % (r.endMs - r.startMs));
        }
        if (t >= duration || t <= 0) {
          t = clampTime(t, 0, duration);
          s.playing = false;
          setPlaying(false);
        }
        s.playheadMs = t;
        s.view = reveal(s.view, t, limits);
        s.dirty = true;
      }
      if (!s.dirty) return;
      s.dirty = false;
      render();
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [session, rowById, duration, limits]);

  // Foxglove's keys. Nothing animates in answer to one: the playhead jumps.
  useEffect(() => {
    const act = (action: KeyAction) => {
      const s = live.current;
      const play = (direction: 1 | -1) => {
        s.direction = direction;
        s.playing = true;
        setPlaying(true);
      };
      switch (action.kind) {
        case "toggle-play":
          if (s.playing) {
            s.playing = false;
            setPlaying(false);
          } else {
            if (s.playheadMs >= duration) s.playheadMs = 0;
            play(1);
          }
          break;
        case "step":
          s.playheadMs = stepped(s.playheadMs, action.ms, 0, duration);
          break;
        case "go-to-start":
          s.playheadMs = 0;
          break;
        case "go-to-end":
          s.playheadMs = duration;
          break;
        case "speed":
          s.speed = nextSpeed(s.speed, action.by);
          setRate(s.speed);
          break;
        case "mark-event": {
          const from = s.range ?? {
            startMs: s.playheadMs,
            endMs: Math.min(duration, s.playheadMs + 1_000),
          };
          setEvents((all) => [
            ...all,
            {
              name: `Marked ${all.length - session.a.events.length + 1}`,
              startMs: from.startMs,
              endMs: from.endMs,
              slot: 6,
            },
          ]);
          break;
        }
        case "range-start":
          s.range = {
            startMs: s.playheadMs,
            endMs: Math.max(s.playheadMs, s.range?.endMs ?? s.playheadMs),
          };
          setHasRange(true);
          break;
        case "range-end":
          s.range = {
            startMs: Math.min(s.playheadMs, s.range?.startMs ?? s.playheadMs),
            endMs: s.playheadMs,
          };
          setHasRange(true);
          break;
        case "shuttle":
          if (action.direction === 0) {
            s.playing = false;
            setPlaying(false);
          } else if (s.playing && s.direction === action.direction) {
            s.speed = nextSpeed(s.speed, 1);
            setRate(s.speed);
          } else {
            play(action.direction);
          }
          break;
      }
      s.view = reveal(s.view, s.playheadMs, limits);
      s.dirty = true;
    };

    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, select, [contenteditable]")) return;
      const action = keyAction(event);
      if (!action) return;
      event.preventDefault();
      act(action);
    };
    // Space plays, even with a button focused, so the button must not take it too.
    const onKeyUp = (event: KeyboardEvent) => {
      if (
        event.key === " " &&
        (event.target as HTMLElement | null)?.closest("button")
      ) {
        event.preventDefault();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp, true);
    };
  }, [duration, limits, session]);

  // Presses and drags: on the ruler, the tracks, the strip and the edge that resizes.
  useEffect(() => {
    const section = sectionRef.current;
    if (!section) return;
    const trackX = (event: PointerEvent) => {
      const box = canvasRef.current?.getBoundingClientRect();
      return { x: event.clientX - (box?.left ?? 0), width: box?.width ?? 1 };
    };

    const onDown = (event: PointerEvent) => {
      if (event.button !== 0) return;
      const zone = (event.target as HTMLElement).closest<HTMLElement>(
        "[data-zone]",
      );
      if (!zone) return;
      const s = live.current;
      const kind = zone.dataset.zone;
      if (kind === "resize") {
        press.current = {
          kind,
          y0: event.clientY,
          height0: section.offsetHeight,
        };
      } else if (kind === "strip") {
        press.current = { kind };
        scrubStrip(event);
      } else if (kind === "ruler") {
        const { x, width } = trackX(event);
        const atPlayhead = Math.abs(x - xAt(s.view, width, s.playheadMs)) <= 6;
        press.current = atPlayhead
          ? { kind: "scrub" }
          : {
              kind: "ruler",
              x0: x,
              t0: timeAt(s.view, width, x),
              moved: false,
            };
      } else if (kind === "track") {
        const row = zone.dataset.row ?? "";
        const { x } = trackX(event);
        press.current =
          structure.current.compare && rowById.get(row)?.recording === "b"
            ? { kind: "slide", x0: x, offset0: s.offsetMs, row, moved: false }
            : { kind: "pan", x0: x, start: s.view, row, moved: false };
      } else {
        return;
      }
      section.setPointerCapture(event.pointerId);
      event.preventDefault();
    };

    const scrubStrip = (event: PointerEvent) => {
      const box = stripRef.current?.getBoundingClientRect();
      if (!box) return;
      const share = (event.clientX - box.left) / box.width;
      live.current.playheadMs = Math.round(
        clampTime(share * duration, 0, duration),
      );
      live.current.dirty = true;
    };

    const onMove = (event: PointerEvent) => {
      const p = press.current;
      if (!p) return;
      const s = live.current;
      const { x, width } = trackX(event);
      const dragged = (x0: number) => Math.abs(x - x0) > DRAG_THRESHOLD_PX;
      switch (p.kind) {
        case "resize":
          setHeight(
            Math.min(
              window.innerHeight - TOP_BAR - LAYOUT_MIN,
              Math.max(200, p.height0 - (event.clientY - p.y0)),
            ),
          );
          return;
        case "strip":
          scrubStrip(event);
          return;
        case "scrub":
          s.playheadMs = Math.round(
            clampTime(timeAt(s.view, width, x), 0, duration),
          );
          break;
        case "ruler":
          if (!p.moved && !dragged(p.x0)) return;
          p.moved = true;
          s.range = orderedRange(
            clampTime(Math.round(p.t0), 0, duration),
            clampTime(Math.round(timeAt(s.view, width, x)), 0, duration),
          );
          setHasRange(true);
          break;
        case "pan":
          if (!p.moved && !dragged(p.x0)) return;
          p.moved = true;
          s.view = panBy(
            p.start,
            (-(x - p.x0) * p.start.spanMs) / width,
            limits,
          );
          break;
        case "slide":
          if (!p.moved && !dragged(p.x0)) return;
          p.moved = true;
          s.offsetMs = Math.round(
            p.offset0 + ((x - p.x0) * s.view.spanMs) / width,
          );
          break;
      }
      s.dirty = true;
    };

    const onUp = (event: PointerEvent) => {
      const p = press.current;
      press.current = null;
      if (!p) return;
      const s = live.current;
      if (p.kind === "resize") {
        try {
          window.localStorage.setItem(HEIGHT_KEY, String(section.offsetHeight));
        } catch {
          // Not kept, then; it still works.
        }
      } else if (p.kind === "ruler" && !p.moved) {
        s.playheadMs = clampTime(Math.round(p.t0), 0, duration);
      } else if ((p.kind === "pan" || p.kind === "slide") && !p.moved) {
        const row = p.row;
        setSelected((current) => (current === row ? null : row));
      }
      s.dirty = true;
      if (section.hasPointerCapture(event.pointerId)) {
        section.releasePointerCapture(event.pointerId);
      }
    };

    section.addEventListener("pointerdown", onDown);
    section.addEventListener("pointermove", onMove);
    section.addEventListener("pointerup", onUp);
    section.addEventListener("pointercancel", onUp);
    return () => {
      section.removeEventListener("pointerdown", onDown);
      section.removeEventListener("pointermove", onMove);
      section.removeEventListener("pointerup", onUp);
      section.removeEventListener("pointercancel", onUp);
    };
  }, [duration, limits, rowById]);

  // Pinch, or Command and scroll, zooms around the pointer; a sideways swipe pans.
  useEffect(() => {
    const body = bodyRef.current;
    if (!expanded || !body) return;
    const onWheel = (event: WheelEvent) => {
      const box = canvasRef.current?.getBoundingClientRect();
      if (!box) return;
      const x = Math.min(box.width, Math.max(0, event.clientX - box.left));
      const gesture = wheelGesture(event, x, box.width);
      if (!gesture) return;
      event.preventDefault();
      const s = live.current;
      s.view =
        gesture.kind === "zoom"
          ? zoomAround(s.view, gesture.factor, gesture.anchor, limits)
          : panBy(s.view, gesture.fraction * s.view.spanMs, limits);
      s.dirty = true;
    };
    body.addEventListener("wheel", onWheel, { passive: false });
    return () => body.removeEventListener("wheel", onWheel);
  }, [expanded, limits]);

  const togglePlay = () => {
    const s = live.current;
    if (!s.playing && s.playheadMs >= duration) s.playheadMs = 0;
    s.direction = 1;
    s.playing = !s.playing;
    setPlaying(s.playing);
  };

  const selectedRow = selected ? rowById.get(selected) : undefined;

  return (
    <main className="flex h-dvh flex-col overflow-hidden bg-white tracking-tight text-zinc-900">
      <h1 className="sr-only">Timeline</h1>
      <div ref={probesRef} hidden>
        {LEVELS.map((level) => (
          <span
            key={level}
            data-level={level}
            className={LEVEL_LOOK[level].mark}
          />
        ))}
      </div>

      <header className="flex h-11 shrink-0 items-center gap-2 px-4 text-[13px]">
        <PlayIcon aria-hidden className="size-3.5 shrink-0 text-indigo-500" />
        <span className="shrink-0 text-zinc-500">Playing back</span>
        <span className="truncate font-medium tracking-tighter">
          {session.a.file}
        </span>
        {compare && (
          <>
            <span className="shrink-0 text-zinc-500">compared with</span>
            <span className="truncate font-medium tracking-tighter">
              {session.b.file}
            </span>
          </>
        )}
      </header>

      <section
        ref={layoutRef}
        aria-label="Layout"
        className="flex min-h-0 flex-1 gap-8 overflow-hidden px-6 pb-3"
      >
        {(
          [
            ["front", "/camera/front/image_raw"],
            ["wrist", "/camera/wrist/compressed"],
          ] as const
        ).map(([which, topic]) => (
          <figure key={which} className="flex min-w-0 flex-col">
            <figcaption className="flex h-7 shrink-0 items-center gap-2 text-[13px]">
              <span className="truncate text-zinc-500">{topic}</span>
              <span
                ref={(element) => {
                  const camera = cameras.current.get(which);
                  if (camera) camera.caption = element;
                }}
                className={`${NUMBER} shrink-0 text-[12px] text-zinc-400`}
              />
            </figcaption>
            <canvas
              ref={(element) => {
                const camera = cameras.current.get(which);
                if (camera) {
                  camera.canvas = element;
                  camera.drawn = "";
                }
              }}
              className="block rounded-lg outline-1 -outline-offset-1 outline-black/10"
            />
          </figure>
        ))}
      </section>

      <section
        ref={sectionRef}
        aria-label="Timeline"
        data-testid="timeline"
        data-expanded={expanded}
        className="relative flex shrink-0 flex-col border-t border-zinc-100 select-none"
        style={expanded ? { height } : undefined}
      >
        {expanded && (
          <div
            data-zone="resize"
            aria-hidden
            title="Drag to resize the timeline"
            className="absolute inset-x-0 -top-1.5 z-20 h-3 cursor-row-resize"
          />
        )}

        <div className="flex h-11 shrink-0 items-center gap-2 pr-3 pl-2.5">
          <button
            type="button"
            onClick={togglePlay}
            aria-label={playing ? "Pause" : "Play"}
            title={`${playing ? "Pause" : "Play"} (Space)`}
            className={clsx(ICON_BUTTON, "size-8 text-zinc-700")}
          >
            {playing ? (
              <PauseIcon className="size-4" />
            ) : (
              // The triangle's weight sits left of its box; nudged so it looks centred.
              <PlayIcon className="size-4 translate-x-px" />
            )}
          </button>
          <span
            ref={clockRef}
            data-testid="playhead-time"
            className={`${NUMBER} text-[13px] font-medium text-zinc-900`}
          />
          <span
            ref={elapsedRef}
            className={`${NUMBER} hidden text-[12px] text-zinc-400 md:inline`}
          />
          <button
            type="button"
            onClick={() => {
              const next = nextSpeed(live.current.speed, 1);
              const wrapped = next === live.current.speed ? 0.01 : next;
              live.current.speed = wrapped;
              setRate(wrapped);
            }}
            title="Playback speed (Shift ↑ and ↓)"
            className={clsx(
              PILL_BUTTON,
              HAIRLINE,
              NUMBER,
              "ml-1 px-2.5 text-[12px] text-zinc-600 hover:text-zinc-900",
            )}
          >
            {speed(rate)}
          </button>

          {expanded ? (
            <div className="min-w-0 flex-1" />
          ) : (
            <canvas
              ref={stripRef}
              data-zone="strip"
              data-testid="playback-strip"
              className="mx-3 h-8 min-w-0 flex-1 cursor-pointer"
            />
          )}

          {expanded && hasRange && (
            <div className="flex shrink-0 items-center gap-0.5 text-[12px]">
              <span className="mr-1.5 text-zinc-400">Range</span>
              <span ref={rangeRef} className={`${NUMBER} mr-1 text-zinc-900`} />
              <button
                type="button"
                aria-pressed={loop}
                aria-label="Loop the range"
                title="Loop the range"
                onClick={() => setLoop((on) => !on)}
                className={clsx(
                  ICON_BUTTON,
                  loop && "bg-indigo-50 text-indigo-600",
                )}
              >
                <RectangleRepeatIcon className="size-4" />
              </button>
              <button
                type="button"
                aria-label="Mark the range as an event"
                title="Mark as an event (⌘E)"
                onClick={() => {
                  const r = live.current.range;
                  if (!r) return;
                  setEvents((all) => [
                    ...all,
                    {
                      name: `Marked ${all.length - session.a.events.length + 1}`,
                      startMs: r.startMs,
                      endMs: r.endMs,
                      slot: 6,
                    },
                  ]);
                }}
                className={ICON_BUTTON}
              >
                <FlagIcon className="size-4" />
              </button>
              <button
                type="button"
                aria-label="Clear the range"
                title="Clear the range"
                onClick={() => {
                  live.current.range = null;
                  live.current.dirty = true;
                  setHasRange(false);
                }}
                className={ICON_BUTTON}
              >
                <XIcon className="size-3.5" />
              </button>
            </div>
          )}

          {expanded && selectedRow?.data && (
            <div className="ml-4 flex min-w-0 items-center gap-1.5 text-[12px]">
              <span className="truncate font-medium tracking-tighter text-indigo-700">
                {selectedRow.name}
              </span>
              <span className="mr-1 truncate text-zinc-400">
                {selectedRow.detail}
              </span>
              {["Plot", "Raw messages", "Add to layout"].map((action) => (
                <button
                  key={action}
                  type="button"
                  className={clsx(
                    PILL_BUTTON,
                    "bg-zinc-100 px-2.5 text-[12px] text-zinc-700 hover:bg-zinc-200 hover:text-zinc-900",
                  )}
                >
                  {action}
                </button>
              ))}
            </div>
          )}

          {expanded && (
            <button
              type="button"
              aria-pressed={compare}
              onClick={() => setCompare((on) => !on)}
              className={clsx(
                PILL_BUTTON,
                "ml-4 px-3 text-[12px]",
                compare
                  ? "bg-indigo-50 text-indigo-600"
                  : `${HAIRLINE} text-zinc-600 hover:text-zinc-900`,
              )}
            >
              Compare
            </button>
          )}
          <button
            type="button"
            aria-expanded={expanded}
            onClick={() => setExpanded((open) => !open)}
            className={clsx(
              PILL_BUTTON,
              HAIRLINE,
              "ml-1 gap-1 pr-2 pl-3 text-[12px] text-zinc-600 hover:text-zinc-900",
            )}
          >
            {expanded ? "Hide tracks" : "Tracks"}
            {expanded ? (
              <ArrowDown2Icon className="size-3.5 text-zinc-400" />
            ) : (
              <ArrowUp2Icon className="size-3.5 text-zinc-400" />
            )}
          </button>
        </div>

        {expanded && (
          <div ref={bodyRef} className="relative min-h-0 flex-1">
            {/* A canvas's own pixel size would set its box, so a box of definite size holds it. */}
            <div
              className="pointer-events-none absolute inset-y-0 right-0"
              style={{ left: NAME_WIDTH }}
            >
              <canvas
                ref={canvasRef}
                data-testid="timeline-canvas"
                className="block size-full"
              />
            </div>
            <div
              className="absolute inset-x-0 top-0 flex"
              style={{ height: RULER_HEIGHT }}
            >
              <div
                className="flex shrink-0 items-center gap-1.5 pr-3 pl-4 text-[12px]"
                style={{ width: NAME_WIDTH }}
              >
                <span className="text-zinc-400">Showing</span>
                <span ref={spanRef} className={`${NUMBER} text-zinc-600`} />
                <button
                  type="button"
                  onClick={() => {
                    live.current.view = fitAll(limits);
                    live.current.dirty = true;
                  }}
                  className={`relative ml-auto rounded-md px-1.5 py-0.5 text-zinc-500 after:absolute after:-inset-x-1 after:-inset-y-2.5 hover:bg-zinc-100 hover:text-zinc-900 ${PRESS} ${FOCUS}`}
                >
                  Fit
                </button>
              </div>
              <div
                ref={rulerRef}
                data-zone="ruler"
                title="Click to move the playhead, drag to select a range"
                className="relative min-w-0 flex-1 cursor-col-resize overflow-hidden"
              >
                <div
                  ref={ticksRef}
                  className="pointer-events-none absolute inset-0 text-[11px] tabular-nums text-zinc-400"
                />
                <span
                  ref={pillRef}
                  data-testid="playhead"
                  className="pointer-events-none absolute top-1 left-0 rounded-full bg-zinc-900 px-1.5 py-[3px] font-mono text-[11px] leading-none tracking-normal text-white"
                />
              </div>
            </div>
            <div
              data-testid="tracks"
              onScroll={(event) => {
                live.current.scrollTop = event.currentTarget.scrollTop;
                live.current.dirty = true;
              }}
              className="absolute inset-x-0 bottom-0 overflow-y-auto overscroll-contain"
              style={{ top: RULER_HEIGHT }}
            >
              <div style={{ height: listHeight }}>
                {placed.map((row) => (
                  <TrackRow
                    key={row.spec.id}
                    row={row}
                    selected={row.spec.id === selected}
                    folded={folded.has(row.spec.id)}
                    onSelect={() =>
                      setSelected((current) =>
                        current === row.spec.id ? null : row.spec.id,
                      )
                    }
                    onFold={() =>
                      setFolded((all) => {
                        const next = new Set(all);
                        if (!next.delete(row.spec.id)) next.add(row.spec.id);
                        return next;
                      })
                    }
                    valueRef={(element) => {
                      if (element) values.current.set(row.spec.id, element);
                      else values.current.delete(row.spec.id);
                    }}
                    offsetRef={row.spec.id === "b" ? offsetRef : undefined}
                  />
                ))}
              </div>
            </div>
          </div>
        )}
      </section>
    </main>
  );
}

/** One row: its name and what it reads at the playhead on the left, the canvas behind the rest. */
function TrackRow({
  row,
  selected,
  folded,
  onSelect,
  onFold,
  valueRef,
  offsetRef,
}: {
  row: PlacedRow<MockRow>;
  selected: boolean;
  folded: boolean;
  onSelect: () => void;
  onFold: () => void;
  valueRef: (element: HTMLElement | null) => void;
  offsetRef?: React.Ref<HTMLSpanElement>;
}) {
  const { spec, height } = row;
  const data = spec.data;
  let name: React.ReactNode;

  if (spec.kind === "recording") {
    name = (
      <div className="flex h-full min-w-0 items-end gap-2 pr-3 pb-1.5 pl-4 text-[12px]">
        <span className="max-w-full shrink-0 truncate font-medium tracking-tighter text-zinc-800">
          {spec.label}
        </span>
        {spec.recording === "b" ? (
          <span className="flex shrink-0 items-baseline gap-1 text-zinc-400">
            slid
            <span ref={offsetRef} className={`${NUMBER} text-zinc-700`} />
          </span>
        ) : (
          <span className="truncate text-zinc-400">{spec.detail}</span>
        )}
      </div>
    );
  } else if (spec.kind === "group") {
    name = (
      <button
        type="button"
        aria-expanded={!folded}
        onClick={onFold}
        className={`flex h-full w-full min-w-0 items-center gap-1.5 pr-3 pl-3 text-left text-[13px] hover:bg-zinc-50 ${FOCUS}`}
      >
        <ArrowDown2Icon
          aria-hidden
          className={clsx(
            "size-3.5 shrink-0 text-zinc-400",
            folded && "-rotate-90",
          )}
        />
        <span className="truncate text-zinc-700">{spec.label}</span>
        <span className="shrink-0 text-[12px] text-zinc-400">
          {spec.detail}
        </span>
      </button>
    );
  } else {
    const reads = data?.kind === "numeric" || data?.kind === "density";
    name = (
      <button
        type="button"
        aria-pressed={selected}
        onClick={onSelect}
        className={clsx(
          "flex h-full w-full min-w-0 items-center gap-2 pr-3 text-left text-[13px]",
          spec.group ? "pl-8" : "pl-4",
          selected ? "bg-indigo-50/60" : "hover:bg-zinc-50",
          FOCUS,
        )}
      >
        <span className="flex min-w-0 flex-1 items-baseline gap-1.5">
          <span
            className={clsx(
              "max-w-full shrink-0 truncate",
              selected ? "text-indigo-700" : "text-zinc-800",
            )}
          >
            {spec.label}
          </span>
          <span className="truncate text-[12px] text-zinc-400">
            {spec.detail}
          </span>
        </span>
        {reads && (
          <span className="flex shrink-0 items-baseline gap-1 text-[12px]">
            <span
              ref={valueRef}
              className={`${NUMBER} whitespace-pre text-zinc-900`}
            />
            <span className="w-7 text-zinc-400">
              {data?.kind === "density" ? "Hz" : data?.unit}
            </span>
          </span>
        )}
      </button>
    );
  }

  return (
    <div
      data-testid="track"
      data-track={spec.id}
      data-selected={selected || undefined}
      className="relative flex"
      style={{ height }}
    >
      <div className="shrink-0 bg-white" style={{ width: NAME_WIDTH }}>
        {name}
      </div>
      <div
        data-zone="track"
        data-row={spec.id}
        title={
          spec.recording === "b" ? "Drag to slide this recording" : undefined
        }
        className={clsx(
          "min-w-0 flex-1 touch-none",
          spec.recording === "b"
            ? "cursor-ew-resize"
            : "cursor-grab active:cursor-grabbing",
        )}
      />
      {selected && (
        <span
          aria-hidden
          className="pointer-events-none absolute inset-0 rounded-md ring-[1.5px] ring-indigo-500 ring-inset"
        />
      )}
    </div>
  );
}
